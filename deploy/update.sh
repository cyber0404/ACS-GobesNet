#!/usr/bin/env bash
# Update satu klik ACS Gobes Net (dijalankan root lewat sudoers terbatas).
# Ambil repo resmi, verifikasi SHA256 arsip dari quick-install, backup,
# pasang, cek health; rollback binary lama bila health gagal.
set -uo pipefail
REPO_URL="https://github.com/cyber0404/ACS-GobesNet.git"
PREFIX="/opt/gobesnet-acs"
SRC="$PREFIX/update-src"
LOG="$PREFIX/update.log"
exec >>"$LOG" 2>&1
echo "=== update $(date '+%F %T') ==="
[ "$(id -u)" -eq 0 ] || { echo "GAGAL: bukan root"; exit 1; }
mkdir -p "$PREFIX/backups"
stamp="$(date +%Y%m%d-%H%M%S)"
pre="$PREFIX/backups/preupdate-$stamp"; mkdir -p "$pre"
[ -f "$PREFIX/gobesnet-acs" ] && cp -a "$PREFIX/gobesnet-acs" "$pre/gobesnet-acs.bak"
[ -f "$PREFIX/data/gobesnet-acs.db" ] && cp -a "$PREFIX/data/gobesnet-acs.db" "$pre/gobesnet-acs.db.bak" || true
echo "backup: $pre"
if [ -d "$SRC/.git" ]; then
  git -C "$SRC" fetch --depth 1 origin main && git -C "$SRC" reset --hard origin/main || { echo "GAGAL git pull"; exit 1; }
else
  rm -rf "$SRC"; git clone --depth 1 "$REPO_URL" "$SRC" || { echo "GAGAL git clone"; exit 1; }
fi
want="$(grep -oE 'ARCHIVE_SHA256="[0-9a-f]{64}"' "$SRC/quick-install.sh" | head -1 | cut -d'"' -f2)"
got="$(sha256sum "$SRC/dist/gobesnet-acs-aarch64.tar.gz" | awk '{print $1}')"
echo "SHA256 arsip: $got (diharapkan $want)"
[ -n "$want" ] && [ "$want" = "$got" ] || { echo "GAGAL SHA256 tidak cocok, update dibatalkan"; exit 1; }
if bash "$SRC/quick-install.sh"; then
  for i in 1 2 3 4 5 6 7 8 9 10; do
    if curl -s -m 5 http://127.0.0.1:7557/api/health | grep -q '"ok":true'; then
      echo "UPDATE BERHASIL health ok $(date '+%F %T')"; exit 0
    fi; sleep 2
  done
fi
echo "health gagal, ROLLBACK binary lama"
[ -f "$pre/gobesnet-acs.bak" ] && install -m 0755 "$pre/gobesnet-acs.bak" "$PREFIX/gobesnet-acs"
chown -R gobesnet:gobesnet "$PREFIX" || true
systemctl restart gobesnet-acs || true
sleep 3
curl -s -m 5 http://127.0.0.1:7557/api/health || true; echo
echo "ROLLBACK selesai $(date '+%F %T')"; exit 1
