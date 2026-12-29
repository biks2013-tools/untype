import AppKit
for (n, s, w) in [("doc.badge.plus", 12.0, NSFont.Weight.regular), ("doc.badge.plus", 15, .semibold), ("cpu", 15, .semibold), ("cpu", 12, .regular), ("key.fill", 10, .semibold), ("trash", 12, .regular), ("mic.fill", 10, .semibold), ("power", 10, .semibold), ("bubble.left.and.bubble.right", 15, .semibold), ("doc.on.doc", 13, .regular), ("paperclip", 12, .regular), ("trash", 10, .regular)] {
    let img = NSImage(systemSymbolName: n, accessibilityDescription: nil)!.withSymbolConfiguration(.init(pointSize: s, weight: w, scale: .medium))!
    print(n, s, "size", img.size, "alignment", img.alignmentRect)
}
