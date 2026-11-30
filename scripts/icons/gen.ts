#!/usr/bin/env bun
// Ori — gerador dos ícones. A grade mestra é 16: uma unidade é um pixel na
// toolbar. Os desenhos vivem em `ICONS`; o script escreve os SVG em
// crates/tsuro/assets/icons/ori/ e confere a gramática.
//
//   bun scripts/icons/gen.ts          escreve os SVG e audita
//   bun scripts/icons/gen.ts --check  só audita (não escreve)
import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import {
  arm,
  band,
  Facet,
  holed,
  measure,
  mirror,
  poly,
  Pt,
  rect,
  ribbon,
  svg,
  Tone,
} from "./lib.ts";

const ROOT = join(dirname(import.meta.dir), "..");
const ORI = join(ROOT, "crates", "tsuro", "assets", "icons", "ori");
const CATALOG = join(ORI, "catalog.tsv");

// ---------------------------------------------------------------- ícones

export const ICONS: Record<string, Facet[]> = {};

// ---------------------------------------------------------------- vocabulário

/**
 * Folha: face iluminada (L) com faixa dobrada (S) à direita. A faixa sangra 0,8
 * unidade por baixo da face: como quem desenha a aresta é a face opaca, a emenda
 * sai limpa em vez de virar uma linha de meia-cobertura.
 */
function leaf(x0: number, y0: number, x1: number, y1: number, fold: number, holes: Pt[][] = []): Facet[] {
  const crease = x1 - fold;
  return [
    rect(2, crease - 0.8, y0, x1, y1),
    holed(1, [[x0, y0], [crease, y0], [crease, y1], [x0, y1]], ...holes),
  ];
}

/** Corte retangular (linha de texto, fenda). */
const slot = (x0: number, y0: number, x1: number, y1: number): Pt[] => [
  [x0, y0],
  [x1, y0],
  [x1, y1],
  [x0, y1],
];

/** Arco em degraus de octógono: a curva do papel é uma sequência de arestas. */
function arc(cx: number, cy: number, r: number, from: number, to: number, steps: number): Pt[] {
  const pts: Pt[] = [];
  for (let i = 0; i <= steps; i++) {
    const a = ((from + ((to - from) * i) / steps) * Math.PI) / 180;
    pts.push([cx + r * Math.cos(a), cy + r * Math.sin(a)]);
  }
  return pts;
}

// ---------------------------------------------------------------- nav

/** Casa: empena dobrada sobre a parede; a porta é escavada na parede. */
ICONS["home"] = [
  poly(2, [8, 2], [14, 7], [14, 14], [9.6, 14], [9.6, 10.6], [6.4, 10.6], [6.4, 14], [2, 14], [2, 7]),
  rect(3, 6.4, 10.6, 9.6, 14),
  poly(1, [8, 2], [2, 7], [8, 7]),
];

/** Chevron: fita dobrada no vértice; braço de cima na luz. */
const CHEV: Pt[] = [[11.4, 2.8], [6.2, 8], [11.4, 13.2]];
ICONS["chevron-left"] = [ribbon(2, CHEV, 2.2), arm(CHEV, 2.2, 0, 1, 1)];
ICONS["chevron-right"] = mirror(ICONS["chevron-left"]);

/** Mais: três quadrados dobrados em losango, o do meio virado para a luz. */
const diamond = (cx: number, tone: Tone): Facet => poly(tone, [cx, 5.6], [cx + 2.4, 8], [cx, 10.4], [cx - 2.4, 8]);
ICONS["more"] = [diamond(3.4, 2), diamond(8, 1), diamond(12.6, 2)];

/** Menos: fita dobrada ao comprimento. */
ICONS["minus"] = [band(2, [[3, 8.3], [13, 8.3]], 1.3, -1.3), band(1, [[3, 8.3], [13, 8.3]], -1.3, 0)];

/** Mais: fita horizontal na sombra, vertical na luz passando por cima. */
ICONS["plus"] = [band(2, [[3.4, 8], [12.6, 8]], 1.4, -1.4), band(1, [[8, 3.4], [8, 12.6]], 1.4, -1.4)];

/** Xis: duas fitas cruzadas, a da luz por cima. */
ICONS["x"] = [
  band(2, [[3.6, 3.6], [12.4, 12.4]], 1.25, -1.25),
  band(1, [[12.4, 3.6], [3.6, 12.4]], 1.25, -1.25),
];

/** Check: fita dobrada no vértice; braço longo na luz. */
const TICK: Pt[] = [[3.4, 8.4], [6.6, 11.6], [12.6, 4.4]];
ICONS["check"] = [band(2, TICK, 1.25, -1.25), band(1, [[6.6, 11.6], [12.6, 4.4]], 1.25, 0.15)];

// ---------------------------------------------------------------- file

/** Pasta: aba e costas, boca escura, capa em trapézio. */
ICONS["folder"] = [
  poly(2, [2, 3], [6.2, 3], [7.6, 4.4], [14, 4.4], [14, 7], [2, 7]),
  rect(3, 2, 7, 14, 9.2),
  poly(1, [2.6, 8.2], [13.4, 8.2], [14, 14], [2, 14]),
];

/** Pasta aberta: capa caída para a esquerda, miolo escuro. */
ICONS["folder-open"] = [
  poly(2, [2, 3.4], [6, 3.4], [7.4, 4.8], [13, 4.8], [13, 7.4], [2, 7.4]),
  rect(3, 2, 7.4, 14, 10.4),
  poly(1, [2, 8.6], [12, 8.6], [14.4, 14], [1.2, 14]),
];

/** Documento de texto: folha dobrada com três cortes de linha. */
ICONS["file-text"] = leaf(3, 1.6, 13, 14.4, 2.6, [
  slot(4.6, 5.6, 9.6, 6.8),
  slot(4.6, 8.2, 9.6, 9.4),
  slot(4.6, 10.8, 8.6, 12),
]);

/** Página única: a mesma folha, sem linhas. */
ICONS["page-single"] = leaf(3, 1.6, 13, 14.4, 2.6);

/** Páginas: duas folhas, a de trás na sombra. */
ICONS["pages"] = [
  poly(2, [5.8, 2], [14, 2], [14, 9.4], [11.6, 9.4], [11.6, 5], [5.8, 5]),
  ...leaf(2, 5, 11.6, 14.4, 2.6),
];

/** Contínuo: folha com o rodapé enrolado num tubo. */
ICONS["continuous"] = [
  rect(2, 2.8, 11.8, 13.2, 14.2),
  band(1, [[3.2, 12.6], [12.8, 12.6]], -0.6, 0.6),
  holed(
    1,
    [[4, 1.4], [12.4, 1.4], [12.4, 11.8], [4, 11.8]],
    slot(5.4, 4, 9.8, 5.2),
    slot(5.4, 6.4, 9.8, 7.6),
  ),
];

/** Copiar: folha de trás na sombra, folha da frente na luz. */
ICONS["copy"] = [
  holed(2, [[2, 2], [8.2, 2], [9.6, 3.4], [9.6, 10], [2, 10]]),
  ...leaf(5, 5.6, 13, 14.4, 2.4),
];

/** Salvar: bandeja dobrada e seta descendo para dentro. */
ICONS["save"] = [
  poly(2, [2, 9.6], [14, 9.6], [14, 14], [2, 14]),
  poly(1, [2, 9.6], [14, 9.6], [14, 11.4], [2, 11.4]),
  band(1, [[8, 2.6], [8, 8.6]], 1.3, -1.3),
  poly(1, [8, 11.6], [4.8, 8], [11.2, 8]),
];

/** Marcador: fita dobrada com entalhe em V. */
ICONS["bookmark"] = [
  poly(2, [4.4, 2], [11.6, 2], [11.6, 14.4], [8, 11.4], [4.4, 14.4]),
  poly(1, [4.4, 2], [8, 2], [8, 11.4], [4.4, 14.4]),
];

/** Lixeira: corpo em trapézio, tampa na luz. */
ICONS["trash"] = [
  holed(2, [[2, 5.2], [13.6, 5.2], [13.6, 14.4], [2, 14.4]], slot(4.6, 11.6, 11.4, 14)),
  poly(1, [2.4, 3.2], [13.6, 3.2], [13.6, 5], [2.4, 5]),
  rect(1, 6, 1.6, 10, 3.2),
];

// ---------------------------------------------------------------- página / vista

/** Ajustar à página: folha na sombra e quatro cantos de mira na luz. */
ICONS["fit-page"] = [
  rect(2, 5, 4.8, 11, 11.4),
  poly(1, [2, 2], [6, 2], [6, 4], [4, 4], [4, 6], [2, 6]),
  poly(1, [10, 2], [14, 2], [14, 6], [12, 6], [12, 4], [10, 4]),
  poly(1, [2, 10], [4, 10], [4, 12], [6, 12], [6, 14], [2, 14]),
  poly(1, [12, 10], [14, 10], [14, 14], [10, 14], [10, 12], [12, 12]),
];

/** Ajustar à largura: fita da largura da página, pontas dobradas para fora. */
ICONS["fit-width"] = [
  band(2, [[4.6, 8], [11.4, 8]], 1.2, -1.2),
  poly(1, [4.2, 8], [6.8, 5.4], [6.8, 10.6]),
  poly(1, [11.8, 8], [9.2, 5.4], [9.2, 10.6]),
  poly(1, [1.6, 8], [5, 5], [5, 11]),
  poly(1, [14.4, 8], [11, 5], [11, 11]),
];

/** Girar: arco de papel com a ponta dobrada apontando o sentido. */
ICONS["rotate"] = [
  band(2, [[4.6, 10.8], [4.6, 4.8], [11.4, 4.8]], 1.3, -1.3),
  poly(1, [11.4, 8.2], [9, 3.5], [13.8, 3.5]),
];

// ---------------------------------------------------------------- anotação

/** Marca-texto: bastão dobrado ao meio, bico de tinta na ponta. */
const MARK: Pt[] = [[11.6, 4.2], [6.8, 9]];
ICONS["highlighter"] = [
  band(2, MARK, 0, -3.6),
  band(3, [[6.8, 9], [5, 10.8]], 1.4, -1.4),
  band(1, [[11.6, 4.2], [6.6, 9.2]], 0, -1.8),
];

/** Sublinhado: duas linhas na sombra e a fita dobrada embaixo. */
ICONS["underline"] = [
  rect(2, 2, 3.4, 12.4, 4.8),
  rect(2, 4, 5.8, 12.4, 7.2),
  rect(3, 2, 9.4, 13.6, 10.6),
  poly(1, [2, 10.6], [14, 10.6], [14, 13.4], [2, 13.4]),
];

/** Riscado: as mesmas linhas, com a fita da luz atravessando. */
ICONS["strike"] = [
  rect(2, 2, 3.4, 12.4, 4.8),
  rect(2, 4, 8.4, 12.4, 9.8),
  rect(3, 2, 6.2, 13.6, 7.4),
  poly(1, [2, 6.2], [14, 6.2], [14, 9], [2, 9]),
];

/** Nota: folha dobrada com duas linhas e o canto voltado. */
ICONS["note"] = [
  poly(2, [9.6, 2], [13, 2], [13, 10.2], [9.6, 14.4]),
  holed(
    1,
    [[3, 2], [10.4, 2], [10.4, 13.4], [9.6, 14.4], [3, 14.4]],
    slot(4.6, 7, 8.6, 8.2),
    slot(4.6, 10, 7.2, 11.2),
  ),
];

/** Caixa de texto: moldura dobrada com uma linha dentro. */
ICONS["text-box"] = [
  rect(2, 4.4, 7, 11.6, 8.6),
  holed(1, [[2, 3.4], [14, 3.4], [14, 12.6], [2, 12.6]], slot(3.6, 5, 12.4, 11)),
];

/** Lápis: corpo dobrado ao meio e ponta de tinta. */
const PEN: Pt[] = [[11.4, 4.2], [6.8, 8.8]];
ICONS["pencil"] = [
  band(2, PEN, 0, -3.6),
  poly(3, [6.8, 8.8], [5.2, 11.2], [8.4, 10.4]),
  band(1, [[11.4, 4.2], [6.6, 9]], 0, -1.8),
  poly(1, [11.4, 3], [12.6, 4.2], [11.4, 5.4], [10.2, 4.2]),
];

// ---------------------------------------------------------------- edição

/** Desfazer: fita em L com a ponta dobrada apontando para trás. */
ICONS["undo"] = [
  band(2, [[11, 8], [11, 12.8]], 1.4, -1.4),
  band(1, [[6.2, 8.4], [12.4, 8.4]], 1.4, -1.4),
  poly(1, [3.2, 8.4], [6.6, 5.7], [6.6, 11.1]),
];
ICONS["redo"] = mirror(ICONS["undo"]);

// ---------------------------------------------------------------- busca

/** Lupa: anel octogonal dobrado ao meio, cabo na sombra. */
const RING_OUT: Pt[] = [
  [9, 1.8], [11.8, 4.6], [11.8, 9], [14.4, 11.6], [11.6, 14.4], [9, 11.8], [4.6, 11.8], [1.8, 9], [1.8, 4.6], [4.6, 1.8],
];
const RING_IN: Pt[] = [
  [3.8, 5.1], [5.1, 3.8], [8.5, 3.8], [9.8, 5.1], [9.8, 8.5], [8.5, 9.8], [5.1, 9.8], [3.8, 8.5],
];
ICONS["search"] = [
  holed(2, RING_OUT, RING_IN),
  poly(1, [10.4, 3.2], [9, 1.8], [4.6, 1.8], [1.8, 4.6], [1.8, 9], [3.2, 10.4], [4.45, 9.15], [3.8, 8.5], [3.8, 5.1], [5.1, 3.8], [8.5, 3.8], [9.15, 4.45]),
];

// ---------------------------------------------------------------- impressão / segurança / estado

/** Impressora: corpo na luz com fenda escura, folhas dobradas atrás. */
ICONS["print"] = [
  rect(2, 4.4, 1.2, 11.6, 6.8),
  rect(2, 4.4, 11.4, 11.6, 15),
  rect(3, 3, 7.4, 14, 10.8),
  holed(1, [[3.2, 6], [12.8, 6], [14, 7.2], [14, 12], [2, 12], [2, 7.2]], slot(4, 8.4, 13, 9.8)),
];

/** Escudo: silhueta dobrada ao meio, metade esquerda na luz. */
ICONS["shield"] = [
  poly(2, [8, 1.6], [13.6, 3.4], [13.6, 8.6], [8, 14.4], [2.4, 8.6], [2.4, 3.4]),
  poly(1, [8, 1.6], [2.4, 3.4], [2.4, 8.6], [8, 14.4]),
];

/** Cadeado: corpo dobrado com alça na luz e fechadura recortada. */
ICONS["lock"] = [
  holed(2, [[3, 7.4], [13, 7.4], [13, 14], [3, 14]], slot(7, 9.6, 9, 12)),
  band(1, [[5.8, 7.6], [5.8, 4.8], [10.2, 4.8], [10.2, 7.6]], 1.2, -1.2),
];

/** Assinatura: linha de base e pena na luz. */
ICONS["signature"] = [
  rect(2, 2.6, 11.4, 13.4, 13),
  ribbon(2, [[12.2, 3.2], [6.6, 8.8]], 3.6),
  band(1, [[12.2, 3.2], [6.4, 9]], 1.8, 0),
];

/** Aviso: triângulo dobrado com a exclamação recortada. */
ICONS["warning"] = [
  holed(2, [[8, 1.6], [14.6, 13.4], [1.4, 13.4]], slot(7, 5.6, 9, 9.6), slot(7, 10.8, 9, 12.4)),
  poly(1, [8, 1.6], [1.4, 13.4], [8, 13.4]),
];

/** Informação: disco octogonal dobrado, "i" recortado. */
ICONS["info"] = [
  holed(
    2,
    [[4.4, 1.8], [11.6, 1.8], [14.2, 4.4], [14.2, 11.6], [11.6, 14.2], [4.4, 14.2], [1.8, 11.6], [1.8, 4.4]],
    slot(7, 4.6, 9, 6.4),
    slot(7, 7.6, 9, 11.4),
  ),
  poly(1, [4.4, 1.8], [11.6, 1.8], [8, 8]),
];

/** Círculo: octógono dobrado ao meio. */
ICONS["circle"] = [
  poly(2, [4.4, 1.8], [11.6, 1.8], [14.2, 4.4], [14.2, 11.6], [11.6, 14.2], [4.4, 14.2], [1.8, 11.6], [1.8, 4.4]),
  poly(1, [11.6, 1.8], [14.2, 4.4], [14.2, 11.6], [11.6, 14.2], [8, 14.2], [8, 1.8]),
];

/** Configurações: três fitas dobradas com o cursor de papel. */
ICONS["settings"] = [
  rect(2, 3, 4, 13, 5.4),
  rect(2, 3, 8, 13, 9.4),
  rect(2, 3, 12, 13, 13.4),
  rect(1, 8.8, 2.6, 11.4, 6.4),
  rect(1, 4.4, 6.6, 7, 10.4),
  rect(1, 10, 11.4, 12.6, 14),
];

// ---------------------------------------------------------------- escrita

function catalog(): { name: string; category: string; status: string }[] {
  return readFileSync(CATALOG, "utf8")
    .split("\n")
    .map((l) => l.trim())
    .filter((l) => l && !l.startsWith("#"))
    .map((l) => {
      const [name, category, status] = l.split(/\s+/);
      return { name, category, status };
    });
}

function main(): void {
  const check = process.argv.includes("--check");
  const entries = catalog();
  const known = new Map(entries.map((e) => [e.name, e]));
  const errs: string[] = [];
  const rows: string[] = [];

  for (const [name, facets] of Object.entries(ICONS)) {
    const entry = known.get(name);
    if (!entry) errs.push(`${name}: fora do catalog.tsv`);
    else if (entry.status !== "drawn") errs.push(`${name}: catalog.tsv diz "${entry.status}"`);
    const m = measure(facets);
    if (m.paintError > 0.05) errs.push(`${name}: emenda suja (paintError ${m.paintError.toFixed(2)})`);
    rows.push(
      `${name.padEnd(16)} ink ${m.ink.toFixed(1).padStart(6)}  lit ${String(m.lit).padStart(3)}` +
        `  L/S/D ${(m.share[1] * 100).toFixed(0).padStart(3)}/${(m.share[2] * 100).toFixed(0).padStart(3)}/${(m.share[3] * 100).toFixed(0).padStart(3)}` +
        `  min ${m.minFeature.toFixed(1)}`,
    );
    if (!check) writeFileSync(join(ORI, `${name}.svg`), svg(name, entry?.category ?? "?", facets));
  }

  for (const e of entries) {
    if (e.status === "drawn" && !ICONS[e.name]) errs.push(`${e.name}: marcado drawn, sem desenho`);
  }
  if (!existsSync(ORI)) mkdirSync(ORI, { recursive: true });
  const files = readdirSync(ORI).filter((f) => f.endsWith(".svg"));
  for (const f of files) {
    if (!known.has(f.slice(0, -4))) errs.push(`${f}: arquivo sem entrada no catalog.tsv`);
  }

  console.log(rows.join("\n"));
  const drawn = entries.filter((e) => e.status === "drawn").length;
  console.log(`\n${Object.keys(ICONS).length} desenhados · ${drawn} no catálogo como drawn · ${entries.length} nomes`);
  if (errs.length) {
    console.error("\nFALHAS:\n" + errs.map((e) => "  " + e).join("\n"));
    process.exit(1);
  }
  console.log("gramática ok");
}

if (import.meta.main) main();
