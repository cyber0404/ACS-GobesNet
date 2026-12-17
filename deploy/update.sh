#!/usr/bin/env bash
# Update satu klik ACS Gobes Net. Dijalankan sebagai root oleh unit
# systemd gobesnet-acs-update.service, yang dipicu unit .path saat panel
# menulis file pemicu data/update-request. TIDAK lewat sudo dari service
# panel: unit panel memakai NoNewPrivileges=true sehingga sudo setuid
# selalu gagal (akar bug update diam-diam 2026-12-17 03.30/03.32).
# Ambil repo resmi, verifikasi SHA256 arsip dari quick-install, backup,
# pasang, cek health; rollback binary lama bila health gagal.
# Status selalu ditulis ke update-status.txt agar panel bisa menampilkannya.
set -uo pipefail
REPO_URL="${ACS_UPDATE_REPO_URL:-https://github.com/cyber0404/ACS-GobesNet.git}"
PREFIX="${ACS_UPDATE_PREFIX:-/opt/gobesnet-acs}"
SRC="${ACS_UPDATE_SRC:-$PREFIX/update-src}"
LOG="$PREFIX/update.log"
STATUS="$PREFIX/update-status.txt"
TRIGGER="$PREFIX/data/update-request"
HEALTH_URL="${ACS_UPDATE_HEALTH_URL:-http://127.0.0.1:7557/api/health}"
SYSTEMCTL="${ACS_UPDATE_SYSTEMCTL:-systemctl}"
mkdir -p "$PREFIX/data" "$PREFIX/backups"
# Pemicu dihapus di awal: unit .path tidak memicu ulang, dan panel bisa
# meminta update lagi sesudah yang ini selesai.
rm -f "$TRIGGER"
touch "$LOG"; chmod 644 "$LOG" 2>/dev/null || true
exec >>"$LOG" 2>&1

set_status() { # state message
  local tmp="$STATUS.tmp"
  printf 'state=%s\nmessage=%s\nupdated=%s\n' "$1" "$2" "$(date '+%F %T')" > "$tmp" \
    && chmod 644 "$tmp" && mv "$tmp" "$STATUS"
  echo "[update] $1: $2"
}
fail() { set_status gagal "$1"; echo "GAGAL: $1"; exit 1; }

echo "=== update $(date '+%F %T') ==="
set_status berjalan "memulai update dari GitHub"
if [ "${ACS_UPDATE_SKIP_ROOT_CHECK:-0}" != "1" ] && [ "$(id -u)" -ne 0 ]; then
  fail "bukan root (unit update harus jalan sebagai root)"
fi
stamp="$(date +%Y%m%d-%H%M%S)"
pre="$PREFIX/backups/preupdate-$stamp"; mkdir -p "$pre"
[ -f "$PREFIX/gobesnet-acs" ] && cp -a "$PREFIX/gobesnet-acs" "$pre/gobesnet-acs.bak"
[ -f "$PREFIX/data/gobesnet-acs.db" ] && cp -a "$PREFIX/data/gobesnet-acs.db" "$pre/gobesnet-acs.db.bak" || true
echo "backup: $pre"

set_status berjalan "mengunduh repo dari GitHub"
if [ -d "$SRC/.git" ]; then
  git -C "$SRC" fetch --depth 1 origin main && git -C "$SRC" reset --hard origin/main \
    || fail "git fetch/reset gagal (internet/GitHub?)"
else
  rm -rf "$SRC"
  git clone --depth 1 "$REPO_URL" "$SRC" || fail "git clone gagal (internet/GitHub?)"
fi

set_status berjalan "memverifikasi SHA256 arsip"
want="$(grep -oE 'ARCHIVE_SHA256="[0-9a-f]{64}"' "$SRC/quick-install.sh" | head -1 | cut -d'"' -f2)"
[ -f "$SRC/dist/gobesnet-acs-aarch64.tar.gz" ] || fail "arsip dist tidak ada di repo"
got="$(sha256sum "$SRC/dist/gobesnet-acs-aarch64.tar.gz" | awk '{print $1}')"
echo "SHA256 arsip: $got (diharapkan $want)"
[ -n "$want" ] && [ "$want" = "$got" ] || fail "SHA256 arsip tidak cocok, update dibatalkan"

set_status berjalan "memasang arsip $got"
if bash "$SRC/quick-install.sh"; then
  for i in 1 2 3 4 5 6 7 8 9 10; do
    if curl -s -m 5 "$HEALTH_URL" | grep -q '"ok":true'; then
      set_status berhasil "health ok, arsip $got terpasang"
      exit 0
    fi
    sleep 2
  done
  echo "quick-install selesai tetapi health tidak ok"
else
  echo "quick-install gagal (kode $?)"
fi

set_status rollback "health gagal, memulihkan binary lama"
[ -f "$pre/gobesnet-acs.bak" ] && install -m 0755 "$pre/gobesnet-acs.bak" "$PREFIX/gobesnet-acs"
chown -R gobesnet:gobesnet "$PREFIX/data" "$PREFIX/backups" 2>/dev/null || true
"$SYSTEMCTL" restart gobesnet-acs || true
sleep 3
curl -s -m 5 "$HEALTH_URL" || true; echo
set_status rollback "versi lama dipulihkan dari $pre; lihat update.log"
exit 1
