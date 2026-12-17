#!/usr/bin/env bash
# Simulasi update satu klik: sukses / SHA gagal / health gagal->rollback.
# Repo GitHub diganti repo git lokal; health diganti stub curl di PATH.
set -uo pipefail
APP="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
FAIL=0
check() { # nama kondisi...
  local name="$1"; shift
  if "$@"; then echo "  lulus: $name"; else echo "  GAGAL: $name"; FAIL=1; fi
}

setup_case() { # dir mode(sukses|sha|health)
  local dir="$1" mode="$2"
  mkdir -p "$dir/repo/dist" "$dir/prefix/data" "$dir/bin"
  echo "binary-lama" > "$dir/prefix/gobesnet-acs"
  echo "db" > "$dir/prefix/data/gobesnet-acs.db"
  echo "minta" > "$dir/prefix/data/update-request"
  echo "arsip-baru" > "$dir/repo/dist/gobesnet-acs-aarch64.tar.gz"
  local sha; sha="$(sha256sum "$dir/repo/dist/gobesnet-acs-aarch64.tar.gz" | awk '{print $1}')"
  [ "$mode" = sha ] && sha="0000000000000000000000000000000000000000000000000000000000000000"
  cat > "$dir/repo/quick-install.sh" <<EOF
#!/usr/bin/env bash
ARCHIVE_SHA256="$sha"
echo "binary-baru" > "$dir/prefix/gobesnet-acs"
echo quick-install-jalan
EOF
  git -C "$dir/repo" init -q -b main
  git -C "$dir/repo" add -A
  git -C "$dir/repo" -c user.email=t@t -c user.name=t commit -qm x
  if [ "$mode" = health ]; then
    printf '#!/bin/sh\necho "{\\"ok\\":false}"\n' > "$dir/bin/curl"
  else
    printf '#!/bin/sh\necho "{\\"ok\\":true}"\n' > "$dir/bin/curl"
  fi
  printf '#!/bin/sh\necho "systemctl $*" >> "%s/systemctl.log"\n' "$dir" > "$dir/bin/systemctl"
  chmod +x "$dir/bin/curl" "$dir/bin/systemctl"
}

run_case() { # dir
  local dir="$1"
  PATH="$dir/bin:$PATH" \
  ACS_UPDATE_SKIP_ROOT_CHECK=1 \
  ACS_UPDATE_PREFIX="$dir/prefix" \
  ACS_UPDATE_REPO_URL="$dir/repo" \
  ACS_UPDATE_SYSTEMCTL="$dir/bin/systemctl" \
    bash "$APP/deploy/update.sh" >/dev/null 2>&1
  echo $?
}

for round in 1 2 3; do
  echo "Putaran $round"
  base="$(mktemp -d)"

  setup_case "$base/sukses" sukses
  code="$(run_case "$base/sukses")"
  check "sukses kode 0" [ "$code" = 0 ]
  check "sukses status berhasil" grep -q '^state=berhasil' "$base/sukses/prefix/update-status.txt"
  check "sukses binary baru" grep -q binary-baru "$base/sukses/prefix/gobesnet-acs"
  check "sukses pemicu terhapus" [ ! -e "$base/sukses/prefix/data/update-request" ]
  check "sukses log ada" grep -q 'UPDATE\|berhasil' "$base/sukses/prefix/update.log"

  setup_case "$base/sha" sha
  code="$(run_case "$base/sha")"
  check "sha kode gagal" [ "$code" != 0 ]
  check "sha status gagal" grep -q '^state=gagal' "$base/sha/prefix/update-status.txt"
  check "sha binary lama utuh" grep -q binary-lama "$base/sha/prefix/gobesnet-acs"

  setup_case "$base/health" health
  code="$(run_case "$base/health")"
  check "health kode gagal" [ "$code" != 0 ]
  check "health status rollback" grep -q '^state=rollback' "$base/health/prefix/update-status.txt"
  check "health binary lama pulih" grep -q binary-lama "$base/health/prefix/gobesnet-acs"
  check "health service direstart" grep -q 'restart gobesnet-acs' "$base/health/systemctl.log"

  rm -rf "$base"
done
[ "$FAIL" = 0 ] && echo "UPDATE TEST SEMUA LULUS" || echo "UPDATE TEST ADA GAGAL"
exit "$FAIL"
