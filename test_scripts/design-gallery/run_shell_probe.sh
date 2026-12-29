#!/bin/zsh
# usage: run_shell_probe.sh <probe> light|dark
# Runs one probe of crates/untype/examples/shell_blocks_probe.rs (menu-context, menu-popup,
# menu-pulldown, sheet-own, sheet-dialog, popover, panel-open, panel-save, text), captures the
# windows it names (lines "CAPTURE <name> <window id>") into
# $DESIGN_GALLERY_WORK/shell/<probe>-<appearance>-<name>.png and prints its RESULT lines.
# Waits while the reference harness (ReferenceUI) shows a window.
: "${DESIGN_GALLERY_WORK:?set DESIGN_GALLERY_WORK to a work folder on the local disk}"
: "${CARGO_TARGET_DIR:?set CARGO_TARGET_DIR to the cargo target folder (see .cargo/config.toml)}"
P=$1; A=$2
OUT="$DESIGN_GALLERY_WORK/shell"; mkdir -p "$OUT"
LOG="$OUT/$P-$A.log"
for i in {1..6000}; do pgrep -x ReferenceUI > /dev/null || break; sleep 0.02; done
PROBE=$P PROBE_APPEARANCE=$A "$CARGO_TARGET_DIR/debug/examples/shell_blocks_probe" > "$LOG" 2>&1 &
pid=$!
seen=0
while kill -0 $pid 2> /dev/null; do
  n=$(grep -c '^CAPTURE' "$LOG")
  while (( n > seen )); do
    seen=$((seen+1))
    line=$(grep '^CAPTURE' "$LOG" | sed -n "${seen}p")
    name=$(echo $line | awk '{print $2}'); id=$(echo $line | awk '{print $3}')
    sleep 0.3
    screencapture -x -o -l $id "$OUT/$P-$A-$name.png" 2> /dev/null
  done
  sleep 0.1
done
grep -E '^(RESULT|DONE)|panicked|error' "$LOG"
