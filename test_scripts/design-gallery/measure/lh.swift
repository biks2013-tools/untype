import AppKit
import CoreText
let obs: [(Double, Int)] = [(6.5,8),(7,9),(7.5,9),(8,10),(9,11),(9.5,12),(10,13),(10.5,13),(11,14),(11.5,14),(12,15),(12.5,15),(13,16),(14,17),(15,19),(18,21),(20,24),(22,26),(26,30)]
for (s, h) in obs {
    let f = NSFont.systemFont(ofSize: s, weight: .regular)
    let ct = f as CTFont
    let a = CTFontGetAscent(ct), d = CTFontGetDescent(ct), l = CTFontGetLeading(ct)
    let line = CTLineCreateWithAttributedString(NSAttributedString(string: "Ag untype 0123", attributes: [.font: f]))
    var la: CGFloat = 0, ld: CGFloat = 0, ll: CGFloat = 0
    let w = CTLineGetTypographicBounds(line, &la, &ld, &ll)
    let b = f.boundingRectForFont
    print(String(format: "%5.1f obs %2d | asc %.4f desc %.4f lead %.4f sum %.3f | line asc %.4f desc %.4f lead %.4f w %.3f | ns asc %.3f desc %.3f lead %.3f | bbox h %.3f", s, h, a, d, l, a+d+l, la, ld, ll, w, f.ascender, f.descender, f.leading, b.height))
}
