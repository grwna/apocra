#!/usr/bin/env bash
set -euo pipefail

repo=$(pwd)
script_dir=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
POWERSHELL=/mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe
win_temp=$("$POWERSHELL" -NoProfile -Command '[IO.Path]::GetTempPath()' < /dev/null | tr -d '\r')
work_win="${win_temp}apocra-demo"
work=$(wslpath -u "$work_win")

rm -rf "$work"
mkdir -p "$work"
cp "$repo/target/x86_64-pc-windows-gnu/release/apocra.exe" "$script_dir/demo.ps1" "$work/"

"$POWERSHELL" -NoProfile -STA -ExecutionPolicy Bypass \
    -File "$work_win\\demo.ps1" \
    -Exe "$work_win\\apocra.exe" \
    -OutDir "$work_win\\frames" < /dev/null

demo_dir="$repo/assets/demo"
rm -rf "$demo_dir"
mkdir -p "$demo_dir"
cp -r "$work/frames" "$demo_dir/frames"

for seg in main tray; do
    (
        cd "$demo_dir/frames/$seg"
        ffmpeg -y -loglevel warning -f concat -safe 0 -i concat.txt \
            -vf "fps=30,format=yuv420p" -c:v libx264 -preset slow -crf 8 \
            -movflags +faststart "$demo_dir/apocra-$seg.mp4"
        ffmpeg -y -loglevel warning -i "$demo_dir/apocra-$seg.mp4" \
            -vf "fps=15,split[s0][s1];[s0]palettegen=stats_mode=diff[p];[s1][p]paletteuse=dither=sierra2_4a" \
            "$demo_dir/apocra-$seg.gif"
    )
done
ls -lh "$demo_dir"/apocra-*.mp4 "$demo_dir"/apocra-*.gif