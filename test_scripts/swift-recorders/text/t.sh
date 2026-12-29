cd "/Volumes/My Shared Files/aiwork/tools/Untype-2"; T=/private/tmp/claude-501/s/411994933016/scratchpad/text/t.txt
cargo test -p untype-mac --features ${F:-text} "$@" > $T 2>&1; grep -E "^(error|test result)|FAILED|panicked|^warning: unused [ivm]|^warning: .*never" -A12 $T | grep -v "workspace = true" | cut -c1-900 | head -${N:-150}
