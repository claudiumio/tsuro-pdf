#!/usr/bin/env bun
// Ori — olho textual: imprime a grade de 16 px em que cada célula mostra o plano
// visível (ou a cobertura parcial), mais as medidas. É como se confere forma e
// proporção sem abrir imagem.
//
//   bun scripts/icons/dump.ts               todos os desenhados
//   bun scripts/icons/dump.ts home print    só os nomeados
import { Facet, measure, TONE_NAME } from "./lib.ts";
import { ICONS } from "./gen.ts";

const CH: Record<string, string> = { "1": "#", "2": "+", "3": ".", none: " " };

function toneMap(facets: Facet[]): string[] {
  const out: string[] = [];
  for (let y = 0; y < 16; y++) {
    let line = "";
    for (let x = 0; x < 16; x++) {
      let best: string = "none";
      let alpha = 0;
      for (const f of facets) {
        if (!hit(f, x + 0.5, y + 0.5)) continue;
        if (f.tone === 1) best = "1";
        else if (best !== "1" && f.tone === 2) best = "2";
        else if (best === "none") best = "3";
        alpha = Math.max(alpha, f.tone === 1 ? 1 : f.tone === 2 ? 0.78 : 0.56);
      }
      line += best === "none" ? " " : alpha < 0.5 ? "," : CH[best];
    }
    out.push(line);
  }
  return out;
}

function hit(f: Facet, x: number, y: number): boolean {
  const rings = f.holes ? [f.pts, ...f.holes] : [f.pts];
  let inside = false;
  for (const poly of rings) {
    for (let i = 0, j = poly.length - 1; i < poly.length; j = i++) {
      const [xi, yi] = poly[i];
      const [xj, yj] = poly[j];
      if (yi > y !== yj > y && x < ((xj - xi) * (y - yi)) / (yj - yi) + xi) inside = !inside;
    }
  }
  return inside;
}

const names = process.argv.slice(2).filter((a) => !a.startsWith("-"));
const list = names.length ? names : Object.keys(ICONS);
for (const name of list) {
  const facets = ICONS[name];
  if (!facets) {
    console.log(`${name}: não desenhado`);
    continue;
  }
  const m = measure(facets);
  const art = toneMap(facets);
  console.log(
    `\n${name}  ink ${m.ink.toFixed(1)}  lit ${m.lit}  L/S/D ${(m.share[1] * 100).toFixed(0)}/${(m.share[2] * 100).toFixed(0)}/${(m.share[3] * 100).toFixed(0)}  min ${m.minFeature.toFixed(1)}  seam ${m.paintError.toFixed(3)}`,
  );
  console.log("   +----------------+");
  art.forEach((line, i) => console.log(`${String(i).padStart(2)} |${line}|`));
  console.log("   +----------------+   # L(1.00)  + S(0.78)  . D(0.56)  , borda");
}
