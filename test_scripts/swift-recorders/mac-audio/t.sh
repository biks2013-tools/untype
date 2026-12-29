cd "/Volumes/My Shared Files/aiwork/tools/Untype-2/"
cargo test -p untype-mac --features audio "$@" 2>&1 | sed -n '/Compiling untype-mac/,$p;/Running/,$p' | awk '!/Cargo.toml|unused dep|workspace = true|^help: consider removing the dep|^ *\|$|^ *\| *\^+$|cargo::unused/' | uniq
