#!/bin/zsh
# usage: compare.sh light|dark [imgtool compare options, e.g. --only 72]
# Compares the two captures cell by cell (run_swift.sh and run_rust.sh first).
source "${0:A:h}/common.sh"
A=$1; shift
python3 -I "$HERE/imgtool.py" compare "$DESIGN_GALLERY_WORK/shots/swift-$A.png" "$DESIGN_GALLERY_WORK/shots/rust-$A.png" "$SPEC" "$@"
