#!/bin/zsh
# usage: run_rust.sh light|dark  -> shots/rust-<appearance>.png and .log
set -e
source "${0:A:h}/common.sh"
A=$1
GALLERY_APPEARANCE=$A GALLERY_SECONDS=6 "$RUST_GALLERY" > "$DESIGN_GALLERY_WORK/shots/rust-$A.log" 2>&1 &
sleep 3.5
id=$(grep '^WINDOW' "$DESIGN_GALLERY_WORK/shots/rust-$A.log" | awk '{print $2}')
screencapture -x -o -l $id "$DESIGN_GALLERY_WORK/shots/rust-$A.png"
wait
echo "rust-$A window $id $(sips -g pixelWidth -g pixelHeight "$DESIGN_GALLERY_WORK/shots/rust-$A.png" | tail -2 | tr '\n' ' ')"
