#!/usr/bin/env bun
// Bancada visual da toolbar. Nenhum modelo da crew lê imagem, então a prova de
// uma mudança de interface é número: esta sonda abre o app, recorta a área
// cliente, conta pixel que mudou e lê cor por ponto.
//
//   bun scripts/verify-toolbar.ts --shot [arquivo.png] [--click x,y] [--key down|up|enter|esc]
//   bun scripts/verify-toolbar.ts --diff <a.png> <b.png> [--tolerance N]
//   bun scripts/verify-toolbar.ts --probe x,y[,x,y...] [--from arquivo.png]
//
// O shot mede a área cliente em pixel físico (DPI-aware), a mesma origem que o
// `--probe` usa. Onde o recorte mora fica anotado em `.verify/last-shot` para o
// `--probe` achar o shot mais recente sem argumento. Ver docs/design/04-bancada-visual.md.
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { inflateSync } from "node:zlib";

const ROOT = join(import.meta.dir, "..");
const WORK = join(ROOT, ".verify");
const LAST = join(WORK, "last-shot");
const SAMPLE = join(ROOT, "public", "samples", "guia-folio.pdf");

// ---------------------------------------------------------------- argumentos

const argv = process.argv.slice(2);
const opts = { tolerance: 0, from: "", fresh: false, click: "", key: "" };
const free: string[] = [];
for (let i = 0; i < argv.length; i++) {
  const a = argv[i];
  if (a === "--tolerance") opts.tolerance = Number(argv[++i] ?? 0);
  else if (a === "--from") opts.from = argv[++i] ?? "";
  else if (a === "--fresh") opts.fresh = true;
  else if (a === "--click") opts.click = argv[++i] ?? "";
  else if (a === "--key") opts.key = argv[++i] ?? "";
  else if (a === "-h" || a === "--help") usage(0);
  else free.push(a);
}

function usage(code: number): never {
  const doc = [
    "uso:",
    "  bun scripts/verify-toolbar.ts --shot [arquivo.png] [--click x,y] [--key down|up|enter|esc]",
    "  bun scripts/verify-toolbar.ts --diff <a.png> <b.png> [--tolerance N]",
    "  bun scripts/verify-toolbar.ts --probe x,y[,x,y...] [--from arquivo.png]",
    "",
    "--shot       abre (ou reaproveita) o TsuruPDF com public/samples/guia-folio.pdf e recorta a área cliente",
    "--click      com --shot, clica o ponto da área cliente antes de recortar (abre menu, escolhe linha)",
    "--key        com --shot, manda uma tecla depois do clique: down, up, enter ou esc",
    "--diff       conta os pixels diferentes entre dois shots e desenha as caixas das diferenças",
    "--probe      imprime a cor de cada ponto no shot mais recente (ou em --from)",
    "--tolerance  canal máximo que conta como igual no --diff (padrão 0, exato)",
    "--fresh      com --shot, abre uma janela nova em vez de medir a que já está aberta",
  ].join("\n");
  console.log(doc);
  process.exit(code);
}

// ---------------------------------------------------------------- captura

/**
 * Passa por PowerShell porque a receita já está provada neste dispositivo:
 * `AttachThreadInput` antes de `SetForegroundWindow` (sem isso o app não sobe
 * para a frente e as teclas não chegam), `SetWindowPos` com `HWND_TOPMOST`
 * antes do `CopyFromScreen` (o terminal que roda o comando fica na frente e o
 * recorte pega o terminal) e `GetClientRect`+`ClientToScreen`, porque o rect da
 * janela inclui title bar e sombra e corta a barra.
 */
const CAPTURE_PS = String.raw`
param(
  [Parameter(Mandatory=$true)][string]$Exe,
  [Parameter(Mandatory=$true)][string]$Pdf,
  [Parameter(Mandatory=$true)][string]$Out,
  [string]$WorkDir = "",
  [switch]$Fresh,
  [string]$Click = "",
  [string]$Key = "",
  [int]$TimeoutMs = 20000,
  [int]$SettleMs = 1400
)
$ErrorActionPreference = "Stop"

Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public class V {
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int c);
  [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h, ref POINT p);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, IntPtr pid);
  [DllImport("user32.dll")] public static extern bool AttachThreadInput(uint a, uint b, bool f);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int cx, int cy, uint flags);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint dx, uint dy, uint data, UIntPtr extra);
  [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
  [DllImport("kernel32.dll")] public static extern uint GetCurrentThreadId();
  public struct RECT { public int Left, Top, Right, Bottom; }
  public struct POINT { public int X, Y; }
}
'@
[V]::SetProcessDPIAware() | Out-Null

function Fail($msg) { Write-Output "error $msg"; exit 1 }

$proc = $null
$reused = $false
if (-not $Fresh) {
  $running = @(Get-Process -Name TsuruPDF -ErrorAction SilentlyContinue)
  if ($running.Count -gt 0) { $proc = $running[0]; $reused = $true }
}
if ($null -eq $proc) {
  if (-not (Test-Path $Exe)) { Fail "binario ausente: $Exe" }
  $quoted = '"' + $Pdf + '"'
  if ($WorkDir) { $proc = Start-Process -FilePath $Exe -ArgumentList $quoted -WorkingDirectory $WorkDir -PassThru }
  else { $proc = Start-Process -FilePath $Exe -ArgumentList $quoted -PassThru }
}

$deadline = (Get-Date).AddMilliseconds($TimeoutMs)
$h = [IntPtr]::Zero
$w = 0
$ht = 0
# A janela só existe para o GetClientRect depois do primeiro frame: esperar o
# handle aparecer não basta, a área cliente fica 0x0 por um instante.
while ((Get-Date) -lt $deadline) {
  if ($proc.HasExited) { Fail "o processo $($proc.Id) saiu antes de abrir a janela" }
  $proc.Refresh()
  # MainWindowHandle vem vazio em momentos de recriação da janela; tratar vazio e
  # zero do mesmo jeito evita passar null para a API do Windows.
  $cand = $null
  try { $cand = [IntPtr]$proc.MainWindowHandle } catch { $cand = $null }
  if ($null -ne $cand -and $cand -ne [IntPtr]::Zero) {
    if ($cand -ne $h) {
      $h = $cand
      if ([V]::IsIconic($h)) { [V]::ShowWindow($h, 9) | Out-Null }
      $fgT = [V]::GetWindowThreadProcessId([V]::GetForegroundWindow(), [IntPtr]::Zero)
      $me = [V]::GetCurrentThreadId()
      [V]::AttachThreadInput($me, $fgT, $true) | Out-Null
      [V]::SetForegroundWindow($h) | Out-Null
      [V]::AttachThreadInput($me, $fgT, $false) | Out-Null
      Start-Sleep -Milliseconds $SettleMs
    }
    $cr = New-Object V+RECT
    if ([V]::GetClientRect($h, [ref]$cr)) {
      $w = $cr.Right - $cr.Left
      $ht = $cr.Bottom - $cr.Top
      if ($w -gt 0 -and $ht -gt 0) { break }
    }
  }
  Start-Sleep -Milliseconds 120
}
if ($h -eq [IntPtr]::Zero) { Fail "sem janela depois de $($TimeoutMs)ms (pid $($proc.Id))" }
if ($w -le 0 -or $ht -le 0) { Fail "area cliente vazia depois de $($TimeoutMs)ms (pid $($proc.Id))" }

# O terminal que roda este comando fica na frente da janela do app. HWND_TOPMOST
# sobe a janela na ordem Z sem depender do direito de assumir o primeiro plano,
# que o Windows recusa para quem não é o processo ativo.
$raised = [V]::SetWindowPos($h, [IntPtr]::new(-1), 0, 0, 0, 0, 0x0043)
Start-Sleep -Milliseconds 400

$pt = New-Object V+POINT
$pt.X = 0
$pt.Y = 0
if (-not [V]::ClientToScreen($h, [ref]$pt)) { Fail "ClientToScreen falhou" }

if ($Click) {
  $parts = $Click.Split(",")
  $cp = New-Object V+POINT
  $cp.X = [int]$parts[0]
  $cp.Y = [int]$parts[1]
  if (-not [V]::ClientToScreen($h, [ref]$cp)) { Fail "ClientToScreen falhou no clique" }
  [V]::SetCursorPos($cp.X, $cp.Y) | Out-Null
  Start-Sleep -Milliseconds 150
  [V]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero)
  Start-Sleep -Milliseconds 60
  [V]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero)
  # Ponteiro longe da lista: hover parado não entra na medida.
  [V]::SetCursorPos($pt.X + $w - 2, $pt.Y + $ht - 2) | Out-Null
  Start-Sleep -Milliseconds 500
}

if ($Key) {
  $vk = switch ($Key) { "down" { 0x28 } "up" { 0x26 } "enter" { 0x0D } "esc" { 0x1B } default { Fail "tecla desconhecida: $Key" } }
  [V]::keybd_event([byte]$vk, 0, 0, [UIntPtr]::Zero)
  Start-Sleep -Milliseconds 60
  [V]::keybd_event([byte]$vk, 0, 2, [UIntPtr]::Zero)
  Start-Sleep -Milliseconds 400
}

$bmp = New-Object System.Drawing.Bitmap($w, $ht)
$g = [System.Drawing.Graphics]::FromImage($bmp)
try { $g.CopyFromScreen($pt.X, $pt.Y, 0, 0, $bmp.Size) } finally { $g.Dispose() }
$dir = Split-Path -Parent $Out
if ($dir -and -not (Test-Path $dir)) { New-Item -ItemType Directory -Force -Path $dir | Out-Null }
$bmp.Save($Out, [System.Drawing.Imaging.ImageFormat]::Png)
$bmp.Dispose()
[V]::SetWindowPos($h, [IntPtr]::new(-2), 0, 0, 0, 0, 0x0043) | Out-Null

Write-Output "pid $($proc.Id)"
Write-Output "reused $reused"
Write-Output "title $($proc.MainWindowTitle)"
Write-Output "client $($w)x$($ht) at $($pt.X),$($pt.Y)"
Write-Output "raised $raised"
Write-Output "saved $Out"
`;

function findExe(): string {
  const target = process.env.CARGO_TARGET_DIR ?? join(ROOT, "target");
  const dirs = [join(target, "debug"), join(target, "release"), join(ROOT, "target", "debug"), join(ROOT, "target", "release")];
  for (const d of dirs) for (const name of ["TsuruPDF.exe", "TsuruPDF"]) {
    const p = join(d, name);
    if (existsSync(p)) return p;
  }
  console.error(
    `não achei o binário. Compile antes de medir:\n\n  cargo build -p tsuro\n\nele sai em target/debug/TsuruPDF.exe.`,
  );
  process.exit(1);
}

function shot(asked: string | undefined): void {
  if (process.platform !== "win32") {
    console.error(
      "o --shot abre a janela e recorta a área cliente só no Windows (user32 + GDI via PowerShell).\n" +
        "No macOS capture a janela com o `screencapture` do sistema e use --diff/--probe no PNG, que são puros.",
    );
    process.exit(1);
  }
  const out = resolve(asked ?? join(WORK, "shot.png"));
  mkdirSync(dirname(out), { recursive: true });
  mkdirSync(WORK, { recursive: true });
  const ps1 = join(WORK, "capture.ps1");
  writeFileSync(ps1, CAPTURE_PS);

  const args = [
    "-NoProfile",
    "-NonInteractive",
    "-ExecutionPolicy",
    "Bypass",
    "-File",
    ps1,
    "-Exe",
    findExe(),
    "-Pdf",
    SAMPLE,
    "-Out",
    out,
    "-WorkDir",
    ROOT,
  ];
  if (opts.fresh) args.push("-Fresh");
  if (opts.click) args.push("-Click", opts.click);
  if (opts.key) args.push("-Key", opts.key);

  const run = Bun.spawnSync(["powershell", ...args], { stdout: "pipe", stderr: "pipe" });
  const text = new TextDecoder().decode(run.stdout).trim();
  const err = new TextDecoder().decode(run.stderr).trim();
  const lines = text.split(/\r?\n/).filter(Boolean);
  const bad = lines.find((l) => l.startsWith("error "));
  if (bad) {
    console.error(`captura falhou: ${bad.slice(6)}`);
    if (err) console.error(err);
    process.exit(1);
  }
  if (run.exitCode !== 0) {
    console.error(`captura falhou (exit ${run.exitCode})\n${text}\n${err}`);
    process.exit(1);
  }
  for (const l of lines) if (l.startsWith("client ") || l.startsWith("title ")) console.log(l);
  writeFileSync(LAST, out);
  console.log(`saved ${out}`);
  const by = lines.find((l) => l.startsWith("reused "));
  console.log(by === "reused True" ? "janela reaproveitada (use --fresh para uma nova)" : "janela nova");
  if (lines.includes("raised False")) console.log("atenção: não consegui subir a janela na ordem Z; outra janela pode estar por cima");
}

// ---------------------------------------------------------------- PNG

type Img = { w: number; h: number; px: Uint8Array };

function paeth(a: number, b: number, c: number): number {
  const p = a + b - c;
  const pa = Math.abs(p - a);
  const pb = Math.abs(p - b);
  const pc = Math.abs(p - c);
  return pa <= pb && pa <= pc ? a : pb <= pc ? b : c;
}

/** Lê PNG 8-bit (cinza, cinza+alfa, RGB, RGBA), sem entrelaçamento, como RGBA. */
function readPng(path: string): Img {
  const buf = readFileSync(path);
  if (buf.length < 8 || buf.readUInt32BE(0) !== 0x89504e47) throw new Error(`${path} não é PNG`);
  let off = 8;
  let w = 0, h = 0, depth = 0, color = 0;
  const idat: Uint8Array[] = [];
  while (off + 8 <= buf.length) {
    const len = buf.readUInt32BE(off);
    const type = buf.toString("ascii", off + 4, off + 8);
    const data = buf.subarray(off + 8, off + 8 + len);
    if (type === "IHDR") {
      w = data.readUInt32BE(0);
      h = data.readUInt32BE(4);
      depth = data[8];
      color = data[9];
      if (data[12] !== 0) throw new Error(`${path}: PNG entrelaçado não é suportado`);
    } else if (type === "IDAT") idat.push(data);
    else if (type === "IEND") break;
    off += 12 + len;
  }
  const channels = color === 0 ? 1 : color === 2 ? 3 : color === 4 ? 2 : color === 6 ? 4 : 0;
  if (!channels) throw new Error(`${path}: tipo de cor PNG ${color} não é suportado`);
  if (depth !== 8) throw new Error(`${path}: PNG de ${depth} bits não é suportado (só 8)`);

  const raw = inflateSync(Buffer.concat(idat));
  const stride = w * channels;
  const flat = new Uint8Array(stride * h);
  let pos = 0;
  for (let y = 0; y < h; y++) {
    const filter = raw[pos++];
    const row = y * stride;
    const prev = row - stride;
    for (let i = 0; i < stride; i++) {
      const x = raw[pos + i];
      const a = i >= channels ? flat[row + i - channels] : 0;
      const b = y > 0 ? flat[prev + i] : 0;
      const c = y > 0 && i >= channels ? flat[prev + i - channels] : 0;
      const v = filter === 0 ? x : filter === 1 ? x + a : filter === 2 ? x + b : filter === 3 ? x + ((a + b) >> 1) : filter === 4 ? x + paeth(a, b, c) : NaN;
      if (Number.isNaN(v)) throw new Error(`${path}: filtro PNG ${filter} desconhecido na linha ${y}`);
      flat[row + i] = v & 0xff;
    }
    pos += stride;
  }

  const px = new Uint8Array(w * h * 4);
  for (let i = 0, o = 0; i < w * h; i++, o += 4) {
    const s = i * channels;
    if (channels === 1) { px[o] = px[o + 1] = px[o + 2] = flat[s]; px[o + 3] = 255; }
    else if (channels === 2) { px[o] = px[o + 1] = px[o + 2] = flat[s]; px[o + 3] = flat[s + 1]; }
    else if (channels === 3) { px[o] = flat[s]; px[o + 1] = flat[s + 1]; px[o + 2] = flat[s + 2]; px[o + 3] = 255; }
    else { px[o] = flat[s]; px[o + 1] = flat[s + 1]; px[o + 2] = flat[s + 2]; px[o + 3] = flat[s + 3]; }
  }
  return { w, h, px };
}

const hex = (px: Uint8Array, o: number): string =>
  "#" + [px[o], px[o + 1], px[o + 2]].map((v) => v.toString(16).padStart(2, "0").toUpperCase()).join("");

// ---------------------------------------------------------------- diff

/** Duas linhas com diferença separadas por até este tanto de linhas iguais são a mesma caixa. */
const BAND_GAP = 4;

function diffPath(a: string, b: string): void {
  const ia = readPng(a);
  const ib = readPng(b);
  if (ia.w !== ib.w || ia.h !== ib.h) {
    console.error(`tamanhos diferentes: ${ia.w}x${ia.h} (${a}) contra ${ib.w}x${ib.h} (${b}) — recapture os dois na mesma janela`);
    process.exit(2);
  }
  const rows = new Uint32Array(ia.h);
  let count = 0, maxDelta = 0;
  let minX = Infinity, minY = Infinity, maxX = -1, maxY = -1;
  const samples: string[] = [];
  for (let y = 0; y < ia.h; y++) {
    for (let x = 0; x < ia.w; x++) {
      const o = (y * ia.w + x) * 4;
      const d = Math.max(
        Math.abs(ia.px[o] - ib.px[o]),
        Math.abs(ia.px[o + 1] - ib.px[o + 1]),
        Math.abs(ia.px[o + 2] - ib.px[o + 2]),
      );
      if (d <= opts.tolerance) continue;
      count++;
      rows[y]++;
      if (d > maxDelta) maxDelta = d;
      if (x < minX) minX = x;
      if (x > maxX) maxX = x;
      if (y < minY) minY = y;
      if (y > maxY) maxY = y;
      if (samples.length < 5) samples.push(`  ${x},${y} ${hex(ia.px, o)} -> ${hex(ib.px, o)}`);
    }
  }

  const total = ia.w * ia.h;
  if (count === 0) {
    console.log(`diff 0 px em ${ia.w}x${ia.h} — idênticos (tolerância ${opts.tolerance})`);
    return;
  }
  console.log(`diff ${count} px de ${total} (${((count / total) * 100).toFixed(2)}%)  canal máx ${maxDelta}  ${ia.w}x${ia.h}`);
  console.log(`bbox (${minX},${minY})-(${maxX},${maxY})`);

  // caixas: faixas de linhas com diferença, fundidas quando o vão é do tamanho de um traço
  const bands: Array<{ y0: number; y1: number; px: number; x0: number; x1: number }> = [];
  for (let y = 0; y < ia.h; y++) {
    if (!rows[y]) continue;
    const last = bands[bands.length - 1];
    if (last && y - last.y1 <= BAND_GAP) { last.y1 = y; last.px += rows[y]; }
    else bands.push({ y0: y, y1: y, px: rows[y], x0: Infinity, x1: -1 });
  }
  for (const band of bands) {
    for (let y = band.y0; y <= band.y1; y++) {
      if (!rows[y]) continue;
      for (let x = 0; x < ia.w; x++) {
        const o = (y * ia.w + x) * 4;
        const d = Math.max(
          Math.abs(ia.px[o] - ib.px[o]),
          Math.abs(ia.px[o + 1] - ib.px[o + 1]),
          Math.abs(ia.px[o + 2] - ib.px[o + 2]),
        );
        if (d <= opts.tolerance) continue;
        if (x < band.x0) band.x0 = x;
        if (x > band.x1) band.x1 = x;
      }
    }
  }
  console.log(`caixas ${bands.length}`);
  bands.slice(0, 12).forEach((b, i) => console.log(`  ${i + 1}: (${b.x0},${b.y0})-(${b.x1},${b.y1})  ${b.y1 - b.y0 + 1} linhas  ${b.px} px`));
  if (bands.length > 12) console.log(`  … e mais ${bands.length - 12} faixas`);
  console.log("amostra:");
  for (const s of samples) console.log(s);
}

// ---------------------------------------------------------------- probe

function probe(arg: string): void {
  const path = opts.from ? resolve(opts.from) : existsSync(LAST) ? readFileSync(LAST, "utf8").trim() : "";
  if (!path || !existsSync(path)) {
    console.error("sem shot para sondar. Rode --shot primeiro, ou passe --from <arquivo.png>.");
    process.exit(1);
  }
  const img = readPng(path);
  console.log(`shot ${path}  ${img.w}x${img.h}`);
  const pts: Array<number[]> = [];
  const re = /(\d+)\s*,\s*(\d+)/g;
  for (let m = re.exec(arg); m; m = re.exec(arg)) pts.push([Number(m[1]), Number(m[2])]);
  if (!pts.length) {
    console.error(`nenhum ponto em "${arg}" (use x,y[,x,y...])`);
    process.exit(1);
  }
  for (const [x, y] of pts) {
    if (x >= img.w || y >= img.h) {
      console.error(`ponto ${x},${y} fora do shot ${img.w}x${img.h}`);
      process.exit(1);
    }
    const o = (y * img.w + x) * 4;
    console.log(`${x},${y} ${hex(img.px, o)} rgb(${img.px[o]}, ${img.px[o + 1]}, ${img.px[o + 2]})`);
  }
}

// ---------------------------------------------------------------- modo

const take = (flag: string): string[] => {
  const i = free.indexOf(flag);
  if (i < 0) usage(1);
  return free.slice(i + 1);
};

try {
  if (free[0] === "--shot") shot(take("--shot")[0]);
  else if (free[0] === "--diff") {
    const [a, b] = take("--diff");
    if (!a || !b) usage(1);
    diffPath(resolve(a), resolve(b));
  } else if (free[0] === "--probe") {
    const arg = take("--probe")[0];
    if (!arg) usage(1);
    probe(arg);
  } else usage(1);
} catch (e) {
  console.error(`erro: ${(e as Error).message}`);
  process.exit(1);
}
