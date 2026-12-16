#!/usr/bin/env bash
# Backup harian SQLite ACS Gobes Net. Simpan 14 hari.
# Hanya menghapus backup dengan pola nama gobesnet-acs-*.db di folder backup.
set -euo pipefail

DB="${ACS_DB:-/opt/gobesnet-acs/data/gobesnet-acs.db}"
BACKUP_DIR="${ACS_BACKUP_DIR:-/opt/gobesnet-acs/backups}"
KEEP_DAYS="${ACS_BACKUP_KEEP_DAYS:-14}"

mkdir -p "$BACKUP_DIR"

if [ ! -f "$DB" ]; then
  echo "Database belum ada: $DB — backup dilewati." >&2
  exit 0
fi

stamp="$(date +%Y%m%d-%H%M%S)"
dest="$BACKUP_DIR/gobesnet-acs-$stamp.db"
tmp="$dest.tmp"

# VACUUM INTO membuat salinan konsisten walau ACS sedang jalan.
if command -v sqlite3 >/dev/null 2>&1; then
  sqlite3 "$DB" "VACUUM INTO '$tmp';"
else
  # Cadangan: salin file (SQLite WAL/journal ikut bila ada).
  cp -a "$DB" "$tmp"
  [ -f "$DB-wal" ] && cp -a "$DB-wal" "$tmp-wal" || true
  [ -f "$DB-shm" ] && cp -a "$DB-shm" "$tmp-shm" || true
fi
mv "$tmp" "$dest"
chmod 600 "$dest"
echo "Backup tersimpan: $dest"

# Retensi: hanya pola nama backup kita sendiri.
find "$BACKUP_DIR" -maxdepth 1 -type f -name 'gobesnet-acs-*.db' \
  -mtime +"$KEEP_DAYS" -print -delete
