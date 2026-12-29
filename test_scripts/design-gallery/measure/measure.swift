import AppKit
import SwiftUI

func hex(_ c: NSColor) -> String {
    guard let s = c.usingColorSpace(.sRGB) else { return "n/a" }
    return String(format: "%.4f %.4f %.4f %.4f", s.redComponent, s.greenComponent, s.blueComponent, s.alphaComponent)
}
let ns: [(String, NSColor)] = [
    ("labelColor", .labelColor), ("secondaryLabelColor", .secondaryLabelColor), ("tertiaryLabelColor", .tertiaryLabelColor),
    ("quaternaryLabelColor", .quaternaryLabelColor), ("quinaryLabel", .quinaryLabel),
    ("windowBackgroundColor", .windowBackgroundColor), ("textBackgroundColor", .textBackgroundColor),
    ("controlBackgroundColor", .controlBackgroundColor), ("underPageBackgroundColor", .underPageBackgroundColor),
    ("controlColor", .controlColor), ("controlTextColor", .controlTextColor), ("disabledControlTextColor", .disabledControlTextColor),
    ("textColor", .textColor), ("placeholderTextColor", .placeholderTextColor), ("selectedTextBackgroundColor", .selectedTextBackgroundColor),
    ("selectedContentBackgroundColor", .selectedContentBackgroundColor), ("unemphasizedSelectedContentBackgroundColor", .unemphasizedSelectedContentBackgroundColor),
    ("separatorColor", .separatorColor), ("gridColor", .gridColor), ("keyboardFocusIndicatorColor", .keyboardFocusIndicatorColor),
    ("controlAccentColor", .controlAccentColor), ("linkColor", .linkColor), ("shadowColor", .shadowColor),
    ("systemRed", .systemRed), ("systemOrange", .systemOrange), ("systemYellow", .systemYellow), ("systemGreen", .systemGreen),
    ("systemBlue", .systemBlue), ("systemGray", .systemGray), ("systemPurple", .systemPurple), ("systemPink", .systemPink),
    ("systemTeal", .systemTeal), ("systemIndigo", .systemIndigo), ("systemMint", .systemMint), ("systemCyan", .systemCyan), ("systemBrown", .systemBrown),
    ("alternatingContentBackgroundColors[1]", NSColor.alternatingContentBackgroundColors[1]),
    ("windowFrameTextColor", .windowFrameTextColor), ("headerTextColor", .headerTextColor),
    ("selectedControlColor", .selectedControlColor), ("selectedMenuItemTextColor", .selectedMenuItemTextColor),
]
let sw: [(String, Color)] = [
    ("Color.primary", .primary), ("Color.secondary", .secondary), ("Color.accentColor", .accentColor),
    ("Color.red", .red), ("Color.orange", .orange), ("Color.yellow", .yellow), ("Color.green", .green), ("Color.blue", .blue),
    ("Color.gray", .gray), ("Color.white", .white), ("Color.black", .black),
    ("Color(nsColor:.windowBackgroundColor)", Color(nsColor: .windowBackgroundColor)), ("Color(nsColor:.textBackgroundColor)", Color(nsColor: .textBackgroundColor)),
]
for (name, appearanceName, scheme) in [("light", NSAppearance.Name.aqua, ColorScheme.light), ("dark", NSAppearance.Name.darkAqua, ColorScheme.dark)] {
    print("== \(name)")
    NSAppearance(named: appearanceName)!.performAsCurrentDrawingAppearance {
        for (n, c) in ns { print("ns \(n): \(hex(c))") }
    }
    var env = EnvironmentValues(); env.colorScheme = scheme
    for (n, c) in sw {
        let r = c.resolve(in: env)
        print(String(format: "sw \(n): %.4f %.4f %.4f %.4f", r.red, r.green, r.blue, r.opacity))
    }
    for (n, s) in [("primary", HierarchicalShapeStyle.primary), ("secondary", .secondary), ("tertiary", .tertiary), ("quaternary", .quaternary)] {
        _ = s; _ = n
    }
}
print("== scale \(NSScreen.main?.backingScaleFactor ?? 0) frame \(NSScreen.main?.frame ?? .zero)")
print("== fonts")
let styles: [(String, NSFont.TextStyle)] = [("largeTitle", .largeTitle), ("title1", .title1), ("title2", .title2), ("title3", .title3), ("headline", .headline), ("subheadline", .subheadline), ("body", .body), ("callout", .callout), ("footnote", .footnote), ("caption1", .caption1), ("caption2", .caption2)]
let lm = NSLayoutManager()
for (n, s) in styles {
    let f = NSFont.preferredFont(forTextStyle: s)
    let w = (f.fontDescriptor.object(forKey: .traits) as? [NSFontDescriptor.TraitKey: Any])?[.weight] ?? "?"
    print("\(n): \(f.fontName) size \(f.pointSize) weight \(w) asc \(f.ascender) desc \(f.descender) lead \(f.leading) lineHeight \(lm.defaultLineHeight(for: f))")
}
print("== system fonts line heights")
let weights: [(String, NSFont.Weight)] = [("regular", .regular), ("medium", .medium), ("semibold", .semibold), ("bold", .bold), ("heavy", .heavy)]
for size in [6.5, 7, 7.5, 8, 9, 9.5, 10, 10.5, 11, 11.5, 12, 12.5, 13, 14, 15, 18, 20, 22, 26] as [CGFloat] {
    for design in [NSFontDescriptor.SystemDesign.default, .rounded, .monospaced] {
        let base = NSFont.systemFont(ofSize: size, weight: .regular)
        let d = base.fontDescriptor.withDesign(design)!
        let f = NSFont(descriptor: d, size: size)!
        print("size \(size) design \(design.rawValue): \(f.fontName) asc \(f.ascender) desc \(f.descender) lead \(f.leading) lineHeight \(lm.defaultLineHeight(for: f)) cap \(f.capHeight) x \(f.xHeight)")
    }
}
print("== text widths")
let strings = ["Start Listening", "Stop Recording", "MICROPHONE", "Granted", "The quick brown fox jumps over the lazy dog", "untype", "⌥Space", "Ελληνικά κείμενο", "0123456789", "u", "A", "P"]
func font(_ size: CGFloat, _ weight: NSFont.Weight, _ design: NSFontDescriptor.SystemDesign) -> NSFont {
    let base = NSFont.systemFont(ofSize: size, weight: weight)
    return NSFont(descriptor: base.fontDescriptor.withDesign(design)!, size: size)!
}
for (size, wn, w, design) in [(13.0, "regular", NSFont.Weight.regular, NSFontDescriptor.SystemDesign.default), (13, "semibold", .semibold, .default), (11, "semibold", .semibold, .default), (12, "regular", .regular, .default), (10, "medium", .medium, .default), (12, "semibold", .semibold, .default), (11, "regular", .regular, .default), (15, "semibold", .semibold, .default), (26, "semibold", .semibold, .default), (12, "bold", .bold, .monospaced), (11, "semibold", .semibold, .monospaced), (10.5, "regular", .regular, .monospaced), (13.2, "bold", .bold, .rounded), (11, "semibold", .semibold, .rounded), (9.5, "medium", .medium, .rounded)] as [(CGFloat, String, NSFont.Weight, NSFontDescriptor.SystemDesign)] {
    let f = font(size, w, design)
    for s in strings {
        let a = NSAttributedString(string: s, attributes: [.font: f])
        let sz = a.size()
        print("W|\(size)|\(wn)|\(design.rawValue)|\(f.fontName)|\(s)|\(sz.width)|\(sz.height)")
    }
}
