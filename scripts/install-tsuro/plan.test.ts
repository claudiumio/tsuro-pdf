import { describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import {
  checksumMatches,
  compareSemver,
  hostFrom,
  isNewer,
  isTranslocated,
  listsSubkey,
  parseDigest,
  parseSha256File,
  planFromRelease,
  selectAsset,
  sha256Hex,
  versionFromInfoPlist,
  versionFromRegQuery,
  WIN_UNINSTALL_KEY,
  type GhRelease,
} from "./plan.ts";

const fixtures = join(dirname(fileURLToPath(import.meta.url)), "../fixtures/releases");

function load(name: string): GhRelease | null {
  const raw = JSON.parse(readFileSync(join(fixtures, name), "utf8")) as GhRelease & {
    message?: string;
  };
  if (!raw.tag_name || raw.message === "Not Found") return null;
  return raw;
}

const mac = hostFrom("darwin", "arm64");
const win = hostFrom("win32", "x64");

describe("host triple", () => {
  test("Mac arm64 e Windows x64", () => {
    expect(mac).toEqual({ ok: true, triple: "aarch64-apple-darwin", os: "macos" });
    expect(win).toEqual({ ok: true, triple: "x86_64-pc-windows-msvc", os: "windows" });
  });

  test("Mac Intel e Linux recusam", () => {
    const intel = planFromRelease(load("latest-macos.json"), hostFrom("darwin", "x64"));
    expect("error" in intel && intel.error.code).toBe("unsupported-host");
    const linux = planFromRelease(load("latest-macos.json"), hostFrom("linux", "x64"));
    expect("error" in linux && linux.error.code).toBe("unsupported-host");
  });
});

describe("release JSON → plano", () => {
  test("escolhe o DMG arm64 e os passos do hdiutil", () => {
    const result = planFromRelease(load("latest-macos.json"), mac);
    expect("plan" in result).toBe(true);
    if (!("plan" in result)) return;
    expect(result.plan.assetName).toBe("TsuruPDF-0.2.0-aarch64-apple-darwin.dmg");
    expect(result.plan.url).toContain("v0.2.0/TsuruPDF-0.2.0-aarch64-apple-darwin.dmg");
    expect(result.plan.digest).toBe("a".repeat(64));
    expect(result.plan.steps).toEqual([
      "hdiutil attach -nobrowse -readonly <dmg>",
      "ditto <TsuruPDF.app> /Applications/TsuruPDF.app",
      "hdiutil detach <mount>",
    ]);
  });

  test("Windows x64 escolhe o NSIS e o /S", () => {
    const result = planFromRelease(load("latest-macos.json"), win);
    expect("plan" in result).toBe(true);
    if (!("plan" in result)) return;
    expect(result.plan.assetName).toBe("TsuruPDF-0.2.0-x86_64-pc-windows-msvc-setup.exe");
    expect(result.plan.steps).toEqual(["<setup.exe> /S"]);
  });

  test("release vazia imprime o caminho de clone", () => {
    const result = planFromRelease(load("latest-empty.json"), mac);
    expect("error" in result && result.error.code).toBe("no-release");
    if (!("error" in result)) return;
    expect(result.error.message).toContain("git clone");
    expect(result.error.message).toContain("cargo build --release -p tsuro");
    expect(result.error.message).toContain("./scripts/bundle-macos.sh");
    expect(result.error.message).toContain("issues/5");
  });

  test("Windows sem exe diz que o NSIS não saiu", () => {
    const result = planFromRelease(load("latest-windows-missing.json"), win);
    expect("error" in result && result.error.code).toBe("windows-unpublished");
  });

  test("--version pin usa a tag e o sidecar .sha256", () => {
    const result = planFromRelease(load("tag-v0.1.0.json"), mac);
    expect("plan" in result).toBe(true);
    if (!("plan" in result)) return;
    expect(result.plan.tag).toBe("v0.1.0");
    expect(result.plan.digest).toBeUndefined();
    expect(result.plan.checksumUrl).toContain(".dmg.sha256");
  });

  test("selectAsset ignora nome sem o triple", () => {
    const release = load("latest-macos.json")!;
    expect(selectAsset(release, "aarch64-apple-darwin")?.name).toContain("aarch64-apple-darwin");
  });

  test("instalador escolhe o nome novo mesmo com o antigo na frente", () => {
    const release = load("tag-v0.9.0-rename-bridge.json")!;
    // O upload segue a ordem do glob (`TsuroPDF-` antes de `TsuruPDF-`): o
    // instalador é a versão nova e não pode pegar o DMG de nome antigo.
    const oldFirst = { ...release, assets: [...release.assets].reverse() };
    expect(selectAsset(oldFirst, "aarch64-apple-darwin")?.name).toBe(
      "TsuruPDF-0.9.0-aarch64-apple-darwin.dmg",
    );
    expect(selectAsset(oldFirst, "x86_64-pc-windows-msvc")?.name).toBe(
      "TsuruPDF-0.9.0-x86_64-pc-windows-msvc-setup.exe",
    );
  });

  test("instalação 0.8.x encontra o asset com o nome antigo na 0.9.0", () => {
    const release = load("tag-v0.9.0-rename-bridge.json")!;
    // O nome do asset é o que está compilado no updater de cada versão: o 0.8.x
    // pede o nome antigo, e o SHA256SUMS (aqui, o `digest` de cada asset) tem de
    // trazer a linha com esse nome, senão a ponte morre no checksum.
    for (const [triple, old, sum] of [
      ["aarch64-apple-darwin", "TsuroPDF-0.9.0-aarch64-apple-darwin.dmg", "a".repeat(64)],
      [
        "x86_64-pc-windows-msvc",
        "TsuroPDF-0.9.0-x86_64-pc-windows-msvc-setup.exe",
        "b".repeat(64),
      ],
    ] as const) {
      const asset = release.assets.find((candidate) => candidate.name === old);
      expect(asset?.browser_download_url).toBe(
        `https://github.com/claudiumio/tsuro-pdf/releases/download/v0.9.0/${old}`,
      );
      expect(parseSha256File(`${sum}  ${old}\n`, old)).toBe(sum);
      expect(new URL(asset!.browser_download_url).pathname.split("/").pop()).toBe(old);
      // O triple continua no nome: é assim que o updater escolhe o asset.
      expect(old).toContain(triple);
    }

    // O instalador provisório é a versão nova: segue baixando o nome novo.
    for (const host of [mac, win]) {
      const result = planFromRelease(release, host);
      if (!("plan" in result)) throw new Error("a 0.9.0 ficou sem plano de instalação");
      expect(result.plan.assetName).toBe(
        host.os === "macos"
          ? "TsuruPDF-0.9.0-aarch64-apple-darwin.dmg"
          : "TsuruPDF-0.9.0-x86_64-pc-windows-msvc-setup.exe",
      );
    }
  });
});

describe("semver e checksum", () => {
  test("compara tags com ou sem v", () => {
    expect(compareSemver("v0.2.0", "0.1.0")).toBeGreaterThan(0);
    expect(compareSemver("0.1.0", "v0.1.0")).toBe(0);
    expect(isNewer("v0.2.0", "0.1.0")).toBe(true);
    expect(isNewer("v0.1.0", "0.2.0")).toBe(false);
    expect(isNewer("v0.2.0", null)).toBe(true);
  });

  test("digest GitHub e ficheiro SHA256", () => {
    expect(parseDigest("sha256:" + "ab".repeat(32))).toBe("ab".repeat(32));
    const name = "TsuruPDF-aarch64-apple-darwin.dmg";
    expect(parseSha256File(`${"cd".repeat(32)}  ${name}\n`, name)).toBe("cd".repeat(32));
    expect(parseSha256File(`SHA256 (${name}) = ${"ef".repeat(32)}\n`, name)).toBe("ef".repeat(32));
  });

  test("checksum bate e falha", () => {
    const bytes = new TextEncoder().encode("tsuro");
    const hex = sha256Hex(bytes);
    expect(checksumMatches(bytes, hex)).toBe(true);
    expect(checksumMatches(bytes, "0".repeat(64))).toBe(false);
  });
});

describe("registro do Windows", () => {
  const regOut = [
    "",
    String.raw`HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Uninstall\TsuruPDF`,
    "    DisplayName    REG_SZ    TsuruPDF",
    "    DisplayVersion    REG_SZ    0.6.0",
    "    Publisher    REG_SZ    TsuruPDF",
    "",
  ].join("\r\n");

  test("lê DisplayVersion da saída do reg query", () => {
    expect(versionFromRegQuery(regOut)).toBe("0.6.0");
  });

  test("aceita REG_EXPAND_SZ e não confunde DisplayName", () => {
    expect(versionFromRegQuery("    DisplayName    REG_SZ    TsuruPDF\r\n")).toBeNull();
    expect(versionFromRegQuery("    DisplayVersion    REG_EXPAND_SZ    1.2.3\r\n")).toBe("1.2.3");
  });

  test("chave ausente vira ausente, não versão chutada", () => {
    expect(versionFromRegQuery("\r\n\r\n")).toBeNull();
    expect(isNewer("v0.8.0", null)).toBe(true);
  });

  test("listagem do pai decide se a chave existe", () => {
    const listing = [
      "",
      String.raw`HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Uninstall\{53F49750-6209-4FBF-9CA8-7A333C87D1ED}_is1`,
      WIN_UNINSTALL_KEY,
      "",
    ].join("\r\n");
    expect(listsSubkey(listing, WIN_UNINSTALL_KEY)).toBe(true);
    expect(listsSubkey(listing, `${WIN_UNINSTALL_KEY}Nope`)).toBe(false);
    expect(listsSubkey(listing, WIN_UNINSTALL_KEY.toUpperCase())).toBe(true);
  });
});

describe("Info.plist e translocação", () => {
  test("lê CFBundleShortVersionString", () => {
    const xml = `<?xml version="1.0"?>
    <dict><key>CFBundleShortVersionString</key><string>0.2.0</string></dict>`;
    expect(versionFromInfoPlist(xml)).toBe("0.2.0");
  });

  test("recusa caminho translocado", () => {
    expect(isTranslocated("/private/var/folders/xx/AppTranslocation/ABC/d/TsuruPDF.app")).toBe(true);
    expect(isTranslocated("/Volumes/TsuruPDF/TsuruPDF.app")).toBe(false);
  });
});
