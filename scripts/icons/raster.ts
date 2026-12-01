#!/usr/bin/env bun
// Ori — o raster que vale: mede SVG no mesmo motor do app (navegador a 16 px).
// A régua de tinta é esta. O `measure()` analítico do `lib.ts` continua como
// pré-filtro de desenvolvimento; ele não decide portão, e a diferença entre os
// dois é reportada pelo `gen.ts`.
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

export interface Row {
  name: string;
  ink: number;
  lit: number;
  box: [number, number, number, number];
  err?: string;
}

const EDGE = [
  "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe",
  "C:/Program Files/Google/Chrome/Application/chrome.exe",
].find((p) => existsSync(p));
if (!EDGE) throw new Error("raster: nenhum navegador encontrado (Edge/Chrome) — a régua de tinta precisa de um");

const BATCH = 200;

/** Lê um diretório de SVG como nome → fonte. */
export function readSvgs(dir: string): Map<string, string> {
  const out = new Map<string, string>();
  for (const f of readdirSync(dir).filter((f) => f.endsWith(".svg"))) {
    out.set(f.slice(0, -4), readFileSync(join(dir, f), "utf8"));
  }
  return out;
}

/** Mede cada SVG no navegador: tinta em px² a 16 px, pixels acesos e caixa óptica. */
export function measureInBrowser(svgs: Map<string, string>): Row[] {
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
  const file = join(tmpdir(), `ori-raster-${n}.html`);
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
  if (at < 0 || end < 0) {
    const failed = dom.match(/FAIL([^<]*)END/);
    throw new Error(`lote ${n}: sem JSON${failed ? ` — ${failed[1]}` : ` (dom ${dom.length} B)`}`);
  }
  return JSON.parse(dom.slice(at + 4, end)) as Row[];
}
