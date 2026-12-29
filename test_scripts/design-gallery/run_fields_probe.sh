#!/bin/zsh
# usage: run_fields_probe.sh [light|dark]
# Behaviour of the drawn text fields and what Accessibility tells of them
# (crates/untype/examples/drawn_fields_probe.rs): shows one window for about 12 seconds and prints
# RESULT lines. Ends with 1 when a check failed. Start it through test_scripts/with-screen.sh.
: "${CARGO_TARGET_DIR:?set CARGO_TARGET_DIR to the cargo target folder (see .cargo/config.toml)}"
T=$(mktemp -d "${TMPDIR:-/tmp}/untype-fields-probe.XXXXXX")
LOG="$T/log"
env -i PATH=/usr/bin:/bin HOME="$T" CFFIXED_USER_HOME="$T" TMPDIR="$T/" PROBE_APPEARANCE="${1:-light}" \
  "$CARGO_TARGET_DIR/debug/examples/drawn_fields_probe" > "$LOG" 2>&1
code=$?
cat "$LOG"
grep -qE 'FAILED|TIMEOUT|panicked' "$LOG" && code=1
rm -rf "$T"
exit $code
