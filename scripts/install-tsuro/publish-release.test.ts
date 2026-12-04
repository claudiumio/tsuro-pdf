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

const dmg = "TsuruPDF-0.9.0-aarch64-apple-darwin.dmg";
const oldDmg = "TsuroPDF-0.9.0-aarch64-apple-darwin.dmg";
const exe = "TsuruPDF-0.9.0-x86_64-pc-windows-msvc-setup.exe";
const oldExe = "TsuroPDF-0.9.0-x86_64-pc-windows-msvc-setup.exe";
const signed = new TextEncoder().encode("instalador assinado");

type Fixture = {
  root: string;
  ws: string;
  artifacts: string;
  out: string;
  ghLog: string;
  notesCopy: string;
};

/** Workspace descartável com os artefatos do build e um `gh` stub: a tag não existe, o resto passa. */
function fixture(withNote = true): Fixture {
  const root = mkdtempSync(join(tmpdir(), "tsuro-publish-"));
  const ws = join(root, "ws");
  const artifacts = join(ws, "artifacts");
  const bin = join(root, "bin");
  mkdirSync(join(ws, "docs/releases"), { recursive: true });
  mkdirSync(join(ws, "scripts"), { recursive: true });
  mkdirSync(artifacts, { recursive: true });
  mkdirSync(bin, { recursive: true });
  if (withNote) {
    copyFileSync(join(repo, "docs/releases/v0.9.0.md"), join(ws, "docs/releases/v0.9.0.md"));
  }
  for (const name of ["bridge-rename-assets.sh", "publish-release.sh"]) {
    copyFileSync(join(repo, "scripts", name), join(ws, "scripts", name));
  }
  // O macOS entrega o par do DMG (o antigo carrega `TsuroPDF.app`); o Windows
  // só o nome novo — a ponte do `.exe` sai no publish.
  writeFileSync(join(artifacts, dmg), "dmg novo");
  writeFileSync(join(artifacts, oldDmg), "dmg antigo");
  writeFileSync(join(artifacts, exe), signed);

  const ghLog = join(root, "gh.log");
  const notesCopy = join(root, "notes.md");
  writeFileSync(
    join(bin, "gh"),
    [
      "#!/bin/bash",
      `echo "$*" >>"${ghLog.replaceAll("\\", "/")}"`,
      'case "$*" in *"/git/refs/tags/"*) exit 1 ;; esac',
      // Guarda a nota que o publish passou, para o teste ler sem traduzir o
      // caminho do `mktemp` do bash.
      'case "$*" in *"release create"*)',
      '  while [ $# -gt 0 ]; do',
      '    case "$1" in --notes-file) cp "$2" "$NOTES_COPY" ;; esac',
      "    shift",
      "  done ;;",
      "esac",
      "exit 0",
      "",
    ].join("\n"),
  );
  chmodSync(join(bin, "gh"), 0o755);
  return { root, ws, artifacts, out: join(root, "out"), ghLog, notesCopy };
}

function publish(f: Fixture, extra: Record<string, string> = {}) {
  return Bun.spawnSync(["bash", script, f.artifacts, f.out], {
    cwd: f.ws,
    env: {
      ...process.env,
      PATH: `${join(f.root, "bin")}${process.platform === "win32" ? ";" : ":"}${process.env.PATH}`,
      GH_TOKEN: "stub",
      TAG: "v0.9.0",
      SIGNED: "false",
      GITHUB_REPOSITORY: "claudiumio/tsuropdf",
      GITHUB_SHA: "0123456789abcdef",
      GITHUB_WORKSPACE: f.ws,
      NOTES_COPY: f.notesCopy,
      ...extra,
    },
  });
}

describe("publish da release", () => {
  test.skipIf(!hasBash)("publica quatro assets e quatro linhas no SHA256SUMS", () => {
    const f = fixture();
    try {
      const run = publish(f);
      expect(run.exitCode).toBe(0);

      const files = readdirSync(f.out).sort();
      expect(files).toEqual(["SHA256SUMS", oldDmg, oldExe, dmg, exe]);
      // A ponte do Windows é byte-idêntica; o par do macOS tem hash próprio.
      expect(sha256Hex(readFileSync(join(f.out, oldExe)))).toBe(sha256Hex(signed));
      const sums = readFileSync(join(f.out, "SHA256SUMS"), "utf8").trim().split("\n");
      expect(sums).toHaveLength(4);
      expect(sums.some((line) => line.includes(oldExe))).toBe(true);
      expect(readFileSync(f.ghLog, "utf8")).toContain("release create v0.9.0");
      // Instalador não assinado: a nota não pode dizer que o editor aparece.
      const notes = readFileSync(f.notesCopy, "utf8");
      expect(notes).toContain("SmartScreen");
      expect(notes).not.toContain("SignPath Foundation");
    } finally {
      rmSync(f.root, { recursive: true, force: true });
    }
  });

  test.skipIf(!hasBash)("nota do Windows assinado diz que o editor aparece identificado", () => {
    const f = fixture();
    try {
      const run = publish(f, { SIGNED: "true" });
      expect(run.exitCode).toBe(0);
      expect(readFileSync(f.notesCopy, "utf8")).toContain("SignPath Foundation");
    } finally {
      rmSync(f.root, { recursive: true, force: true });
    }
  });

  test.skipIf(!hasBash)("sem docs/releases/$TAG.md o publish falha antes de criar a release", () => {
    const f = fixture(false);
    try {
      const run = publish(f);
      expect(run.exitCode).not.toBe(0);
      expect(run.stderr.toString()).toContain(
        "::error::falta docs/releases/v0.9.0.md — a nota da release é escrita no repositório.",
      );
      // Os assets já estão montados, mas `gh release create` não chegou a rodar.
      expect(readdirSync(f.out).sort()).toEqual(["SHA256SUMS", oldDmg, oldExe, dmg, exe]);
      expect(readFileSync(f.ghLog, "utf8")).not.toContain("release create");
    } finally {
      rmSync(f.root, { recursive: true, force: true });
    }
  });
});