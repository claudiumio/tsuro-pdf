#!/usr/bin/env bun
// Ori — bancada da régua: mede um conjunto de SVGs quaisquer com o mesmo
// critério do Ori — tinta em px² a 16 px e caixa óptica em unidades da grade 16
// — e compara com o Phosphor conceito a conceito.
//
//   bun scripts/icons/bench.ts                              Phosphor fill × Ori
//   bun scripts/icons/bench.ts --fill=~/p/assets/fill        outro checkout
//
// A régua de MASSA é o Phosphor `fill`: plano preenchido compete com plano
// preenchido. O `regular` (contorno) sai na mesma tabela só como envelope
// óptico — extensão e caixa —, nunca como meta de tinta.
import { mkdirSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join } from "node:path";
import { measureInBrowser, readSvgs, type Row } from "./raster";

const arg = (name: string): string | undefined =>
  process.argv.find((a) => a.startsWith(`--${name}=`))?.split("=").slice(1).join("=");
const ROOT = join(dirname(import.meta.dir), "..");
const ORI = join(ROOT, "crates", "tsuro", "assets", "icons", "ori");
const BASE = (arg("base") ?? join(homedir(), ".capy", "work", "ori", "phosphor", "assets")).replace(/^~/, homedir());
const FILL = (arg("fill") ?? join(BASE, "fill")).replace(/^~/, homedir());
const REGULAR = (arg("regular") ?? join(BASE, "regular")).replace(/^~/, homedir());
const OUT = (arg("out") ?? join(ROOT, "target", "icons")).replace(/^~/, homedir());

const PAIRS: [string, string][] = [
  ["home", "house"],
  ["folder", "folder"],
  ["folder-open", "folder-open"],
  ["file-text", "file-text"],
  ["page-single", "file"],
  ["pages", "files"],
  ["copy", "copy"],
  ["search", "magnifying-glass"],
  ["print", "printer"],
  ["save", "floppy-disk"],
  ["trash", "trash"],
  ["bookmark", "bookmark-simple"],
  ["pencil", "pencil-simple"],
  ["undo", "arrow-counter-clockwise"],
  ["redo", "arrow-clockwise"],
  ["check", "check"],
  ["x", "x"],
  ["plus", "plus"],
  ["minus", "minus"],
  ["more", "dots-three"],
  ["settings", "sliders-horizontal"],
  ["lock", "lock-simple"],
  ["shield", "shield"],
  ["warning", "warning"],
  ["info", "info"],
  ["circle", "circle"],
  ["signature", "signature"],
  ["highlighter", "highlighter"],
  ["underline", "text-underline"],
  ["strike", "text-strikethrough"],
  ["note", "note"],
  ["text-box", "textbox"],
  ["fit-page", "corners-out"],
  ["fit-width", "arrows-horizontal"],
  ["rotate", "arrows-clockwise"],
  ["chevron-left", "caret-left"],
  ["continuous", "scroll"],
];
const q = (a: number[], p: number): number => a[Math.floor((a.length - 1) * p)] ?? 0;
const quantiles = (rows: Row[]): string => {
  const ink = rows.filter((r) => r.ink >= 0).map((r) => r.ink).sort((a, b) => a - b);
  const side = (i: number) => rows.map((r) => r.box[i]).sort((a, b) => a - b);
  const w = side(2).map((v, i) => v - side(0)[i]);
  return (
    `n=${ink.length}  tinta p05 ${q(ink, 0.05).toFixed(1)}  p25 ${q(ink, 0.25).toFixed(1)}  ` +
    `p50 ${q(ink, 0.5).toFixed(1)}  p75 ${q(ink, 0.75).toFixed(1)}  p95 ${q(ink, 0.95).toFixed(1)}  ` +
    `max ${ink.at(-1)?.toFixed(1)}\n` +
    `             largura p50 ${q(w, 0.5).toFixed(1)}  altura p50 ${q(side(3).map((v, i) => v - side(1)[i]), 0.5).toFixed(1)}`
  );
};

mkdirSync(OUT, { recursive: true });
const fill = measureInBrowser(readSvgs(FILL));
const ori = measureInBrowser(readSvgs(ORI));
const regularAll = readSvgs(REGULAR);
const wanted = new Set(PAIRS.map(([, p]) => p));
const regular = measureInBrowser(new Map([...regularAll].filter(([n]) => wanted.has(n))));
console.log(`Phosphor fill     ${quantiles(fill)}`);
console.log(`Ori v2            ${quantiles(ori)}`);
console.log(`Phosphor regular   ${quantiles(regular)}  (só os 37 pares; envelope óptico, não meta de tinta)`);

const find = (rows: Row[], name: string) => rows.find((r) => r.name === name);
const w = (r: Row) => (r.box[2] - r.box[0]).toFixed(1);
const h = (r: Row) => (r.box[3] - r.box[1]).toFixed(1);
console.log(`
conceito         Ori tinta  fill tinta  raz.   regular tinta  raz.   Ori ${"tam"}     fill tam`);
const vsFill: number[] = [];
const vsRegular: number[] = [];
for (const [o, p] of PAIRS) {
  const a = find(ori, o);
  const b = find(fill, `${p}-fill`);
  const c = find(regular, p);
  if (!a || !b) continue;
  const rf = a.ink / b.ink;
  vsFill.push(rf);
  const rr = c ? a.ink / c.ink : Number.NaN;
  if (c) vsRegular.push(rr);
  console.log(
    `${o.padEnd(16)} ${String(a.ink).padStart(6)}      ${String(b.ink).padStart(6)}   ${rf.toFixed(2).padStart(5)}` +
      `   ${c ? String(c.ink).padStart(6) : "     -"}   ${c ? rr.toFixed(2).padStart(5) : "    -"}` +
      `   ${w(a)}×${h(a)}   ${w(b)}×${h(b)}`,
  );
}
const med = (a: number[]) => a.slice().sort((x, y) => x - y)[Math.floor((a.length - 1) / 2)];
console.log(
  `
Ori/fill    n=${vsFill.length}  p25 ${med(vsFill.slice().sort((a, b) => a - b).slice(0, Math.floor(vsFill.length / 4))).toFixed(2)}` +
    `  p50 ${med(vsFill).toFixed(2)}  max ${Math.max(...vsFill).toFixed(2)}`,
);
console.log(`Ori/regular n=${vsRegular.length}  p50 ${med(vsRegular).toFixed(2)}  (histórico: o comparador errado)`);
writeFileSync(join(OUT, "bench.json"), JSON.stringify({ fill, regular, ori }, null, 0));
console.log(`json em ${join(OUT, "bench.json")}`);
