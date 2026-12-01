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
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join } from "node:path";
import { pathToFileURL } from "node:url";

const arg = (name: string): string | undefined =>
  process.argv.find((a) => a.startsWith(`--${name}=`))?.split("=").slice(1).join("=");
const ROOT = join(dirname(import.meta.dir), "..");
const ORI = join(ROOT, "crates", "tsuro", "assets", "icons", "ori");
const BASE = (arg("base") ?? join(homedir(), ".capy", "work", "ori", "phosphor", "assets")).replace(/^~/, homedir());
const FILL = (arg("fill") ?? join(BASE, "fill")).replace(/^~/, homedir());
const REGULAR = (arg("regular") ?? join(BASE, "regular")).replace(/^~/, homedir());
const OUT = (arg("out") ?? join(ROOT, "target", "icons")).replace(/^~/, homedir());
const EDGE = [
  "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe",
  "C:/Program Files/Google/Chrome/Application/chrome.exe",
].find((p) => existsSync(p))!;

/** Conceito Ori → arquivo Phosphor regular, para a comparação que importa. */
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

interface Row {
  name: string;
  ink: number;
  lit: number;
  box: [number, number, number, number];
  err?: string;
}

const BATCH = 200;

function read(dir: string): Map<string, string> {
  const out = new Map<string, string>();
  for (const f of readdirSync(dir).filter((f) => f.endsWith(".svg"))) {
    out.set(f.slice(0, -4), readFileSync(join(dir, f), "utf8"));
  }
  return out;
}

function measure(dir: string, svgs: Map<string, string>): Row[] {
  const names = [...svgs.keys()].sort();
  const rows: Row[] = [];
  for (let i = 0; i < names.length; i += BATCH) {
    rows.push(...batch(svgs, names.slice(i, i + BATCH), i / BATCH));
  }
  return rows;
}

function batch(svgs: Map<string, string>, names: string[], n: number): Row[] {
  const items = names
    .map((name) => `<i data-n="${name}" data-s="${encodeURIComponent(svgs.get(name)!)}"></i>`)
    .join("");
  const page = `<!doctype html><meta charset="utf-8"><body><div id=o>wait</div>${items}<script>
const nodes=[...document.querySelectorAll('i')];
const out=[];
const load=(src)=>new Promise((res)=>{const i=new Image();i.onload=()=>res(i);i.onerror=()=>res(null);i.src='data:image/svg+xml;charset=utf-8,'+src;});
(async()=>{
  for(const n of nodes){
    try{
      const img=await load(n.dataset.s);
      if(!img){out.push({name:n.dataset.n,ink:-1,lit:0,box:[0,0,0,0],err:'load'});continue;}
      const a=document.createElement('canvas');a.width=a.height=16;
      const ga=a.getContext('2d');ga.drawImage(img,0,0,16,16);
      const d16=ga.getImageData(0,0,16,16).data;
      let ink=0,lit=0;
      for(let i=3;i<d16.length;i+=4){const v=d16[i]/255;ink+=v;if(v>0.5)lit++;}
      const b=document.createElement('canvas');b.width=b.height=128;
      const gb=b.getContext('2d');gb.drawImage(img,0,0,128,128);
      const d=gb.getImageData(0,0,128,128).data;
      let x0=128,y0=128,x1=-1,y1=-1;
      for(let y=0;y<128;y++)for(let x=0;x<128;x++){
        if(d[(y*128+x)*4+3]>8){if(x<x0)x0=x;if(x>x1)x1=x;if(y<y0)y0=y;if(y>y1)y1=y;}
      }
      out.push({name:n.dataset.n,ink:+ink.toFixed(2),lit,box:x1<0?[0,0,0,0]:[x0/8,y0/8,(x1+1)/8,(y1+1)/8]});
    }catch(e){out.push({name:n.dataset.n,ink:-2,lit:0,box:[0,0,0,0],err:String(e&&e.name)});}
  }
  document.getElementById('o').textContent='JSON'+JSON.stringify(out)+'END';
})().catch(e=>{document.getElementById('o').textContent='FAIL'+String(e)+'END';});
</script></body>`;
  const file = join(OUT, `bench-${n}.html`);
  writeFileSync(file, page);
  const dom = execFileSync(
    EDGE,
    ["--headless=new", "--disable-gpu", "--no-first-run", "--hide-scrollbars", "--virtual-time-budget=180000",
      "--dump-dom", pathToFileURL(file).href],
    { maxBuffer: 1 << 28, encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] },
  );
  const at = dom.indexOf("JSON");
  const end = dom.indexOf("END", at);
  if (at < 0 || end < 0) {
    const failed = dom.match(/FAIL([^<]*)END/);
    throw new Error(`lote ${n}: sem JSON${failed ? ` — ${failed[1]}` : ` (dom ${dom.length} B)`}`);
  }
  return JSON.parse(dom.slice(at + 4, end)) as Row[];
}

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
const fill = measure(FILL, read(FILL));
const ori = measure(ORI, read(ORI));
const regularAll = read(REGULAR);
const wanted = new Set(PAIRS.map(([, p]) => p));
const regular = measure(REGULAR, new Map([...regularAll].filter(([n]) => wanted.has(n))));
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
