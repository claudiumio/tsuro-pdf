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
  test("a abertura do app é única e adiada", () => {
    // O updater roda o instalador em /S e o helper do 0.8.6 relança o app
    // logo depois; a seção só pode abrir uma vez, depois de esperar, e só
    // se ninguém abriu antes.
    const body = section("Abrir o TsuroPDF");
    const lines = instructions(body);
    const execs = lines.filter((line) => line.startsWith("Exec "));
    expect(execs).toHaveLength(1);
    expect(lines[lines.length - 1]).toBe(execs[0]);
    expect(body).not.toMatch(/\b(?:IfSilent|Goto|StrCmp|IntCmp|IfErrors)\b/);
    expect(body).not.toMatch(/[+-]\d/);
    expect(nsi).not.toContain("IfSilent");

    const exec = execs[0]!;
    expect(exec).toContain("Start-Sleep -Seconds 5");
    expect(exec).toContain("Get-Process TsuroPDF");
    expect(exec).toContain("Start-Process -FilePath '$0'");
  });

  test("o caminho vai entre aspas simples, com apóstrofo dobrado", () => {
    // Espaço ou `'` no nome do usuário não podem quebrar o reopen silencioso.
    const body = section("Abrir o TsuroPDF");
    expect(body).toContain(`\${StrRep} $0 "$INSTDIR\\TsuroPDF.exe" "'" "''"`);
  });

  test("o desinstalador não reabre o app", () => {
    const uninstall = nsi.slice(nsi.indexOf(`Section "Uninstall"`));
    expect(uninstall).not.toContain("Exec ");
  });
});
