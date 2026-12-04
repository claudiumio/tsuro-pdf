import { describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const repo = join(dirname(fileURLToPath(import.meta.url)), "../..");
const nsi = readFileSync(join(repo, "scripts/windows/tsuro.nsi"), "utf8");

describe("instalador NSIS", () => {
  test("o update antigo termina com o app novo aberto", () => {
    // O helper do 0.8.x roda o instalador em /S e só relança o caminho
    // antigo; quem abre o 0.9.0 é esta seção, depois da limpeza.
    expect(nsi).toContain(`Exec '"$INSTDIR\\TsuruPDF.exe"'`);
    const legacy = nsi.indexOf(`Section "Limpeza do nome antigo"`);
    const open = nsi.indexOf(`Section "Abrir o TsuruPDF"`);
    expect(legacy).toBeGreaterThan(-1);
    expect(open).toBeGreaterThan(legacy);
  });

  test("a abertura do app não é pulada nem desviada em /S", () => {
    // O updater roda o instalador com /S: um IfSilent, um ${If} ou um Goto
    // antes do Exec deixaria o app fechado justamente no caminho do update.
    const start = nsi.indexOf(`Section "Abrir o TsuruPDF"`);
    expect(start).toBeGreaterThan(-1);
    const end = nsi.indexOf("SectionEnd", start);
    expect(end).toBeGreaterThan(start);
    const body = nsi.slice(start, end);
    const exec = body.indexOf("Exec ");
    expect(exec).toBeGreaterThan(-1);
    const before = body.slice(0, exec);
    for (const escape of ["IfSilent", "${If}", "Goto"]) {
      expect(before).not.toContain(escape);
    }
    // Nada no script inteiro condiciona a instalação a não ser silenciosa:
    // a única forma de instalar é a mesma em /S e na interface.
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
