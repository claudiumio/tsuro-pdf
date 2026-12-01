#!/usr/bin/env bun
// Ori — folha de contato: o artefato em que se olha o conjunto.
//
//   bun scripts/icons/sheet.ts                      gera HTML + PNG (os 3)
//   bun scripts/icons/sheet.ts --out="D:/x"         escolhe a saída
//   bun scripts/icons/sheet.ts --phosphor=~/p/core  inclui a régua Phosphor
//
// Sai `sheet-light.png`, `sheet-dark.png` e `sizes.png`, mais o HTML em que
// nasceram. O PNG é o print de um navegador headless na escala 1:1, então 16 px
// na folha é 16 px de verdade — e o ícone é tingido com a cor de tinta do tema,
// como o iced faz.
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join } from "node:path";
import { Facet, measure } from "./lib.ts";
import { ICONS } from "./gen.ts";

const ROOT = join(dirname(import.meta.dir), "..");
const ORI = join(ROOT, "crates", "tsuro", "assets", "icons", "ori");
const CATALOG = join(ORI, "catalog.tsv");

const arg = (name: string): string | undefined =>
  process.argv.find((a) => a.startsWith(`--${name}=`))?.split("=").slice(1).join("=");
const OUT = (arg("out") ?? join(ROOT, "target", "icons")).replace(/^~/, homedir());
const PHOSPHOR = arg("phosphor")?.replace(/^~/, homedir());

const INK = { light: "#1c1c1a", dark: "#ececea" };

/** Faixa obrigatória: raster real de 16 px ampliado, porque é nele que o glifo é julgado. */
const RASTER = 16;
const ZOOM = 8;
const BG = { light: "#f7f7f6", dark: "#1a1a19" };

const CATEGORY_LABEL: Record<string, string> = {
  "nav-directional": "Navegação direcional",
  "nav-command": "Navegação de comando",
  overflow: "Excesso",
  file: "Arquivo",
  page: "Páginas",
  view: "Visualização",
  annotate: "Anotação",
  edit: "Edição",
  search: "Busca",
  print: "Impressão",
  sign: "Assinatura",
  status: "Estado",
  shape: "Formas",
  action: "Ações",
};

/** Conceito Ori → arquivo Phosphor, para a linha de régua. */
const RULER: [string, string][] = [
  ["home", "house"],
  ["folder", "folder"],
  ["search", "magnifying-glass"],
  ["print", "printer"],
  ["highlighter", "highlighter"],
  ["chevron-left", "caret-left"],
];

const EDGE = [
  "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe",
  "C:/Program Files/Google/Chrome/Application/chrome.exe",
].find((p) => existsSync(p))!;

interface Entry {
  name: string;
  category: string;
  status: string;
}

function catalog(): Entry[] {
  return readFileSync(CATALOG, "utf8")
    .split("\n")
    .map((l) => l.trim())
    .filter((l) => l && !l.startsWith("#"))
    .map((l) => {
      const [name, category, status] = l.split(/\s+/);
      return { name, category, status };
    });
}

const tinted = (svgText: string, color: string): string =>
  `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svgText.replaceAll("currentColor", color))}`;

function screenshot(page: string, png: string, width: number, height: number): void {
  execFileSync(
    EDGE,
    [
      "--headless=new",
      "--disable-gpu",
      "--no-first-run",
      "--hide-scrollbars",
      "--force-device-scale-factor=1",
      `--window-size=${width},${height}`,
      // A faixa 8x pinta canvas depois do load: sem orçamento de tempo o print
      // sai com a faixa vazia, e a folha passaria a mentir sem avisar.
      "--virtual-time-budget=8000",
      `--screenshot=${png}`,
      `file:///${page.replace(/\\/g, "/")}`,
    ],
    { stdio: "ignore" },
  );
}

function html(title: string, theme: "light" | "dark", body: string, width: number, height: number): string {
  return `<!doctype html><html lang="pt-BR"><meta charset="utf-8"><title>${title}</title>
<style>
  :root{
    --bg:${BG[theme]};
    --el:${theme === "dark" ? "#242423" : "#ffffff"};
    --ink:${theme === "dark" ? "#ececea" : "#1c1c1a"};
    --mut:${theme === "dark" ? "#9a9890" : "#787670"};
    --faint:${theme === "dark" ? "#6c6a64" : "#a9a7a1"};
    --ln:${theme === "dark" ? "#333331" : "#e2e0da"};
  }
  html,body{margin:0;padding:0;background:var(--bg);color:var(--ink);
    font:13px/1.35 -apple-system,"Segoe UI",Inter,system-ui,sans-serif;}
  body{width:${width}px;height:${height}px;box-sizing:border-box;padding:24px 28px;overflow:hidden}
  h1{font-size:17px;margin:0 0 2px;font-weight:650;letter-spacing:-.01em}
  h2{font-size:11px;font-weight:650;text-transform:uppercase;letter-spacing:.06em;color:var(--mut);margin:20px 0 6px}
  .sub{color:var(--mut);font-size:12px}
  .catrow{display:flex;align-items:flex-start;gap:8px;border-bottom:1px solid var(--ln)}
  .cat-label{width:92px;flex:none;color:var(--faint);font-size:10px;letter-spacing:.05em;
    text-transform:uppercase;padding-top:14px}
  .cells{display:grid;grid-template-columns:repeat(7,1fr);flex:1}
  .cell{padding:8px 2px 9px;text-align:center}
  .cell img{display:block;margin:0 auto}
  .cell .n{font-size:9.5px;color:var(--mut);margin-top:5px;font-variant-numeric:tabular-nums}
  .cell .sz{display:flex;gap:8px;justify-content:center;align-items:center;height:24px;margin-top:4px;opacity:.92}
  .cell.pending{opacity:.22}
  .pix{display:flex;gap:10px;flex-wrap:wrap}
  .pix figure{margin:0;text-align:center}
  .pix img{image-rendering:pixelated;display:block;background:var(--el);border:1px solid var(--ln);border-radius:3px}
  .pix canvas{image-rendering:pixelated;display:block;background:var(--el);border:1px solid var(--ln);border-radius:3px}
  .pix figcaption{font-size:9px;color:var(--faint);margin-top:3px}
  .sizerow{display:flex;align-items:center;height:104px}
  .nm{width:104px;font-size:10.5px;color:var(--mut)}
  .slot{width:104px;display:flex;align-items:center;justify-content:center}
  table{border-collapse:collapse;font-size:11px;font-variant-numeric:tabular-nums}
  td,th{padding:1px 12px 1px 0;text-align:left;color:var(--mut)}
  th{color:var(--faint);font-weight:500}
  .panel{border-radius:12px;padding:14px 16px;margin-top:10px}
</style><body>${body}</body></html>`;
}

function main(): void {
  mkdirSync(OUT, { recursive: true });
  const entries = catalog();
  const drawn = entries.filter((e) => e.status === "drawn" && ICONS[e.name]);

  const stats = new Map<string, ReturnType<typeof measure>>();
  const rows: string[] = [];
  let minInk = Infinity;
  let maxInk = 0;
  for (const e of drawn) {
    const m = measure(ICONS[e.name]);
    stats.set(e.name, m);
    minInk = Math.min(minInk, m.ink);
    maxInk = Math.max(maxInk, m.ink);
    rows.push(
      `<tr><td>${e.name}</td><td>${m.ink.toFixed(1)}</td><td>${m.lit}</td>` +
        `<td>${(m.share[1] * 100).toFixed(0)}/${(m.share[2] * 100).toFixed(0)}/${(m.share[3] * 100).toFixed(0)}</td>` +
        `<td>${m.paintError.toFixed(3)}</td><td>${m.minFeature.toFixed(1)}</td></tr>`,
    );
  }
  console.log(`ink ${minInk.toFixed(1)}..${maxInk.toFixed(1)} · ${drawn.length} desenhados`);
  console.log(rows.map((r) => r.replace(/<\/?t[rd]>/g, " ").replace(/\s+/g, " ").trim()).join("\n"));

  const byCat = new Map<string, Entry[]>();
  for (const e of entries) {
    if (!byCat.has(e.category)) byCat.set(e.category, []);
    byCat.get(e.category)!.push(e);
  }

  const W = 1180;
  const gridRows = [...byCat.values()].reduce((s, l) => s + Math.max(1, Math.ceil(l.length / 7)), 0);

  for (const theme of ["light", "dark"] as const) {
    const tint = (name: string) => tinted(readFileSync(join(ORI, `${name}.svg`), "utf8"), INK[theme]);
    const grid = [...byCat.entries()]
      .map(([cat, list]) => {
        const cells = list
          .map((e) => {
            if (!ICONS[e.name]) return `<div class="cell pending"><div class="n">${e.name}</div></div>`;
            const uri = tint(e.name);
            return `<div class="cell"><img width="48" height="48" src="${uri}"><div class="n">${e.name}</div>
              <div class="sz"><img width="16" height="16" src="${uri}"><img width="24" height="24" src="${uri}"></div></div>`;
          })
          .join("");
        return `<div class="catrow"><div class="cat-label">${CATEGORY_LABEL[cat] ?? cat}</div><div class="cells">${cells}</div></div>`;
      })
      .join("");

    let rulerBlock = "";
    if (PHOSPHOR) {
      const ph = RULER.filter(([n]) => ICONS[n])
        .map(([, file]) => {
          const f = join(PHOSPHOR, "assets", "regular", `${file}.svg`);
          if (!existsSync(f)) return "";
          const uri = tinted(readFileSync(f, "utf8"), INK[theme]);
          return `<figure><img width="16" height="16" src="${uri}"><figcaption>${file} 16</figcaption></figure>
            <figure><img width="48" height="48" src="${uri}"><figcaption>${file} 48</figcaption></figure>`;
        })
        .join("");
      const ori = RULER.filter(([n]) => ICONS[n])
        .map(([name]) => {
          const uri = tint(name);
          return `<figure><img width="16" height="16" src="${uri}"><figcaption>${name} 16</figcaption></figure>
            <figure><img width="48" height="48" src="${uri}"><figcaption>${name} 48</figcaption></figure>`;
        })
        .join("");
      rulerBlock = `<h2>Régua — mesmo conceito, Phosphor regular (1ª fila) × Ori (2ª), a 16 e 48</h2>
        <div class="pix">${ph}</div><div class="pix" style="margin-top:8px">${ori}</div>`;
    }

    // Raster de verdade: desenha o SVG em 16x16 e amplia x8 com vizinho mais
    // proximo. Renderizar o vetor direto em 128 mentiria a favor do glifo — e a
    // leitura que decidiu cada desenho foi feita no raster de 16.
    const pixelStrip = drawn
      .map((e) => {
        const uri = tint(e.name);
        return `<figure><canvas class="rs" width="${RASTER * ZOOM}" height="${RASTER * ZOOM}" data-src="${uri}"></canvas>` +
          `<figcaption>${e.name}</figcaption></figure>`;
      })
      .join("");
    const rasterScript = `<script>
      const Z = ${ZOOM}, S = ${RASTER};
      for (const c of document.querySelectorAll("canvas.rs")) {
        const img = new Image();
        img.onload = () => {
          const off = document.createElement("canvas");
          off.width = S; off.height = S;
          off.getContext("2d").drawImage(img, 0, 0, S, S);
          const g = c.getContext("2d");
          g.imageSmoothingEnabled = false;
          g.drawImage(off, 0, 0, S * Z, S * Z);
        };
        img.onerror = () => {
          const g = c.getContext("2d");
          g.fillStyle = "#c0392b";
          g.fillRect(0, 0, S * Z, S * Z);
          document.body.dataset.rasterFailed = String(Number(document.body.dataset.rasterFailed ?? 0) + 1);
        };
        img.src = c.dataset.src;
      }
    </script>`;

    const body = `<h1>Ori · linguagem de ícones do Tsuro</h1>
      <div class="sub">${drawn.length} desenhados · ${entries.length - drawn.length} nomes reservados no catálogo ·
      grade mestra 16 · planos 1.00 / 0.78 / 0.56 · tema ${theme}</div>
      <h2>Conjunto — 48 px, com 16 e 24 ao pé</h2>${grid}
      ${rulerBlock}
      <h2>Raster 16 px — ampliado ${ZOOM}× (vizinho mais próximo, sem suavização)</h2><div class="pix">${pixelStrip}</div>${rasterScript}
      <h2>Medida — tinta em px² a 16 px; emenda = erro de composição</h2>
      <table><tr><th>ícone</th><th>tinta</th><th>lit</th><th>L/S/D</th><th>emenda</th><th>mín</th></tr>${rows.join("")}</table>`;

    const height =
      48 + 40 + gridRows * 100 + (PHOSPHOR ? 130 : 0) + Math.ceil(drawn.length / 8) * 150 + 30 + drawn.length * 18 + 40;
    const page = join(OUT, `sheet-${theme}.html`);
    writeFileSync(page, html("Ori", theme, body, W, height));
    screenshot(page, join(OUT, `sheet-${theme}.png`), W, height);
    console.log(`sheet-${theme}.png`);
  }

  // ---- sizes.png: a mesma família a 16/24/48/96, nos dois temas
  const sample = ["home", "folder", "search", "print", "highlighter", "chevron-left", "pages", "file-text"].filter(
    (n) => ICONS[n],
  );
  const sizes = [16, 24, 48, 96];
  const block = (theme: "light" | "dark") =>
    `<div class="panel" style="background:${BG[theme]}">
      <div style="color:${INK[theme]};font-size:10px;letter-spacing:.06em;text-transform:uppercase;margin-bottom:4px">tema ${theme}</div>
      <div style="display:flex;color:${INK[theme]};font-variant-numeric:tabular-nums">
        <div style="width:104px"></div>${sizes.map((s) => `<div style="width:104px;font-size:10px;opacity:.6">${s} px</div>`).join("")}
      </div>
      ${sample
        .map((name) => {
          const uri = tinted(readFileSync(join(ORI, `${name}.svg`), "utf8"), INK[theme]);
          return `<div class="sizerow" style="color:${INK[theme]}"><div class="nm">${name}</div>${sizes
            .map((s) => `<div class="slot"><img width="${s}" height="${s}" src="${uri}"></div>`)
            .join("")}</div>`;
        })
        .join("")}
    </div>`;
  const sizesBody = `<h1>Ori · a mesma família em quatro tamanhos</h1>
    <div class="sub">16 · 24 · 48 · 96 px, escala 1:1 — a coluna de 16 é a que decide</div>
    ${block("light")}${block("dark")}`;
  const sizesH = 48 + 30 + 2 * (24 + sample.length * 104) + 60;
  const sizesPage = join(OUT, "sizes.html");
  writeFileSync(sizesPage, html("Ori", "light", sizesBody, W, sizesH));
  screenshot(sizesPage, join(OUT, "sizes.png"), W, sizesH);
  console.log("sizes.png");
}

main();
