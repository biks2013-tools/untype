# Sourced by the scripts of this folder.
# DESIGN_GALLERY_WORK: a folder on the LOCAL disk for the captures (required).
: "${DESIGN_GALLERY_WORK:?set DESIGN_GALLERY_WORK to a work folder on the local disk}"
RUST_GALLERY="${CARGO_TARGET_DIR:?set CARGO_TARGET_DIR to the cargo target folder (see .cargo/config.toml)}/debug/examples/design_gallery"
mkdir -p "$DESIGN_GALLERY_WORK/shots"
