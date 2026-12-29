#!/bin/zsh
# usage: run.sh <scene> <light|dark> [binary arguments in the environment: SCENE_SIZE=WxH]
# Runs one scene of crates/untype/examples/tool_windows_scenes.rs in a temporary home with an empty
# environment and no network, and captures its window by id into
# ~/.cache/untype-2/tool-windows/captures/<scene>-<appearance>.png (a probe: one file per CAPTURE line).
# The binary runs from a throw-away bundle, so that the version is the reference's 0.1.0 build 112.
# Start it through test_scripts/with-screen.sh. Build first:
#   cargo build -p untype --features ui-tools --example tool_windows_scenes
scene=$1; A=$2
W=$HOME/.cache/untype-2/tool-windows; OUT=$W/captures; mkdir -p "$OUT"
# UNTYPE_SCENES_BIN: another copy of the binary (a build without the feature replaces the one in target).
BIN="${UNTYPE_SCENES_BIN:-${CARGO_TARGET_DIR:-$HOME/.cache/untype-2/target}/debug/examples/tool_windows_scenes}"
tmp=$(mktemp -d "$W/home.XXXXXX"); trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/home" "$tmp/tmp" "$tmp/Scenes.app/Contents/MacOS"
defaults delete com.local.untype-scenes 2>/dev/null; cp "$BIN" "$tmp/Scenes.app/Contents/MacOS/scenes"
cat > "$tmp/Scenes.app/Contents/Info.plist" <<P
<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>CFBundleIdentifier</key><string>com.local.untype-scenes</string><key>CFBundleExecutable</key><string>scenes</string><key>CFBundleShortVersionString</key><string>0.1.0</string><key>CFBundleVersion</key><string>112</string><key>LSUIElement</key><true/></dict></plist>
P
profile='(version 1)(allow default)(deny network-outbound (remote ip))(deny network-outbound (remote unix-socket (path-literal "/private/var/run/mDNSResponder")))(deny process-fork)(deny device-microphone)(deny device-camera)'
for attempt in 1 2 3 4; do
  log="$OUT/$scene-$A.log"
  # Never an old picture in the place of one that failed.
  rm -f "$OUT/$scene-$A.png" "$log"
  /usr/bin/env -i PATH=/usr/bin:/bin CFFIXED_USER_HOME="$tmp/home" HOME="$tmp/home" TMPDIR="$tmp/tmp/" TZ=Europe/Athens \
    SCENE="$scene" SCENE_APPEARANCE="$A" SCENE_SIZE="$SCENE_SIZE" \
    /usr/bin/sandbox-exec -p "$profile" "$tmp/Scenes.app/Contents/MacOS/scenes" > "$log" 2>&1 &
  pid=$!; seen=0; missed=0
  while true; do
    alive=1; kill -0 $pid 2>/dev/null || alive=0
    lines=(${(f)"$(grep '^CAPTURE' "$log")"})
    while (( seen < $#lines )); do
      seen=$((seen+1)); f=(${=lines[$seen]})
      rm -f "$OUT/$f[2]-$A.png"
      screencapture -x -o -l $f[3] "$OUT/$f[2]-$A.png" || missed=1
    done
    (( alive )) || break
    sleep 0.05
  done
  wait $pid; code=$?
  grep -q '^KEY false' "$log" && (( attempt < 4 )) && { echo "$scene $A lost the keyboard, again"; continue }
  (( missed && attempt < 4 )) && { echo "$scene $A was not captured, again"; continue }
  break
done
defaults delete com.local.untype-scenes 2>/dev/null
echo "$scene $A exit=$code"; grep -vE '^(CAPTURE|KEY)' "$log"
