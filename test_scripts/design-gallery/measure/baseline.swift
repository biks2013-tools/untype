import SwiftUI
import AppKit
var out: [String: (CGFloat, CGFloat)] = [:]
struct Probe: View {
    let sizes: [CGFloat] = [6.5,7,7.5,8,9,9.5,10,10.5,11,11.5,12,12.5,13,14,15,16,17,18,20,22,24,26,28,32]
    var body: some View {
        VStack(alignment: .leading) {
            ForEach(sizes, id: \.self) { s in
                ForEach(["default","rounded","mono"], id: \.self) { d in
                    Text("Ag untype 0123").font(.system(size: s, weight: .regular, design: d == "default" ? .default : d == "rounded" ? .rounded : .monospaced))
                        .alignmentGuide(.firstTextBaseline) { dim in
                            out["\(d) \(s)"] = (dim[.firstTextBaseline], dim.height); return dim[.firstTextBaseline] }
                        .alignmentGuide(.leading) { dim in
                            out["\(d) \(s)"] = (dim[.firstTextBaseline], dim.height); return dim[.leading] }
                }
            }
        }
    }
}
let app = NSApplication.shared
let h = NSHostingView(rootView: Probe())
h.frame = NSRect(origin: .zero, size: h.fittingSize)
h.layoutSubtreeIfNeeded()
for d in ["default","rounded","mono"] {
  let design: NSFontDescriptor.SystemDesign = d == "default" ? .default : d == "rounded" ? .rounded : .monospaced
  for s in Probe().sizes {
    let base = NSFont.systemFont(ofSize: s)
    let f = NSFont(descriptor: base.fontDescriptor.withDesign(design)!, size: s)!
    let ct = f as CTFont
    let v = out["\(d) \(s)"] ?? (-1,-1)
    print(String(format: "%@ %.1f baseline %.3f height %.3f | ct ascent %.4f descent %.4f leading %.4f | ns asc %.4f desc %.4f", d, s, v.0, v.1, CTFontGetAscent(ct), CTFontGetDescent(ct), CTFontGetLeading(ct), f.ascender, f.descender))
  }
}
