import { describe, expect, test } from "bun:test";
import {
  chmodSync,
  copyFileSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { sha256Hex } from "./plan.ts";

const repo = join(dirname(fileURLToPath(import.meta.url)), "../..");
const script = join(repo, "scripts/publish-release.sh");
const hasBash = Bun.spawnSync(["bash", "--version"]).exitCode === 0;

describe("publish da release", () => {
  test.skipIf(!hasBash)("publica quatro assets e quatro linhas no SHA256SUMS", () => {
    const root = mkdtempSync(join(tmpdir(), "tsuro-publish-"));
    try {
      const ws = join(root, "ws");
      const artifacts = join(ws, "artifacts");
      const out = join(root, "out");
      const bin = join(root, "bin");
      mkdirSync(join(ws, "docs/releases"), { recursive: true });
      mkdirSync(join(ws, "scripts"), { recursive: true });
      mkdirSync(artifacts, { recursive: true });
      mkdirSync(bin, { recursive: true });
      copyFileSync(join(repo, "docs/releases/v0.9.0.md"), join(ws, "docs/releases/v0.9.0.md"));
      for (const name of ["bridge-rename-assets.sh", "publish-release.sh"]) {
        copyFileSync(join(repo, "scripts", name), join(ws, "scripts", name));
      }
      // Os artefatos que o build entrega: o macOS leva o par do DMG (o antigo
      // carrega `TsuroPDF.app`), o Windows só o nome novo — a ponte do `.exe`
      // sai no publish.
      const dmg = "TsuruPDF-0.9.0-aarch64-apple-darwin.dmg";
      const oldDmg = "TsuroPDF-0.9.0-aarch64-apple-darwin.dmg";
      const exe = "TsuruPDF-0.9.0-x86_64-pc-windows-msvc-setup.exe";
      const signed = new TextEncoder().encode("instalador assinado");
      writeFileSync(join(artifacts, dmg), "dmg novo");
      writeFileSync(join(artifacts, oldDmg), "dmg antigo");
      writeFileSync(join(artifacts, exe), signed);

      // `gh` stub: a tag ainda não existe, o resto passa. O log guarda a chamada.
      const ghLog = join(root, "gh.log");
      writeFileSync(
        join(bin, "gh"),
        [
          "#!/bin/bash",
          `echo "$*" >>"${ghLog.replaceAll("\\", "/")}"`,
          'case "$*" in *"/git/refs/tags/"*) exit 1 ;; esac',
          "exit 0",
          "",
        ].join("\n"),
      );
      chmodSync(join(bin, "gh"), 0o755);

      const run = Bun.spawnSync(["bash", script, artifacts, out], {
        cwd: ws,
        env: {
          ...process.env,
          PATH: `${bin}${process.platform === "win32" ? ";" : ":"}${process.env.PATH}`,
          GH_TOKEN: "stub",
          TAG: "v0.9.0",
          SIGNED: "false",
          GITHUB_REPOSITORY: "claudiumio/tsuropdf",
          GITHUB_SHA: "0123456789abcdef",
          GITHUB_WORKSPACE: ws,
        },
      });
      expect(run.exitCode).toBe(0);

      const files = readdirSync(out).sort();
      expect(files).toEqual([
        "SHA256SUMS",
        "TsuroPDF-0.9.0-aarch64-apple-darwin.dmg",
        "TsuroPDF-0.9.0-x86_64-pc-windows-msvc-setup.exe",
        dmg,
        exe,
      ]);
      // A ponte do Windows é byte-idêntica; o par do macOS tem hash próprio.
      expect(sha256Hex(readFileSync(join(out, "TsuroPDF-0.9.0-x86_64-pc-windows-msvc-setup.exe")))).toBe(
        sha256Hex(signed),
      );
      const sums = readFileSync(join(out, "SHA256SUMS"), "utf8").trim().split("\n");
      expect(sums).toHaveLength(4);
      expect(sums.some((line) => line.includes("TsuroPDF-0.9.0-x86_64-pc-windows-msvc-setup.exe"))).toBe(
        true,
      );
      // O publish chamou `gh release create` com os quatro assets.
      expect(readFileSync(ghLog, "utf8")).toContain("release create v0.9.0");
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });
});