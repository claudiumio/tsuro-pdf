#!/bin/bash
# Publica a release: monta os assets, faz a ponte do rename, escreve a nota e
# cria a release no GitHub.
#
# Saiu do `release.yml` para poder ser executado por teste: o publish real e o
# teste (`scripts/install-tsuro/publish-release.test.ts`) rodam este mesmo
# script, então um teste que quebra o publish de verdade quebra aqui.
#
# Ambiente: GH_TOKEN, TAG, GITHUB_REPOSITORY, GITHUB_SHA, GITHUB_WORKSPACE,
# SIGNED (opcional, "true" quando o instalador saiu assinado).
# Uso: bash scripts/publish-release.sh [<pasta dos artefatos> [<pasta de saída>]]
set -euo pipefail

: "${TAG:?TAG}"
: "${GITHUB_REPOSITORY:?GITHUB_REPOSITORY}"
: "${GITHUB_SHA:?GITHUB_SHA}"
WORKSPACE="${GITHUB_WORKSPACE:-$(pwd)}"
SIGNED="${SIGNED:-false}"
ARTIFACTS="${1:-$WORKSPACE/artifacts}"
OUT="${2:-$(mktemp -d)}"
mkdir -p "$OUT"

# A tag nasce no commit que acabou de ser compilado e testado.
if ! gh api "repos/$GITHUB_REPOSITORY/git/refs/tags/$TAG" >/dev/null 2>&1; then
  gh api "repos/$GITHUB_REPOSITORY/git/refs" -f "ref=refs/tags/$TAG" -f "sha=$GITHUB_SHA"
fi

find "$ARTIFACTS" -type f \( -name '*.dmg' -o -name '*.exe' \) -exec cp {} "$OUT/" \;
test "$(find "$OUT" -type f | wc -l)" -ge 2

# Ponte do rename (uma release só): o updater de 0.8.x pede o asset com o nome
# compilado e acha o checksum por nome de arquivo, então a cópia com o nome
# antigo só atravessa o rename se as duas linhas existirem no SHA256SUMS. Roda
# depois da assinatura (o `.exe` sai assinado) e antes do `sha256sum`. NÃO
# remover achando que é lixo: a ponte cobre só o 0.8.x → 0.9.0 e pode sair em
# 0.9.1, quando ninguém mais pede o nome antigo. O par do macOS já vem do
# bundle (DMG com `TsuroPDF.app` dentro).
bash "$WORKSPACE/scripts/bridge-rename-assets.sh" "$OUT"
( cd "$OUT" && sha256sum * > SHA256SUMS )

NOTES="$(mktemp)"
# A nota é escrita no repositório (docs/releases/$TAG.md): o corpo muda por
# versão e não dá para remendar num heredoc dentro do workflow.
NOTES_FILE="$WORKSPACE/docs/releases/$TAG.md"
if [ ! -f "$NOTES_FILE" ]; then
  echo "::error::falta docs/releases/$TAG.md — a nota da release é escrita no repositório." >&2
  exit 1
fi
cat "$NOTES_FILE" >"$NOTES"
# A nota do Windows segue o que o build fez: assinado muda o que o usuário vê
# no primeiro "Executar".
WIN_NOTE="Se o SmartScreen aparecer: Mais informações → Executar assim mesmo."
if [ "$SIGNED" = "true" ]; then
  WIN_NOTE="Assinado com certificado da SignPath Foundation — o editor aparece identificado."
fi
# Roda-pé: PRs mergeadas com @autores, comparação com a release anterior e o
# bloco de instalação. Falhar aqui não bloqueia a release.
PREV="$(gh release list --json tagName --jq "[.[].tagName | select(. != env.TAG)] | .[0] // empty")"
{
  echo ""
  ARGS=(-f "tag_name=$TAG")
  if [ -n "$PREV" ]; then ARGS+=(-f "previous_tag_name=$PREV"); fi
  gh api "repos/${GITHUB_REPOSITORY}/releases/generate-notes" "${ARGS[@]}" --jq .body \
    | grep -v '^\*\*Full Changelog\*\*' \
    || echo "_Lista de PRs indisponível._"
  if [ -n "$PREV" ]; then
    echo ""
    echo "**Full Changelog**: https://github.com/${GITHUB_REPOSITORY}/compare/$PREV...$TAG"
  fi
} >>"$NOTES"
cat >>"$NOTES" <<EOF

Instalação:

- Mac Apple Silicon: \`TsuruPDF-*-aarch64-apple-darwin.dmg\` — arraste para Applications.
  Na primeira abertura: clique com o botão direito em TsuruPDF → Abrir (assinatura ad-hoc, sem Apple Developer Program).
- Windows x64: \`TsuruPDF-*-x86_64-pc-windows-msvc-setup.exe\` — instala em %LOCALAPPDATA%\\Programs\\TsuruPDF, sem admin.
  ${WIN_NOTE}

SHA-256 em \`SHA256SUMS\`. Instalador terminal: \`bun run install:tsuro -- --install\`.
Code signing policy: https://github.com/${GITHUB_REPOSITORY}/blob/$TAG/docs/code-signing.md
EOF
gh release create "$TAG" --title "TsuruPDF ${TAG}" --notes-file "$NOTES" "$OUT"/*