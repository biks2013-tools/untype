#!/bin/zsh
# usage: compare.sh <scene> light|dark [--shift]
# Compares the capture run.sh made with the reference capture, by the regions of <scene>.regions
# (a sheet scene: the sheet cut-outs, coordinates in the sheet).
: "${MAIN_COMPARE_WORK:=$HOME/.cache/untype-2/main-compare}"
: "${REFERENCE_UI_WORK:=$HOME/.cache/untype-2/reference-ui}"
here="${0:A:h}"; scene=$1; A=$2; shift 2
part=""
case $scene in main-onboarding|onboarding-*|credentials*) part=-sheet ;; esac
[[ $scene == onboarding-credentials ]] && part=-sheet2
python3 -I "$here/../../design-gallery/regions.py" compare "$REFERENCE_UI_WORK/captures/$scene-$A$part.png" \
  "$MAIN_COMPARE_WORK/$scene-$A$part.png" "$here/$scene.regions" --dump "$MAIN_COMPARE_WORK/dump/$scene-$A" "$@"
