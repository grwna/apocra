#!/usr/bin/env bash
# Builds and packages the Windows release binary with checksums and checksum markdown.
set -euo pipefail

usage() {
  cat >&2 <<'EOF'
usage: tools/package_release.sh [options]

options:
  --tag <tag>             release tag (defaults to $GITHUB_REF_NAME)
  --out-dir <dir>         output directory for release assets (default: dist)
  --checksums-md <path>   output path for checksums markdown (default: checksums.md)
  --no-build              skip running cargo win --locked
  -h, --help              show this help message
EOF
}

warn() {
  if [[ "${GITHUB_ACTIONS:-}" == "true" ]]; then
    echo "::warning::$1"
  else
    printf 'warning: %s\n' "$1" >&2
  fi
}

fail() {
  if [[ "${GITHUB_ACTIONS:-}" == "true" ]]; then
    echo "::error::$1"
  else
    printf 'error: %s\n' "$1" >&2
  fi
  exit 1
}

tag="${GITHUB_REF_NAME:-}"
out_dir="dist"
checksums_md="checksums.md"
do_build=1
target="${TARGET:-x86_64-pc-windows-gnu}"

while [[ $# -gt 0 ]]; do
  case "$1" in
    --tag)
      if [[ $# -lt 2 ]]; then
        usage
        exit 2
      fi
      tag="$2"
      shift 2
      ;;
    --out-dir)
      if [[ $# -lt 2 ]]; then
        usage
        exit 2
      fi
      out_dir="$2"
      shift 2
      ;;
    --checksums-md)
      if [[ $# -lt 2 ]]; then
        usage
        exit 2
      fi
      checksums_md="$2"
      shift 2
      ;;
    --no-build)
      do_build=0
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      printf 'error: unknown option: %s\n' "$1" >&2
      usage
      exit 2
      ;;
  esac
done

if [[ -z "$tag" ]]; then
  printf 'error: --tag or GITHUB_REF_NAME is required\n' >&2
  usage
  exit 2
fi

repo_root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
cd "$repo_root"

if [[ "$do_build" -eq 1 ]]; then
  cargo win --locked
fi

built="target/$target/release/apocra.exe"
if [[ ! -f "$built" ]]; then
  fail "$built does not exist"
fi
if [[ "$(head --bytes=2 "$built")" != "MZ" ]]; then
  fail "$built is not a Windows executable"
fi

# A tag can hold characters that don't belong in a file name.
version=$(printf '%s' "$tag" | tr --complement 'A-Za-z0-9._-' '-')
asset="apocra-$version-windows-x86_64.exe"
mkdir -p -- "$out_dir"
cp -- "$built" "$out_dir/$asset"
cp -- assets/fonts/OFL.txt "$out_dir/OFL.txt"

(
  cd -- "$out_dir"
  sha256sum "$asset" > SHA256SUMS.txt
  sha512sum "$asset" > SHA512SUMS.txt
  sha256sum --check SHA256SUMS.txt
  sha512sum --check SHA512SUMS.txt
)

mkdir -p -- "$(dirname -- "$checksums_md")"
{
  echo '## Verification'
  echo
  echo 'SHA-256 and SHA-512 checksums are published as the `SHA256SUMS.txt` and `SHA512SUMS.txt` release assets.'
  echo
  echo 'To check your download in PowerShell, compare this with the value in `SHA256SUMS.txt`:'
  echo
  echo '```powershell'
  echo "(Get-FileHash $asset -Algorithm SHA256).Hash.ToLower()"
  echo '```'
  echo
  echo 'The binary is not code-signed, so Windows SmartScreen may warn when it first runs.'
} > "$checksums_md"

declared=$(cargo metadata --no-deps --locked --format-version 1 |
  python3 -c 'import json, sys; packages = json.load(sys.stdin)["packages"]; print(next(p["version"] for p in packages if p["name"] == "apocra-win"))')
if [[ "${tag#v}" != "$declared" ]]; then
  warn "The tag $tag doesn't match version $declared in Cargo.toml"
fi
