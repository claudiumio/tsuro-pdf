import { describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const repo = join(dirname(fileURLToPath(import.meta.url)), "../..");
const nsi = readFileSync(join(repo, "scripts/windows/tsuro.nsi"), "utf8");

/** Corpo da seção `name`, sem as linhas comentadas: um `;Exec` não é um Exec. */
function section(name: string): string {
  const start = nsi.indexOf(`Section "${name}"`);
  expect(start).toBeGreaterThan(-1);
  const end = nsi.indexOf("SectionEnd", start);
  expect(end).toBeGreaterThan(start);
  return nsi
    .slice(start, end)
    .split(/\r?\n/)
    .filter((line) => !line.trimStart().startsWith(";"))
    .join("\n");
}

/** Instruções da seção: sem o cabeçalho `Section` e sem linhas vazias. */
function instructions(body: string): string[] {
  return body
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter((line) => line && !line.startsWith("Section"));
}

describe("instalador NSIS", () => {
  test("o update antigo termina com o app novo aberto", () => {
    // O helper do 0.8.x roda o instalador em /S e só relança o caminho
    // antigo; quem abre o 0.9.0 é esta seção, depois da limpeza.
    expect(section("Abrir o TsuruPDF")).toContain(
      `Exec '"$INSTDIR\\TsuruPDF.exe"'`,
    );
    expect(nsi.indexOf(`Section "Limpeza do nome antigo"`)).toBeLessThan(
      nsi.indexOf(`Section "Abrir o TsuruPDF"`),
    );
  });

  test("a abertura do app é a única instrução da seção", () => {
    // Estrutural, não "contém Exec": nenhum IfSilent, condição, salto
    // relativo ou Exec comentado pode sobreviver entre a seção e a abertura.
    // O updater roda o instalador em /S, então qualquer desvio aqui deixa o
    // app fechado justamente no caminho do update.
    const body = section("Abrir o TsuruPDF");
    expect(instructions(body)).toEqual([`Exec '"$INSTDIR\\TsuruPDF.exe"'`]);
    expect(body).not.toMatch(/\b(?:IfSilent|Goto|StrCmp|IntCmp|IfErrors)\b/);
    expect(body).not.toMatch(/[+-]\d/);
    expect(nsi).not.toContain("IfSilent");
  });

  test("não sobra atalho nem entrada do nome antigo", () => {
    expect(nsi).toContain(`Delete "$SMPROGRAMS\\TsuroPDF.lnk"`);
    expect(nsi).toContain(
      `DeleteRegKey HKCU "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\TsuroPDF"`,
    );
    expect(nsi).toContain(`CreateShortCut "$SMPROGRAMS\\TsuruPDF.lnk"`);
    expect(nsi).toContain(
      `WriteRegStr HKCU "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\TsuruPDF"`,
    );
  });

  test("o desinstalador não reabre o app", () => {
    const uninstall = nsi.slice(nsi.indexOf(`Section "Uninstall"`));
    expect(uninstall).not.toContain("Exec ");
  });
});
