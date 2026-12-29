# Sourced by the scripts of this folder.
# DESIGN_GALLERY_WORK: a folder on the LOCAL disk for the Swift build and the captures (required;
# the project folder is on a shared volume, where neither the Swift build nor rustc output belongs).
: "${DESIGN_GALLERY_WORK:?set DESIGN_GALLERY_WORK to a work folder on the local disk}"
HERE="${0:A:h}"
REPO="${HERE:h:h}"
SPEC="$REPO/crates/untype/examples/design_gallery.spec"
SWIFT_SOURCE="${UNTYPE_SWIFT_REPO:?set UNTYPE_SWIFT_REPO to a clone of https://github.com/BikS2013-tools-history/untype-s}/Sources/UntypeMac/UntypeDesignSystem.swift"
RUST_GALLERY="${CARGO_TARGET_DIR:?set CARGO_TARGET_DIR to the cargo target folder (see .cargo/config.toml)}/debug/examples/design_gallery"
mkdir -p "$DESIGN_GALLERY_WORK/shots"
