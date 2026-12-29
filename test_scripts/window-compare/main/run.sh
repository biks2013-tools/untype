#!/bin/zsh
# usage: run.sh <scene> light|dark
# Runs one scene of crates/untype/examples/main_window_scenes.rs in a temporary home with an empty
# environment and captures its window by window id into $MAIN_COMPARE_WORK/<scene>-<appearance>.png
# (with -sheet.png / -sheet2.png cut out of it, as the reference harness does). `probe`: only runs.
# Takes the screen lock for the scene. Repeats (up to 4 times) when the window was not key.
: "${MAIN_COMPARE_WORK:=$HOME/.cache/untype-2/main-compare}"
: "${CARGO_TARGET_DIR:=$HOME/.cache/untype-2/target}"
here="${0:A:h}"
if [[ -z "$MAIN_COMPARE_LOCKED" ]]; then
  MAIN_COMPARE_LOCKED=1 exec "$here/../../with-screen.sh" "$0" "$@"
fi
scene=$1; A=$2
mkdir -p "$MAIN_COMPARE_WORK"
out="$MAIN_COMPARE_WORK/$scene-$A"
BIN="$CARGO_TARGET_DIR/debug/examples/main_window_scenes"
# No network, no child process, no microphone or camera, whatever the scene does.
profile='(version 1)(allow default)(deny network-outbound (remote ip))(deny network-outbound (remote unix-socket (path-literal "/private/var/run/mDNSResponder")))(deny process-fork)(deny device-microphone)(deny device-camera)'
for attempt in 1 2 3 4; do
  # Never leave an older picture behind: it would be compared as if it were this one.
  rm -f "$out.png" "$out"-sheet*.png(N)
  tmp=$(mktemp -d "$MAIN_COMPARE_WORK/home.XXXXXX"); mkdir -p "$tmp/home" "$tmp/tmp"
  /usr/bin/env -i PATH=/usr/bin:/bin CFFIXED_USER_HOME="$tmp/home" HOME="$tmp/home" TMPDIR="$tmp/tmp/" TZ=Europe/Athens ${METRICS:+METRICS=1} \
    SCENE="$scene" SCENE_APPEARANCE="$A" /usr/bin/sandbox-exec -p "$profile" "$BIN" > "$out.log" 2>&1 &
  pid=$!
  if [[ $scene != probe* ]]; then
    for i in {1..120}; do
      grep -q '^CAPTURE' "$out.log" 2>/dev/null && break
      kill -0 $pid 2>/dev/null || break
      sleep 0.1
    done
    id=$(awk '/^CAPTURE/{print $3; exit}' "$out.log")
    [[ -n "$id" ]] && screencapture -x -o -l "$id" "$out.png"
  fi
  wait $pid
  rm -rf "$tmp"
  [[ $scene == probe* ]] && { cat "$out.log"; exit }
  grep -q '^HELD true' "$out.log" && [[ -s "$out.png" ]] && break
  echo "  $scene $A was not key or not captured, again"
  sleep 0.5
done
[[ -s "$out.png" ]] || { echo "NO CAPTURE $scene $A"; exit 1 }
cut_sheet() { sips -c $(($4*2)) $(($3*2)) --cropOffset $(($2*2)) $(($1*2)) "$out.png" --out "$5" > /dev/null }
case $scene in
  main-onboarding) cut_sheet 210 60 760 640 "$out-sheet.png" ;;
  onboarding-credentials) cut_sheet 50 0 760 640 "$out-sheet.png"; cut_sheet 120 40 620 560 "$out-sheet2.png" ;;
  onboarding-*) cut_sheet 50 0 760 640 "$out-sheet.png" ;;
  credentials*) cut_sheet 120 40 620 560 "$out-sheet.png" ;;
esac
grep -vE '^$' "$out.log" | grep -v '^CAPTURE\|^HELD true'
