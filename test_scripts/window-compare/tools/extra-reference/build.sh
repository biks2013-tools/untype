#!/bin/zsh
# usage: build.sh            makes a private copy of the reference harness with more states (Extra.swift)
#        build.sh light|dark <scene>...   captures them into ~/.cache/untype-2/tool-windows/ref
# The states of the tool windows that test_scripts/reference-ui does not have (`x-*`): paused, long
# texts, long lists, the open text part of the channels sheet, the on-demand microphone, … The shared
# harness (~/.cache/untype-2/reference-ui) is copied and stays as it is. Capture through
# test_scripts/with-screen.sh.
set -e
HERE="${0:A:h}"; W=$HOME/.cache/untype-2/tool-windows; PKG=$W/pkg
if [[ -z "$1" ]]; then
  rm -rf "$PKG"; mkdir -p "$W"; cp -R $HOME/.cache/untype-2/reference-ui/pkg "$PKG"
  cp "$HERE/Extra.swift" "$PKG/Sources/ReferenceUI/"
  python3 -I - "$PKG/Sources" <<'P'
import sys
root = sys.argv[1]
def patch(path, rules):
    text = open(path, encoding="utf-8").read()
    for old, new in rules:
        assert text.count(old) == 1, (path, old)
        text = text.replace(old, new)
    open(path, "w", encoding="utf-8").write(text)
patch(root + "/ReferenceUI/Scenes.swift", [("overlay + panels + meetingWindows + videoWindows + update\n", "overlay + panels + meetingWindows + videoWindows + update + extra\n")])
patch(root + "/UntypeMac/VideoDigestWindow.swift", [
    ("@State var fromText = false", '@State var fromText = ReferenceHooks.flag("channels.fromText")'),
    ('    @State var text = ""', '    @State var text = ReferenceHooks.value("channels.text", "")'),
    ("VideoChannelsView(model: VideoChannelsModel(library: library.url))", "VideoChannelsView(model: ReferenceExtra.channels ?? VideoChannelsModel(library: library.url))"),
])
open(root + "/UntypeMac/VideoDigestWindow.swift", "a", encoding="utf-8").write("\n@MainActor enum ReferenceExtra { static var channels: VideoChannelsModel? }\n")
P
  (cd "$PKG" && swift build --product ReferenceUI 2>&1 | tail -1)
  exit
fi
O=$W/ref; mkdir -p $O; A=$1; shift
p='(version 1)(allow default)(deny network-outbound (remote ip))(deny process-fork)(deny device-microphone)(deny device-camera)'
for s in $@; do for try in 1 2 3 4 5 6; do
t=$(mktemp -d $W/home.XXXXXX); mkdir -p $t/home $t/tmp; o=$O/$s-$A
/usr/bin/env -i PATH=/usr/bin:/bin CFFIXED_USER_HOME=$t/home HOME=$t/home TMPDIR=$t/tmp/ TZ=Europe/Athens REFERENCE_UI_STATE=$o.state /usr/bin/sandbox-exec -p "$p" $W/pkg/.build/debug/ReferenceUI $s --appearance $A --seconds 4 --dump-views $o.views.txt > $o.log 2>&1 &
pid=$!; for i in {1..60}; do grep -q ^READY $o.log && break; sleep .1; done
id=$(grep -m1 ^WINDOW $o.log | awk '{print $2}'); screencapture -x -o -l $id $o.png; wait $pid; rm -rf $t
grep -q "^KEYWINDOW .* key=false\|^ACTIVE false expected=true" $o.log || break; done; echo "$s $A try=$try $(tail -1 $o.log)"; done
