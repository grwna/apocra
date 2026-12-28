#!/usr/bin/env bash
# Tests the Windows build on Linux, under Wine.
#
#   bash tests/e2e/run-wine.sh                    everything, about 12 minutes
#   bash tests/e2e/run-wine.sh profiles           one part, about a minute
#   bash tests/e2e/run-wine.sh --list             the parts
#   bash tests/e2e/run-wine.sh --exe old.exe main  test another build
#   bash tests/e2e/run-wine.sh --dpi 144 settings  at 150% scale
#
# Each run gets its own Wine prefix and X display, so its registry, %APPDATA%
# and clipboard are its own. Your desktop, ~/.wine and profiles are not touched.
# Logs and screenshots go to target/e2e-wine (or --out).
#
# A pass under Wine is not a pass on Windows: see
# docs/apocra-docs/implement-artifacts/test-environment.md
#
# Needs: wine, Xvfb, mutter, dbus-run-session, script (util-linux), gcc,
# mingw-w64, and the Rust target x86_64-pc-windows-gnu. PowerShell for Windows is
# fetched into target/test-tools with micromamba on first use, or set APOCRA_PWSH to a pwsh.exe.
set -euo pipefail

repo=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)
here="$repo/tests/e2e"
target=x86_64-pc-windows-gnu
pwsh_version=7.5.4
script_parts=(main import profiles settings generator)
other_parts=(unit rename storm)

usage() {
  sed -n '2,/^set -euo/p' "${BASH_SOURCE[0]}" | sed '$d; s/^# \{0,1\}//'
}

list() {
  cat <<'EOF'
unit      the test suite as Windows executables
rename    the Linux suite, with Windows' rule that open files can't be moved
storm     messages sent into the middle of a copy
main      e2e.ps1: everything from before profiles (about 4 minutes)
import    e2e.ps1: CSV import by keyboard
profiles  e2e.ps1: profiles, and their edge cases
settings  e2e.ps1: lock with Windows, startup entry, compact rows
generator e2e.ps1: password generator, options overlay, unsaved password
EOF
}

die() {
  printf 'error: %s\n' "$*" >&2
  exit 2
}

need() {
  command -v "$1" >/dev/null 2>&1 || die "$1 is not installed ($2)"
}

exe=""
out=""
dpi=96
parts=()
while (($#)); do
  case "$1" in
    --exe) exe=${2:?--exe needs a path}; shift ;;
    --out) out=${2:?--out needs a path}; shift ;;
    --dpi) dpi=${2:?--dpi needs 96, 144 or 192}; shift ;;
    --list) list; exit 0 ;;
    -h | --help) usage; exit 0 ;;
    all) parts+=("${other_parts[@]}" "${script_parts[@]}") ;;
    unit | rename | storm | main | import | profiles | settings | generator) parts+=("$1") ;;
    *) die "unknown part or option: $1 (see --list)" ;;
  esac
  shift
done
((${#parts[@]})) || parts=("${other_parts[@]}" "${script_parts[@]}")
[[ $dpi =~ ^(96|144|192)$ ]] || die "--dpi must be 96, 144 or 192"

wanted() {
  local part
  for part in "${parts[@]}"; do
    [[ $part == "$1" ]] && return 0
  done
  return 1
}

script_selection=()
for part in "${script_parts[@]}"; do
  if wanted "$part"; then script_selection+=("$part"); fi
done

[[ -z $exe ]] || exe=$(realpath -e "$exe")
out=$(realpath -m "${out:-$repo/target/e2e-wine}")
mkdir -p "$out"
cd "$repo"

need wine "the Windows compatibility layer"
need Xvfb "package xvfb"
need cargo "rustup"
target_lib=$(rustc --print target-libdir --target "$target" 2>/dev/null || true)
[[ -d $target_lib ]] ||
  die "Rust has no $target. Run: rustup target add $target (and put rustup's cargo first on PATH)"

work=$(mktemp -d "${TMPDIR:-/tmp}/apocra-wine.XXXXXX")
export WINEPREFIX="$work/prefix" WINEDEBUG=-all
unset WAYLAND_DISPLAY
display_pid=""
wm_pid=""

# shellcheck disable=SC2317 # called by the trap
cleanup() {
  wineserver -k >/dev/null 2>&1 || true
  [[ -z $wm_pid ]] || kill -- "-$wm_pid" 2>/dev/null || true
  [[ -z $display_pid ]] || kill "$display_pid" 2>/dev/null || true
  wait 2>/dev/null || true
  rm -rf "$work"
}
trap cleanup EXIT
trap 'exit 130' INT TERM

start_display() {
  local size=1600x1100x24
  ((dpi == 96)) || size=2400x1500x24
  Xvfb -displayfd 3 -screen 0 "$size" -nolisten tcp 3>"$work/display" >"$out/xvfb.log" 2>&1 &
  display_pid=$!
  for _ in $(seq 100); do
    [[ -s $work/display ]] && break
    sleep 0.1
  done
  # Never fall back to the caller's display: the tests use the clipboard.
  [[ -s $work/display ]] || die "Xvfb did not start (see $out/xvfb.log)"
  DISPLAY=":$(tr -d '[:space:]' <"$work/display")"
  export DISPLAY
}

start_wine() {
  WINEDLLOVERRIDES="mscoree,mshtml=" timeout 180 wineboot -i >"$out/wineboot.log" 2>&1 ||
    die "wineboot failed (see $out/wineboot.log)"
  # A fresh prefix has no theme key, and a console too narrow for the log checks.
  wine reg add 'HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize' \
    /v AppsUseLightTheme /t REG_DWORD /d 1 /f >/dev/null 2>&1
  wine reg add 'HKCU\Console' /v ScreenBufferSize /t REG_DWORD /d 0x0BB800C8 /f >/dev/null 2>&1
  wine reg add 'HKCU\Control Panel\Desktop' /v LogPixels /t REG_DWORD /d "$dpi" /f >/dev/null 2>&1
  wineserver -k >/dev/null 2>&1 || true
  wineserver -w
}

start_window_manager() {
  need mutter "popup activation needs a window manager"
  need dbus-run-session "package dbus"
  setsid dbus-run-session -- mutter --x11 --sm-disable "--display=$DISPLAY" >"$out/mutter.log" 2>&1 &
  wm_pid=$!
  sleep 4
}

find_pwsh() {
  if [[ -n ${APOCRA_PWSH:-} ]]; then
    [[ -f $APOCRA_PWSH ]] || die "APOCRA_PWSH is not a file: $APOCRA_PWSH"
    printf '%s\n' "$APOCRA_PWSH"
    return
  fi
  local cache="$repo/target/test-tools/pwsh-$pwsh_version"
  if [[ ! -f $cache/powershell/pwsh.exe ]]; then
    need micromamba "or set APOCRA_PWSH to a Windows pwsh.exe"
    echo "    fetching PowerShell $pwsh_version for Windows" >&2
    MAMBA_ROOT_PREFIX="${cache%/*}/mamba" micromamba create -y -p "$cache" --platform win-64 \
      -c conda-forge --override-channels --no-deps "powershell=$pwsh_version" >"$out/pwsh-install.log" 2>&1 ||
      die "could not fetch PowerShell (see $out/pwsh-install.log)"
  fi
  printf '%s\n' "$cache/powershell/pwsh.exe"
}

failed=0
report() {
  if [[ $2 == 0 ]]; then
    printf '==> %-8s pass\n' "$1"
  else
    printf '==> %-8s FAIL  (%s)\n' "$1" "$3"
    failed=1
  fi
}

run_unit() {
  local status=0
  CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUNNER=wine \
    cargo test --locked --workspace --target "$target" >"$out/unit.log" 2>&1 || status=$?
  awk '/^test result:/ { n += $4 } END { printf "    %d tests\n", n }' "$out/unit.log"
  report unit "$status" "$out/unit.log"
}

run_rename() {
  need gcc "build-essential"
  local status=0 binary
  gcc -shared -fPIC -o "$work/windows_rename.so" "$here/wine/windows_rename.c" -ldl
  cargo test --locked --no-run >"$out/rename-build.log" 2>&1 || {
    report rename 1 "$out/rename-build.log"
    return
  }
  : >"$out/rename.log"
  while IFS= read -r binary; do
    LD_PRELOAD="$work/windows_rename.so" "$binary" --test-threads=1 >>"$out/rename.log" 2>&1 || status=1
  done < <(sed -n 's/^ *Executable .* (\(.*\))$/\1/p' "$out/rename-build.log")
  grep -q '^test result:' "$out/rename.log" || status=1
  awk '/^test result:/ { n += $4 } END { printf "    %d tests\n", n }' "$out/rename.log"
  report rename "$status" "$out/rename.log"
}

run_storm() {
  need x86_64-w64-mingw32-gcc "package gcc-mingw-w64-x86-64"
  local status=0 c="$WINEPREFIX/drive_c/storm"
  mkdir -p "$c"
  x86_64-w64-mingw32-gcc -municode -O1 -o "$c/storm.exe" "$here/wine/message_storm.c"
  cp "$exe" "$c/apocra.exe"
  timeout 360 wine "$c/storm.exe" 'C:\storm\apocra.exe' 'C:\storm\result.txt' >"$out/storm-tty.log" 2>&1 || status=$?
  if [[ -f $c/result.txt ]]; then
    tr -d '\r' <"$c/result.txt" >"$out/storm.log"
    grep '^FAIL' "$out/storm.log" | sed 's/^/    /' || true
    tail -n 1 "$out/storm.log" | sed 's/^/    /'
  else
    status=1
  fi
  report storm "$status" "$out/storm.log"
  wineserver -k >/dev/null 2>&1 || true
  wineserver -w
}

run_script() {
  need script "package bsdutils"
  local pwsh selection c="$WINEPREFIX/drive_c/e2e" status=0
  pwsh=$(find_pwsh)
  start_window_manager
  mkdir -p "$c/shots"
  cp "$exe" "$c/apocra.exe"
  cp "$here/e2e.ps1" "$c/e2e.ps1"
  selection=$(IFS=,; echo "${script_selection[*]}")
  # PowerShell under Wine prints nothing to a pipe, so it writes to a file.
  cat >"$c/wrap.ps1" <<EOF
try {
    & C:\\e2e\\e2e.ps1 -Exe C:\\e2e\\apocra.exe -OutDir C:\\e2e\\shots -Wine -Only '$selection' *>&1 |
        ForEach-Object { Add-Content -Path C:\\e2e\\out.txt -Value "\$_" -Encoding utf8 }
} catch {
    Add-Content -Path C:\\e2e\\out.txt -Value "  FAIL  harness: \$_"
}
Add-Content -Path C:\\e2e\\out.txt -Value 'HARNESS-DONE'
EOF
  # script gives it the terminal it insists on.
  (cd "$c" && timeout 1500 script -qec \
    "wine '$pwsh' -NoProfile -NonInteractive -STA -ExecutionPolicy Bypass -File 'C:\\e2e\\wrap.ps1'" \
    /dev/null) >"$out/e2e-tty.log" 2>&1 || true

  rm -rf "$out/shots"
  cp -r "$c/shots" "$out/shots"
  : >"$out/e2e.log"
  [[ ! -f $c/out.txt ]] || tr -d '\r' <"$c/out.txt" >"$out/e2e.log"

  local passed known=0 line pattern match
  local -a patterns
  mapfile -t patterns < <(grep -vE '^(#|$)' "$here/wine/known-failures.txt")
  passed=$(grep -c '^  ok ' "$out/e2e.log" || true)
  while IFS= read -r line; do
    match=""
    for pattern in "${patterns[@]}"; do
      [[ $line == *"$pattern"* ]] && match=yes
    done
    if [[ -n $match ]]; then
      known=$((known + 1))
    else
      printf '    %s\n' "$line"
      status=1
    fi
  done < <(grep '^  FAIL ' "$out/e2e.log" || true)
  grep -q '^HARNESS-DONE' "$out/e2e.log" || {
    echo "    the script did not finish"
    status=1
  }
  ((passed > 0)) || status=1
  printf '    %s: %d passed, %d known Wine failures\n' "$selection" "$passed" "$known"
  report e2e "$status" "$out/e2e.log"
}

start_display
start_wine

if wanted storm || ((${#script_selection[@]})); then
  if [[ -z $exe ]]; then
    cargo win --locked >"$out/build.log" 2>&1 || die "cargo win failed (see $out/build.log)"
    exe="${CARGO_TARGET_DIR:-$repo/target}/$target/release/apocra.exe"
  fi
fi

if wanted unit; then run_unit; fi
if wanted rename; then run_rename; fi
if wanted storm; then run_storm; fi
if ((${#script_selection[@]})); then run_script; fi

echo "Logs and screenshots: $out"
exit "$failed"
