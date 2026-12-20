#!/usr/bin/env bash
# Runs the formatting, lint, test and Windows build checks locally and in CI.
set -euo pipefail

usage() {
  cat >&2 <<'EOF'
usage: tools/check.sh <mode>

modes:
  fmt   run cargo fmt --check
  all   run fmt, both clippy commands, the tests and the Windows build
EOF
}

step() {
  printf '==> %s\n' "$*"
  if ! "$@"; then
    printf 'FAILED: %s\n' "$*" >&2
    exit 1
  fi
}

require_windows_toolchain() {
  if ! command -v x86_64-w64-mingw32-gcc >/dev/null 2>&1; then
    cat >&2 <<'EOF'
error: mingw-w64 (x86_64-w64-mingw32-gcc) is not installed.
Install it with: sudo apt-get install gcc-mingw-w64-x86-64
EOF
    exit 1
  fi

  if ! command -v rustup >/dev/null 2>&1; then
    cat >&2 <<'EOF'
error: rustup is not installed, so the x86_64-pc-windows-gnu target cannot be checked.
Install rustup, then add the target with: rustup target add x86_64-pc-windows-gnu
EOF
    exit 1
  fi

  if ! rustup target list --installed | grep -qx x86_64-pc-windows-gnu; then
    cat >&2 <<'EOF'
error: the x86_64-pc-windows-gnu Rust target is not installed.
Install it with: rustup target add x86_64-pc-windows-gnu
EOF
    exit 1
  fi
}

if [[ $# -ne 1 ]]; then
  usage
  exit 2
fi

repo_root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
cd "$repo_root"

case "$1" in
  fmt)
    step cargo fmt --check
    ;;
  all)
    require_windows_toolchain
    step cargo fmt --check
    step cargo clippy --all-targets -- -D warnings
    step cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnu -- -D warnings
    step cargo test --locked
    step cargo win --locked
    ;;
  *)
    usage
    exit 2
    ;;
esac
