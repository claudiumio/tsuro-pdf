#!/bin/bash
# Ponte do rename TsuroPDF → TsuruPDF, uma release só.
#
# O updater de 0.8.x monta a URL do asset com o nome compilado
# (`TsuroPDF-<versão>-…`) e confere o SHA-256 procurando a linha com esse nome
# dentro do `SHA256SUMS`. A ponte é a cópia byte-idêntica com o nome antigo,
# mais a linha dela no checksum — que o publish monta depois, com `sha256sum *`.
#
# Só o Windows passa por aqui: o instalador é assinado depois do build, e
# copiar antes mandaria um `.exe` não assinado. O par do macOS (o DMG com
# `TsuroPDF.app` dentro) nasce em `scripts/bundle-macos.sh`, porque o nome do
# bundle é o que o updater de 0.8.x procura lá dentro.
#
# Uso: scripts/bridge-rename-assets.sh <pasta com os assets>
set -euo pipefail

dir="${1:?pasta com os assets}"
for new in "$dir"/TsuruPDF-*-setup.exe; do
  [ -e "$new" ] || continue
  old="${new/TsuruPDF-/TsuroPDF-}"
  cp "$new" "$old"
  echo "ponte: $(basename "$old")"
done