#!/usr/bin/env bash
# Quick install ACS Gobes Net dari hasil git clone:
#   git clone https://github.com/cyber0404/ACS-GobesNet.git
#   cd ACS-GobesNet
#   sudo bash quick-install.sh
#
# Cara kerja:
# 1. Arsip dist/gobesnet-acs-aarch64.tar.gz di repo diverifikasi
#    SHA256-nya, diekstrak ke folder sementara, lalu install.sh di dalamnya
#    dijalankan. Ini jalan utama: tidak perlu cargo.
# 2. Bila arsip tidak ada (mis. clone lama), binary dibangun dari source
#    dengan cargo (cargo build --release) lalu dipasang bersama deploy/.
# 3. Bila arsip tidak ada dan cargo juga tidak ada, script berhenti dengan
#    petunjuk cara pasang arsip manual.
#
# Login panel memakai username+password. Akun admin pertama dibuat saat
# instal pertama: isi ACS_ADMIN_USER/ACS_ADMIN_PASSWORD di lingkungan
# bila mau menentukan sendiri, atau kosongkan agar password acak
# ditampilkan sekali di output installer + wajib ganti saat login
# pertama. Update tidak menimpa akun/password yang sudah ada.
#
# Token API hanya untuk API Billing di belakang layar (bukan login
# manusia): bila konfigurasi lama sudah punya token, token lama
# DIPERTAHANKAN saat update. Token baru hanya dibuat pada instal
# pertama, atau rotasi eksplisit ACS_API_TOKEN dari lingkungan.
#
# Uji aman tanpa memasang apa pun:
#   QUICK_INSTALL_DRY_RUN=1 ./quick-install.sh
set -euo pipefail

REPO_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ARCHIVE="$REPO_DIR/dist/gobesnet-acs-aarch64.tar.gz"
ARCHIVE_SHA256="76c46578e5c1367703454e693306d7ff833af66bf7dc096d7a92b16be3f8d267"
DRY_RUN="${QUICK_INSTALL_DRY_RUN:-0}"

log() { echo "[quick-install $(date +%H:%M:%S)] $*"; }
run_to() { local secs="$1"; shift; log "tahap: $* (timeout ${secs}s)";
  if command -v timeout >/dev/null 2>&1; then timeout --foreground -k 5 "$secs" "$@";
  else "$@"; fi; }
die() { echo "[quick-install] GAGAL: $*" >&2; exit 1; }

# --- Pemeriksaan dasar -------------------------------------------------------
arch="$(uname -m)"
glibc_ver=""
if command -v ldd >/dev/null 2>&1; then
  glibc_ver="$(ldd --version 2>/dev/null | head -1 | grep -oE '[0-9]+\.[0-9]+' | tail -1 || true)"
fi

if [ "$DRY_RUN" = "1" ]; then
  log "DRY-RUN: tidak memasang apa pun, hanya mencetak langkah."
  log "DRY-RUN: cek root dilewati; arsitektur terdeteksi '$arch' (syarat aarch64), glibc '${glibc_ver:-tidak diketahui}' (syarat >= 2.34)."
else
  [ "$(id -u)" -eq 0 ] || die "jalankan sebagai root: sudo bash quick-install.sh"
  case "$arch" in
    aarch64|arm64) ;;
    *) die "arsitektur '$arch' bukan aarch64; ACS Gobes Net paket ini untuk STB aarch64" ;;
  esac
  if [ -n "$glibc_ver" ]; then
    log "glibc STB: $glibc_ver (syarat minimal 2.34)"
    if [ "$(printf '%s\n2.34\n' "$glibc_ver" | sort -V | head -1)" != "2.34" ]; then
      die "glibc $glibc_ver lebih tua dari 2.34; update sistem STB dulu atau build dari source di STB ini"
    fi
  else
    log "PERINGATAN: versi glibc tidak terbaca; installer akan memeriksa lagi."
  fi
fi

# --- Token API ---------------------------------------------------------------
# Urutan: 1) ACS_API_TOKEN eksplisit dari Imam = rotasi token.
#         2) Token lama di konfigurasi = dipertahankan apa adanya.
#         3) Belum ada token = buat acak (instal pertama).
CONFIG_FILE="${ACS_CONFIG_FILE:-/etc/gobesnet-acs/gobesnet-acs.env}"
TOKEN_GENERATED=0
TOKEN_PRESERVED=0
if [ -n "${ACS_API_TOKEN:-}" ]; then
  export ACS_FORCE_TOKEN=1
  log "token API memakai ACS_API_TOKEN dari lingkungan (rotasi eksplisit)."
elif [ -f "$CONFIG_FILE" ] && grep -q '^ACS_API_TOKEN=..*' "$CONFIG_FILE"; then
  TOKEN_PRESERVED=1
  unset ACS_API_TOKEN
  log "token lama dipertahankan (update tidak mengganti token API Billing)."
else
  if command -v openssl >/dev/null 2>&1; then
    ACS_API_TOKEN="$(openssl rand -hex 24)"
  else
    ACS_API_TOKEN="$(head -c 24 /dev/urandom | od -An -tx1 | tr -d ' \n')"
  fi
  [ -n "$ACS_API_TOKEN" ] || die "gagal membuat token acak"
  TOKEN_GENERATED=1
  log "token API dibuat otomatis (ditampilkan sekali di akhir)."
fi
[ -n "${ACS_API_TOKEN:-}" ] && export ACS_API_TOKEN || true
# Akun admin pertama (opsional ditentukan Imam; kosong = acak sekali tampil)
[ -n "${ACS_ADMIN_USER:-}" ] && export ACS_ADMIN_USER || true
[ -n "${ACS_ADMIN_PASSWORD:-}" ] && export ACS_ADMIN_PASSWORD || true

print_generated_token() {
  if [ "$TOKEN_GENERATED" -eq 1 ]; then
    echo
    echo "=================================================================="
    echo "TOKEN API ANDA (tampil sekali ini saja, simpan baik-baik):"
    echo "  $ACS_API_TOKEN"
    echo "Token ini kunci API Billing (login panel pakai username+password)."
    echo "chat/repo. Tersimpan di STB pada /etc/gobesnet-acs/gobesnet-acs.env"
    echo "(izin 600)."
    echo "=================================================================="
  fi
}

# --- Pilih cabang: arsip di repo, atau build dari source --------------------
WORK_DIR=""
cleanup() { [ -n "$WORK_DIR" ] && rm -rf "$WORK_DIR" || true; }
trap cleanup EXIT

run_installer() {
  local dir="$1"
  [ -f "$dir/install.sh" ] || die "install.sh tidak ditemukan di $dir"
  [ -f "$dir/gobesnet-acs" ] || die "binary gobesnet-acs tidak ditemukan di $dir"
  if [ "$DRY_RUN" = "1" ]; then
    log "DRY-RUN: akan menjalankan: ACS_API_TOKEN=<token> $dir/install.sh"
    return 0
  fi
  chmod +x "$dir/install.sh" "$dir/gobesnet-acs" || true
  log "tahap: jalankan install.sh di $dir"
  (cd "$dir" && run_to 300 ./install.sh)
}

if [ -f "$ARCHIVE" ]; then
  log "arsip siap pasang ditemukan: dist/gobesnet-acs-aarch64.tar.gz"
  if command -v sha256sum >/dev/null 2>&1; then
    actual="$(sha256sum "$ARCHIVE" | awk '{print $1}')"
    [ "$actual" = "$ARCHIVE_SHA256" ] || \
      die "SHA256 arsip tidak cocok (dapat $actual); jangan dipasang, unduh/clone ulang"
    log "SHA256 arsip cocok."
  else
    die "sha256sum tidak ada; tidak bisa memverifikasi arsip"
  fi
  if [ "$DRY_RUN" = "1" ]; then
    log "DRY-RUN: cabang ARSIP — akan ekstrak arsip ke folder sementara lalu jalankan install.sh di dalamnya."
  else
    WORK_DIR="$(mktemp -d)"
    log "tahap: ekstrak arsip ke $WORK_DIR"
    run_to 120 tar xzf "$ARCHIVE" -C "$WORK_DIR"
    pkg_dir="$(find "$WORK_DIR" -maxdepth 2 -name install.sh -printf '%h\n' | head -1)"
    [ -n "$pkg_dir" ] || die "install.sh tidak ada di dalam arsip"
    run_installer "$pkg_dir"
  fi
elif command -v cargo >/dev/null 2>&1; then
  log "arsip belum ada di repo; membangun binary dari source dengan cargo..."
  log "catatan: build pertama di STB bisa memakan waktu dan RAM; sabar."
  if [ "$DRY_RUN" = "1" ]; then
    log "DRY-RUN: cabang BUILD SOURCE — akan menjalankan: cargo build --release"
    log "DRY-RUN: lalu salin target/release/gobesnet-acs + deploy/* ke folder sementara dan jalankan install.sh."
  else
    run_to 1800 bash -c 'cd "$1" && cargo build --release' _ "$REPO_DIR"
    binary="$REPO_DIR/target/release/gobesnet-acs"
    [ -f "$binary" ] || die "hasil build tidak ditemukan: $binary"
    WORK_DIR="$(mktemp -d)"
    cp -a "$REPO_DIR/deploy/." "$WORK_DIR/"
    cp -a "$binary" "$WORK_DIR/gobesnet-acs"
    run_installer "$WORK_DIR"
  fi
else
  print_generated_token
  die "arsip dist/gobesnet-acs-aarch64.tar.gz belum ada di repo dan cargo tidak terpasang di STB ini.
Pilih salah satu:
  A) Pasang Rust lalu ulangi quick install:
       curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
       source \"\$HOME/.cargo/env\"
       sudo -E bash quick-install.sh
  B) Pasang arsip manual: salin gobesnet-acs-aarch64.tar.gz ke STB, lalu
       sha256sum gobesnet-acs-aarch64.tar.gz   # harus $ARCHIVE_SHA256
       tar xzf gobesnet-acs-aarch64.tar.gz
       cd gobesnet-acs-aarch64
       ACS_API_TOKEN='token-unik-buatan-anda' sudo -E ./install.sh"
fi

print_generated_token
if [ "$DRY_RUN" = "1" ]; then
  log "DRY-RUN selesai. Tidak ada yang dipasang."
else
  log "Selesai. Panel: http://192.168.4.52:7557/ atau http://10.243.176.236:7557/"
  log "Pantau modem inform: journalctl -u gobesnet-acs -f"
fi
