W=/private/tmp/claude-501/s/411994933016/scratchpad/rerec/uimodel
rm -rf $W/home; mkdir -p $W/home
env -i CFFIXED_USER_HOME=$W/home HOME=$W/home PATH=/usr/bin:/bin TZ=Europe/Athens $W/build/debug/Gen $W/cases.json $1
