#!/usr/bin/env bash
# Builds the Windows exe from WSL and runs the end-to-end test on the Windows
# side. Screenshots go to the directory given as $1 (default: target/e2e-shots).
set -euo pipefail
cd "$(dirname "$0")/../.."

POWERSHELL=/mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe
shots=$(realpath -m "${1:-target/e2e-shots}")

cargo win
win_temp=$("$POWERSHELL" -NoProfile -Command '[IO.Path]::GetTempPath()' < /dev/null | tr -d '\r')
work_win="${win_temp}apocra-e2e"
work=$(wslpath -u "$work_win")
mkdir -p "$work"
cp target/x86_64-pc-windows-gnu/release/apocra.exe tests/e2e/e2e.ps1 "$work/"

set +e
"$POWERSHELL" -NoProfile -STA -ExecutionPolicy Bypass -File "$work_win\\e2e.ps1" \
    -Exe "$work_win\\apocra.exe" -OutDir "$work_win\\shots" < /dev/null
status=$?
set -e

rm -rf "$shots"
mkdir -p "$shots"
cp "$work"/shots/*.png "$shots/" 2>/dev/null || true
echo "Screenshots: $shots"
exit "$status"
