import SwiftUI
import AppKit
var out: [String: (CGFloat, CGFloat, CGFloat)] = [:]
let styles: [(String, Font, NSFont.TextStyle)] = [("largeTitle", .largeTitle, .largeTitle), ("title", .title, .title1), ("title2", .title2, .title2), ("title3", .title3, .title3), ("headline", .headline, .headline), ("subheadline", .subheadline, .subheadline), ("body", .body, .body), ("callout", .callout, .callout), ("footnote", .footnote, .footnote), ("caption", .caption, .caption1), ("caption2", .caption2, .caption2)]
struct Probe: View {
    var body: some View {
        VStack(alignment: .leading) {
            ForEach(0..<styles.count, id: \.self) { i in
                Text("Hamburgefonstiv 0123456789").font(styles[i].1).fixedSize()
                    .alignmentGuide(.leading) { d in out[styles[i].0] = (d[.firstTextBaseline], d.height, d.width); return d[.leading] }
                Text("Hamburgefonstiv 0123456789").font(styles[i].1.weight(.semibold)).fixedSize()
                    .alignmentGuide(.leading) { d in out[styles[i].0 + ".semibold"] = (d[.firstTextBaseline], d.height, d.width); return d[.leading] }
            }
        }
    }
}
let app = NSApplication.shared
let h = NSHostingView(rootView: Probe())
h.frame = NSRect(origin: .zero, size: h.fittingSize); h.layoutSubtreeIfNeeded()
for (n, _, ts) in styles {
    let f = NSFont.preferredFont(forTextStyle: ts)
    let s = NSAttributedString(string: "Hamburgefonstiv 0123456789", attributes: [.font: f]).size()
    let g = NSFont.systemFont(ofSize: f.pointSize, weight: (f.fontDescriptor.object(forKey: .traits) as? [NSFontDescriptor.TraitKey: Any])?[.weight] as? NSFont.Weight ?? .regular)
    let s2 = NSAttributedString(string: "Hamburgefonstiv 0123456789", attributes: [.font: g]).size()
    let v = out[n]!, v2 = out[n + ".semibold"]!
    print(String(format: "%@ size %.1f | swiftui baseline %.2f height %.2f width %.2f | semibold height %.2f width %.2f | preferredFont size %.3f x %.3f asc %.3f desc %.3f lead %.3f | systemFont %.3f x %.3f", n, f.pointSize, v.0, v.1, v.2, v2.1, v2.2, s.width, s.height, f.ascender, f.descender, f.leading, s2.width, s2.height))
}
