import { describe, expect, test } from "bun:test";
import { mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { sha256Hex } from "./plan.ts";

const script = join(dirname(fileURLToPath(import.meta.url)), "../bridge-rename-assets.sh");
const hasBash = Bun.spawnSync(["bash", "--version"]).exitCode === 0;

describe("ponte de assets do rename", () => {
  test.skipIf(!hasBash)("copia o instalador assinado com o nome antigo", () => {
    const dir = mkdtempSync(join(tmpdir(), "tsuro-bridge-"));
    try {
      const bytes = new TextEncoder().encode("instalador assinado");
      const dmg = "TsuruPDF-0.9.0-aarch64-apple-darwin.dmg";
      writeFileSync(join(dir, dmg), bytes);
      writeFileSync(join(dir, "TsuruPDF-0.9.0-x86_64-pc-windows-msvc-setup.exe"), bytes);

      // Bash do git não entende `C:\...`: passa o caminho com barras normais.
      const run = Bun.spawnSync(["bash", script, dir.replaceAll("\\", "/")]);
      expect(run.exitCode).toBe(0);

      const old = "TsuroPDF-0.9.0-x86_64-pc-windows-msvc-setup.exe";
      expect(sha256Hex(readFileSync(join(dir, old)))).toBe(sha256Hex(bytes));
      expect(run.stdout.toString()).toContain(old);
      // O DMG não é tocado: o par dele já vem do bundle, com `TsuroPDF.app` dentro.
      expect(readdirSync(dir)).toContain(dmg);
      expect(readdirSync(dir)).not.toContain("TsuroPDF-0.9.0-aarch64-apple-darwin.dmg");
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });
});