#!/bin/zsh
# usage: run_scene.sh <scene> <light|dark> [seconds]
# Starts ReferenceUI with an empty environment and a temporary home, waits until the scene says
# it is ready and captures each window it announced by window id:
#   $REFERENCE_UI_WORK/captures/<scene>-<appearance>.png          the scene's first window
#   $REFERENCE_UI_WORK/captures/<scene>-<appearance>-<role>.png   a sheet (cut out of the first capture), a popover or another window
#   $REFERENCE_UI_WORK/captures/<scene>-<appearance>.log / .state the output and the scripted state
#   with DUMP_VIEWS=1: <scene>-<appearance>.views.txt, the NSView tree of the shown windows
# REFERENCE_UI_SIZE=WxH sets the content size of the scene's window.
set -e
source "${0:A:h}/common.sh"
scene=$1; A=$2; seconds=${3:-5}
[[ -n "$scene" && ( "$A" == light || "$A" == dark ) ]] || { echo "usage: run_scene.sh <scene> <light|dark> [seconds]"; exit 2; }
tmp=$(mktemp -d "$REFERENCE_UI_WORK/home.XXXXXX")
mkdir -p "$tmp/home" "$tmp/tmp"
out="$CAPTURES/$scene-$A"
# No network, no child process, no microphone or camera, whatever the scene does.
profile='(version 1)(allow default)(deny network-outbound (remote ip))(deny network-outbound (remote unix-socket (path-literal "/private/var/run/mDNSResponder")))(deny process-fork)(deny device-microphone)(deny device-camera)'
extra=()
[[ -n "$DUMP_VIEWS" ]] && extra+=(--dump-views "$out.views.txt")
[[ -n "$REFERENCE_UI_SIZE" ]] && extra+=(--size "$REFERENCE_UI_SIZE")
attempt=0
while true; do
attempt=$((attempt+1))
rm -f "$out".png "$out"-*.png(N) "$out.log" "$out.state" "$out.views.txt"
# The Rust probes of the same comparison activate themselves too: never while one is on screen
# (at most 20 s). REFERENCE_UI_WAIT_FOR names more processes to wait for, as a pgrep -x pattern.
for i in {1..40}; do
  pgrep -x "drawn_fields_probe|shell_blocks_probe${REFERENCE_UI_WAIT_FOR:+|$REFERENCE_UI_WAIT_FOR}" > /dev/null || break
  sleep 0.5
done
/usr/bin/env -i PATH=/usr/bin:/bin CFFIXED_USER_HOME="$tmp/home" HOME="$tmp/home" TMPDIR="$tmp/tmp/" TZ=Europe/Athens \
  REFERENCE_UI_STATE="$out.state" \
  /usr/bin/sandbox-exec -p "$profile" "$BIN" "$scene" --appearance "$A" --seconds "$seconds" $extra > "$out.log" 2>&1 &
pid=$!
for i in {1..100}; do
  grep -q '^READY' "$out.log" 2>/dev/null && break
  kill -0 $pid 2>/dev/null || break
  sleep 0.1
done
n=0
grep '^WINDOW' "$out.log" | while read -r line; do
  fields=(${=line})
  id=$fields[2]; dims=$fields[4]
  role=${${(M)fields:#role=*}#role=}; at=${${(M)fields:#at=*}#at=}; key=${(M)fields:#key=*}
  if (( n == 0 )); then
    file="$out.png"
    screencapture -x -o -l "$id" "$file"
  else
    file="$out-$role.png"
    [[ -e "$file" ]] && file="$out-$role$n.png"
    if [[ $role == sheet* || $role == popover ]]; then
      # A sheet is captured together with its window (the window server composes the pair), so
      # the sheet alone is cut out of that capture at the sheet's frame. Scale 2 is assumed.
      # The same holds for a popover: the capture of its window is the pair (wider than the
      # window where the popover reaches past it), and so is a capture by the popover's own id.
      w=${dims%x*}; h=${dims#*x}; x=${at%,*}; y=${at#*,}
      (( x < 0 )) && x=0; (( y < 0 )) && y=0
      sips -c $((h*2)) $((w*2)) --cropOffset $((y*2)) $((x*2)) "$out.png" --out "$file" > /dev/null
    else
      screencapture -x -o -l "$id" "$file"
    fi
  fi
  echo "$file  window $id $dims $key role=$role $(sips -g pixelWidth -g pixelHeight "$file" 2>/dev/null | tail -2 | awk '{print $2}' | tr '\n' ' ')"
  n=$((n+1))
done
wait $pid || { echo "FAILED $scene $A (exit $?): $(tail -3 "$out.log")"; break }
# A surface that takes the keyboard must be captured while its app is active (accent colours,
# focus ring); another app can take the front on a shared machine: try again.
if ! grep -q '^WINDOW' "$out.log" && (( attempt < 5 )); then
  echo "  no window (a panel that lost the keyboard closes itself), again"; sleep 1; continue
fi
# Lost between the announcement and the capture: a window that was key and is not any more,
# a push-to-act panel that cancelled itself, a popover that closed when the app lost the front.
if (( attempt < 5 )) && { { grep -m1 '^WINDOW' "$out.log" | grep -q ' key=true' && grep -q '^KEYWINDOW .* key=false' "$out.log" } || grep -q '^NOTE push-to-act cancelled' "$out.log" || { [[ $scene == *popover* ]] && ! grep -q 'role=popover' "$out.log" } }; then
  echo "  lost the keyboard or the popover before the capture, again"; sleep 1; continue
fi
if grep -q '^ACTIVE false expected=true' "$out.log" || { grep -q '^ACTIVE true expected=true' "$out.log" && grep -q '^KEYWINDOW .* key=false' "$out.log" }; then
  (( attempt < 5 )) && { echo "  not active and key, again"; sleep 1; continue }
  echo "NOT KEY $scene $A after $attempt attempts"
fi
break
done
grep -q '^READY' "$out.log" || echo "NOT READY $scene $A: $(tail -3 "$out.log")"
rm -rf "$tmp"
# A moment for the Rust probe of the same comparison to take its turn.
sleep 1
