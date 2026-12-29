#!/bin/zsh
# usage: compare.sh <scene> light|dark [arguments of regions.py compare]
# Compares a capture of run_scene.sh with the reference capture, region by region. With SCENE_UPTIME
# set: against the capture of the Swift panel at the same clock ($APP_SCENES_REFERENCE).
here=${0:A:h}
: "${APP_SCENES_WORK:=$HOME/.cache/untype-2/app-scenes}"
: "${REFERENCE_UI_WORK:=$HOME/.cache/untype-2/reference-ui}"
scene=$1; A=$2; shift 2
reference="${APP_SCENES_REFERENCE:-$REFERENCE_UI_WORK/captures}/$scene-$A${SCENE_UPTIME:+-t$SCENE_UPTIME}.png"
case $scene in
  overlay-tray*) regions=overlay-tray ;;
  overlay-saved*|overlay-reminder|overlay-naming*) regions=overlay-card ;;
  overlay-meeting) regions=overlay-meeting ;;
  overlay-*) regions=overlay ;;
  *) regions=$scene ;;
esac
python3 -I "$here/../../design-gallery/regions.py" compare "$reference" "$APP_SCENES_WORK/captures/$scene-$A${SCENE_UPTIME:+-t$SCENE_UPTIME}.png" "$here/$regions.regions" "$@"
