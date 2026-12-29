#!/bin/zsh
# usage: run_scene.sh <scene> light|dark
# Runs one scene of crates/untype/examples/app_scenes.rs in a home of its own, captures the windows
# it names by window id into $APP_SCENES_WORK/captures/<name>-<appearance>[-t<uptime>].png.
# The program runs from a small bundle, so that the version line is that of the reference (0.1.0,
# build 112). SCENE_UPTIME=<seconds> moves the frozen clock. Run it through with-screen.sh.
set -e
: "${CARGO_TARGET_DIR:=$HOME/.cache/untype-2/target}"
: "${APP_SCENES_WORK:=$HOME/.cache/untype-2/app-scenes}"
scene=$1; A=$2
[[ -n "$scene" && ( "$A" == light || "$A" == dark ) ]] || { echo "usage: run_scene.sh <scene> light|dark"; exit 2; }
mkdir -p "$APP_SCENES_WORK/captures"
tmp=$(mktemp -d "$APP_SCENES_WORK/untype-scenes.XXXXXX")
app="$tmp/AppScenes.app/Contents"; mkdir -p "$app/MacOS" "$tmp/home" "$tmp/tmp"
ln "$CARGO_TARGET_DIR/debug/examples/app_scenes" "$app/MacOS/app_scenes" 2>/dev/null || cp "$CARGO_TARGET_DIR/debug/examples/app_scenes" "$app/MacOS/app_scenes"
cat > "$app/Info.plist" <<'P'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>com.local.untype-scenes</string>
<key>CFBundleExecutable</key><string>app_scenes</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>0.1.0</string>
<key>CFBundleVersion</key><string>112</string>
<key>LSUIElement</key><true/>
</dict></plist>
P
log="$APP_SCENES_WORK/captures/$scene-$A.log"
# An older picture must not be taken for the one of this run.
rm -f "$APP_SCENES_WORK/captures/$scene-$A${SCENE_UPTIME:+-t$SCENE_UPTIME}.png"
missed=0
( cd "$tmp/home"; exec /usr/bin/env -i PATH=/usr/bin:/bin CFFIXED_USER_HOME="$tmp/home" HOME="$tmp/home" TMPDIR="$tmp/tmp/" TZ=Europe/Athens \
  SCENE="$scene" SCENE_APPEARANCE="$A" ${SCENE_UPTIME:+SCENE_UPTIME=$SCENE_UPTIME} ${SCENE_SECONDS:+SCENE_SECONDS=$SCENE_SECONDS} ${SCENE_CANCEL:+SCENE_CANCEL=1} ${RUST_BACKTRACE:+RUST_BACKTRACE=$RUST_BACKTRACE} "$app/MacOS/app_scenes" ) > "$log" 2>&1 &
pid=$!
seen=0
while kill -0 $pid 2> /dev/null; do
  n=$(grep -c '^CAPTURE' "$log" || true)
  while (( n > seen )); do
    seen=$((seen+1))
    fields=($(grep '^CAPTURE' "$log" | sed -n "${seen}p"))
    sleep 0.15
    picture="$APP_SCENES_WORK/captures/$fields[2]-$A${SCENE_UPTIME:+-t$SCENE_UPTIME}.png"
    rm -f "$picture"
    # On a busy machine the window server may not have the window yet.
    while [[ ! -s "$picture" ]] && kill -0 $pid 2> /dev/null; do
      screencapture -x -o -l $fields[3] "$picture" 2> /dev/null || sleep 0.2
    done
    [[ -s "$picture" ]] || { echo "NO CAPTURE of $fields[2]"; missed=1; }
  done
  sleep 0.05
done
rm -rf "$tmp"
grep -E '^(WINDOW|RESULT|NOTE)|panicked|rror|untype:' "$log" || true
(( seen > 0 )) || { echo "NOTHING CAPTURED $scene $A"; tail -5 "$log"; exit 1; }
(( missed == 0 )) || exit 1
