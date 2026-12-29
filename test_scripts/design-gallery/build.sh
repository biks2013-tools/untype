#!/bin/zsh
# Builds both galleries. The Swift one is compiled in DESIGN_GALLERY_WORK from a COPY of the real
# UntypeDesignSystem.swift (never inside the Swift repository).
set -e
source "${0:A:h}/common.sh"
rm -rf "$DESIGN_GALLERY_WORK/swift-gallery/Sources" "$DESIGN_GALLERY_WORK/swift-gallery/Package.swift"
mkdir -p "$DESIGN_GALLERY_WORK/swift-gallery"
cp -R "$HERE/swift-gallery/Package.swift" "$HERE/swift-gallery/Sources" "$DESIGN_GALLERY_WORK/swift-gallery/"
cp "$SWIFT_SOURCE" "$DESIGN_GALLERY_WORK/swift-gallery/Sources/Gallery/"
(cd "$DESIGN_GALLERY_WORK/swift-gallery" && swift build)
(cd "$REPO" && cargo build -p untype --example design_gallery)
