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
# Sensor sisa kredensial log lama (ACS_ADMIN_PASSWORD=... pernah tercatat
# dari argumen installer) sebelum log tampil lagi di panel.
sed -i -E 's/(ACS_ADMIN_PASSWORD|ACS_API_TOKEN|ACS_NEW_PASSWORD|ACS_OLT_COMMUNITY)=[^[:space:]]*/\1=***/g' "$LOG" 2>/dev/null || true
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

# install.sh lama chown -R $PREFIX ke user service, termasuk update-src,
# sehingga git sebagai root menolak "dubious ownership". Sembuhkan sendiri:
# kembalikan kepemilikan update-src ke pengguna updater (root) dan daftarkan
# safe.directory; per-perintah -c safe.directory juga dipakai agar tidak
# tergantung HOME/config global.
fix_src_ownership() {
  [ -e "$SRC" ] && chown -R "$(id -u):$(id -g)" "$SRC" 2>/dev/null || true
  if ! git config --global --get-all safe.directory 2>/dev/null | grep -qxF "$SRC"; then
    git config --global --add safe.directory "$SRC" 2>/dev/null || true
  fi
}
git_src() { git -c safe.directory="$SRC" -C "$SRC" "$@"; }
# Pesan gagal akurat dari keluaran git asli, bukan tebakan "internet".
git_fail() { # aksi file-keluaran
  local aksi="$1" out="$2" last
  last="$(grep -v '^\s*$' "$out" 2>/dev/null | tail -1)"
  if grep -qi 'dubious ownership' "$out"; then
    fail "git $aksi gagal: dubious ownership di $SRC (kepemilikan folder bukan root) dan perbaikan otomatis tidak berhasil: $last"
  elif grep -qiE 'could not resolve host|name or service not known|temporary failure in name resolution' "$out"; then
    fail "git $aksi gagal: DNS tidak bisa menyelesaikan host GitHub (cek internet/DNS STB): $last"
  elif grep -qiE 'connection (refused|timed out|reset)|network is unreachable|failed to connect|timed out' "$out"; then
    fail "git $aksi gagal: koneksi ke GitHub terputus/timeout (cek internet STB): $last"
  elif grep -qiE 'authentication failed|403|404|repository .* not found|does not exist|permission denied' "$out"; then
    fail "git $aksi gagal: repo tidak ditemukan/ditolak GitHub (cek URL repo): $last"
  else
    fail "git $aksi gagal: ${last:-tanpa keluaran git} (rincian di update.log)"
  fi
}
run_git_logged() { # file-keluaran perintah...
  local out="$1"; shift
  "$@" >"$out" 2>&1; local code=$?
  cat "$out"
  return $code
}

set_status berjalan "mengunduh repo dari GitHub"
git_out="$(mktemp)"
if [ -d "$SRC/.git" ]; then
  fix_src_ownership
  if ! run_git_logged "$git_out" git_src fetch --depth 1 origin main; then
    if grep -qi 'dubious ownership' "$git_out"; then
      echo "dubious ownership terdeteksi, memperbaiki kepemilikan $SRC lalu coba lagi"
      fix_src_ownership
      run_git_logged "$git_out" git_src fetch --depth 1 origin main \
        || git_fail fetch "$git_out"
    else
      git_fail fetch "$git_out"
    fi
  fi
  run_git_logged "$git_out" git_src reset --hard origin/main \
    || git_fail reset "$git_out"
else
  rm -rf "$SRC"
  run_git_logged "$git_out" git clone --depth 1 "$REPO_URL" "$SRC" \
    || git_fail clone "$git_out"
  fix_src_ownership
fi
rm -f "$git_out"

set_status berjalan "memverifikasi SHA256 arsip"
want="$(grep -oE 'ARCHIVE_SHA256="[0-9a-f]{64}"' "$SRC/quick-install.sh" | head -1 | cut -d'"' -f2)"
[ -f "$SRC/dist/gobesnet-acs-aarch64.tar.gz" ] || fail "arsip dist tidak ada di repo"
got="$(sha256sum "$SRC/dist/gobesnet-acs-aarch64.tar.gz" | awk '{print $1}')"
echo "SHA256 arsip: $got (diharapkan $want)"
[ -n "$want" ] && [ "$want" = "$got" ] || fail "SHA256 arsip tidak cocok, update dibatalkan"

set_status berjalan "memasang arsip $got"
if bash "$SRC/quick-install.sh"; then
  # ~7 menit: STB terbebani bisa lama startup, jangan rollback palsu.
  for i in $(seq 1 "${ACS_UPDATE_HEALTH_TRIES:-60}"); do
    if curl -s -m 5 "$HEALTH_URL" | grep -q '"ok":true'; then
      set_status berhasil "health ok, arsip $got terpasang"
      exit 0
    fi
    sleep "${ACS_UPDATE_HEALTH_SLEEP:-2}"
  done
  echo "quick-install selesai tetapi health tidak ok"
else
  echo "quick-install gagal (kode $?)"
fi

set_status rollback "health gagal, memulihkan binary lama"
# Stop dulu: menimpa binary yang sedang jalan bisa gagal (ETXTBSY)
# diam-diam dan service tertinggal versi rusak/offline.
"$SYSTEMCTL" stop gobesnet-acs || true
[ -f "$pre/gobesnet-acs.bak" ] && install -m 0755 "$pre/gobesnet-acs.bak" "$PREFIX/gobesnet-acs"
chown -R gobesnet:gobesnet "$PREFIX/data" "$PREFIX/backups" 2>/dev/null || true
"$SYSTEMCTL" restart gobesnet-acs || true
# Tunggu health versi lama benar-benar menjawab sebelum mengaku
# rollback berhasil; status jujur bila tetap tidak menjawab.
for i in $(seq 1 "${ACS_UPDATE_HEALTH_TRIES:-60}"); do
  if curl -s -m 5 "$HEALTH_URL" | grep -q '"ok":true'; then
    set_status rollback "versi lama dipulihkan dari $pre dan health ok; lihat update.log"
    exit 1
  fi
  sleep "${ACS_UPDATE_HEALTH_SLEEP:-2}"
done
curl -s -m 5 "$HEALTH_URL" || true; echo
set_status rollback "versi lama dipasang dari $pre tetapi health BELUM menjawab; cek journalctl -u gobesnet-acs dan htop STB"
exit 1
