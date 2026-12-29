import AppKit
for (n, s, w, exp) in [("trash", 12.0, NSFont.Weight.regular, "13.5x15.5"), ("gearshape", 12, .regular, "15x15"), ("paperclip", 12, .regular, "14x15.5"), ("key.fill", 12, .regular, "10.5x16.5"), ("list.bullet.indent", 12, .regular, "18x11"), ("gearshape", 15, .semibold, "19.5x19.5"), ("trash", 15, .semibold, "17x20"), ("gearshape", 22, .regular, "27x27"), ("trash", 13, .regular, "14.5x16.5"), ("trash", 10, .regular, "10.5x13"), ("trash", 10, .semibold, "11x13.5"), ("mic.fill", 12, .regular, "12.5x14.5"), ("xmark", 12, .regular, "12.5x11.5"), ("folder", 12, .regular, "16.5x13"), ("bubble.left.and.bubble.right", 12, .regular, "20x15.5"), ("doc.on.doc", 12, .regular, "15x17"), ("lock.fill", 12, .regular, "11x13.5")] as [(String, CGFloat, NSFont.Weight, String)] {
    let k: CGFloat = 64
    let big = NSImage(systemSymbolName: n, accessibilityDescription: nil)!.withSymbolConfiguration(NSImage.SymbolConfiguration(pointSize: s * k, weight: w, scale: .medium))!
    let a = big.alignmentRect
    func r(_ v: CGFloat) -> CGFloat { (v / k * 2).rounded(.up) / 2 }
    print(n, s, "swiftui", exp, "| big/k", big.size.width / k, big.size.height / k, "→", r(big.size.width), r(big.size.height), "align/k", a.origin.x / k, a.origin.y / k, a.width / k, a.height / k)
}
