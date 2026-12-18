#!/usr/bin/env bash
set -euo pipefail

# Rust-ACS (Pure Rust) — Installer otomatis Linux / Armbian (systemd)
# Deteksi arsitektur otomatis: x86_64 / amd64 / aarch64 / arm64

INSTALL_DIR="/opt/rust-acs"
SERVICE_NAME="rust-acs"
CWMP_PORT="${CWMP_PORT:-7547}"
NBI_PORT="${NBI_PORT:-7557}"
ADMIN_PORT="${ADMIN_PORT:-15100}"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
TMP_DIR="$(mktemp -d)"

log() { echo "[install] $*"; }
die() { echo "ERROR: $*" >&2; exit 1; }

cleanup() {
  if [ "${KEEP_TMP:-0}" = "1" ]; then
    log "Direktori sementara disimpan: $TMP_DIR" >&2
  else
    rm -rf "$TMP_DIR"
  fi
}
trap cleanup EXIT

if [ "$(id -u)" -ne 0 ]; then
  die "Jalankan installer ini sebagai root: sudo bash $0"
fi

# --- 1. Deteksi arsitektur otomatis ---
RAW_ARCH="$(uname -m)"
case "$RAW_ARCH" in
  x86_64|amd64)
    BIN_ARCH="x86_64"
    ALT_ARCH="amd64"
    ;;
  aarch64|arm64)
    BIN_ARCH="aarch64"
    ALT_ARCH="arm64"
    ;;
  *)
    die "Arsitektur tidak didukung: $RAW_ARCH (didukung: x86_64/amd64, aarch64/arm64)"
    ;;
esac

log "Terdeteksi arsitektur: $RAW_ARCH (target: $BIN_ARCH)"

# --- 2. Cari binary sesuai arsitektur (atau build otomatis jika belum ada) ---
binary_matches_arch() {
  local bin="$1"
  local info=""

  # Tolak file yang jelas bukan binary (mis. halaman HTML / JSON hasil unduhan).
  if head -c 64 "$bin" 2>/dev/null | grep -qiE '<!doctype|<html|^[[:space:]]*\{'; then
    return 1
  fi

  if command -v readelf >/dev/null 2>&1; then
    info="$(readelf -h "$bin" 2>/dev/null | awk -F: '/Machine:/{print $2}' || true)"
  fi
  if [ -z "$info" ] && command -v file >/dev/null 2>&1; then
    info="$(file -b "$bin" 2>/dev/null || true)"
  fi

  if [ -z "$info" ]; then
    log "Tidak bisa memverifikasi arsitektur $bin (readelf/file tidak tersedia); dilewati." >&2
    return 1
  fi

  case "$BIN_ARCH:$info" in
    x86_64:*X86-64*|x86_64:*x86-64*) return 0 ;;
    aarch64:*AArch64*|aarch64:*aarch64*) return 0 ;;
    *) return 1 ;;
  esac
}

# Jalankan binary sebentar untuk memastikan ia benar-benar bisa dieksekusi.
# Binary versi baru mendukung --version (langsung exit 0); versi lama akan
# menjalankan server, jadi di-timeout dan dianggap sehat bila tetap hidup
# sampai timeout. Port 0 + DB di TMP_DIR agar tidak mengganggu service aktif.
smoke_test_binary() {
  local bin="$1"
  local dir="$TMP_DIR/smoke"
  local out="$TMP_DIR/smoke.log"
  local rc=0

  if ! command -v timeout >/dev/null 2>&1; then
    log "timeout tidak tersedia, smoke test dilewati." >&2
    return 0
  fi

  # Jadikan absolut supaya tetap valid setelah pindah ke $dir.
  case "$bin" in
    /*) ;;
    *) bin="$(cd "$(dirname "$bin")" && pwd)/$(basename "$bin")" ;;
  esac

  mkdir -p "$dir"
  if ( cd "$dir" && \
       CWMP_PORT=0 NBI_PORT=0 ADMIN_PORT=0 \
       DB_PATH="$dir/smoke.db" \
       timeout 5 "$bin" --version ) >"$out" 2>&1; then
    rc=0
  else
    rc=$?
  fi

  if [ "$rc" -eq 0 ] || [ "$rc" -eq 124 ]; then
    return 0
  fi

  log "Smoke test gagal untuk $bin (exit $rc). Output:" >&2
  tail -20 "$out" | sed 's/^/    /' >&2
  return 1
}

check_candidate() {
  local c="$1"
  [ -n "$c" ] && [ -f "$c" ] || return 1
  if ! binary_matches_arch "$c"; then
    log "Lewati binary arsitektur tidak cocok / tidak valid: $c" >&2
    return 1
  fi
  if ! smoke_test_binary "$c"; then
    log "Lewati binary yang gagal smoke test: $c" >&2
    return 1
  fi
  echo "$c"
  return 0
}

source_newer_than() {
  local bin="$1"
  local paths=()
  local p
  for p in \
    "$SCRIPT_DIR/src" \
    "$SCRIPT_DIR/web" \
    "$SCRIPT_DIR/migrations" \
    "$SCRIPT_DIR/profiles" \
    "$SCRIPT_DIR/Cargo.toml" \
    "$SCRIPT_DIR/Cargo.lock"; do
    [ -e "$p" ] && paths+=("$p")
  done
  [ "${#paths[@]}" -gt 0 ] || return 1

  local newer
  newer="$(find "${paths[@]}" -newer "$bin" -print -quit 2>/dev/null || true)"
  [ -n "$newer" ]
}

find_local_binary() {
  local candidates=(
    "${RUST_ACS_BIN:-${RUST_TR069_BIN:-}}"
    "$SCRIPT_DIR/rust-acs"
    "$SCRIPT_DIR/rust-acs-linux-$BIN_ARCH"
    "$SCRIPT_DIR/rust-acs-linux-$ALT_ARCH"
  )
  local c
  for c in "${candidates[@]}"; do
    if check_candidate "$c"; then return 0; fi
  done

  local built="$SCRIPT_DIR/target/release/rust-acs"
  if [ -f "$built" ]; then
    if source_newer_than "$built"; then
      log "Binary $built lebih lama dari source terbaru; akan build ulang dari source." >&2
      return 2
    elif check_candidate "$built"; then
      echo "$built"
      return 0
    fi
  fi
  return 1
}

# dist/ hanya dipakai sebagai upaya terakhir karena isinya bisa lebih lama
# dari source di repo (dan lebih lama dari rilis terbaru).
find_dist_binary() {
  local candidates=(
    "$SCRIPT_DIR/dist/rust-acs-linux-$BIN_ARCH"
    "$SCRIPT_DIR/dist/rust-acs-linux-$ALT_ARCH"
    "$SCRIPT_DIR/dist/rust-acs"
  )
  local c
  for c in "${candidates[@]}"; do
    if check_candidate "$c"; then return 0; fi
  done
  return 1
}

find_cargo() {
  local c
  c="$(command -v cargo 2>/dev/null || true)"
  [ -n "$c" ] && { echo "$c"; return 0; }

  for c in "$HOME/.cargo/bin/cargo" /root/.cargo/bin/cargo; do
    [ -x "$c" ] && { echo "$c"; return 0; }
  done

  if [ -n "${SUDO_USER:-}" ]; then
    local USER_HOME
    USER_HOME="$(getent passwd "$SUDO_USER" | cut -d: -f6 || true)"
    if [ -n "$USER_HOME" ] && [ -x "$USER_HOME/.cargo/bin/cargo" ]; then
      echo "$USER_HOME/.cargo/bin/cargo"
      return 0
    fi
  fi
  return 1
}

install_build_prereqs() {
  local need_pkg=0
  command -v curl >/dev/null 2>&1 || need_pkg=1
  if ! command -v cc >/dev/null 2>&1 && ! command -v gcc >/dev/null 2>&1; then
    need_pkg=1
  fi
  [ "$need_pkg" -eq 0 ] && return 0

  log "Menginstal dependensi build (curl + compiler C)..."
  if command -v apt-get >/dev/null 2>&1; then
    export DEBIAN_FRONTEND=noninteractive
    apt-get update -y
    apt-get install -y ca-certificates curl build-essential
  elif command -v dnf >/dev/null 2>&1; then
    dnf install -y ca-certificates curl gcc gcc-c++ make
  elif command -v yum >/dev/null 2>&1; then
    yum install -y ca-certificates curl gcc gcc-c++ make
  elif command -v apk >/dev/null 2>&1; then
    apk add --no-cache ca-certificates curl build-base
  elif command -v pacman >/dev/null 2>&1; then
    pacman -Sy --noconfirm ca-certificates curl base-devel
  else
    die "curl/compiler C belum tersedia dan package manager tidak dikenal. Install manual: curl, ca-certificates, gcc/make."
  fi
}

install_rust_toolchain() {
  install_build_prereqs
  command -v curl >/dev/null 2>&1 || die "curl tidak tersedia untuk menginstal Rust toolchain."

  local cargo_home="${CARGO_HOME:-$HOME/.cargo}"
  local rustup_home="${RUSTUP_HOME:-$HOME/.rustup}"

  log "Rust toolchain belum terpasang, menginstal via rustup..."
  curl --proto '=https' --tlsv1.2 -fsSL https://sh.rustup.rs | \
    CARGO_HOME="$cargo_home" RUSTUP_HOME="$rustup_home" sh -s -- -y --profile minimal --default-toolchain stable
}

forgejo_latest_asset_url() {
  local base="https://github.com/cyber0404/ACS-GobesNet"
  local final tag

  command -v curl >/dev/null 2>&1 || return 1
  final="$(curl -fsSIL -o /dev/null -w '%{url_effective}' "$base/releases/latest" 2>/dev/null || true)"
  case "$final" in
    */releases/tag/*)
      tag="${final##*/}"
      [ -n "$tag" ] && echo "$base/releases/download/$tag/rust-acs-linux-$BIN_ARCH"
      ;;
  esac
}

download_prebuilt() {
  local asset="rust-acs-linux-$BIN_ARCH"
  local out="$TMP_DIR/$asset"
  local urls=() forgejo_url

  if [ -n "${RUST_ACS_BIN_URL:-}" ]; then
    urls+=("$RUST_ACS_BIN_URL")
  elif [ -n "${RUST_ACS_RELEASE_BASE:-}" ]; then
    urls+=("${RUST_ACS_RELEASE_BASE%/}/$asset")
  else
    urls+=("https://github.com/cyber0404/ACS-GobesNet/releases/latest/download/$asset")
    forgejo_url="$(forgejo_latest_asset_url || true)"
    [ -n "$forgejo_url" ] && urls+=("$forgejo_url")
  fi

  if ! command -v curl >/dev/null 2>&1 && ! command -v wget >/dev/null 2>&1; then
    install_build_prereqs
  fi

  local url
  for url in "${urls[@]}"; do
    log "Mencoba mengunduh binary prebuilt ($BIN_ARCH): $url"
    rm -f "$out"
    if command -v curl >/dev/null 2>&1; then
      if ! curl --proto '=https' --tlsv1.2 -fL --retry 2 --connect-timeout 15 -o "$out" "$url"; then
        log "Binary prebuilt tidak tersedia di $url"
        continue
      fi
    else
      if ! wget -q -O "$out" "$url"; then
        log "Binary prebuilt tidak tersedia di $url"
        continue
      fi
    fi

    if [ ! -s "$out" ] || ! binary_matches_arch "$out"; then
      log "Binary unduhan tidak valid / arsitektur tidak cocok: $url"
      rm -f "$out"
      continue
    fi

    chmod +x "$out"
    if ! smoke_test_binary "$out"; then
      log "Binary unduhan gagal smoke test: $url"
      rm -f "$out"
      continue
    fi

    printf '%s\n' "$out"
    return 0
  done
  return 1
}


verify_binary_checksum() {
  local bin="$1" expected="${RUST_ACS_SHA256:-}" actual=""
  if [ -z "$expected" ] && [ -f "$bin.sha256" ]; then
    expected="$(awk '{print $1}' "$bin.sha256" | head -1)"
  fi
  if [ -z "$expected" ]; then
    log "Checksum SHA256 tidak disediakan (set RUST_ACS_SHA256 atau file .sha256); verifikasi arsitektur+smoke tetap jalan."
    return 0
  fi
  command -v sha256sum >/dev/null 2>&1 || die "sha256sum tidak tersedia untuk verifikasi checksum."
  actual="$(sha256sum "$bin" | awk '{print $1}')"
  [ "$actual" = "$expected" ] || die "Checksum SHA256 binary tidak cocok; instalasi dibatalkan."
  log "Checksum SHA256 binary cocok."
}

# --- 3. Pre-flight: pastikan target instalasi & port siap ---
port_in_use() {
  local p="$1"
  if command -v ss >/dev/null 2>&1; then
    ss -lntH 2>/dev/null | awk '{print $4}' | grep -qE "[:.]${p}\$"
  elif command -v netstat >/dev/null 2>&1; then
    netstat -lnt 2>/dev/null | awk '{print $4}' | grep -qE "[:.]${p}\$"
  else
    return 1
  fi
}

stop_service_if_active() {
  if command -v systemctl >/dev/null 2>&1 && [ -d /run/systemd/system ]; then
    if systemctl is-active --quiet "$SERVICE_NAME"; then
      log "Menghentikan service $SERVICE_NAME sebelum upgrade..."
      systemctl stop "$SERVICE_NAME"
    fi
  fi
}

preflight_checks() {
  mkdir -p "$INSTALL_DIR/profiles"
  [ -w "$INSTALL_DIR" ] || die "$INSTALL_DIR tidak writable oleh root (mount read-only?)."

  if command -v findmnt >/dev/null 2>&1; then
    local opts
    opts="$(findmnt -no OPTIONS --target "$INSTALL_DIR" 2>/dev/null || true)"
    case ",$opts," in
      *,noexec,*) die "$INSTALL_DIR berada di mount noexec; binary tidak bisa dieksekusi." ;;
      *,ro,*) die "$INSTALL_DIR berada di mount read-only; DB tidak bisa dibuat." ;;
    esac
  fi

  local avail_kb
  avail_kb="$(df -Pk "$INSTALL_DIR" 2>/dev/null | awk 'NR==2{print $4}' || true)"
  if [ -n "$avail_kb" ] && [ "$avail_kb" -lt 51200 ]; then
    log "PERINGATAN: sisa disk $INSTALL_DIR hanya $((avail_kb / 1024)) MB." >&2
  fi
}

check_ports_free() {
  local p busy=0
  for p in "$CWMP_PORT" "$NBI_PORT" "$ADMIN_PORT"; do
    if port_in_use "$p"; then
      busy=1
      local holder
      holder="$(ss -lntp 2>/dev/null | grep -E "[:.]${p}[[:space:]]" | head -1 || true)"
      log "Port $p masih dipakai: ${holder:-<tidak diketahui>}" >&2
    fi
  done
  [ "$busy" -eq 0 ] || die "Port masih terpakai. Hentikan proses di atas lalu jalankan ulang installer."
}

checkpoint_db_wal() {
  local db="$INSTALL_DIR/rust-acs.db"
  local wal="$db-wal"
  [ -f "$db" ] || return 0
  [ -f "$wal" ] || return 0

  if ! command -v sqlite3 >/dev/null 2>&1; then
    log "PERINGATAN: sqlite3 tidak tersedia; WAL DB tidak bisa di-checkpoint sebelum upgrade." >&2
    return 0
  fi

  local before_kb after_kb
  before_kb="$(du -k "$wal" 2>/dev/null | awk '{print $1}' || echo 0)"
  if sqlite3 "$db" "PRAGMA busy_timeout=5000; PRAGMA wal_checkpoint(TRUNCATE);" >/dev/null 2>&1; then
    after_kb="$(du -k "$wal" 2>/dev/null | awk '{print $1}' || echo 0)"
    log "Checkpoint WAL DB: ${before_kb:-0} KB -> ${after_kb:-0} KB"
  else
    log "PERINGATAN: checkpoint WAL gagal (DB tetap dibackup via sqlite3 .backup)." >&2
  fi
}

backup_db() {
  local db="$INSTALL_DIR/rust-acs.db"
  [ -f "$db" ] || return 0

  local dst
  dst="$db.bak-$(date +%Y%m%d-%H%M%S)"

  if command -v sqlite3 >/dev/null 2>&1; then
    if sqlite3 "$db" ".backup '$dst'" 2>/dev/null; then
      log "Backup DB: $dst"
    else
      log "PERINGATAN: backup DB via sqlite3 gagal, salin file langsung." >&2
      cp -a "$db" "$dst" || true
    fi
  else
    cp -a "$db" "$dst" || true
    [ -f "$db-wal" ] && cp -a "$db-wal" "$dst-wal" || true
    [ -f "$db-shm" ] && cp -a "$db-shm" "$dst-shm" || true
    log "Backup DB: $dst"
  fi

  local old
  while IFS= read -r old; do
    [ -n "$old" ] && rm -f "$old"
  done < <(ls -1t "$db".bak-????????-?????? 2>/dev/null | tail -n +3 | while IFS= read -r b; do echo "$b"; echo "$b-wal"; echo "$b-shm"; done || true)
}

# --- 4. Pilih binary: lokal terbaru -> rilis -> dist -> build dari source ---
NEED_SOURCE_BUILD=0
LOCAL_BIN_RC=0
BIN_SRC="$(find_local_binary)" || LOCAL_BIN_RC=$?
if [ "$LOCAL_BIN_RC" -eq 2 ]; then
  NEED_SOURCE_BUILD=1
fi

if [ -z "$BIN_SRC" ] && [ "$NEED_SOURCE_BUILD" != "1" ] && [ "${RUST_ACS_FORCE_BUILD:-0}" != "1" ]; then
  BIN_SRC="$(download_prebuilt || true)"
fi

if [ -z "$BIN_SRC" ] && [ "$NEED_SOURCE_BUILD" != "1" ] && [ "${RUST_ACS_FORCE_BUILD:-0}" != "1" ]; then
  BIN_SRC="$(find_dist_binary || true)"
  if [ -n "$BIN_SRC" ]; then
    log "PERINGATAN: memakai binary darurat dari dist/ ($BIN_SRC)." >&2
    log "            Binary ini bisa lebih lama dari source/rilis. Pakai RUST_ACS_FORCE_BUILD=1 untuk build ulang." >&2
  fi
fi

if [ -z "$BIN_SRC" ] && [ -f "$SCRIPT_DIR/Cargo.toml" ]; then
  CARGO_BIN="$(find_cargo || true)"
  if [ -z "$CARGO_BIN" ]; then
    install_rust_toolchain
    CARGO_BIN="$(find_cargo || true)"
    [ -n "$CARGO_BIN" ] || CARGO_BIN="${CARGO_HOME:-$HOME/.cargo}/bin/cargo"
  fi
  [ -x "$CARGO_BIN" ] || die "cargo tidak ditemukan setelah instalasi Rust toolchain."

  log "Build/update binary dari source (release)..."
  if ! (cd "$SCRIPT_DIR" && if [ -f Cargo.lock ]; then "$CARGO_BIN" build --release --locked; else "$CARGO_BIN" build --release; fi); then
    die "Build release gagal. Pastikan koneksi internet tersedia dan dependensi build terpasang."
  fi
  BIN_SRC="$SCRIPT_DIR/target/release/rust-acs"
fi

if [ -z "$BIN_SRC" ] || [ ! -f "$BIN_SRC" ]; then
  echo "Binary rust-acs untuk arsitektur $BIN_ARCH tidak ditemukan." >&2
  echo "Jalankan installer dari dalam folder repo Rust-ACS (pastikan ada Cargo.toml)," >&2
  echo "atau set RUST_ACS_BIN=/path/ke/rust-acs / RUST_ACS_BIN_URL=<url binary>." >&2
  echo "Catatan: binary prebuilt diunduh dari GitHub Releases; jika gagal, installer build otomatis dari source (butuh internet untuk rustup + crate)." >&2
  echo "Gunakan RUST_ACS_FORCE_BUILD=1 untuk memaksa build dari source." >&2
  exit 1
fi

verify_binary_checksum "$BIN_SRC"
binary_matches_arch "$BIN_SRC" || die "Binary $BIN_SRC bukan untuk arsitektur $BIN_ARCH."
smoke_test_binary "$BIN_SRC" || die "Binary $BIN_SRC gagal smoke test; tidak dipasang."

log "Menggunakan binary: $BIN_SRC"

# --- 5. Hentikan service, pre-flight, backup DB, install binary & profiles ---
stop_service_if_active
preflight_checks
check_ports_free
checkpoint_db_wal
backup_db

OLD_BIN_BACKUP=""
if [ -f "$INSTALL_DIR/rust-acs" ]; then
  OLD_BIN_BACKUP="$INSTALL_DIR/rust-acs.bak-$(date +%Y%m%d-%H%M%S)"
  cp -a "$INSTALL_DIR/rust-acs" "$OLD_BIN_BACKUP"
  log "Backup binary lama: $OLD_BIN_BACKUP"
fi

install -m 0755 "$BIN_SRC" "$INSTALL_DIR/rust-acs"

PROFILE_SRC=""
for p in "$SCRIPT_DIR/profiles/indonesian_onts.toml"; do
  if [ -f "$p" ]; then PROFILE_SRC="$p"; break; fi
done
if [ -n "$PROFILE_SRC" ]; then
  cp "$PROFILE_SRC" "$INSTALL_DIR/profiles/indonesian_onts.toml"
else
  log "Profil $INSTALL_DIR/profiles/indonesian_onts.toml tidak diperbarui (sumber tidak ada)."
fi

# --- 6. Buat & jalankan systemd service ---
mkdir -p /etc/systemd/system
cat >"/etc/systemd/system/${SERVICE_NAME}.service" <<UNIT
[Unit]
Description=Rust-ACS Pure Rust ACS Server
After=network-online.target
Wants=network-online.target
StartLimitIntervalSec=60
StartLimitBurst=5

[Service]
Type=simple
WorkingDirectory=$INSTALL_DIR
Environment="RUST_LOG=rust_acs=info,tower_http=warn"
Environment="CWMP_PORT=$CWMP_PORT"
Environment="NBI_PORT=$NBI_PORT"
Environment="ADMIN_PORT=$ADMIN_PORT"
Environment="DB_PATH=$INSTALL_DIR/rust-acs.db"
Environment="PROFILES_DIR=$INSTALL_DIR/profiles"
ExecStart=$INSTALL_DIR/rust-acs
Restart=on-failure
RestartSec=3
LimitNOFILE=65535

[Install]
WantedBy=multi-user.target
UNIT

if command -v systemctl >/dev/null 2>&1 && [ -d /run/systemd/system ]; then
  systemctl daemon-reload
  systemctl enable "$SERVICE_NAME" >/dev/null
  systemctl restart "$SERVICE_NAME"

  for _ in 1 2 3 4 5; do
    systemctl is-active --quiet "$SERVICE_NAME" && break
    sleep 1
  done

  if systemctl is-active --quiet "$SERVICE_NAME"; then
    log "Service $SERVICE_NAME aktif."
  else
    echo "ERROR: $SERVICE_NAME gagal start. Log terakhir:" >&2
    journalctl -u "$SERVICE_NAME" -n 40 --no-pager >&2 || true
    if [ -n "${OLD_BIN_BACKUP:-}" ] && [ -f "$OLD_BIN_BACKUP" ]; then
      echo "Rollback ke binary lama: $OLD_BIN_BACKUP" >&2
      systemctl stop "$SERVICE_NAME" || true
      install -m 0755 "$OLD_BIN_BACKUP" "$INSTALL_DIR/rust-acs"
      systemctl restart "$SERVICE_NAME" || true
      sleep 2
      if systemctl is-active --quiet "$SERVICE_NAME"; then echo "Rollback berhasil, service aktif dengan binary lama." >&2; else echo "Rollback juga gagal; cek journalctl -u $SERVICE_NAME" >&2; fi
    fi
    echo "" >&2
    echo "Cek lengkap: journalctl -u $SERVICE_NAME -n 100 --no-pager" >&2
    exit 1
  fi
else
  log "systemd tidak aktif di lingkungan ini; service tidak dijalankan otomatis."
  log "Jalankan manual: DB_PATH=$INSTALL_DIR/rust-acs.db PROFILES_DIR=$INSTALL_DIR/profiles $INSTALL_DIR/rust-acs"
fi

IP_ADDR="$(hostname -I 2>/dev/null | awk '{print $1}' || true)"
[ -z "$IP_ADDR" ] && IP_ADDR="<IP-SERVER>"
log "Selesai! Admin UI: http://${IP_ADDR}:${ADMIN_PORT} | CWMP: :${CWMP_PORT} | NBI: :${NBI_PORT}"
