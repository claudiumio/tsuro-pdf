#!/usr/bin/env bun
// Ori — IoU de silhueta entre glifos a 32 px. Diagnóstico, não portão.
//
// Mede o quanto dois ícones ocupam o mesmo lugar na grade. Serve para ordenar
// suspeita de colisão antes de o olho reclamar; NÃO decide merge e não reprova
// nada: silhueta igual não é leitura igual. Não existe limiar defensável no
// conjunto — 12% dos pares passam de 0,55 — então o uso honesto é comparar
// versões do mesmo conceito ou os vizinhos de uma família. Ver o doc §6.
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { pathToFileURL } from "node:url";

export interface Mask {
  name: string;
  bits: string;
}

const EDGE = [
  "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe",
  "C:/Program Files/Google/Chrome/Application/chrome.exe",
].find((p) => existsSync(p));
if (!EDGE) throw new Error("similaridade: nenhum navegador encontrado (Edge/Chrome)");

const ORI = join(dirname(import.meta.dir), "..", "crates", "tsuro", "assets", "icons", "ori");

/** Quantos pares a varredura imprime: é ranking, não limiar. */
export const TOP = 20;

/** Máscara de cada SVG a 32 px: `1` onde o alfa passa de 90. */
export function masks(dir: string): Mask[] {
  const names = readdirSync(dir).filter((f) => f.endsWith(".svg")).sort();
  const items = names
    .map((f) => `<i data-n="${f.slice(0, -4)}" data-s="${encodeURIComponent(readFileSync(join(dir, f), "utf8"))}"></i>`)
    .join("");
  const page = `<!doctype html><meta charset="utf-8"><body><div id=o>wait</div>${items}<script>
const out=[];
const load=(src)=>new Promise((res)=>{const i=new Image();i.onload=()=>res(i);i.onerror=()=>res(null);i.src='data:image/svg+xml;charset=utf-8,'+src;});
(async()=>{
 for(const n of document.querySelectorAll('i')){
  const img=await load(n.dataset.s);
  if(!img){out.push({name:n.dataset.n,bits:''});continue;}
  const c=document.createElement("canvas");c.width=c.height=32;
  const g=c.getContext('2d');g.drawImage(img,0,0,32,32);
  const d=g.getImageData(0,0,32,32).data;
  let bits='';
  for(let i=3;i<d.length;i+=4) bits += d[i]>90 ? '1' : '0';
  out.push({name:n.dataset.n,bits});
 }
 document.getElementById('o').textContent='JSON'+JSON.stringify(out)+'END';
})().catch(e=>{document.getElementById('o').textContent='FAIL'+String(e)+'END';});
</script></body>`;
  const file = join(tmpdir(), "ori-similarity.html");
  writeFileSync(file, page);
  const dom = execFileSync(
    EDGE,
    ["--headless=new", "--disable-gpu", "--no-first-run", "--hide-scrollbars", "--virtual-time-budget=180000",
      "--dump-dom", pathToFileURL(file).href],
    { maxBuffer: 1 << 28, encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] },
  );
  rmSync(file, { force: true });
  const at = dom.indexOf("JSON");
  const end = dom.indexOf("END", at);
  if (at < 0 || end < 0) throw new Error("similaridade: sem JSON no dom");
  return JSON.parse(dom.slice(at + 4, end)) as Mask[];
}

/** Interseção sobre união das duas máscaras. */
export function iou(a: string, b: string): number {
  let inter = 0;
  let union = 0;
  for (let i = 0; i < a.length; i++) {
    const x = a[i] === "1";
    const y = b[i] === "1";
    if (x && y) inter++;
    if (x || y) union++;
  }
  return union ? inter / union : 1;
}

/** Todos os pares, do mais parecido para o menos. */
export function pairs(rows: Mask[]): { a: string; b: string; iou: number }[] {
  const out: { a: string; b: string; iou: number }[] = [];
  for (let i = 0; i < rows.length; i++) {
    for (let j = i + 1; j < rows.length; j++) {
      out.push({ a: rows[i].name, b: rows[j].name, iou: iou(rows[i].bits, rows[j].bits) });
    }
  }
  return out.sort((x, y) => y.iou - x.iou);
}

function main(): void {
  const all = pairs(masks(ORI));
  const [one, two] = process.argv.slice(2);
  if (one && two) {
    const hit = all.find((p) => (p.a === one && p.b === two) || (p.a === two && p.b === one));
    console.log(`${one} × ${two}  IoU ${hit ? hit.iou.toFixed(3) : "par ausente"}`);
    return;
  }
  for (const p of all.slice(0, TOP)) console.log(`${p.iou.toFixed(3)}  ${p.a} × ${p.b}`);
  const median = all[Math.floor(all.length / 2)].iou;
  console.log("");
  console.log(`${all.length} pares · os ${TOP} mais parecidos acima · mediana ${median.toFixed(3)}`);
}

if (import.meta.main) main();
