cd "/Volumes/My Shared Files/aiwork/tools/Untype-2"; T=/private/tmp/claude-501/s/411994933016/scratchpad/mac-data/t.txt
cargo test -p untype-mac --features data "$@" > $T 2>&1; grep -E "^(error|test result)|FAILED|panicked" -A7 $T | grep -v "workspace = true\|unused" | cut -c1-1500 | head -${N:-120}
