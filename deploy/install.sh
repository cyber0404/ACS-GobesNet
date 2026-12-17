#!/usr/bin/env bash
# Pemasang ACS Gobes Net untuk STB Armbian aarch64. Idempoten:
# aman dijalankan ulang; database SQLite yang sudah ada TIDAK dihapus.
# Login panel memakai username+password. Akun admin pertama dibuat
# saat instal pertama (env ACS_ADMIN_USER/ACS_ADMIN_PASSWORD bila diisi;
# bila tidak, password acak ditampilkan sekali + wajib ganti).
# Update tidak menimpa akun/password yang sudah ada. Token API hanya
# untuk API Billing di belakang layar, bukan untuk login manusia:
#   ACS_API_TOKEN='token-unik' sudo -E ./install.sh
# atau isi /etc/gobesnet-acs/gobesnet-acs.env sesudahnya lalu restart service.
set -euo pipefail

SRC_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PREFIX="/opt/gobesnet-acs"
DATA_DIR="$PREFIX/data"
BACKUP_DIR="$PREFIX/backups"
CONFIG_DIR="/etc/gobesnet-acs"
CONFIG_FILE="$CONFIG_DIR/gobesnet-acs.env"
SERVICE_USER="gobesnet"
CWMP_PORT="${ACS_CWMP_PORT:-7547}"
API_PORT="${ACS_API_PORT:-7557}"
stamp="$(date +%Y%m%d-%H%M%S)"

log() { echo "[gobesnet-acs $(date +%H:%M:%S)] $*"; }
# Setiap tahap eksternal dibatasi waktu: installer tidak boleh hang
# diam-diam (bukti live >17 menit load 0 sesudah SHA cocok).
run_to() { local secs="$1"; shift;
  # Sensor: argumen env kredensial (ACS_ADMIN_PASSWORD=...) tidak boleh
  # masuk log update yang tampil di panel.
  local shown; shown=$(printf '%s ' "$@" | sed -E 's/(ACS_ADMIN_PASSWORD|ACS_API_TOKEN|ACS_NEW_PASSWORD|ACS_OLT_COMMUNITY)=[^ ]*/\1=***/g')
  log "tahap: $shown (timeout ${secs}s)";
  if command -v timeout >/dev/null 2>&1; then timeout --foreground -k 5 "$secs" "$@";
  else "$@"; fi; }
die() { echo "[gobesnet-acs] GAGAL: $*" >&2; exit 1; }

[ "$(id -u)" -eq 0 ] || die "jalankan sebagai root (sudo ./install.sh)"
[ -f "$SRC_DIR/gobesnet-acs" ] || die "binary gobesnet-acs tidak ada di $SRC_DIR"

arch="$(uname -m)"
case "$arch" in
  aarch64|arm64) ;;
  *) die "arsitektur STB '$arch' bukan aarch64; binary paket ini untuk aarch64" ;;
esac

# Binary menuntut GLIBC sampai 2.34; periksa sebelum memasang.
if command -v ldd >/dev/null 2>&1; then
  if ldd "$SRC_DIR/gobesnet-acs" 2>&1 | grep -q 'not found'; then
    ldd "$SRC_DIR/gobesnet-acs" || true
    die "library binary tidak lengkap di STB ini (lihat ldd di atas)"
  fi
  glibc_ver="$(ldd --version 2>/dev/null | head -1 | grep -oE '[0-9]+\.[0-9]+' | tail -1 || true)"
  if [ -n "${glibc_ver:-}" ]; then
    log "glibc STB: $glibc_ver (binary menuntut glibc minimal 2.34)"
    if [ "$(printf '%s\n2.34\n' "$glibc_ver" | sort -V | head -1)" != "2.34" ]; then
      die "glibc $glibc_ver lebih tua dari 2.34; binary tidak akan jalan, perlu build ulang untuk STB ini"
    fi
  fi
fi

# Pengguna khusus tanpa login.
if ! id "$SERVICE_USER" >/dev/null 2>&1; then
  useradd --system --home-dir "$PREFIX" --shell /usr/sbin/nologin "$SERVICE_USER" \
    || useradd --system --home-dir "$PREFIX" --shell /bin/false "$SERVICE_USER"
  log "pengguna sistem $SERVICE_USER dibuat"
fi

mkdir -p "$PREFIX" "$DATA_DIR" "$BACKUP_DIR" "$CONFIG_DIR"

# Backup binary/config lama sebelum ditimpa. Database tidak disentuh.
pre="$BACKUP_DIR/preinstall-$stamp"
mkdir -p "$pre"
[ -f "$PREFIX/gobesnet-acs" ] && cp -a "$PREFIX/gobesnet-acs" "$pre/gobesnet-acs.bak" || true
[ -f "$CONFIG_FILE" ] && cp -a "$CONFIG_FILE" "$pre/gobesnet-acs.env.bak" || true
[ -f /etc/systemd/system/gobesnet-acs.service ] && \
  cp -a /etc/systemd/system/gobesnet-acs.service "$pre/" || true
log "backup pra-pasang: $pre"

# Hentikan service lama dulu: menimpa binary yang sedang jalan +
# ensure-admin membuka DB yang dipegang service bisa macet/lock.
if command -v systemctl >/dev/null 2>&1; then
  run_to 30 systemctl stop gobesnet-acs.service || log "PERINGATAN: stop service lama timeout/gagal, lanjut"
fi
log "tahap: pasang binary (atomik via rename)"
install -m 0755 "$SRC_DIR/gobesnet-acs" "$PREFIX/.gobesnet-acs.new"
mv -f "$PREFIX/.gobesnet-acs.new" "$PREFIX/gobesnet-acs"
install -m 0755 "$SRC_DIR/gobesnet-acs-backup.sh" "$PREFIX/gobesnet-acs-backup.sh"
[ -f "$SRC_DIR/update.sh" ] && install -m 0755 -o root -g root "$SRC_DIR/update.sh" "$PREFIX/update.sh" || true
# Update satu klik panel TANPA sudo: unit panel memakai
# NoNewPrivileges=true sehingga sudo setuid dari panel selalu gagal
# diam-diam (bug 2026-12-17). Panel menulis data/update-request;
# unit .path systemd memulai gobesnet-acs-update.service sebagai root.
rm -f /etc/sudoers.d/gobesnet-acs-update
[ -f "$SRC_DIR/gobesnet-acs-update.service" ] && \
  install -m 0644 "$SRC_DIR/gobesnet-acs-update.service" /etc/systemd/system/gobesnet-acs-update.service || true
[ -f "$SRC_DIR/gobesnet-acs-update.path" ] && \
  install -m 0644 "$SRC_DIR/gobesnet-acs-update.path" /etc/systemd/system/gobesnet-acs-update.path || true
touch "$PREFIX/update.log" "$PREFIX/update-status.txt"
chmod 644 "$PREFIX/update.log" "$PREFIX/update-status.txt"
install -m 0644 "$SRC_DIR/gobesnet-acs.service" /etc/systemd/system/gobesnet-acs.service
install -m 0644 "$SRC_DIR/gobesnet-acs-backup.service" /etc/systemd/system/gobesnet-acs-backup.service
install -m 0644 "$SRC_DIR/gobesnet-acs-backup.timer" /etc/systemd/system/gobesnet-acs-backup.timer
install -m 0644 "$SRC_DIR/gobesnet-acs.env.example" "$CONFIG_DIR/gobesnet-acs.env.example"

# Konfigurasi: token lama WAJIB dipertahankan saat update agar token panel
# Imam tidak berubah. Token lingkungan hanya dipakai untuk instal pertama,
# atau rotasi eksplisit bila ACS_FORCE_TOKEN=1 (quick-install mengeset ini
# hanya bila Imam sendiri memberi ACS_API_TOKEN di lingkungan).
existing_token=""
if [ -f "$CONFIG_FILE" ]; then
  existing_token="$(sed -n 's/^ACS_API_TOKEN=//p' "$CONFIG_FILE" | head -1)"
fi
if [ -n "$existing_token" ] && [ "${ACS_FORCE_TOKEN:-0}" != "1" ]; then
  log "token lama dipertahankan (konfigurasi tidak ditimpa): $CONFIG_FILE"
elif [ -n "${ACS_API_TOKEN:-}" ] && [ -f "$CONFIG_FILE" ]; then
  # Rotasi eksplisit: ubah baris token saja, pengaturan lain dipertahankan.
  umask 077
  tmp_cfg="$(mktemp)"
  grep -v '^ACS_API_TOKEN=' "$CONFIG_FILE" > "$tmp_cfg" || true
  printf 'ACS_API_TOKEN=%s\n' "$ACS_API_TOKEN" >> "$tmp_cfg"
  cat "$tmp_cfg" > "$CONFIG_FILE"
  rm -f "$tmp_cfg"
  log "token diganti atas permintaan eksplisit; pengaturan lain dipertahankan"
elif [ -n "${ACS_API_TOKEN:-}" ]; then
  umask 077
  cat > "$CONFIG_FILE" <<EOF
ACS_CWMP_PORT=$CWMP_PORT
ACS_API_PORT=$API_PORT
ACS_DB=$DATA_DIR/gobesnet-acs.db
ACS_SUMMON_OPTICAL=1
ACS_API_TOKEN=$ACS_API_TOKEN
EOF
  log "konfigurasi ditulis dengan token dari lingkungan pemasangan"
elif [ ! -f "$CONFIG_FILE" ]; then
  umask 077
  cp "$SRC_DIR/gobesnet-acs.env.example" "$CONFIG_FILE"
  log "PERINGATAN: ACS_API_TOKEN masih kosong di $CONFIG_FILE"
  log "Isi token unik buatan Imam, lalu: systemctl restart gobesnet-acs"
else
  log "konfigurasi lama dipertahankan: $CONFIG_FILE"
fi
chmod 600 "$CONFIG_FILE"
# PREFIX milik root (update.sh jalan root; service tidak boleh
# mengganti file di PREFIX). Hanya data/ + backups/ milik service.
log "tahap: kepemilikan $PREFIX root, data/backups service"
chown root:root "$PREFIX" 2>/dev/null || true; chmod 755 "$PREFIX" 2>/dev/null || true
run_to 60 chown -R "$SERVICE_USER:$SERVICE_USER" "$DATA_DIR" "$BACKUP_DIR"
chmod 700 "$DATA_DIR" "$BACKUP_DIR" 2>/dev/null || true
chown root:root "$PREFIX/gobesnet-acs" "$PREFIX/gobesnet-acs-backup.sh" 2>/dev/null || true
# update.sh dijalankan root oleh unit update; jangan bisa diubah service.
chown root:root "$PREFIX/update.sh" 2>/dev/null || true
chmod 755 "$PREFIX/update.sh" 2>/dev/null || true
# update-src milik root: kalau ikut user service, git root menolak
# "dubious ownership" dan update satu klik gagal.
[ -e "$PREFIX/update-src" ] && chown -R root:root "$PREFIX/update-src" 2>/dev/null || true
chown root:"$SERVICE_USER" "$CONFIG_FILE" || true

# Akun admin pertama: hanya bila belum ada pengguna sama sekali.
# Dijalankan sebagai pengguna service agar database tetap miliknya.
log "memastikan akun admin pertama (akun yang sudah ada tidak diubah)..."
if command -v runuser >/dev/null 2>&1; then
  run_to 30 runuser -u "$SERVICE_USER" -- env \
    ACS_DB="$DATA_DIR/gobesnet-acs.db" \
    ACS_ADMIN_USER="${ACS_ADMIN_USER:-admin}" \
    ACS_ADMIN_PASSWORD="${ACS_ADMIN_PASSWORD:-}" \
    "$PREFIX/gobesnet-acs" ensure-admin || log "PERINGATAN: ensure-admin gagal; cek journal sesudah service jalan"
else
  run_to 30 su -s /bin/sh "$SERVICE_USER" -c \
    "ACS_DB='$DATA_DIR/gobesnet-acs.db' ACS_ADMIN_USER='${ACS_ADMIN_USER:-admin}' ACS_ADMIN_PASSWORD='${ACS_ADMIN_PASSWORD:-}' '$PREFIX/gobesnet-acs' ensure-admin" \
    || log "PERINGATAN: ensure-admin gagal; cek journal sesudah service jalan"
fi
# PREFIX milik root (update.sh jalan root; service tidak boleh
# mengganti file di PREFIX). Hanya data/ + backups/ milik service.
log "tahap: kepemilikan $PREFIX root, data/backups service"
chown root:root "$PREFIX" 2>/dev/null || true; chmod 755 "$PREFIX" 2>/dev/null || true
run_to 60 chown -R "$SERVICE_USER:$SERVICE_USER" "$DATA_DIR" "$BACKUP_DIR"
chmod 700 "$DATA_DIR" "$BACKUP_DIR" 2>/dev/null || true
chown root:root "$PREFIX/gobesnet-acs" "$PREFIX/gobesnet-acs-backup.sh" 2>/dev/null || true
chown root:root "$PREFIX/update.sh" 2>/dev/null || true
chmod 755 "$PREFIX/update.sh" 2>/dev/null || true
# update-src milik root: kalau ikut user service, git root menolak
# "dubious ownership" dan update satu klik gagal.
[ -e "$PREFIX/update-src" ] && chown -R root:root "$PREFIX/update-src" 2>/dev/null || true
chmod 644 "$PREFIX/update.log" "$PREFIX/update-status.txt" 2>/dev/null || true

run_to 30 systemctl daemon-reload
run_to 30 systemctl enable gobesnet-acs.service gobesnet-acs-backup.timer gobesnet-acs-update.path >/dev/null
run_to 60 systemctl restart gobesnet-acs.service
run_to 30 systemctl start gobesnet-acs-backup.timer
run_to 30 systemctl restart gobesnet-acs-update.path || run_to 30 systemctl start gobesnet-acs-update.path

# Verifikasi port mendengarkan + panel/health menjawab.
ok=1
# 180 detik: STB bisa sangat terbebani sesudah reboot/update
# (load 214 pada 2026-12-17); menyerah 60 detik memicu rollback
# palsu padahal service sedang startup. Binary baru bind port
# sebelum buka DB, jadi normalnya port dengar dalam hitungan detik.
for i in $(seq 1 180); do
  if (exec 3<>"/dev/tcp/127.0.0.1/$CWMP_PORT") 2>/dev/null && \
     (exec 4<>"/dev/tcp/127.0.0.1/$API_PORT") 2>/dev/null; then
    ok=0; break
  fi
  sleep 1
done
[ "$ok" -eq 0 ] || { systemctl status gobesnet-acs --no-pager || true; \
  die "port $CWMP_PORT/$API_PORT belum mendengarkan"; }
log "port $CWMP_PORT (CWMP) dan $API_PORT (API+panel) mendengarkan"

if command -v curl >/dev/null 2>&1; then
  # Ulangi health s.d. ~7 menit, bukan sekali tembak: STB terbebani
  # bisa lama menjawab walau service sehat (health timeout palsu
  # memicu rollback + ACS offline).
  health=""; panel_code=""
  for i in $(seq 1 60); do
    health="$(curl -s -m 5 "http://127.0.0.1:$API_PORT/api/health" || true)"
    panel_code="$(curl -s -o /dev/null -w '%{http_code}' -m 5 "http://127.0.0.1:$API_PORT/" || true)"
    case "$health" in *'"ok":true'*|*'"ok": true'*) [ "$panel_code" = "200" ] && break ;; esac
    sleep 2
  done
  log "health: $health"
  log "panel HTTP: $panel_code"
  case "$health" in *'"ok":true'*|*'"ok": true'*) ;; *) die "health API tidak menjawab ok" ;; esac
  [ "$panel_code" = "200" ] || die "panel tidak menjawab HTTP 200 (dapat $panel_code)"
elif command -v wget >/dev/null 2>&1; then
  wget -qO- -T 5 "http://127.0.0.1:$API_PORT/api/health" || die "health API tidak menjawab"
  echo
else
  log "curl/wget tidak ada; verifikasi HTTP dilewati, port terbukti mendengarkan"
fi

systemctl --no-pager --lines=0 status gobesnet-acs.service || true
log "Selesai. Panel: http://192.168.4.52:$API_PORT/ atau http://10.243.176.236:$API_PORT/"
log "Modem inform ke http://10.243.176.236:$CWMP_PORT/ — pantau: journalctl -u gobesnet-acs -f"
