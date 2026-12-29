import AppKit
for s in [6.5,7,7.5,8,9,9.5,10,10.5,11,11.5,12,12.5,13,14,15,16,17,18,20,22,24,26,28,32] as [CGFloat] {
    var out = "\(s):"
    for d in [NSFontDescriptor.SystemDesign.default, .rounded, .monospaced] {
        for w in [NSFont.Weight.regular, .semibold, .heavy] {
            let base = NSFont.systemFont(ofSize: s, weight: w)
            let f = d == .default ? base : NSFont(descriptor: base.fontDescriptor.withDesign(d)!, size: s)!
            out += " \(NSAttributedString(string: "Ag", attributes: [.font: f]).size().height)"
        }
        out += " |"
    }
    print(out)
}
