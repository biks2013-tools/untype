#!/bin/zsh
# usage: compare.sh <scene> <light|dark>
# Compares a capture of run_scene.sh with the reference capture, region by region, each region also
# at small shifts. Prints one line with `group max/mean/>8 %` for the whole pane, the whole sidebar and
# every group, then the regions whose mean is above LIMIT (default 1.6). All regions are in
# $WORK/<scene>-<appearance>.txt. The regions files are made from the view dumps when missing.
here="${0:A:h}"
WORK=${WORK:-$HOME/.cache/untype-2/settings-compare}
REF=${REF:-$HOME/.cache/untype-2/reference-ui/captures}
scene=$1; A=$2; out="$WORK/$scene-$A"
regions="$here/$scene.regions"
[[ -s "$regions" ]] || python3 -I "$here/regions_from_dump.py" "$REF/$scene-light.views.txt" > "$regions"
grep -v whole "$regions" > "$out.elements"
tool() { for i in 1 2 3; do python3 "$here/../../design-gallery/regions.py" compare "$REF/$scene-$A.png" "$out.png" "$@" 2> /dev/null && return; sleep 1; done; echo "FAILED"; }
tool "$out.elements" --shift > "$out.txt"
tool "$regions" --only whole-pane,whole-sidebar > "$out.whole.txt"
rm -f "$out.elements"
echo "$scene $A: $(awk '/^whole-/ {printf "%s %s/%s/%s  ", $1, $3, $4, $5}' "$out.whole.txt")$(awk '/^group /{on=1; next} on && NF {printf "%s %s/%s/%s  ", $1, $3, $4, $5}' "$out.txt")"
awk -v limit="${LIMIT:-1.6}" '/^group /{exit} NF >= 7 && $4 + 0 > limit && $3 ~ /^[0-9]+$/ {print "     " $0}' "$out.txt"
exit 0
