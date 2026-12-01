#!/usr/bin/env bun
// Ori — prova dos tons sobre superfície: os três planos são alfa (1,00/0,78/0,56)
// sobre `currentColor`, então a cor final compõe com o que está atrás, não com o
// papel. Sobre fundo neutro é o que queremos; sobre superfície preenchida (botão
// primário, chip ativo, barra de estado) o fundo atravessa e o degrau da dobra
// encolhe. Este script desenha os mesmos ícones nas quatro superfícies reais do
// app, mede no raster a 16 px o que sobra de cada plano e escreve a folha que o
// doc cita.
//
//   bun scripts/icons/surfaces.ts
//
// Sai `docs/design/img/ori-superficies.png` (a folha) e, no terminal, a tabela
// de tons compostos por superfície com ΔL* entre os planos — o número que diz se
// a dobra ainda existe ou se o ícone virou silhueta.

import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { pathToFileURL } from "node:url";

const ROOT = join(dirname(import.meta.dir), "..");
const ORI = join(ROOT, "crates", "tsuro", "assets", "icons", "ori");
const OUT = join(ROOT, "target", "icons");
const DOC = join(ROOT, "docs", "design", "img");

const EDGE = [
  "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe",
  "C:/Program Files/Google/Chrome/Application/chrome.exe",
].find((p) => existsSync(p));

interface Surface {
  id: string;
  nome: string;
  bg: string;
  ink: string;
}

/** As quatro superfícies em que um ícone do Tsuro pode cair hoje. */
const SURFACES: Surface[] = [
  { id: "papel-claro", nome: "Papel claro · window_bg", bg: "#ffffff", ink: "#262626" },
  { id: "papel-escuro", nome: "Papel escuro · window_bg", bg: "#1e1e1e", ink: "#ffffff" },
  { id: "accent-claro", nome: "Accent cheio · tema claro", bg: "#1f7d76", ink: "#ffffff" },
  { id: "accent-escuro", nome: "Accent cheio · tema escuro", bg: "#4db8b0", ink: "#0b1514" },
];

/** Ícones de amostra: dois tons, três tons, mucha sombra, pouco fundo. */
const SAMPLE = ["home", "search", "print", "folder", "highlighter", "check"];

const RAMP = [1, 0.78, 0.56];

const rgb = (h: string): [number, number, number] => [
  parseInt(h.slice(1, 3), 16),
  parseInt(h.slice(3, 5), 16),
  parseInt(h.slice(5, 7), 16),
];
const hex = (c: number[]): string =>
  "#" + c.map((v) => Math.round(Math.min(255, Math.max(0, v))).toString(16).padStart(2, "0")).join("");
const mix = (fg: number[], bg: number[], a: number): number[] => fg.map((v, i) => v * a + bg[i] * (1 - a));
const lin = (v: number) => {
  const s = v / 255;
  return s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
};
const lum = (c: number[]) => 0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2]);
const lstar = (c: number[]) => {
  const y = lum(c);
  return y > 216 / 24389 ? 116 * Math.cbrt(y) - 16 : y * (24389 / 27);
};
const contrast = (a: number[], b: number[]) => {
  const [hi, lo] = [lum(a), lum(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
};

const dist = (a: number[], b: number[]) => Math.max(...a.map((v, i) => Math.abs(v - b[i])));

const svgOf = (name: string): string => readFileSync(join(ORI, `${name}.svg`), "utf8");
const tinted = (svg: string, color: string) =>
  `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg.replaceAll("currentColor", color))}`;

// ---------------------------------------------------------------- sonda

interface Probe {
  surface: string;
  icon: string;
  colors: { hex: string; pixels: number }[];
}

/**
 * Desenha cada ícone a 16 px no fundo da superfície, dentro de um canvas, e lê os
 * pixels de volta: é o raster que o iced produz, não a matemática do SVG.
 */
function probe(): Probe[] {
  const cells = SURFACES.flatMap((s) =>
    SAMPLE.map(
      (n) =>
        `<span data-s="${tinted(svgOf(n), s.ink)}" data-surf="${s.bg}" data-name="${s.id}|${n}"></span>`,
    ),
  ).join("");
  const page = `<!doctype html><meta charset="utf-8"><body><div id="i">${cells}</div>
<pre id="o"></pre>
<script>
(async () => {
  const load = (s) => new Promise((ok, no) => { const i = new Image(); i.onload = () => ok(i); i.onerror = no; i.src = s; });
  const out = [];
  for (const el of document.querySelectorAll('[data-s]')) {
    const [surface, icon] = el.dataset.name.split('|');
    const img = await load(el.dataset.s);
    const c = document.createElement('canvas');
    c.width = c.height = 16;
    const g = c.getContext('2d');
    g.fillStyle = el.dataset.surf;
    g.fillRect(0, 0, 16, 16);
    g.drawImage(img, 0, 0, 16, 16);
    const d = g.getImageData(0, 0, 16, 16).data;
    const tally = new Map();
    for (let i = 0; i < d.length; i += 4) {
      const k = ((d[i] >> 3) << 10) | ((d[i + 1] >> 3) << 5) | (d[i + 2] >> 3);
      tally.set(k, (tally.get(k) || 0) + 1);
    }
    const colors = [...tally.entries()]
      .sort((a, b) => b[1] - a[1])
      .map(([k, pixels]) => ({
        hex: '#' + [(k >> 10) & 31, (k >> 5) & 31, k & 31].map((v) => (v * 8).toString(16).padStart(2, '0')).join(''),
        pixels,
      }));
    out.push({ surface, icon, colors });
  }
  document.getElementById('o').textContent = 'JSON' + JSON.stringify(out) + 'END';
})().catch((e) => { document.getElementById('o').textContent = 'FAIL' + String(e) + 'END'; });
</script></body>`;
  mkdirSync(OUT, { recursive: true });
  const file = join(OUT, "surfaces-probe.html");
  writeFileSync(file, page);
  const dom = execFileSync(
    EDGE!,
    [
      "--headless=new",
      "--disable-gpu",
      "--no-first-run",
      "--hide-scrollbars",
      "--virtual-time-budget=30000",
      "--dump-dom",
      pathToFileURL(file).href,
    ],
    { maxBuffer: 1 << 26, encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] },
  );
  const at = dom.indexOf("JSON");
  const end = dom.indexOf("END", at);
  if (at < 0 || end < 0) throw new Error(`sonda sem JSON (dom ${dom.length} B)`);
  return JSON.parse(dom.slice(at + 4, end)) as Probe[];
}

// ---------------------------------------------------------------- folha

function sheet(): string {
  const cell = (s: Surface, n: string, px: number) =>
    `<img src="${tinted(svgOf(n), s.ink)}" width="${px}" height="${px}" alt="${n}">`;
  const panel = (s: Surface) => {
    const tones = RAMP.map((a) => hex(mix(rgb(s.ink), rgb(s.bg), a)));
    const swatches = tones
      .map((h, i) => {
        const L = lstar(rgb(h));
        return `<span class="sw"><i style="background:${h}"></i>${i === 0 ? "L" : i === 1 ? "S" : "D"} ${h} · L*${L.toFixed(0)}</span>`;
      })
      .join("");
    const rows = SAMPLE.map(
      (n) =>
        `<div class="row"><span class="nm">${n}</span>${[16, 24, 48]
          .map((px) => `<span class="slot" style="width:${px + 26}px">${cell(s, n, px)}</span>`)
          .join("")}</div>`,
    ).join("");
    const lt = lstar(rgb(tones[0]));
    const ls = lstar(rgb(tones[1]));
    const ld = lstar(rgb(tones[2]));
    return `<section style="background:${s.bg}">
      <h2>${s.nome}</h2>
      <div class="sws">${swatches}</div>
      <div class="rows" style="color:${s.ink}">${rows}</div>
      <p class="m">ΔL* dobra <b>${Math.abs(lt - ls).toFixed(0)}</b> · fundo <b>${Math.abs(lt - ld).toFixed(0)}</b>
        · contraste L/fundo <b>${contrast(rgb(tones[0]), rgb(s.bg)).toFixed(2)}:1</b></p>
    </section>`;
  };
  const W = 1180;
  const H = 760;
  return `<!doctype html><html lang="pt-BR"><meta charset="utf-8"><title>Ori · tons por superfície</title>
<style>
  html,body{margin:0;padding:0;background:#f4f3ef;color:#1c1c1a;
    font:13px/1.4 -apple-system,"Segoe UI",Inter,system-ui,sans-serif}
  body{width:${W}px;height:${H}px;box-sizing:border-box;padding:22px 26px}
  h1{font-size:16px;margin:0 0 2px;font-weight:650;letter-spacing:-.01em}
  .sub{color:#787670;font-size:11.5px;margin:0 0 14px}
  .grid{display:grid;grid-template-columns:1fr 1fr;gap:14px}
  section{border-radius:6px;padding:12px 14px 10px;border:1px solid rgba(0,0,0,.10)}
  h2{font-size:10px;margin:0 0 8px;font-weight:650;letter-spacing:.06em;
    text-transform:uppercase;opacity:.72}
  .sws{display:flex;gap:12px;flex-wrap:wrap;font-size:9.5px;margin-bottom:10px;opacity:.9}
  .sw{display:flex;align-items:center;gap:5px;font-variant-numeric:tabular-nums}
  .sw i{width:11px;height:11px;border-radius:2px;display:block;outline:1px solid rgba(0,0,0,.18)}
  .row{display:flex;align-items:center;height:52px}
  .nm{width:82px;font-size:10px;opacity:.65}
  .slot{display:flex;align-items:center;justify-content:center}
  img{display:block;image-rendering:auto}
  .m{margin:6px 0 0;font-size:10px;opacity:.7;font-variant-numeric:tabular-nums}
  .m b{opacity:1}
</style>
<h1>Ori · os três tons sobre quatro superfícies</h1>
<p class="sub">Os planos são alfa sobre <code>currentColor</code>: o fundo atravessa. A dobra sobrevive onde o degrau de L* entre L, S e D é grande; sobre accent cheio ela encolhe.</p>
<div class="grid">${SURFACES.map(panel).join("")}</div>
</html>`;
}

// ---------------------------------------------------------------- main

const rows = probe();
mkdirSync(DOC, { recursive: true });
const page = join(OUT, "surfaces.html");
writeFileSync(page, sheet());
execFileSync(
  EDGE!,
  [
    "--headless=new",
    "--disable-gpu",
    "--no-first-run",
    "--hide-scrollbars",
    "--force-device-scale-factor=1",
    "--window-size=1180,760",
    `--screenshot=${join(DOC, "ori-superficies.png")}`,
    pathToFileURL(page).href,
  ],
  { stdio: "ignore" },
);

console.log("superfície            L      S      D     ΔL* S  ΔL* D  L/fundo   planos no raster a 16 px");
for (const s of SURFACES) {
  const tones = RAMP.map((a) => mix(rgb(s.ink), rgb(s.bg), a));
  const L = tones.map(lstar);
  const planes = rows.filter((r) => r.surface === s.id);
  // Quantos dos três tons aparecem de fato no raster, em vez de virar antialias.
  const counts = planes.map((r) => {
    const seen = tones.filter((t) =>
      r.colors.some((c) => c.pixels >= 4 && dist(rgb(c.hex), rgb(hex(t))) <= 14),
    ).length;
    return seen === 3 ? "3" : `${r.icon} ${seen}/3`;
  });
  console.log(
    `${s.nome.replace(/ · .*/, "").padEnd(16)} ${tones.map((t) => hex(t)).join(" ")}  ` +
      `${Math.abs(L[0] - L[1]).toFixed(0).padStart(4)}  ${Math.abs(L[0] - L[2]).toFixed(0).padStart(6)}  ` +
      `${contrast(tones[0], rgb(s.bg)).toFixed(2).padStart(5)}:1   ` +
      `${counts.join(" ")}`,
  );
}
console.log(`\nfolha: docs/design/img/ori-superficies.png`);
