#!/usr/bin/env bun
// Ori — bancada da régua: mede o Phosphor regular com o mesmo critério do Ori
// (tinta em px² a 16 px, caixa ótica em unidades da grade 16). É a fonte dos
// números da gramática e da banda de peso.
//
//   bun scripts/icons/bench.ts --dir=~/.capy/work/ori/phosphor/assets/regular
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";

const arg = (name: string): string | undefined =>
  process.argv.find((a) => a.startsWith(`--${name}=`))?.split("=").slice(1).join("=");
const DIR = (arg("dir") ?? "").replace(/^~/, homedir());
const OUT = (arg("out") ?? join(homedir(), ".capy", "work", "ori")).replace(/^~/, homedir());
const EDGE = [
  "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe",
  "C:/Program Files/Google/Chrome/Application/chrome.exe",
].find((p) => existsSync(p))!;

interface Row {
  name: string;
  ink: number;
  lit: number;
  box: [number, number, number, number];
}

const files = readdirSync(DIR).filter((f) => f.endsWith(".svg"));
const rows: Row[] = [];

function batch(list: string[]): void {
  const items = list
    .map((f) => {
      const svg = readFileSync(join(DIR, f), "utf8");
      return `<i data-n="${f.slice(0, -4)}" data-s="${encodeURIComponent(svg)}"></i>`;
    })
    .join("");
  const page = `<!doctype html><meta charset="utf-8"><body><div id=o>wait</div>${items}<script>
const nodes=[...document.querySelectorAll('i')];
const out=[];
const load=(src)=>new Promise((res)=>{const i=new Image();i.onload=()=>res(i);i.onerror=()=>res(null);i.src='data:image/svg+xml;charset=utf-8,'+src;});
(async()=>{
  for(const n of nodes){
    const img=await load(n.dataset.s);
    if(!img){out.push({name:n.dataset.n,ink:-1,lit:0,box:[0,0,0,0]});continue;}
    const a=document.createElement('canvas');a.width=a.height=16;
    const ga=a.getContext('2d');ga.drawImage(img,0,0,16,16);
    const d16=ga.getImageData(0,0,16,16).data;
    let ink=0,lit=0;
    for(let i=3;i<d16.length;i+=4){const a2=d16[i]/255;ink+=a2;if(a2>0.5)lit++;}
    const b=document.createElement('canvas');b.width=b.height=128;
    const gb=b.getContext('2d');gb.drawImage(img,0,0,128,128);
    const d=b.getImageData(0,0,128,128).data;
    let x0=999,y0=999,x1=-1,y1=-1;
    for(let y=0;y<128;y++)for(let x=0;x<128;x++){
      if(d[(y*128+x)*4+3]>8){if(x<x0)x0=x;if(x>x1)x1=x;if(y<y0)y0=y;if(y>y1)y1=y;}
    }
    out.push({name:n.dataset.n,ink:+ink.toFixed(2),lit,box:[x0/8,y0/8,(x1+1)/8,(y1+1)/8]});
  }
  document.getElementById('o').textContent='JSON'+JSON.stringify(out)+'END';
})();
</script></body>`;
  const p = join(OUT, "bench.html");
  writeFileSync(p, page);
  const dom = execFileSync(
    EDGE,
    ["--headless=new", "--disable-gpu", "--no-first-run", `--virtual-time-budget=120000`, "--dump-dom",
      `file:///${p.replace(/\\/g, "/")}`],
    { maxBuffer: 1 << 28, encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] },
  );
  const m = dom.match(/JSON(\[.*?\])END/);
  if (!m) throw new Error("sem resultado no DOM");
  rows.push(...(JSON.parse(m[1]) as Row[]));
}

mkdirSync(OUT, { recursive: true });
function run(list: string[]): void {
  try {
    batch(list);
  } catch {
    if (list.length <= 40) throw new Error(`lote de ${list.length} falhou`);
    const mid = Math.floor(list.length / 2);
    run(list.slice(0, mid));
    run(list.slice(mid));
  }
}
for (let i = 0; i < files.length; i += 250) run(files.slice(i, i + 250));

const valid = rows.filter((r) => r.ink >= 0);
const inks = valid.map((r) => r.ink).sort((a, b) => a - b);
const q = (p: number) => inks[Math.floor((inks.length - 1) * p)];
const boxes = valid.map((r) => r.box[2] - r.box[0]);
const hs = valid.map((r) => r.box[3] - r.box[1]);
const qa = (a: number[], p: number) => a.sort((x, y) => x - y)[Math.floor((a.length - 1) * p)];
console.log(`n=${valid.length}/${rows.length}`);
console.log(`tinta 16px  p05 ${q(0.05).toFixed(1)}  p25 ${q(0.25).toFixed(1)}  p50 ${q(0.5).toFixed(1)}  p75 ${q(0.75).toFixed(1)}  p95 ${q(0.95).toFixed(1)}  max ${inks.at(-1)!.toFixed(1)}`);
console.log(`largura     p05 ${qa(boxes, 0.05)}  p50 ${qa(boxes, 0.5)}  p95 ${qa(boxes, 0.95)}`);
console.log(`altura      p05 ${qa(hs, 0.05)}  p50 ${qa(hs, 0.5)}  p95 ${qa(hs, 0.95)}`);
writeFileSync(join(OUT, "bench-phosphor.json"), JSON.stringify(rows, null, 0));
for (const want of ["house", "folder", "magnifying-glass", "printer", "highlighter", "caret-left", "gear", "dots-three", "plus", "x", "text-align-left", "file-text", "floppy-disk", "arrow-counter-clockwise", "shield-check", "note-pencil", "selection", "magnifying-glass-plus"]) {
  const r = rows.find((x) => x.name === want);
  if (r) console.log(`${want.padEnd(24)} ink ${String(r.ink).padStart(6)}  lit ${String(r.lit).padStart(3)}  box ${r.box.join(",")}`);
}
