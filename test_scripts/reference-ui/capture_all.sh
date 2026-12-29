#!/bin/zsh
# usage: capture_all.sh [light|dark|both] [scene-prefix]
# Captures every scene (or those whose name starts with the prefix) in light and dark into
# $REFERENCE_UI_WORK/captures/ and writes captures/INDEX.txt (file, pixel size, scene summary).
source "${0:A:h}/common.sh"
which=${1:-both}; prefix=$2
[[ $which == both ]] && appearances=(light dark) || appearances=($which)
"$BIN" --list | while IFS=$'\t' read -r scene summary; do
  [[ -n "$prefix" && "$scene" != "$prefix"* ]] && continue
  for A in $appearances; do
    DUMP_VIEWS=1 "$HERE/run_scene.sh" "$scene" "$A" "${REFERENCE_UI_SECONDS:-5}" < /dev/null
  done
done
{
  "$BIN" --list | while IFS=$'\t' read -r scene summary; do
    for f in "$CAPTURES/$scene"-(light|dark)*.png(N); do
      echo "${f:t}\t$(sips -g pixelWidth -g pixelHeight "$f" | tail -2 | awk '{print $2}' | tr '\n' ' ')\t$summary"
    done
  done
} > "$CAPTURES/INDEX.txt"
echo "$(wc -l < "$CAPTURES/INDEX.txt") captures listed in $CAPTURES/INDEX.txt"
