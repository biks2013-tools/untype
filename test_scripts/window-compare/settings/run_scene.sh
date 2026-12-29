#!/bin/zsh
# usage: run_scene.sh <scene> <light|dark>
# Runs one scene of crates/untype/examples/settings_scenes.rs in a new temporary home with an empty
# environment and captures its window by window id into $WORK/<scene>-<appearance>.png (WORK:
# ~/.cache/untype-2/settings-compare). The scenes `behaviour` and `window` print their checks.
# SLOW=<n>: the behaviour script waits n times longer (a busy machine draws late).
# Start it through ../../with-screen.sh.
set -e
scene=$1; A=$2
[[ -n "$scene" && ( "$A" == light || "$A" == dark ) ]] || { echo "usage: run_scene.sh <scene> <light|dark>"; exit 2; }
WORK=${WORK:-$HOME/.cache/untype-2/settings-compare}; mkdir -p "$WORK"
# BIN: another copy of the example (a build of all examples without `ui-settings` replaces the one
# in the target folder by a stub).
BIN="${BIN:-${CARGO_TARGET_DIR:-$HOME/.cache/untype-2/target}/debug/examples/settings_scenes}"
out="$WORK/$scene-$A"
for attempt in 1 2 3 4; do
  tmp=$(mktemp -d "${TMPDIR:-/tmp}/untype-settings.XXXXXX")
  rm -f "$out.png"; : > "$out.log"
  /usr/bin/env -i PATH=/usr/bin:/bin CFFIXED_USER_HOME="$tmp" HOME="$tmp" TMPDIR="$tmp/" TZ=Europe/Athens \
    SCENE="$scene" SCENE_APPEARANCE="$A" SLOW="${SLOW:-1}" "$BIN" > "$out.log" 2>&1 &
  pid=$!
  while kill -0 $pid 2> /dev/null; do
    id=$(awk '/^CAPTURE/ {print $3; exit}' "$out.log")
    [[ -n "$id" ]] && { sleep 0.25; screencapture -x -o -l "$id" "$out.png" || true; break }
    sleep 0.05
  done
  wait $pid || true
  rm -rf "$tmp"
  # Another app may have taken the front: a window that should be key was not.
  if [[ $scene == behaviour || $scene == window ]]; then break; fi
  if [[ -f "$out.png" ]] && { [[ $scene == *inactive* ]] || ! grep -q '^NOTE key=false' "$out.log" }; then break; fi
  echo "  not key, again"; sleep 1
done
grep -E '^(NOTE|PASS|FAIL|DONE|     )|panicked|error' "$out.log" || true
