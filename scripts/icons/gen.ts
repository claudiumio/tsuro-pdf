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
  chamfer,
  Facet,
  flipV,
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

/**
 * Faixa de tinta a 16 px, ancorada no Phosphor `fill` (p05 39, p95 129, max 150).
 * O `regular` do Phosphor é contorno e não serve de meta de massa; ver
 * docs/design/02-origami-icons.md §6.
 */
const INK_BAND: [number, number] = [12, 140];

// ---------------------------------------------------------------- vocabulário

/**
 * Folha: face iluminada (L) com faixa dobrada (S) à direita. A faixa sangra 0,8
 * unidade por baixo da face: como quem desenha a aresta é a face opaca, a emenda
 * sai limpa em vez de virar uma linha de meia-cobertura.
 */
function leaf(x0: number, y0: number, x1: number, y1: number, fold: number, holes: Pt[][] = [], wall = 0): Facet[] {
  const crease = x1 - fold;
  const outline: Pt[] = [[x0, y0], [crease, y0], [crease, y1], [x0, y1]];
  const ring: Pt[] = wall > 0 ? [[x0 + wall, y0 + wall], [crease, y0 + wall], [crease, y1 - wall], [x0 + wall, y1 - wall]] : [];
  return [
    rect(2, crease - 0.8, y0, x1, y1),
    holed(1, outline, ...(wall > 0 ? [ring] : []), ...holes),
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
const diamond = (cx: number, tone: Tone): Facet => poly(tone, [cx, 6.4], [cx + 1.6, 8], [cx, 9.6], [cx - 1.6, 8]);
ICONS["more"] = [diamond(3.4, 2), diamond(8, 1), diamond(12.6, 2)];

/** Menos: fita dobrada ao comprimento. */
ICONS["minus"] = [band(2, [[3, 8.2], [13, 8.2]], 0.9, -0.9), band(1, [[3, 8.2], [13, 8.2]], -0.9, 0)];

/** Mais: fita horizontal na sombra, vertical na luz passando por cima. */
ICONS["plus"] = [band(2, [[3.4, 8], [12.6, 8]], 0.95, -0.95), band(1, [[8, 3.4], [8, 12.6]], 0.95, -0.95)];

/** Xis: duas fitas cruzadas, a da luz por cima. */
ICONS["x"] = [
  band(2, [[3.6, 3.6], [12.4, 12.4]], 1.25, -1.25),
  band(1, [[12.4, 3.6], [3.6, 12.4]], 1.25, -1.25),
];

/** Check: fita dobrada no vértice; braço longo na luz. */
const TICK: Pt[] = [[3.4, 8.4], [6.6, 11.6], [12.6, 4.4]];
ICONS["check"] = [band(2, TICK, 0.9, -0.9), band(1, [[6.6, 11.6], [12.6, 4.4]], 0.9, 0.1)];


/** Chevron para cima e para baixo: a mesma fita dobrada no vértice, virada. */
const CHEV_UP: Pt[] = [[2.8, 11.4], [8, 6.2], [13.2, 11.4]];
ICONS["chevron-up"] = [ribbon(2, CHEV_UP, 2.2), arm(CHEV_UP, 2.2, 0, 1, 1)];
const CHEV_DOWN: Pt[] = [[2.8, 4.6], [8, 9.8], [13.2, 4.6]];
ICONS["chevron-down"] = [ribbon(2, CHEV_DOWN, 2.2), arm(CHEV_DOWN, 2.2, 0, 1, 1)];

/** Seta: haste na sombra, ponta na luz — a dobra é a base da ponta. */
ICONS["arrow-left"] = [
  band(2, [[13.2, 8], [7.4, 8]], 1.3, -1.3),
  poly(1, [2.8, 8], [7.4, 4.4], [7.4, 11.6]),
];
ICONS["arrow-right"] = mirror(ICONS["arrow-left"]);
ICONS["arrow-up"] = [band(2, [[8, 13.2], [8, 7.4]], 1.3, -1.3), poly(1, [8, 2.8], [4.4, 7.4], [11.6, 7.4])];
ICONS["arrow-down"] = flipV(ICONS["arrow-up"]);

/** Painel: moldura na sombra com a trilha na luz; o vão é fundo, não tinta. */
ICONS["panel-left"] = [
  holed(2, [[2, 2.6], [14, 2.6], [14, 13.4], [2, 13.4]], [[5.6, 4.2], [12.4, 4.2], [12.4, 11.8], [5.6, 11.8]]),
  rect(1, 3.2, 3.8, 5.2, 12.2),
];
ICONS["panel-right"] = mirror(ICONS["panel-left"]);

/** Link externo: moldura em U na sombra, seta saindo na luz. */
ICONS["external-link"] = [
  poly(2, [2, 8], [2, 14], [14, 14], [14, 8], [11.4, 8], [11.4, 11.4], [4.6, 11.4], [4.6, 8]),
  band(1, [[7.4, 8.6], [12.4, 3.6]], 1.1, -1.1),
  poly(1, [13.6, 2.4], [13.6, 6.2], [9.8, 2.4]),
];

/** Tela cheia: quatro cantos dobrados, os de cima na luz. */
ICONS["fullscreen"] = [
  poly(1, [2.4, 2.4], [7.4, 2.4], [2.4, 7.4]),
  poly(2, [13.6, 2.4], [13.6, 7.4], [8.6, 2.4]),
  poly(2, [2.4, 13.6], [2.4, 8.6], [7.4, 13.6]),
  poly(3, [13.6, 13.6], [8.6, 13.6], [13.6, 8.6]),
];

/** Sair da tela cheia: os mesmos cantos apontando para dentro. */
ICONS["fullscreen-exit"] = [
  poly(1, [7.4, 7.4], [2.4, 7.4], [7.4, 2.4]),
  poly(2, [8.6, 7.4], [13.6, 7.4], [8.6, 2.4]),
  poly(2, [7.4, 8.6], [7.4, 13.6], [2.4, 8.6]),
  poly(3, [8.6, 8.6], [13.6, 8.6], [8.6, 13.6]),
];

/** Menu: três tiras empilhadas, a de cima na luz. */
ICONS["menu"] = [
  band(1, [[2.6, 4.4], [13.4, 4.4]], 0.9, -0.9),
  band(2, [[2.6, 8], [13.4, 8]], 0.9, -0.9),
  band(3, [[2.6, 11.6], [13.4, 11.6]], 0.9, -0.9),
];

/** Três pontos em pé: os losangos de `more` girados. */
const diamondAt = (cx: number, cy: number, tone: Tone): Facet =>
  poly(tone, [cx, cy - 1.6], [cx + 1.6, cy], [cx, cy + 1.6], [cx - 1.6, cy]);
ICONS["more-vertical"] = [diamondAt(8, 3.4, 2), diamondAt(8, 8, 1), diamondAt(8, 12.6, 2)];

/** Alça de arrasto: duas colunas de pontos cortados, a esquerda na luz. */
ICONS["drag-handle"] = [3.6, 8, 12.4].flatMap((cy) => [
  chamfer(1, 4.2, cy - 1.2, 6.4, cy + 1.2, 0.5),
  chamfer(2, 8.6, cy - 1.2, 10.8, cy + 1.2, 0.5),
]);

/** Elo: dois anéis octogonais, o da luz por cima no cruzamento. */
const linkBar = (x0: number, x1: number, tone: Tone): Facet =>
  holed(
    tone,
    [[x0 + 1.2, 5.6], [x1 - 1.2, 5.6], [x1, 6.8], [x1, 9.2], [x1 - 1.2, 10.4], [x0 + 1.2, 10.4], [x0, 9.2], [x0, 6.8]],
    [[x0 + 1.4, 7], [x1 - 1.4, 7], [x1 - 1.4, 9], [x0 + 1.4, 9]],
  );
ICONS["link"] = [linkBar(2.4, 8.8, 2), linkBar(7.2, 13.6, 1)];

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
  poly(2, [5.8, 2.8], [13.6, 2.8], [13.6, 9.4], [11.6, 9.4], [11.6, 5], [5.8, 5]),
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
  holed(
    2,
    [[4.6, 5.4], [11.4, 5.4], [11.4, 10.8], [4.6, 10.8]],
    [[6, 6.8], [10, 6.8], [10, 9.4], [6, 9.4]],
  ),
  poly(1, [2, 2], [5.6, 2], [5.6, 3.6], [3.6, 3.6], [3.6, 5.6], [2, 5.6]),
  poly(1, [10.4, 2], [14, 2], [14, 5.6], [12.4, 5.6], [12.4, 3.6], [10.4, 3.6]),
  poly(1, [2, 10.4], [3.6, 10.4], [3.6, 12.4], [5.6, 12.4], [5.6, 14], [2, 14]),
  poly(1, [12.4, 10.4], [14, 10.4], [14, 14], [10.4, 14], [10.4, 12.4], [12.4, 12.4]),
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
  band(2, [[11.2, 4.8], [4.8, 4.8], [4.8, 11.2], [11.2, 11.2]], 1.3, -1.3),
  poly(1, [14.6, 4.8], [10.2, 1.9], [10.2, 7.7]),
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

/** Marcador: tampa na luz, corpo na sombra e bico de feltro. */
ICONS["marker"] = [
  rect(2, 4.8, 4.0, 11.2, 10.2),
  chamfer(1, 4.2, 1.8, 11.8, 5.6, 1.2),
  poly(3, [6.2, 10.2], [9.8, 10.2], [9.4, 13.4], [6.6, 12.6]),
];

/** Comentário: balão dobrado com duas linhas na luz. */
ICONS["comment"] = [
  poly(2, [2.4, 2.4], [13.6, 2.4], [13.6, 10.4], [7.8, 10.4], [4.2, 13.8], [4.2, 10.4], [2.4, 10.4]),
  band(1, [[4.8, 5.4], [11.2, 5.4]], 0.9, -0.9),
  band(1, [[4.8, 8.0], [9.2, 8.0]], 0.9, -0.9),
];

/** Amostra: cartão com a faixa de cor na luz e a legenda na sombra. */
ICONS["swatch"] = [
  chamfer(1, 2.6, 2.6, 13.4, 7.4, [1.0, 1.0, 0, 0]),
  holed(2, [[2.6, 7.4], [13.4, 7.4], [13.4, 12.2], [2.6, 12.2]], slot(4.2, 9.0, 10.0, 10.4)),
  chamfer(3, 2.6, 12.2, 13.4, 13.4, [0, 0, 1.0, 1.0]),
];

/** Borracha: bloco em perspectiva, frente com a manga recortada. */
ICONS["eraser"] = [
  poly(1, [2.6, 7.6], [6.2, 3.4], [13.4, 3.4], [9.8, 7.6]),
  holed(2, [[2.6, 7.6], [9.8, 7.6], [9.8, 13.4], [2.6, 13.4]], slot(3.8, 11.0, 8.6, 12.2)),
  poly(3, [9.8, 7.6], [13.4, 3.4], [13.4, 9.2], [9.8, 13.4]),
];

/** Tinta: gota dobrada ao meio. */
ICONS["ink"] = [
  poly(2, [8, 1.6], [11.9, 6.6], [12.6, 9.6], [11.3, 12.4], [8, 14.0], [4.7, 12.4], [3.4, 9.6], [4.1, 6.6]),
  poly(1, [8, 1.6], [4.1, 6.6], [3.4, 9.6], [4.7, 12.4], [8, 14.0]),
];

// ---------------------------------------------------------------- edição

/** Desfazer: fita em L com a ponta dobrada apontando para trás. */
ICONS["undo"] = [
  band(2, [[11, 8], [11, 12.8]], 1.4, -1.4),
  band(1, [[6.2, 8.4], [12.4, 8.4]], 1.4, -1.4),
  poly(1, [3.2, 8.4], [6.6, 5.7], [6.6, 11.1]),
];
ICONS["redo"] = mirror(ICONS["undo"]);


/** Miniatura: quatro páginas em grade, luz no canto de cima. */
ICONS["thumbnails"] = [
  rect(1, 3, 3, 7.4, 7.4),
  rect(2, 8.6, 3, 13, 7.4),
  rect(2, 3, 8.6, 7.4, 13),
  rect(3, 8.6, 8.6, 13, 13),
];

/** Selecionar: cursor dobrado, a face da esquerda na luz. */
ICONS["select"] = [
  poly(2, [3.6, 1.8], [11.0, 9.2], [7.8, 9.6], [9.8, 13.2], [7.9, 14.1], [6.0, 10.4], [3.6, 12.9]),
  poly(1, [3.6, 1.8], [6.0, 10.4], [3.6, 12.9]),
];

/** Selecionar tudo: moldura em cantos com o conteúdo selecionado na luz. */
ICONS["select-all"] = [
  band(2, [[2.2, 4.6], [2.2, 2.2], [4.6, 2.2]], 0.8, -0.8),
  band(2, [[11.4, 2.2], [13.8, 2.2], [13.8, 4.6]], 0.8, -0.8),
  band(2, [[13.8, 11.4], [13.8, 13.8], [11.4, 13.8]], 0.8, -0.8),
  band(2, [[4.6, 13.8], [2.2, 13.8], [2.2, 11.4]], 0.8, -0.8),
  chamfer(1, 4.8, 4.8, 11.2, 11.2, 0.6),
];

/** Selecionar texto: cursor em I sobre as linhas. */
ICONS["text-select"] = [
  rect(2, 2.2, 4.6, 13.8, 6.0),
  rect(2, 2.2, 9.4, 13.8, 10.8),
  poly(1, [6.4, 2.2], [9.6, 2.2], [9.6, 3.6], [8.8, 3.6], [8.8, 12.4], [9.6, 12.4], [9.6, 13.8], [6.4, 13.8], [6.4, 12.4], [7.2, 12.4], [7.2, 3.6], [6.4, 3.6]),
];

/** Editar texto: linhas e o lápis escrevendo a última. */
ICONS["edit-text"] = [
  rect(2, 2.4, 1.8, 9.6, 4.0),
  rect(2, 2.4, 5.4, 9.6, 7.6),
  rect(2, 2.4, 9.0, 7.4, 11.2),
  band(1, [[13.6, 8.2], [9.6, 12.2]], 1.35, -1.35),
  poly(1, [8.65, 11.25], [10.55, 13.15], [7.6, 14.0]),
];

/** Alinhar: quatro linhas, a primeira na luz, encostadas na margem. */
ICONS["align-left"] = [
  rect(1, 2.2, 2.0, 13.8, 4.2),
  rect(2, 2.2, 5.4, 10.4, 7.6),
  rect(2, 2.2, 8.8, 13.8, 11.0),
  rect(2, 2.2, 12.2, 6.8, 14.4),
];
ICONS["align-center"] = [
  rect(1, 2.2, 2.0, 13.8, 4.2),
  rect(2, 4.0, 5.4, 12.0, 7.6),
  rect(2, 3.0, 8.8, 13.0, 11.0),
  rect(2, 5.2, 12.2, 10.8, 14.4),
];
ICONS["align-right"] = [
  rect(1, 2.2, 2.0, 13.8, 4.2),
  rect(2, 5.6, 5.4, 13.8, 7.6),
  rect(2, 3.2, 8.8, 13.8, 11.0),
  rect(2, 7.2, 12.2, 13.8, 14.4),
];

/** Cruz de buraco: a marca é recorte de papel, não plano pintado. */
function cross(cx: number, cy: number, arm: number, w: number): Pt[] {
  const b = w / 2;
  return [
    [cx - b, cy - arm], [cx + b, cy - arm], [cx + b, cy - b], [cx + arm, cy - b],
    [cx + arm, cy + b], [cx + b, cy + b], [cx + b, cy + arm], [cx - b, cy + arm],
    [cx - b, cy + b], [cx - arm, cy + b], [cx - arm, cy - b], [cx - b, cy - b],
  ];
}

/** Setor de anel (o arco da rotação) como buraco. */
function sector(cx: number, cy: number, r0: number, r1: number, from: number, to: number, steps: number): Pt[] {
  const outer = arc(cx, cy, r1, from, to, steps);
  const inner = arc(cx, cy, r0, to, from, steps);
  return [...outer, ...inner];
}

ICONS["page-plus"] = leaf(2.2, 2, 13.8, 14, 2.8, [cross(8, 8, 3.2, 1.2)]);
ICONS["page-minus"] = leaf(2.2, 2, 13.8, 14, 2.8, [slot(4.8, 7.1, 11.2, 8.9)]);
ICONS["page-rotate"] = [
  rect(3, 6, 4.8, 10, 11.2),
  poly(2, ...sector(8, 8, 4.2, 6.2, 180, 360, 4)),
  poly(1, [11.7, 7.2], [14.7, 7.2], [13.2, 10.6]),
];

/** Primeira e última página: barra no batente, triângulo apontando para ela. */
ICONS["page-first"] = [
  band(2, [[3.4, 3.8], [3.4, 12.2]], 0.9, -0.9),
  poly(1, [13, 3.8], [13, 12.2], [7.2, 8]),
];
ICONS["page-last"] = mirror(ICONS["page-first"]);

/** Corte: dois cantos em L opostos, a marca de recorte. */
ICONS["page-crop"] = [
  band(2, [[2.6, 9.6], [2.6, 2.6], [9.6, 2.6]], 0.95, -0.95),
  band(1, [[13.4, 6.4], [13.4, 13.4], [6.4, 13.4]], 0.95, -0.95),
];

/** Dividir: a página partida em duas, a direita na luz. */
ICONS["page-split"] = [rect(2, 2.6, 2.6, 7.2, 13.4), ...leaf(8.8, 2.6, 13.4, 13.4, 1.8)];

/** Juntar: duas páginas e a ponte que as costura. */
ICONS["page-merge"] = [
  rect(2, 2.6, 2.6, 6.4, 13.4),
  ...leaf(9.6, 2.6, 13.4, 13.4, 1.8),
  band(1, [[6.4, 8], [9.6, 8]], 1.4, -1.4),
];

/** Selecionar: página com a moldura de seleção em volta. */
ICONS["page-select"] = [
  ...leaf(3.6, 3.6, 12.4, 12.4, 2.2),
  band(2, [[1.6, 5], [1.6, 1.6], [5, 1.6]], 0.8, -0.8),
  band(2, [[11, 1.6], [14.4, 1.6], [14.4, 5]], 0.8, -0.8),
  band(2, [[14.4, 11], [14.4, 14.4], [11, 14.4]], 0.8, -0.8),
  band(2, [[5, 14.4], [1.6, 14.4], [1.6, 11]], 0.8, -0.8),
];

/** Número da página: o "1" recortado na folha. */
ICONS["page-number"] = leaf(2.4, 2, 13.6, 14, 0.8, [
    slot(7.2, 4.9, 10.2, 12.3),
    [[7.2, 4.9], [4.3, 6.6], [4.3, 9], [7.2, 7.3]],
  ]);

// ---------------------------------------------------------------- busca

/** Lupa: anel octogonal dobrado ao meio, cabo na sombra. */
const RING_OUT: Pt[] = [
  [9, 1.8], [11.8, 4.6], [11.8, 9], [14.4, 11.6], [11.6, 14.4], [9, 11.8], [4.6, 11.8], [1.8, 9], [1.8, 4.6], [4.6, 1.8],
];
const RING_IN: Pt[] = [
  [3.8, 5.1], [5.1, 3.8], [8.5, 3.8], [9.8, 5.1], [9.8, 8.5], [8.5, 9.8], [5.1, 9.8], [3.8, 8.5],
];
/** O anel com o arco de cima na luz; a leva de busca acrescenta a marca no vidro. */
const LENS: Facet[] = [
  holed(2, RING_OUT, RING_IN),
  poly(1, [10.4, 3.2], [9, 1.8], [4.6, 1.8], [1.8, 4.6], [1.8, 9], [3.2, 10.4], [4.45, 9.15], [3.8, 8.5], [3.8, 5.1], [5.1, 3.8], [8.5, 3.8], [9.15, 4.45]),
];
ICONS["search"] = LENS;

// ---------------------------------------------------------------- impressão / segurança / estado

/**
 * Corpo da impressora, visto de frente: folha na traseira (S), corpo (D) e capa
 * com a fenda da bandeja. A capa é a face que recebe a luz; quem entrega um
 * ícone com a máquina apagada passa `cover` na sombra e acende a marca por cima.
 */
function press(cover: Tone = 1, sheet = true, tray = false): Facet[] {
  const out: Facet[] = [];
  if (sheet) out.push(rect(2, 4.4, 1.2, 11.6, 6.8));
  if (tray) out.push(rect(2, 4.4, 11.4, 11.6, 15));
  out.push(rect(3, 3, 7.4, 14, 10.8));
  out.push(holed(cover, [[3.2, 6], [12.8, 6], [14, 7.2], [14, 12], [2, 12], [2, 7.2]], slot(4, 8.4, 13, 9.8)));
  return out;
}

/** Impressora: corpo na luz com fenda escura, folhas dobradas atrás. */
ICONS["print"] = press(1, true, true);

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

/** Cadeado aberto: a alça sobe à esquerda e solta a ponta à direita. */
ICONS["lock-open"] = [
  holed(2, [[3, 7.4], [12.2, 7.4], [12.2, 14], [3, 14]], slot(6.8, 9.8, 8.4, 12.2)),
  band(1, [[5.4, 7.6], [5.4, 4.6], [7.2, 3.0], [11.0, 3.0], [12.8, 4.2]], 1.3, -1.3),
];

/** Escudo com visto: a silhueta na sombra e a marca na luz. */
const CHECK: Pt[] = [[4.8, 7.8], [7.4, 10.6], [11.6, 5.4]];
ICONS["shield-check"] = [
  poly(2, [8, 1.6], [13.6, 3.4], [13.6, 8.6], [8, 14.4], [2.4, 8.6], [2.4, 3.4]),
  band(1, CHECK, 1.0, -1.0),
];

/** Verificado: selo octogonal com o visto na luz. */
ICONS["verified"] = [
  poly(2, [8, 1.8], [12.4, 3.4], [14.2, 8], [12.4, 12.6], [8, 14.2], [3.6, 12.6], [1.8, 8], [3.6, 3.4]),
  band(1, CHECK, 1.0, -1.0),
];

/** Selo: lacre dobrado com as fitas penduradas embaixo. */
ICONS["seal"] = [
  poly(2, [8, 1.4], [11.0, 2.6], [12.2, 5.6], [11.0, 8.6], [11.2, 14.2], [9.0, 14.2], [9.0, 11.0], [7.0, 11.0], [7.0, 14.2], [4.8, 14.2], [5.0, 8.6], [3.8, 5.6], [5.0, 2.6]),
  poly(1, [8, 1.4], [5.0, 2.6], [3.8, 5.6], [5.0, 8.6], [4.8, 14.2], [7.0, 14.2], [7.0, 11.0], [8.0, 11.0]),
];

/** Certificado: folha com linhas e o selo na luz, mordendo o canto. */
ICONS["certificate"] = [
  holed(2, [[2, 1.8], [10.2, 1.8], [10.2, 10.8], [2, 10.8]], slot(3.6, 3.8, 8.6, 5.2), slot(3.6, 6.4, 8.6, 7.8), slot(3.6, 9.0, 6.6, 10.4)),
  poly(1, [10.6, 6.8], [12.4, 7.5], [13.2, 9.6], [12.4, 11.7], [10.6, 12.6], [8.8, 11.7], [8.0, 9.6], [8.8, 7.5]),
];

/** Carimbo: cabo na luz, corpo em trapézio e base de tinta. */
ICONS["stamp"] = [
  chamfer(1, 6.2, 1.8, 9.8, 5.0, 0.8),
  poly(2, [5.6, 5.0], [10.4, 5.0], [12.0, 10.2], [4.0, 10.2]),
  chamfer(3, 3.0, 10.2, 13.0, 13.6, 0.8),
];

/** Redigir: tarja na luz cobrindo o meio da linha. */
ICONS["redact"] = [
  rect(2, 2.0, 2.4, 13.0, 4.6),
  rect(2, 2.0, 6.6, 13.0, 8.8),
  rect(2, 2.0, 10.8, 13.0, 13.0),
  rect(1, 4.8, 5.8, 11.2, 9.6),
];

/** Cifrado: folha na sombra e cadeado na luz. */
ICONS["encrypted"] = [
  holed(2, [[2, 1.8], [10.4, 1.8], [10.4, 13.4], [2, 13.4]], slot(3.6, 4.0, 8.8, 5.2), slot(3.6, 6.6, 8.8, 7.8)),
  band(1, [[10.6, 9.8], [10.6, 7.2], [12.0, 5.9], [13.4, 7.2], [13.4, 9.8]], 0.9, -0.9),
  poly(1, [9.4, 9.8], [14.4, 9.8], [14.4, 13.8], [9.4, 13.8]),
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

// ---------------------------------------------------------------- forma

/**
 * Quadrado: uma folha quadrada, com a dobra de cima na luz e a espessura do
 * papel na sombra funda. Um quadrado chapado e meio a meio pesa 150 de tinta e
 * estoura a faixa; quem segura a massa é a espessura, não o desenho.
 */
ICONS["square"] = [
  rect(2, 2.6, 2.6, 13.4, 12.4),
  rect(3, 2.6, 12.4, 13.4, 13.4),
  rect(1, 2.6, 2.6, 13.4, 4.6),
];

/** Triângulo: empena dobrada na vertical. */
ICONS["triangle"] = [
  poly(2, [8, 1.8], [14.3, 13.9], [1.7, 13.9]),
  poly(1, [8, 1.8], [8, 13.9], [1.7, 13.9]),
];

/** Losango: a mesma dobra na vertical. */
ICONS["diamond"] = [
  poly(2, [8, 1.6], [14.4, 8], [8, 14.4], [1.6, 8]),
  poly(1, [8, 1.6], [1.6, 8], [8, 14.4]),
];

/** Hexágono: seis arestas, dobra na vertical. */
ICONS["hexagon"] = [
  poly(2, [8, 1.6], [13.4, 4.8], [13.4, 11.2], [8, 14.4], [2.6, 11.2], [2.6, 4.8]),
  poly(1, [8, 1.6], [2.6, 4.8], [2.6, 11.2], [8, 14.4]),
];

/** Linha: fita na diagonal, a metade de cima na luz. */
const DIAG: Pt[] = [[2.6, 13.4], [13.4, 2.6]];
ICONS["line"] = [band(2, DIAG, 1.6, -1.6), band(1, DIAG, 1.6, 0)];

/** Moldura: aro de 2,8 com o canto de cima na luz. */
ICONS["frame"] = [
  holed(2, [[2, 2], [14, 2], [14, 14], [2, 14]], slot(4.8, 4.8, 11.2, 11.2)),
  poly(1, [2, 2], [14, 2], [14, 4.8], [4.8, 4.8], [4.8, 14], [2, 14]),
];

/** Cruz: a forma do sinal, metade esquerda na luz. */
ICONS["cross"] = [
  poly(2, [5.8, 1.8], [10.2, 1.8], [10.2, 5.8], [14.2, 5.8], [14.2, 10.2], [10.2, 10.2], [10.2, 14.2], [5.8, 14.2], [5.8, 10.2], [1.8, 10.2], [1.8, 5.8], [5.8, 5.8]),
  poly(1, [5.8, 1.8], [8, 1.8], [8, 14.2], [5.8, 14.2], [5.8, 10.2], [1.8, 10.2], [1.8, 5.8], [5.8, 5.8]),
];

/** Estrela: cinco pontas, dobra na vertical. */
ICONS["star"] = [
  poly(2, [8, 1.4], [10.1, 5.2], [14.4, 6], [11.3, 9.1], [11.9, 13.4], [8, 11.4], [4.1, 13.4], [4.7, 9.1], [1.6, 6], [5.9, 5.2]),
  poly(1, [8, 1.4], [5.9, 5.2], [1.6, 6], [4.7, 9.1], [4.1, 13.4], [8, 11.4]),
];

/** Seta: haste na sombra e ponta na luz, subindo na diagonal. */
ICONS["arrow"] = [
  poly(2, [4.1, 14.1], [10.8, 7.3], [12.3, 8.8], [13, 3], [7.2, 3.7], [8.7, 5.2], [1.9, 11.9]),
  poly(1, [12.3, 8.8], [13, 3], [7.2, 3.7]),
];

// ---------------------------------------------------------------- impressão · leva

/** Só a máquina, com a capa fechada e a bandeja à frente. */
ICONS["printer"] = [
  rect(2, 3.4, 3.2, 12.6, 6.4),
  rect(3, 2, 6.4, 14, 10.6),
  holed(1, [[2.4, 6.4], [13.6, 6.4], [14, 7], [14, 9.4], [2, 9.4], [2, 7]], slot(4.2, 7.6, 12.6, 8.8)),
  poly(1, [3.4, 10.6], [12.6, 10.6], [13.4, 13.6], [2.6, 13.6]),
];

/**
 * Silhueta da máquina inteira numa peça só, na sombra: a marca da luz entra por
 * cima sem emenda, porque não há dois planos translúcidos se sobrepondo.
 */
const MACHINE: Pt[] = [[2.4, 6.4], [13.6, 6.4], [14, 7], [14, 10.6], [2, 10.6], [2, 7]];

/** Impressora desligada: a máquina apagada e a tarja da luz por cima. */
ICONS["printer-off"] = [
  rect(2, 3.4, 3.2, 12.6, 6.4),
  holed(2, MACHINE, slot(4.2, 7.8, 12.6, 9.2)),
  poly(2, [3.4, 10.6], [12.6, 10.6], [13.4, 13.6], [2.6, 13.6]),
  band(1, [[3, 12.9], [13, 2.9]], 1.4, -1.4),
];

/** Cópias: três folhas empilhadas, a da frente na luz. */
ICONS["copies"] = [
  poly(2, [10, 1.8], [14, 1.8], [14, 6], [12, 6], [12, 3.8], [10, 3.8]),
  poly(2, [8.4, 3.8], [12, 3.8], [12, 8], [10.4, 8], [10.4, 5.8], [8.4, 5.8]),
  ...leaf(1.6, 5.8, 9.8, 14.4, 2.2),
];

/** Pré-visualização: a máquina na sombra e a folha impressa na luz, à frente. */
ICONS["print-preview"] = [
  rect(2, 4.4, 1.2, 6.4, 6.4),
  rect(1, 6.4, 1.2, 11.6, 6.4),
  holed(2, MACHINE, slot(4.2, 7.8, 12.6, 9.2)),
  poly(2, [3.4, 10.6], [12.6, 10.6], [13.4, 13.6], [2.6, 13.6]),
];

/** Intervalo: a folha leva a faixa do meio na luz — o trecho escolhido. */
ICONS["print-range"] = [...press(1, true, true), rect(1, 4.4, 2.6, 11.6, 4.4)];

/** Cor: a folha vira tira de prova, com os três tons lado a lado. */
ICONS["print-color"] = [
  ...press(1, false, true),
  rect(1, 4.4, 1.2, 6.6, 6.8),
  rect(2, 6.6, 1.2, 9.2, 6.8),
  rect(3, 9.2, 1.2, 11.6, 6.8),
];

/** Frente e verso: a folha leva a seta de duas pontas. */
ICONS["print-duplex"] = [
  ...press(1, false, true),
  rect(2, 4.4, 1.2, 11.6, 6.8),
  rect(1, 4.4, 1.2, 8, 6.8),
];

/** Configurar página: a folha com as guias de margem na luz. */
ICONS["page-setup"] = [
  rect(2, 3, 2.6, 13, 13.8),
  band(1, [[6.8, 2.6], [6.8, 13.8]], 0.6, -0.6),
  band(1, [[3, 7.8], [13, 7.8]], 0.6, -0.6),
];

// ---------------------------------------------------------------- busca · leva

/** Mais na lupa: o sinal cresce no vazado do vidro. */
ICONS["search-plus"] = [
  ...LENS,
  poly(1, [6, 4.8], [7.6, 4.8], [7.6, 6], [8.8, 6], [8.8, 7.6], [7.6, 7.6], [7.6, 8.8], [6, 8.8], [6, 7.6], [4.8, 7.6], [4.8, 6], [6, 6]),
];

/** Menos na lupa: uma barra só no vidro. */
ICONS["search-minus"] = [...LENS, rect(1, 4.8, 6, 8.8, 7.6)];

/** Próxima ocorrência: a lupa com o triângulo apontando para baixo no vidro. */
ICONS["find-next"] = [...LENS, poly(1, [4.4, 4.6], [9.2, 4.6], [6.8, 9.2])];
ICONS["find-prev"] = [...LENS, poly(1, [4.4, 9.2], [9.2, 9.2], [6.8, 4.6])];

/** Filtro: funil dobrado, a metade esquerda na luz. */
ICONS["filter"] = [
  poly(2, [1.8, 2.6], [14.2, 2.6], [9.4, 8.6], [9.4, 13.6], [6.6, 13.6], [6.6, 8.6]),
  poly(1, [1.8, 2.6], [8, 2.6], [8, 13.6], [6.6, 13.6], [6.6, 8.6]),
];

/** Substituir: duas setas em sentidos opostos, a de cima na luz. */
ICONS["replace"] = [
  poly(2, [2.6, 9.4], [9.6, 9.4], [9.6, 7.8], [13.4, 10.4], [9.6, 13], [9.6, 11.4], [2.6, 11.4]),
  poly(1, [13.4, 4.6], [6.4, 4.6], [6.4, 3], [2.6, 5.6], [6.4, 8.2], [6.4, 6.6], [13.4, 6.6]),
];

/** Diferenciar maiúscula: o "A" na luz e o "a" na sombra. */
ICONS["match-case"] = [
  holed(2, [[8, 1.6], [14.2, 13.8], [1.8, 13.8]], [[8, 5.4], [10.4, 11.2], [5.6, 11.2]]),
  holed(1, [[8, 1.6], [8, 13.8], [1.8, 13.8]], [[8, 5.4], [8, 11.2], [5.6, 11.2]]),
];

// ---------------------------------------------------------------- envelope

/**
 * Caixa óptica: o Phosphor desenha 13 de 16 e o Ori nasceu com 11 — o ícone
 * parecia encolhido ao lado do vizinho. Cada desenho cresce em volta de (8,8)
 * até a caixa alvo; a margem de 1 unidade manda mais que o alvo, então quem já
 * está no limite não cresce. A escala é uniforme porque crescer um eixo só
 * deforma o desenho, e é por isso que a página (estreita e alta) trava na
 * altura e fica mais estreita que o quadrado.
 */
const ENVELOPE: [number, number] = [13, 12.6];
/** Piso da mediana do conjunto: a do Phosphor `fill` é 13,0 × 12,5. */
const ENVELOPE_MIN: [number, number] = [12.5, 12.0];

/** Piso de espessura: nenhum plano nem recorte abaixo de 1 unidade (some a 16 px). */
const BAND_MIN = 1.0;

function box(facets: Facet[]): { x0: number; y0: number; x1: number; y1: number } {
  let x0 = Infinity;
  let y0 = Infinity;
  let x1 = -Infinity;
  let y1 = -Infinity;
  for (const f of facets) {
    for (const p of [f.pts, ...(f.holes ?? [])].flat()) {
      x0 = Math.min(x0, p[0]);
      y0 = Math.min(y0, p[1]);
      x1 = Math.max(x1, p[0]);
      y1 = Math.max(y1, p[1]);
    }
  }
  return { x0, y0, x1, y1 };
}

function fitToField(facets: Facet[]): Facet[] {
  const b = box(facets);
  const margin = Math.min(
    7 / Math.max(8 - b.x0, 0.01),
    7 / Math.max(b.x1 - 8, 0.01),
    7 / Math.max(8 - b.y0, 0.01),
    7 / Math.max(b.y1 - 8, 0.01),
  );
  const s = Math.min(ENVELOPE[0] / (b.x1 - b.x0), ENVELOPE[1] / (b.y1 - b.y0), margin);
  const at = (v: number) => {  // cresce e volta para a grade 0,2
    const snapped = Math.round((8 + (v - 8) * s) * 5) / 5;
    return Math.min(15, Math.max(1, snapped));
  };
  const scale = (pts: Pt[]): Pt[] => pts.map(([x, y]) => [at(x), at(y)]);
  return facets.map((f) => ({ tone: f.tone, pts: scale(f.pts), holes: f.holes?.map(scale) }));
}

for (const name of Object.keys(ICONS)) ICONS[name] = fitToField(ICONS[name]);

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
  const boxes: { w: number; h: number }[] = [];

  for (const [name, facets] of Object.entries(ICONS)) {
    const entry = known.get(name);
    if (!entry) errs.push(`${name}: fora do catalog.tsv`);
    else if (entry.status !== "drawn") errs.push(`${name}: catalog.tsv diz "${entry.status}"`);
    const m = measure(facets);
    if (m.paintError > 0.05) errs.push(`${name}: emenda suja (paintError ${m.paintError.toFixed(2)})`);
    if (m.ink < INK_BAND[0] || m.ink > INK_BAND[1]) {
      errs.push(`${name}: tinta ${m.ink.toFixed(1)} fora da faixa ${INK_BAND[0]}–${INK_BAND[1]}`);
    }
    if (m.minBand < BAND_MIN) {
      errs.push(`${name}: bloco de ${m.minBand.toFixed(1)} abaixo do piso ${BAND_MIN}`);
    }
    const b = box(facets);
    boxes.push({ w: b.x1 - b.x0, h: b.y1 - b.y0 });
    rows.push(
      `${name.padEnd(16)} ink ${m.ink.toFixed(1).padStart(6)}  lit ${String(m.lit).padStart(3)}` +
        `  L/S/D ${(m.share[1] * 100).toFixed(0).padStart(3)}/${(m.share[2] * 100).toFixed(0).padStart(3)}/${(m.share[3] * 100).toFixed(0).padStart(3)}` +
        `  bloco ${m.minBand.toFixed(1)}  dom ${m.dominance.toFixed(2)}  min ${m.minFeature.toFixed(1)}  caixa ${(b.x1 - b.x0).toFixed(1)}×${(b.y1 - b.y0).toFixed(1)}`,
    );
    if (!check) writeFileSync(join(ORI, `${name}.svg`), svg(name, entry?.category ?? "?", facets));
  }

  for (const e of entries) {
    if (e.status === "drawn" && !ICONS[e.name]) errs.push(`${e.name}: marcado drawn, sem desenho`);
  }

  const median = (values: number[]) => {
    const sorted = [...values].sort((x, y) => x - y);
    const mid = (sorted.length - 1) / 2;
    return (sorted[Math.floor(mid)] + sorted[Math.ceil(mid)]) / 2;
  };
  const envelope: [number, number] = [median(boxes.map((c) => c.w)), median(boxes.map((c) => c.h))];
  if (envelope[0] < ENVELOPE_MIN[0] || envelope[1] < ENVELOPE_MIN[1]) {
    errs.push(
      `envelope mediano ${envelope[0].toFixed(2)}×${envelope[1].toFixed(2)} abaixo do piso ` +
        `${ENVELOPE_MIN[0]}×${ENVELOPE_MIN[1]}`,
    );
  }
  if (!existsSync(ORI)) mkdirSync(ORI, { recursive: true });
  const files = readdirSync(ORI).filter((f) => f.endsWith(".svg"));
  for (const f of files) {
    if (!known.has(f.slice(0, -4))) errs.push(`${f}: arquivo sem entrada no catalog.tsv`);
  }

  console.log(rows.join("\n"));
  const drawn = entries.filter((e) => e.status === "drawn").length;
  console.log(`\n${Object.keys(ICONS).length} desenhados · ${drawn} no catálogo como drawn · ${entries.length} nomes`);
  console.log(
    `envelope mediano ${envelope[0].toFixed(2)} × ${envelope[1].toFixed(2)} (Phosphor fill p50 13,0 × 12,5)`,
  );
  if (errs.length) {
    console.error("\nFALHAS:\n" + errs.map((e) => "  " + e).join("\n"));
    process.exit(1);
  }
  console.log("gramática ok");
}

if (import.meta.main) main();
