# Sourced by the scripts of this folder.
# REFERENCE_UI_WORK: a folder on the LOCAL disk for the patched copy of the Swift sources, its
# build and the captures (required; nothing is ever built inside the Swift repository or on the share).
# UNTYPE_SWIFT_REPO: the untype-s checkout (read only).
: "${REFERENCE_UI_WORK:?set REFERENCE_UI_WORK to a work folder on the local disk}"
: "${UNTYPE_SWIFT_REPO:?set UNTYPE_SWIFT_REPO to a clone of https://github.com/BikS2013-tools-history/untype-s}"
HERE="${0:A:h}"
PKG="$REFERENCE_UI_WORK/pkg"
BIN="$PKG/.build/debug/ReferenceUI"
CAPTURES="$REFERENCE_UI_WORK/captures"
mkdir -p "$CAPTURES"
