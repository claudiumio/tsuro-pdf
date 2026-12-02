#!/usr/bin/env bun
// Ori — gerador dos ícones. A grade mestra é 16: uma unidade é um pixel na
// toolbar. Os desenhos vivem em `ICONS`; o script escreve os SVG em
// crates/tsuro/assets/icons/ori/ e confere a gramática.
//
//   bun scripts/icons/gen.ts          escreve os SVG e audita
//   bun scripts/icons/gen.ts --check  só audita (não escreve)
import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { measureInBrowser as measureRaster } from "./raster";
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
ICONS["check"] = [band(2, TICK, 0.9, -0.9), band(1, [[6.6, 11.6], [12.6, 4.4]], 1.3, 0.1)];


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
  holed(2, [[2, 2.6], [14, 2.6], [14, 13.4], [2, 13.4]], [[3.5, 4.1], [12.5, 4.1], [12.5, 11.9], [3.5, 11.9]]),
  rect(1, 3.5, 4.1, 5.1, 11.9),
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
    slot(5.4, 3.7, 9.8, 5.5),
    slot(5.4, 6.3, 9.8, 8.1),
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

/** Pasta com mais: a cruz recortada na capa, como papel removido. */
ICONS["folder-plus"] = [
  poly(2, [2, 3], [6.2, 3], [7.6, 4.4], [14, 4.4], [14, 7], [2, 7]),
  rect(3, 2, 7, 14, 9.2),
  holed(1, [[2.6, 8.2], [13.4, 8.2], [14, 14], [2, 14]], cross(8, 11.1, 1.9, 1.3)),
];

/** Arquivo: folha com o canto de cima dobrado — a dobra é a faixa da sombra. */
const FILE_FOLD: Pt[] = [[8.8, 1.6], [10.6, 1.6], [13, 4], [13, 14.4], [8.8, 14.4]];
const FILE_FACE: Pt[] = [[3, 1.6], [9.6, 1.6], [9.6, 14.4], [3, 14.4]];
ICONS["file"] = [poly(2, ...FILE_FOLD), poly(1, ...FILE_FACE)];

/** Arquivo com mais: a mesma folha, com a cruz vazada. */
ICONS["file-plus"] = [poly(2, ...FILE_FOLD), holed(1, FILE_FACE, cross(6.2, 8, 2.6, 1.3))];

/** Arquivo de imagem: montanha e sol recortados na folha. */
ICONS["file-image"] = [
  poly(2, ...FILE_FOLD),
  holed(1, FILE_FACE, [[3.8, 10.9], [6.2, 7.3], [8.6, 10.9]], [[5.6, 3.15], [6.85, 4.4], [5.6, 5.65], [4.35, 4.4]]),
];

/** Salvar como: a folha na luz, a seta descendo para a bandeja da sombra. */
ICONS["save-as"] = [
  ...leaf(1.4, 2.6, 7.6, 9.8, 1.6),
  poly(2, [7.6, 10.6], [14.4, 10.6], [14.4, 14.4], [7.6, 14.4]),
  band(1, [[10.6, 3.4], [10.6, 8.6]], 0.75, -0.75),
  poly(1, [10.6, 11.4], [8.4, 8.4], [12.8, 8.4]),
];

/** Abrir: a pasta na sombra e a seta subindo da boca para a luz. */
ICONS["open"] = [
  poly(2, [2, 6.6], [6.2, 6.6], [7.4, 7.8], [14, 7.8], [14, 9.4], [2, 9.4]),
  rect(3, 3, 9.4, 14, 10.6),
  poly(1, [2.4, 10.4], [13.6, 10.4], [14, 14.4], [2, 14.4]),
  band(1, [[9.8, 9.4], [9.8, 5.6]], 0.75, -0.75),
  poly(1, [9.8, 2.6], [7.2, 6], [12.4, 6]),
];

/** Recente: anel octogonal dobrado com os ponteiros na luz. */
// `r` é o raio do arco, não do vértice: o octógono inscrito sai ~7,6% menor que
// `octagon` com o mesmo número. Cada ícone foi medido contra a sua convenção.
const oct = (cx: number, cy: number, r: number): Pt[] => arc(cx, cy, r, 22.5, 382.5, 8).slice(0, 8);
ICONS["recent"] = [
  holed(2, oct(8, 8, 6.2), oct(8, 8, 4.2)),
  band(1, [[8, 8], [8, 3.9]], 0.7, -0.7),
  band(1, [[8, 8], [11.7, 8]], 0.7, -0.7),
];

/** Marcador com mais: a folha dobrada ao meio, com a cruz vazada no alto. */
const BM: Pt[] = [[4.4, 2], [11.6, 2], [11.6, 14.4], [8, 11.4], [4.4, 14.4]];
ICONS["bookmark-plus"] = [
  holed(2, BM, cross(8, 5.2, 2.2, 1.3)),
  holed(1, [[4.4, 2], [11.6, 2], [11.6, 8.4], [4.4, 8.4]], cross(8, 5.2, 2.2, 1.3)),
];

/** Arquivo morto: caixa na sombra, tampa na luz, fenda escavada. */
ICONS["archive"] = [
  holed(2, [[3.4, 4.8], [12.6, 4.8], [12.6, 14.4], [3.4, 14.4]], slot(5.8, 8.6, 10.2, 10.2)),
  poly(1, [2, 2.4], [14, 2.4], [14, 5.6], [2, 5.6]),
];

/** Baixar: haste na sombra, ponta e base na luz. */
ICONS["download"] = [
  band(2, [[8, 2.4], [8, 8.4]], 1.1, -1.1),
  poly(1, [8, 11.6], [4.4, 7.8], [11.6, 7.8]),
  rect(1, 2.6, 12.2, 13.4, 14.2),
];
ICONS["upload"] = flipV(ICONS["download"]);

/** Duplicar: a mesma folha duas vezes, lado a lado. */
ICONS["duplicate"] = [...leaf(1.8, 2.6, 7.4, 13.4, 1.8), ...leaf(8.6, 2.6, 14.2, 13.4, 1.8)];

/** Fixar: percevejo na diagonal — a cabeça larga na luz, a agulha afilada na sombra. */
ICONS["pin"] = [
  poly(2, [13.3, 8.1], [7.9, 2.9], [2.2, 14.0]),
  poly(1, [11.3, 0.66], [15.54, 4.9], [11.3, 9.14], [7.06, 4.9]),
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

/** Octógono da linguagem: o disco do Ori nunca é curva. */
function octagon(cx: number, cy: number, r: number): Pt[] {
  const k = r * 0.42;
  return [
    [cx - k, cy - r], [cx + k, cy - r], [cx + r, cy - k], [cx + r, cy + k],
    [cx + k, cy + r], [cx - k, cy + r], [cx - r, cy + k], [cx - r, cy - k],
  ];
}

/** Zoom: lente octogonal com o cabo na diagonal; só a marca do vidro muda. */
function lens(marks: Facet[]): Facet[] {
  return [
    holed(2, octagon(6.4, 6.4, 5.0), octagon(6.4, 6.4, 3.2)),
    band(2, [[10.0, 10.0], [13.8, 13.8]], 2.2, -2.2),
    ...marks,
  ];
}
ICONS["zoom-in"] = lens([poly(1, ...cross(6.4, 6.4, 2.0, 1.5))]);
ICONS["zoom-out"] = lens([rect(1, 4.4, 5.65, 8.4, 7.15)]);

/**
 * Ajustar à seleção: o bloco escolhido no meio e as quatro pontas puxando a
 * vista para fora dele — a seleção é o que passa a ocupar a tela.
 */
ICONS["fit-selection"] = [
  chamfer(1, 5.6, 5.6, 10.4, 10.4, 0.6),
  poly(2, [1.8, 8.0], [5.1, 5.0], [5.1, 11.0]),
  poly(2, [14.2, 8.0], [10.9, 5.0], [10.9, 11.0]),
  poly(2, [8.0, 1.8], [5.0, 5.1], [11.0, 5.1]),
  poly(2, [8.0, 14.2], [5.0, 10.9], [11.0, 10.9]),
];

/** Folha com a dobra à esquerda: a página que abre para fora do caderno. */
const leafLeft = (x0: number, y0: number, x1: number, y1: number, fold: number, holes: Pt[][] = []): Facet[] => [
  rect(2, x0, y0, x0 + fold + 0.8, y1),
  holed(1, [[x0 + fold, y0], [x1, y0], [x1, y1], [x0 + fold, y1]], ...holes),
];

/** Página dupla: duas folhas com o vinco no meio, cada uma com suas linhas. */
ICONS["two-page"] = [
  ...leaf(1.8, 2.6, 7.5, 13.4, 1.0, [slot(3.0, 5.4, 6.0, 6.6), slot(3.0, 8.0, 6.0, 9.2)]),
  ...leafLeft(8.5, 2.6, 14.2, 13.4, 1.0, [slot(10.0, 5.4, 13.0, 6.6), slot(10.0, 8.0, 13.0, 9.2)]),
];

/** Rolagem: folha pendurada entre dois tubos, com as linhas à mostra. */
ICONS["scroll"] = [
  holed(
    2,
    [[4.6, 3.2], [11.4, 3.2], [11.4, 12.8], [4.6, 12.8]],
    slot(6.2, 5.2, 9.8, 7.0),
    slot(6.2, 8.6, 9.8, 10.4),
  ),
  chamfer(1, 2.6, 1.4, 13.4, 4.4, 1.1),
  chamfer(1, 2.6, 11.6, 13.4, 14.6, 1.1),
];

/** Grade: a folha cortada em nove e uma célula dobrada para fora do corte. */
ICONS["grid"] = [
  holed(
    2,
    [[2.4, 2.4], [13.6, 2.4], [13.6, 13.6], [2.4, 13.6]],
    slot(5.0, 2.6, 7.3, 13.4),
    slot(8.7, 2.6, 11.0, 13.4),
    slot(2.6, 5.0, 13.4, 7.3),
    slot(2.6, 8.7, 13.4, 11.0),
  ),
  rect(1, 2.4, 2.4, 4.8, 4.8),
];

/** Sumário: marcadores recuados, cada nível com sua linha na luz. */
ICONS["outline"] = [
  chamfer(1, 2.0, 2.2, 4.2, 4.4, 0.5),
  chamfer(1, 3.0, 6.9, 5.2, 9.1, 0.5),
  chamfer(1, 4.0, 11.6, 6.2, 13.8, 0.5),
  rect(2, 5.4, 2.2, 14.0, 4.4),
  rect(2, 6.4, 6.9, 14.0, 9.1),
  rect(2, 7.4, 11.6, 14.0, 13.8),
];

/** Ler: livro aberto — as páginas sobem para o lombo, com o texto à mostra. */
ICONS["reading"] = [
  holed(
    2,
    [[1.8, 3.4], [7.4, 2.0], [7.4, 12.6], [1.8, 11.0]],
    slot(2.9, 5.0, 6.5, 6.6),
    slot(2.9, 7.6, 6.5, 9.2),
  ),
  holed(
    1,
    [[8.6, 2.0], [14.2, 3.4], [14.2, 11.0], [8.6, 12.6]],
    slot(9.5, 5.0, 13.1, 6.6),
    slot(9.5, 7.6, 13.1, 9.2),
  ),
];

/** Girar no sentido do relógio: arco de papel e a ponta dobrada no alto. */
ICONS["rotate-right"] = [
  band(2, arc(8, 8, 4.6, 40, 290, 3), 0.95, -0.95),
  poly(1, [8.9, 5.5], [10.2, 1.9], [12.4, 4.7]),
];
ICONS["rotate-left"] = mirror(ICONS["rotate-right"]);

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

/** Amostra: chapa de cor dobrada para fora do cartão; a dobra é fenda, não risco. */
ICONS["swatch"] = [
  chamfer(1, 2.6, 2.6, 13.4, 5.6, [1.0, 1.0, 0, 0]),
  holed(2, [[2.6, 8.0], [13.4, 8.0], [13.4, 13.4], [2.6, 13.4]], slot(4.2, 10.1, 10.6, 11.6)),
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

ICONS["page-plus"] = leaf(2.2, 2, 13.8, 14, 2.8, [cross(7.6, 8, 2.0, 1.4)]);
ICONS["page-minus"] = leaf(2.2, 2, 13.8, 14, 2.8, [slot(4.8, 7.1, 11.2, 8.9)]);
ICONS["page-rotate"] = [
  rect(3, 5.4, 5.0, 10.4, 13.4),
  poly(2, ...sector(8, 8, 4.2, 6.6, 180, 360, 4)),
  poly(1, [10.8, 6.5], [14.4, 6.5], [12.6, 10.7]),
];

/** Primeira e última página: barra no batente, triângulo apontando para ela. */
ICONS["page-first"] = [
  band(2, [[3.4, 3.8], [3.4, 12.2]], 0.9, -0.9),
  poly(1, [13, 3.8], [13, 12.2], [7.2, 8]),
];
ICONS["page-last"] = mirror(ICONS["page-first"]);

/** Corte: dois cantos em L opostos, a marca de recorte. */
ICONS["page-crop"] = [
  band(2, [[2.6, 9.6], [2.6, 2.6], [9.6, 2.6]], 1.3, -1.3),
  band(1, [[13.4, 6.4], [13.4, 13.4], [6.4, 13.4]], 1.3, -1.3),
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
  holed(1, [[3.2, 6], [12.8, 6], [14, 7.2], [14, 12], [2, 12], [2, 7.2]], slot(4, 8.25, 13, 9.95)),
];

/** Impressora: folha entrando na dobra, corpo com a fenda de saída e a bandeja na frente. */
ICONS["printer"] = [
  poly(2, [5.6, 1.4], [12.8, 1.4], [12.8, 5.8], [5.6, 5.8]),
  holed(1, [[2, 4.6], [14, 4.6], [14, 11.4], [2, 11.4]], slot(3.6, 6.4, 12.4, 9.4)),
  rect(1, 4.4, 10.6, 11.6, 14.4),
];

/** Prévia: página pequena dentro do quadro. */
ICONS["print-preview"] = [
  poly(2, [6.4, 1.6], [14.4, 1.6], [14.4, 8.8], [12.4, 8.8], [12.4, 3.6], [6.4, 3.6]),
  holed(1, [[2, 4.2], [11.6, 4.2], [11.6, 14.2], [2, 14.2]], slot(4, 6.4, 9.6, 12.2)),
];

/** Intervalo: página cheia com duas frestas; a faixa entre elas é o trecho escolhido. */
ICONS["print-range"] = leaf(2.6, 2, 13.4, 14, 2.6, [slot(4.6, 4.6, 10.8, 6.6), slot(4.6, 9.6, 8.8, 11.6)]);

/** Cópias: três folhas em pilha, a da frente na luz. */
ICONS["copies"] = [
  poly(2, [6.6, 2.2], [13.6, 2.2], [13.6, 9.0], [11.8, 9.0], [11.8, 4.0], [6.6, 4.0]),
  ...leaf(2, 4.6, 10.0, 12.4, 2.0),
  rect(1, 3.4, 12.4, 11.0, 14.2),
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

/**
 * Disco de estado: a mesma silhueta de `info`, com a marca recortada e a aba da
 * luz encostada no topo — a dobra que faz do disco uma folha, não um selo.
 */
function statusDisc(...marks: Pt[][]): Facet[] {
  return [
    holed(2, octagon(8, 8, 6.2), ...marks),
    poly(1, [5.4, 1.8], [10.6, 1.8], [10.6, 3.2], [8, 3.6], [5.4, 3.2]),
  ];
}

/** Erro: disco com o xis recortado. */
ICONS["error"] = statusDisc(cross(8, 8.6, 2.9, 1.3));

/** Sucesso: o mesmo disco, com o visto no lugar do xis. */
ICONS["success"] = statusDisc([[4.4, 8.4], [7.2, 11.5], [12.4, 5.4], [11.0, 4.2], [7.2, 9.0], [5.6, 7.4]]);

/** Pergunta: disco com o gancho da interrogação e o pingo. */
ICONS["question"] = statusDisc(
  [...arc(8, 6.4, 2.6, 175, 365, 3), [9.3, 9.6], [7.9, 9.6], ...arc(8, 6.4, 1.05, 365, 175, 3)],
  slot(7.9, 11.2, 9.5, 12.6),
);

/** Progresso: trilho na sombra e a carga na luz, com a frente em ponta de seta. */
ICONS["progress"] = [
  chamfer(2, 2.0, 5.4, 14.0, 10.6, 1.2),
  poly(1, [2.0, 5.4], [8.0, 5.4], [10.9, 8.0], [8.0, 10.6], [2.0, 10.6]),
];

/** Carregando: três pás do mesmo arco, a da frente na luz e a cauda sumindo. */
ICONS["spinner"] = [
  poly(1, ...sector(8, 8, 3.2, 5.8, 235, 335, 2)),
  poly(2, ...sector(8, 8, 3.2, 5.8, 10, 95, 2)),
  poly(3, ...sector(8, 8, 3.2, 5.8, 120, 190, 2)),
];

/** Sem rede: os arcos do sinal, o ponto e a tarja que os corta. */
/**
 * Sem rede: o disco cortado por uma faixa — a folha aberta em dois papéis, o
 * corte no lugar do sinal. É o "sem conexão" sem depender de desenhar ondas.
 */
ICONS["offline"] = [
  poly(1, [5.4, 1.8], [10.6, 1.8], [11.77, 2.97], [2.97, 11.77], [1.8, 10.6], [1.8, 5.4]),
  poly(2, [13.03, 4.23], [14.2, 5.4], [14.2, 10.6], [10.6, 14.2], [5.4, 14.2], [4.23, 13.03]),
];

/** Não salvo: folha na sombra, lombo na luz e o selo mordendo o canto. */
ICONS["unsaved"] = [
  holed(
    2,
    [[2.4, 2.6], [11.8, 2.6], [11.8, 13.4], [2.4, 13.4]],
    slot(4.6, 6.0, 9.4, 7.2),
    slot(4.6, 8.6, 9.4, 9.8),
  ),
  rect(1, 2.4, 2.6, 4.0, 13.4),
  poly(1, ...octagon(11.8, 4.4, 2.4)),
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

// ---------------------------------------------------------------- action

/** Ponta de seta tangente a um arco: a dobra apontando o sentido do giro. */
function tip(cx: number, cy: number, r: number, deg: number, len: number, half: number): Pt[] {
  const a = (deg * Math.PI) / 180;
  const p: Pt = [cx + r * Math.cos(a), cy + r * Math.sin(a)];
  const t: Pt = [-Math.sin(a), Math.cos(a)];
  const n: Pt = [Math.cos(a), Math.sin(a)];
  return [
    [p[0] + t[0] * len, p[1] + t[1] * len],
    [p[0] + n[0] * half, p[1] + n[1] * half],
    [p[0] - n[0] * half, p[1] - n[1] * half],
  ];
}

/** Atualizar: anel aberto na sombra, ponta dobrada na luz fechando o giro. */
ICONS["refresh"] = [band(2, arc(8, 8, 3.8, 70, 360, 10), 0.7, -0.7), poly(1, ...tip(8, 8, 3.8, 360, 3.2, 2.1))];

/** Ajuda: o "?" desenhado em fita dobrada, o ponto na luz. */
const HOOK: Pt[] = [[4.6, 6.4], [5.6, 3.9], [8, 2.9], [10.4, 3.9], [10.8, 5.9], [9.2, 7.6], [8, 8.4], [8, 9.9]];
ICONS["help"] = [band(2, HOOK, 1.05, -1.05), rect(1, 7, 11.8, 9, 13.8)];

/** Teclado: placa na sombra, borda de cima na luz, teclas vazadas. */
ICONS["keyboard"] = [
  holed(
    2,
    [[2, 2.8], [14, 2.8], [14, 12.6], [2, 12.6]],
    slot(3.6, 5.6, 12.4, 7),
    slot(3.6, 7.8, 12.4, 9.2),
    slot(3.6, 10, 5.4, 11.4),
    slot(6.4, 10, 9.8, 11.4),
    slot(10.8, 10, 12.4, 11.4),
  ),
  poly(1, [2, 2.8], [14, 2.8], [14, 4.4], [2, 4.4]),
];

/** Cruz de quatro braços girada: a base dos raios do sol. */
function ray4(cx: number, cy: number, arm: number, w: number, rot: number): Pt[] {
  const c = Math.cos(rot);
  const s = Math.sin(rot);
  return cross(0, 0, arm, w).map(([x, y]) => [cx + x * c - y * s, cy + x * s + y * c] as Pt);
}

/** Sol: oito raios na sombra em volta do disco na luz. */
ICONS["sun"] = [
  holed(2, ray4(8, 8, 6.4, 1.6, 0), ray4(8, 8, 2.9, 2.9, 0)),
  holed(2, ray4(8, 8, 6.4, 1.6, Math.PI / 4), ray4(8, 8, 2.9, 2.9, Math.PI / 4)),
  poly(1, ...oct(8, 8, 3.4)),
];

/** Lua: crescente na luz com a espessura da folha aparecendo na sombra. */
const crescent = (dx: number): Pt[] =>
  [...arc(8, 8, 6.2, 57, 303, 8), ...arc(11.4, 8, 5.2, 270, 90, 6)].map(([x, y]) => [x + dx, y] as Pt);
ICONS["moon"] = [poly(2, ...crescent(1.2)), poly(1, ...crescent(0))];

/** Sistema: a tela na sombra com o vão escavado, o pé na luz. */
ICONS["system"] = [
  holed(
    2,
    [[2, 2.4], [14, 2.4], [14, 11.6], [2, 11.6]],
    [[4, 4.4], [12, 4.4], [12, 9.6], [4, 9.6]],
  ),
  rect(1, 6.4, 11.6, 9.6, 12.9),
  rect(1, 4.6, 12.9, 11.4, 14.2),
];

/** Compartilhar: três nós na luz, as duas dobras na sombra. */
ICONS["share"] = [
  band(2, [[3.6, 8], [12.2, 3.8]], 0.7, -0.7),
  band(2, [[3.6, 8], [12.2, 12.2]], 0.7, -0.7),
  chamfer(1, 1.5, 5.9, 5.7, 10.1, 1),
  chamfer(1, 10.1, 1.7, 14.3, 5.9, 1),
  chamfer(1, 10.1, 10.1, 14.3, 14.3, 1),
];

/** Bandeira: mastro na luz, galhardete na sombra. */
ICONS["flag"] = [poly(2, [3.4, 2.6], [13.4, 6.2], [3.4, 9.8]), rect(1, 2.4, 2, 4, 14.4)];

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

/**
 * Piso de vão: nenhum plano nem recorte abaixo de 1,5 unidade. Em 1,0 a fresta
 * cai num pixel único a 16 px e desaparece no antialias; 1,5 ainda deixa meio
 * pixel de respiro depois de rasterizada. O alvo publicado é 2,0, e a subida
 * está presa a um gatilho: ver CLA-74 ("quando a cobertura fechar").
 */
/**
 * Piso de margem externa: a distância do glifo até a borda do envelope. A régua
 * antiga crescia o desenho até a margem de 1,0 e a 16 px isso encosta na borda —
 * o `page-plus` lia "página dividida em quatro" com tinta e vão dentro. O piso de
 * 1,5 vale para desenho novo; os que já existiam ficam em `MARGIN_LEGACY` com o
 * valor que a régua antiga lhes deu, e a auditoria reprova a lista se um deles
 * passar a passar.
 *
 * Quem garante o piso é o encaixe, não uma recusa: o `at()` prende a coordenada
 * em [piso, 16 − piso]. Então um desenho que pedia 1,4 sai em 1,5, e o que a
 * auditoria faz é **nomear** quem foi empurrado — o silêncio do encaixe seria a
 * régua mentindo sobre o que fez.
 */
const MARGIN_MIN = 1.5;
/** Nomes medidos abaixo de 1,5 em 01/12/2026 (piso 1,0 da régua anterior). */
const MARGIN_LEGACY = new Set([
  "align-center", "align-left", "align-right", "archive", "arrow-left", "arrow-right",
  "bookmark", "bookmark-plus", "certificate", "check", "chevron-down", "chevron-up", "copies",
  "copy", "download", "duplicate", "edit-text", "encrypted", "eraser", "external-link",
  "fit-width", "flag", "folder", "folder-open", "folder-plus", "help", "highlighter", "ink",
  "keyboard", "link", "lock", "marker", "menu", "minus", "more", "note", "open", "outline",
  "page-first", "page-last", "page-rotate", "pages", "panel-left", "panel-right", "pencil",
  "pin", "progress", "reading", "redact", "redo", "refresh", "rotate", "rotate-left",
  "rotate-right", "save", "save-as", "settings", "signature", "stamp", "strike", "text-box",
  "two-page", "underline", "undo", "unsaved", "upload", "warning", "zoom-in", "zoom-out",
]);
const BAND_MIN = 1.5;

/**
 * Faixa de tinta por categoria, ±50% da mediana medida nos 84 desenhos de
 * 01/12/2026. Categoria larga (`nav` vai de 13 a 101) não cabe em faixa
 * estreita: em ±35% um quarto do set reprovaria por não parecer com o vizinho.
 * Categoria com menos de cinco desenhos não tem mediana confiável e fica nula
 * até a leva que a completa pousar.
 */
const INK_RANGE: Record<string, [number, number] | null> = {
  action: [29.1, 87.2], // n=12, mediana 58.1
  annotate: [35.8, 107.3], // n=11, mediana 71.5
  edit: [32.4, 97.2], // n=9, mediana 64.8
  file: [48.5, 145.5], // n=20, mediana 97.0
  "nav-directional": [21.9, 65.6], // n=14, mediana 43.75 — traço: chevron, seta, painel, tela cheia, alça, link
  "nav-command": null, // n=3, sem mediana até a cobertura trazer mais comandos
  overflow: null, // n=2, provisória
  page: [53.0, 158.9], // n=15, mediana 105.9
  sign: [41.0, 123.1], // n=11, mediana 82.1
  print: [43.8, 131.3], // n=5, mediana 87.5
  search: null, // n=1, provisória
  shape: null, // n=1, provisória
  status: [47.1, 141.4], // n=9, mediana 94.3
  view: [27.6, 82.9], // n=12, mediana 55.3
};

/**
 * Dívidas medidas quando a régua entrou em 01/12/2026: desenho já mergeado que
 * a regra reprova hoje. A lista é catraca — sai daqui quando o ícone for
 * redesenhado, e a auditoria reprova se um nome listado passar a passar.
 */
// Dívida só para desenho anterior à régua, e cada linha diz quanto falta para sair:
// valor medido a 16 px → alvo. Desenho novo entra conforme ou não entra, nunca aqui.
const DEBT_INK = new Set([
  "home", // 103,5 → alvo pendente: amostra insuficiente da categoria comando
  "more", // 12,8 → alvo pendente: amostra insuficiente do balde overflow
  "external-link", // 69,3 → alvo pendente: amostra insuficiente da categoria comando
  "more-vertical", // 13,2 → alvo pendente: amostra insuficiente do balde overflow
]);
// Vão abaixo do piso de 1,5: valor medido → 1,5.
const DEBT_BAND = new Set<string>([]);

/**
 * Distância do limite em que a auditoria avisa em vez de decidir: um ícone a
 * 0,1 px² do piso está sendo julgado por ruído de raster, e a saída é revisar a
 * categoria ou o limite — nunca ajustar o desenho até passar.
 */
// Margem de fronteira proporcional ao limite: 5% dele, com piso de 1,0 px².
// O ruído medido do raster é 0,3 px² entre rodadas do mesmo desenho, então o
// piso mantém a margem em ~3x o ruído mesmo numa categoria de tinta baixa, e os
// 5% mantêm a mesma folga relativa em ícones de escalas diferentes.
const inkMargin = (limit: number) => Math.max(0.05 * limit, 1.0);
const EDGE_MARGIN_BAND = 0.2;

/** Teto da diferença entre o analítico e o raster: acima disso um dos dois está mentindo. */
const GAP_MAX = 0.15;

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

function fitToField(facets: Facet[], floor: number): { facets: Facet[]; held: boolean } {
  const b = box(facets);
  const room = 8 - floor;
  const margin = Math.min(
    room / Math.max(8 - b.x0, 0.01),
    room / Math.max(b.x1 - 8, 0.01),
    room / Math.max(8 - b.y0, 0.01),
    room / Math.max(b.y1 - 8, 0.01),
  );
  const env = Math.min(ENVELOPE[0] / (b.x1 - b.x0), ENVELOPE[1] / (b.y1 - b.y0));
  const s = Math.min(env, margin);
  // O piso empurra por dois caminhos: prende a coordenada no `at()` e encolhe o
  // termo de margem que define `s`. Contar só o clamp subconta os desenhos que o
  // piso dimensionou sem nunca encostar na borda.
  let held = floor > 1 && margin <= env;
  const at = (v: number) => {  // cresce e volta para a grade 0,2 — e o piso ganha da grade
    const snapped = Math.round((8 + (v - 8) * s) * 5) / 5;
    const bounded = Math.min(16 - floor, Math.max(floor, snapped));
    if (bounded !== snapped) held = true;
    return bounded;
  };
  const scale = (pts: Pt[]): Pt[] => pts.map(([x, y]) => [at(x), at(y)]);
  return {
    facets: facets.map((f) => ({ tone: f.tone, pts: scale(f.pts), holes: f.holes?.map(scale) })),
    held,
  };
}

/** Desenhos novos que pediram menos que o piso e saíram prensados nele. */
const MARGIN_HELD: string[] = [];
for (const name of Object.keys(ICONS)) {
  const floor = MARGIN_LEGACY.has(name) ? 1 : MARGIN_MIN;
  const fitted = fitToField(ICONS[name], floor);
  ICONS[name] = fitted.facets;
  if (fitted.held && !MARGIN_LEGACY.has(name)) MARGIN_HELD.push(name);
}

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
  const metrics: { name: string; m: ReturnType<typeof measure>; b: { x0: number; y0: number; x1: number; y1: number } }[] = [];
  const boxes: { w: number; h: number }[] = [];
  const debtInk: string[] = [];
  const debtBand: string[] = [];
  const nearEdge: string[] = [];
  const legacyMarginStale: string[] = [];
  const sources = new Map<string, string>();

  for (const [name, facets] of Object.entries(ICONS)) {
    const entry = known.get(name);
    if (!entry) errs.push(`${name}: fora do catalog.tsv`);
    else if (entry.status !== "drawn") errs.push(`${name}: catalog.tsv diz "${entry.status}"`);
    const m = measure(facets);
    if (m.paintError > 0.05) errs.push(`${name}: emenda suja (paintError ${m.paintError.toFixed(2)})`);
    if (Math.abs(m.minBand - BAND_MIN) <= EDGE_MARGIN_BAND) {
      nearEdge.push(`${name}: vão ${m.minBand.toFixed(1)} a ${Math.abs(m.minBand - BAND_MIN).toFixed(1)} do piso ${BAND_MIN}`);
    }
    if (m.minBand < BAND_MIN) {
      if (DEBT_BAND.has(name)) debtBand.push(name);
      else errs.push(`${name}: bloco de ${m.minBand.toFixed(1)} abaixo do piso ${BAND_MIN}`);
    }
    if (m.share[3] > 0 && m.share[1] + m.share[2] === 0) {
      errs.push(`${name}: fundo (0,56) sem corpo nem dobra na frente`);
    }
    const b = box(facets);
    const margin = Math.min(b.x0, b.y0, 16 - b.x1, 16 - b.y1);
    if (MARGIN_LEGACY.has(name) && margin >= MARGIN_MIN - 0.05) legacyMarginStale.push(name);
    boxes.push({ w: b.x1 - b.x0, h: b.y1 - b.y0 });
    metrics.push({ name, m, b });
    const source = svg(name, entry?.category ?? "?", facets);
    sources.set(name, source);
    const file = join(ORI, `${name}.svg`);
    if (!check) writeFileSync(file, source);
    else if ((existsSync(file) ? readFileSync(file, "utf8").replace(/\r\n/g, "\n") : "") !== source) {
      errs.push(`${name}: SVG commitado difere do gerado`);
    }
  }

  // Régua de tinta: quem decide é o raster do navegador, medido no SVG final —
  // mesmo motor do app. O analítico acima é pré-filtro de desenvolvimento e a
  // diferença entre os dois é reportada e cobrada. Mede o que o código gera, e
  // não o que está no disco: no `--check` o disco é conferido acima, byte a byte.
  const raster = new Map(measureRaster(sources).map((r) => [r.name, r]));
  for (const { name, m, b } of metrics) {
    const r = raster.get(name);
    if (!r || r.ink < 0) {
      errs.push(`${name}: raster não mediu (${r?.err ?? "ausente"})`);
      continue;
    }
    if (r.ink < INK_BAND[0] || r.ink > INK_BAND[1]) {
      errs.push(`${name}: tinta raster ${r.ink.toFixed(1)} fora da faixa ${INK_BAND[0]}–${INK_BAND[1]}`);
    }
    const category = known.get(name)?.category ?? "";
    const range = INK_RANGE[category];
    if (range === undefined) errs.push(`${name}: categoria "${category}" sem faixa no INK_RANGE`);
    if (range && (Math.abs(r.ink - range[0]) <= inkMargin(range[0]) || Math.abs(r.ink - range[1]) <= inkMargin(range[1]))) {
      nearEdge.push(`${name}: tinta ${r.ink.toFixed(1)} a ${Math.min(Math.abs(r.ink - range[0]), Math.abs(r.ink - range[1])).toFixed(1)} do limite ${range[0]}–${range[1]}`);
    }
    if (range && (r.ink < range[0] || r.ink > range[1])) {
      const off = r.ink < range[0] ? range[0] - r.ink : r.ink - range[1];
      if (DEBT_INK.has(name)) debtInk.push(name);
      else if (off > inkMargin(r.ink < range[0] ? range[0] : range[1])) {
        errs.push(`${name}: tinta ${r.ink.toFixed(1)} fora da faixa da categoria ${range[0]}–${range[1]}`);
      }
    }
    const gap = Math.abs(r.ink - m.ink) / r.ink;
    if (gap > GAP_MAX) {
      errs.push(
        `${name}: analítico ${m.ink.toFixed(1)} vs raster ${r.ink.toFixed(1)} — ${(gap * 100).toFixed(1)}% acima de ${(GAP_MAX * 100).toFixed(0)}%`,
      );
    }
    rows.push(
      `${name.padEnd(16)} ink ${r.ink.toFixed(1).padStart(6)} (an ${m.ink.toFixed(1).padStart(6)})  lit ${String(r.lit).padStart(3)}` +
        `  L/S/D ${(m.share[1] * 100).toFixed(0).padStart(3)}/${(m.share[2] * 100).toFixed(0).padStart(3)}/${(m.share[3] * 100).toFixed(0).padStart(3)}` +
        `  bloco ${m.minBand.toFixed(1)}  dom ${m.dominance.toFixed(2)}  min ${m.minFeature.toFixed(1)}  caixa ${(b.x1 - b.x0).toFixed(1)}×${(b.y1 - b.y0).toFixed(1)}` +
        `  margem ${Math.min(b.x0, b.y0, 16 - b.x1, 16 - b.y1).toFixed(1)}`,
    );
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
  // Dívida cuja categoria ainda não tem faixa continua listada: sem régua não há
  // "já passa", e apagar a linha seria apagar o que falta medir.
  for (const n of DEBT_INK) {
    const rg = INK_RANGE[known.get(n)?.category ?? ""];
    if (rg && !debtInk.includes(n)) errs.push(`${n}: na DEBT_INK mas já passa — remova da lista`);
  }
  for (const n of DEBT_BAND) if (!debtBand.includes(n)) errs.push(`${n}: na DEBT_BAND mas já passa — remova da lista`);
  for (const n of legacyMarginStale) errs.push(`${n}: margem legada já passa — remova de MARGIN_LEGACY`);
  if (MARGIN_LEGACY.size) {
    console.log(
      `\nmargem externa: piso ${MARGIN_MIN} para desenho novo · ${MARGIN_LEGACY.size} nomes no piso 1,0 anterior`,
    );
  }
  if (MARGIN_HELD.length) {
    console.log(`\nno piso e prensados nele (${MARGIN_HELD.length}):`);
    for (const n of MARGIN_HELD) console.log(`  ${n}`);
  }
  const debtPending = [...DEBT_INK].filter((n) => !INK_RANGE[known.get(n)?.category ?? ""]);
  if (debtInk.length || debtBand.length || debtPending.length) {
    console.log(`
dívida aberta: ${debtInk.length} de tinta, ${debtBand.length} de vão` +
      (debtPending.length ? ` · ${debtPending.length} sem alvo: ${debtPending.join(", ")}` : ""));
  }
  if (nearEdge.length) {
    console.log(`
na fronteira do limite (${nearEdge.length}), revisar categoria ou limite:`);
    for (const n of nearEdge) console.log(`  ${n}`);
  }
  if (errs.length) {
    console.error("\nFALHAS:\n" + errs.map((e) => "  " + e).join("\n"));
    process.exit(1);
  }
  console.log("gramática ok");
}

if (import.meta.main) main();
