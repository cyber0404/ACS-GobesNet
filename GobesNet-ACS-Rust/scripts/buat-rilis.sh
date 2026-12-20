#!/bin/sh
# Buat GitHub Release + asset binary untuk tombol Update ACS.
# Pakai sesudah binary aarch64 selesai dibangun, contoh:
#   ./scripts/buat-rilis.sh 0.3.6 /path/rust-acs-0.3.6-aarch64
# Butuh GitHub CLI (gh) yang sudah login sebagai pemilik repo.
set -eu
VERSION="${1:?versi tanpa v, mis. 0.3.6}"
BIN="${2:?path binary aarch64}"
REPO="cyber0404/ACS-GobesNet"
ASSET="rust-acs-${VERSION}-aarch64"
TMP="$(mktemp -d)"
cp "$BIN" "$TMP/$ASSET"
chmod 755 "$TMP/$ASSET"
(cd "$TMP" && sha256sum "$ASSET" > "$ASSET.sha256")
gh release create "v${VERSION}" "$TMP/$ASSET" "$TMP/$ASSET.sha256" \
  --repo "$REPO" --title "GobesNet-ACS-Rust v${VERSION}" \
  --notes "Binary aarch64 musl + SHA256 untuk tombol Update ACS di panel."
echo "Rilis v${VERSION} terbit. Panel versi lama bisa klik Cek versi terbaru lalu Update Sekarang."
