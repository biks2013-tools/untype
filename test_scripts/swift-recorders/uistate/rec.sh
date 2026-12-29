cd /private/tmp/claude-501/s/411994933016/scratchpad/rerec/uistate; mkdir -p tmp
for w in "$@"; do rm -rf home; mkdir -p home; /usr/bin/env -i PATH=/usr/bin:/bin TMPDIR=$PWD/tmp/ CFFIXED_USER_HOME=$PWD/home HOME=$PWD/home TZ=Europe/Athens build/debug/Rec $w $w.json || echo FAIL $w; done; ls -la *.json
