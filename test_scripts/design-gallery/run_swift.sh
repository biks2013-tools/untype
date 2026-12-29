#!/bin/zsh
# usage: run_swift.sh light|dark [press-cell-index]  -> shots/swift-<appearance>[-press<i>].png and .log
set -e
source "${0:A:h}/common.sh"
A=$1; P=$2
name=swift-$A${P:+-press$P}
export GALLERY_SPEC="$SPEC"
[[ -n "$P" ]] && export GALLERY_PRESS=$P
GALLERY_APPEARANCE=$A GALLERY_SECONDS=6 "$DESIGN_GALLERY_WORK/swift-gallery/.build/debug/Gallery" > "$DESIGN_GALLERY_WORK/shots/$name.log" 2>&1 &
sleep 3.5
id=$(grep '^WINDOW' "$DESIGN_GALLERY_WORK/shots/$name.log" | awk '{print $2}')
screencapture -x -o -l $id "$DESIGN_GALLERY_WORK/shots/$name.png"
wait
echo "$name window $id $(sips -g pixelWidth -g pixelHeight "$DESIGN_GALLERY_WORK/shots/$name.png" | tail -2 | tr '\n' ' ')"
