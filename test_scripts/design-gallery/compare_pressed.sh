#!/bin/zsh
# usage: compare_pressed.sh light|dark
# Captures the Swift gallery once per "pressed" cell (the gallery presses its own button in
# process, with an NSEvent it hands to its own window: no synthetic system events) and compares
# that cell with the Rust capture.
source "${0:A:h}/common.sh"
A=$1
for i in $(grep '^cell' "$SPEC" | grep -n 'pressed' | cut -d: -f1); do
  idx=$((i-1))
  "$HERE/run_swift.sh" $A $idx > /dev/null
  python3 -I "$HERE/imgtool.py" compare "$DESIGN_GALLERY_WORK/shots/swift-$A-press$idx.png" "$DESIGN_GALLERY_WORK/shots/rust-$A.png" "$SPEC" --only $idx | grep -E "^ *$idx "
done
