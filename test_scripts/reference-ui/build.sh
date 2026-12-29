#!/bin/zsh
# Copies the Swift sources of untype-s into $REFERENCE_UI_WORK/pkg, patches the copy (patch.py),
# adds the ReferenceUI executable (swift/) and builds it there.
set -e
source "${0:A:h}/common.sh"
rm -rf "$PKG/Sources" "$PKG/Package.swift" "$PKG/Vendor"
mkdir -p "$PKG/Sources/ReferenceUI" "$PKG/Vendor"
cp -R "$UNTYPE_SWIFT_REPO/Sources/UntypeCore" "$UNTYPE_SWIFT_REPO/Sources/UntypeMac" "$PKG/Sources/"
cp -R "$UNTYPE_SWIFT_REPO/Vendor/UntypeAEC" "$PKG/Vendor/"
cp "$HERE/swift/Package.swift" "$PKG/Package.swift"
cp "$HERE"/swift/*.swift "$PKG/Sources/ReferenceUI/"
rm "$PKG/Sources/ReferenceUI/Package.swift"
cp "$HERE/swift/inject/"*.swift "$PKG/Sources/UntypeMac/"
python3 -I "$HERE/patch.py" "$PKG/Sources"
(cd "$PKG" && swift build --product ReferenceUI 2>&1 | grep -v "warning:" | tail -${BUILD_TAIL:-40})
ls -la "$BIN"
