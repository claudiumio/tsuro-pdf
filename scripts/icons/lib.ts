// Ori — vocabulário de dobra (grade mestra 16) e a bancada que mede o desenho.
//
// Planos, com luz do alto-esquerda:
//   L (1.00) face voltada para a luz — opaca, e por isso pintada por último: é a
//            aresta dela que desenha a dobra;
//   S (0.78) face virada para quem olha (parede, lombo, lâmina de trás);
//   D (0.56) face voltada para baixo: recesso, sombra sob a dobra;
//   H (vazado) corte na folha: o fundo do botão aparece (a boca da pasta, o
//            vão entre duas folhas, a linha de texto recortada).
//
// Regra de pintura: as facetas translúcidas (S, D) ladrilham — se tocam, não se
// sobrepõem. Uma faceta translúcida pode invadir até 1 unidade sob uma L, que é
// opaca e cobre a emenda; é assim que a aresta fica limpa em vez de virar uma
// linha suja de 0,5 px. O medidor `paintError` reprova o resto.

export type Pt = [number, number];
export type Tone = 1 | 2 | 3;

export interface Facet {
  tone: Tone;
  /** Contorno externo. */
  pts: Pt[];
  /** Vazados (even-odd). */
  holes?: Pt[][];
}

export const ALPHA: Record<Tone, number> = { 1: 1, 2: 0.78, 3: 0.56 };
export const TONE_NAME: Record<Tone, string> = { 1: "L", 2: "S", 3: "D" };
/** Ordem de pintura: escuro primeiro, luz por cima. */
export const PAINT_ORDER: Tone[] = [3, 2, 1];

export const poly = (tone: Tone, ...pts: Pt[]): Facet => ({ tone, pts });
export const holed = (tone: Tone, pts: Pt[], ...holes: Pt[][]): Facet => ({ tone, pts, holes });

/** Retângulo por dois cantos. */
export const rect = (tone: Tone, x0: number, y0: number, x1: number, y1: number): Facet =>
  poly(tone, [x0, y0], [x1, y0], [x1, y1], [x0, y1]);

/** Retângulo com cantos cortados em `c` (octógono); `c` aceita um valor por canto. */
export function chamfer(
  tone: Tone,
  x0: number,
  y0: number,
  x1: number,
  y1: number,
  c: number | [number, number, number, number],
): Facet {
  const [tl, tr, br, bl] = typeof c === "number" ? [c, c, c, c] : c;
  const pts: Pt[] = [
    [x0 + tl, y0],
    [x1 - tr, y0],
    [x1, y0 + tr],
    [x1, y1 - br],
    [x1 - br, y1],
    [x0 + bl, y1],
    [x0, y1 - bl],
    [x0, y0 + tl],
  ];
  const out: Pt[] = [];
  for (const p of pts) {
    const last = out[out.length - 1];
    if (!last || last[0] !== p[0] || last[1] !== p[1]) out.push(p);
  }
  return { tone, pts: out };
}

/** Espelho vertical na grade de 16 (y → 16 − y). */
export const flipV = (facets: Facet[]): Facet[] =>
  facets.map((f) => ({
    tone: f.tone,
    pts: f.pts.map(([x, y]) => [x, 16 - y] as Pt),
    holes: f.holes?.map((h) => h.map(([x, y]) => [x, 16 - y] as Pt)),
  }));

/** Espelho horizontal na grade de 16 (x → 16 − x). */
export const mirror = (facets: Facet[]): Facet[] =>
  facets.map((f) => ({
    tone: f.tone,
    pts: f.pts.map(([x, y]) => [16 - x, y] as Pt),
    holes: f.holes?.map((h) => h.map(([x, y]) => [16 - x, y] as Pt)),
  }));

// ---------------------------------------------------------------- fitas

const sub = (a: Pt, b: Pt): Pt => [a[0] - b[0], a[1] - b[1]];
const add = (a: Pt, b: Pt): Pt => [a[0] + b[0], a[1] + b[1]];
const mul = (a: Pt, k: number): Pt => [a[0] * k, a[1] * k];
const unit = (a: Pt): Pt => mul(a, 1 / Math.hypot(a[0], a[1]));

/** Normal à esquerda do sentido de percurso. */
const normal = (a: Pt, b: Pt): Pt => {
  const d = unit(sub(b, a));
  return [-d[1], d[0]];
};

/** Normal de mitra em cada vértice — dobra dura, sem canto arredondado. */
function miters(pts: Pt[]): Pt[] {
  return pts.map((_, i) => {
    const prev = pts[i - 1];
    const next = pts[i + 1];
    if (!prev && !next) return [0, 0];
    if (!prev) return normal(pts[i], next);
    if (!next) return normal(prev, pts[i]);
    const n1 = normal(prev, pts[i]);
    const n2 = normal(pts[i], next);
    const m = unit(add(n1, n2));
    return mul(m, 1 / Math.max(m[0] * n1[0] + m[1] * n1[1], 0.56));
  });
}

/** Faixa entre dois deslocamentos laterais assinados (positivo = esquerda). */
export function band(
  tone: Tone,
  pts: Pt[],
  off0: number,
  off1: number,
): Facet {
  const m = miters(pts);
  const side = (off: number): Pt[] => pts.map((p, i) => add(p, mul(m[i], off)));
  return { tone, pts: [...side(off0), ...side(off1).reverse()] };
}

/** Fita centrada de espessura `t` sobre a polilinha. */
export const ribbon = (tone: Tone, pts: Pt[], t: number): Facet => band(tone, pts, t / 2, -t / 2);

/** Trecho da fita entre dois vértices: os trechos ladrilham o todo na mitra. */
export function arm(pts: Pt[], t: number, from: number, to: number, tone: Tone): Facet {
  const m = miters(pts);
  const side = (off: number): Pt[] => pts.map((p, i) => add(p, mul(m[i], off)));
  const a = side(t / 2).slice(from, to + 1);
  const b = side(-t / 2).slice(from, to + 1).reverse();
  return { tone, pts: [...a, ...b] };
}

// ---------------------------------------------------------------- medida

function inside(p: Pt, rings: Pt[][]): boolean {
  let hit = false;
  for (const poly of rings) {
    for (let i = 0, j = poly.length - 1; i < poly.length; j = i++) {
      const [xi, yi] = poly[i];
      const [xj, yj] = poly[j];
      if (yi > p[1] !== yj > p[1] && p[0] < ((xj - xi) * (p[1] - yi)) / (yj - yi) + xi) hit = !hit;
    }
  }
  return hit;
}

export interface Measure {
  /** Tinta em px² a 16 px: soma da cobertura alfa nos 256 pixels. */
  ink: number;
  /** Fração da tinta por tom. */
  share: Record<Tone, number>;
  /** Maior diferença entre o composto e a faceta de topo (0 = emenda limpa). */
  paintError: number;
  /** Pixels acesos (alfa > 0,5) a 16 px — a métrica da banda de peso. */
  lit: number;
  /** Largura mínima do traço em unidades (diâmetro do maior disco garantido). */
  minFeature: number;
  /** Espessura característica do bloco mais fino no raster de 16 px (1 = um pixel). */
  minBand: number;
  /** Área do maior bloco sobre a tinta total; perto de 1 = um bloco domina o ícone. */
  dominance: number;
  /** Cobertura por pixel (256 valores), para o mapa da folha. */
  pixels: number[];
}

/** Rasteriza a 16 px com `ss` amostras por eixo e mede o que a gramática cobra. */
export function measure(facets: Facet[], ss = 8): Measure {
  const N = 16;
  const pixels: number[] = new Array(N * N).fill(0);
  const byTone: Record<Tone, number> = { 1: 0, 2: 0, 3: 0 };
  const label: number[] = new Array(N * N).fill(0);
  const ordered = [...facets].sort(
    (a, b) => PAINT_ORDER.indexOf(a.tone) - PAINT_ORDER.indexOf(b.tone),
  );
  let paintError = 0;
  const step = 1 / ss;
  const area = step * step;
  for (let py = 0; py < N; py++) {
    for (let px = 0; px < N; px++) {
      let acc = 0;
      const tally: number[] = [0, 0, 0, 0];
      for (let sy = 0; sy < ss; sy++) {
        for (let sx = 0; sx < ss; sx++) {
          const p: Pt = [px + (sx + 0.5) * step, py + (sy + 0.5) * step];
          let a = 0;
          let top = 0;
          let visible: Tone | null = null;
          for (const f of ordered) {
            if (!inside(p, f.holes ? [f.pts, ...f.holes] : [f.pts])) continue;
            const af = ALPHA[f.tone];
            a = af + a * (1 - af);
            top = af;
            visible = f.tone;
          }
          if (a > 0) {
            paintError = Math.max(paintError, Math.abs(a - top));
            byTone[visible!] += area;
            tally[visible!] += area;
          }
          acc += a;
        }
      }
      pixels[py * N + px] = acc / (ss * ss);
      const heavy = Math.max(tally[1], tally[2], tally[3]);
      label[py * N + px] = !heavy ? 0 : tally[1] === heavy ? 1 : tally[2] === heavy ? 2 : 3;
    }
  }
  const ink = pixels.reduce((s, v) => s + v, 0);
  const total = byTone[1] + byTone[2] + byTone[3] || 1;
  const dominance = dominanceOf(label, N);
  const minBand = Math.min(
    ...facets.flatMap((f) => [
      facetWidth(f),
      ...(f.holes ?? []).map((h) => facetWidth({ tone: f.tone, pts: h })),
    ]),
  );
  return {
    ink,
    share: { 1: byTone[1] / total, 2: byTone[2] / total, 3: byTone[3] / total },
    paintError,
    lit: pixels.filter((v) => v > 0.5).length,
    minFeature: Math.min(...facets.map(facetWidth)),
    minBand,
    dominance,
    pixels,
  };
}

/** Peso do maior bloco de tinta sobre a tinta total: perto de 1, um bloco domina o ícone. */
function dominanceOf(label: number[], N: number): number {
  const seen = new Uint8Array(N * N);
  let total = 0;
  for (let i = 0; i < N * N; i++) if (label[i]) total++;
  let biggest = 0;
  for (let s = 0; s < N * N; s++) {
    if (!label[s] || seen[s]) continue;
    const c = label[s];
    const stack = [s];
    seen[s] = 1;
    let area = 0;
    while (stack.length) {
      const i = stack.pop()!;
      area++;
      const x = i % N;
      const y = (i - x) / N;
      for (const [dx, dy] of [
        [1, 0],
        [-1, 0],
        [0, 1],
        [0, -1],
      ] as const) {
        const nx = x + dx;
        const ny = y + dy;
        if (nx < 0 || ny < 0 || nx >= N || ny >= N) continue;
        const j = ny * N + nx;
        if (seen[j] || label[j] !== c) continue;
        seen[j] = 1;
        stack.push(j);
      }
    }
    biggest = Math.max(biggest, area);
  }
  return total ? biggest / total : 0;
}

/** Largura da faceta em unidades: diâmetro do maior disco inscrito nela. */
function facetWidth(f: Facet): number {
  const N = 64;
  const per = N / 16;
  const rings = f.holes ? [f.pts, ...f.holes] : [f.pts];
  const mask = new Uint8Array(N * N);
  for (let y = 0; y < N; y++) {
    for (let x = 0; x < N; x++) {
      mask[y * N + x] = inside([(x + 0.5) / per, (y + 0.5) / per], rings) ? 1 : 0;
    }
  }
  const INF = 1e6;
  const d = new Float64Array(N * N);
  for (let i = 0; i < N * N; i++) d[i] = mask[i] ? INF : 0;
  const at = (x: number, y: number): number => (x < 0 || y < 0 || x >= N || y >= N ? 0 : d[y * N + x]);
  const K = 1.4142;
  for (let y = 0; y < N; y++) {
    for (let x = 0; x < N; x++) {
      if (!mask[y * N + x]) continue;
      const i = y * N + x;
      d[i] = Math.min(d[i], at(x - 1, y) + 1, at(x - 1, y - 1) + K, at(x, y - 1) + 1, at(x + 1, y - 1) + K);
    }
  }
  for (let y = N - 1; y >= 0; y--) {
    for (let x = N - 1; x >= 0; x--) {
      if (!mask[y * N + x]) continue;
      const i = y * N + x;
      d[i] = Math.min(d[i], at(x + 1, y) + 1, at(x + 1, y + 1) + K, at(x, y + 1) + 1, at(x - 1, y + 1) + K);
    }
  }
  let best = 0;
  for (let i = 0; i < N * N; i++) if (mask[i] && d[i] < INF) best = Math.max(best, d[i]);
  // 4 células por unidade: o raio em células / 2 é o raio em unidades.
  return (best * 2) / per;
}

// ---------------------------------------------------------------- SVG

const fmt = (n: number): string => (Number.isInteger(n) ? String(n) : String(+n.toFixed(2)));

export function svgPath(pts: Pt[]): string {
  const [first, ...rest] = pts;
  return `M${fmt(first[0])} ${fmt(first[1])}` + rest.map(([x, y]) => `L${fmt(x)} ${fmt(y)}`).join("") + "Z";
}

/** Remove vértices colineares: arquivo menor, mesmo desenho. */
export function tidy(pts: Pt[]): Pt[] {
  const out: Pt[] = [];
  for (let i = 0; i < pts.length; i++) {
    const a = pts[(i + pts.length - 1) % pts.length];
    const b = pts[i];
    const c = pts[(i + 1) % pts.length];
    const cross = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
    if (Math.abs(cross) > 1e-9) out.push(b);
  }
  return out;
}

export function svg(name: string, category: string, facets: Facet[]): string {
  const ordered = [...facets].sort(
    (a, b) => PAINT_ORDER.indexOf(a.tone) - PAINT_ORDER.indexOf(b.tone),
  );
  const body = ordered
    .map((f) => {
      const op = f.tone === 1 ? "" : ` opacity="${ALPHA[f.tone]}"`;
      const rule = f.holes?.length ? ` fill-rule="evenodd"` : "";
      const d = [f.pts, ...(f.holes ?? [])].map(svgPath).join("");
      return `  <path${op}${rule} d="${d}"/>\n`;
    })
    .join("");
  return (
    `<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16" fill="currentColor" aria-hidden="true">\n` +
    `  <!-- Ori · ${name} · ${category} · grade 16 · planos 1.00/0.78/0.56 -->\n` +
    body +
    `</svg>\n`
  );
}
