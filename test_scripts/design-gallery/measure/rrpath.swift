import SwiftUI
func dump(_ w: CGFloat, _ h: CGFloat, _ r: CGFloat) {
    let p = RoundedRectangle(cornerRadius: r, style: .continuous).path(in: CGRect(x: 0, y: 0, width: w, height: h))
    print("rect \(w)x\(h) r \(r)")
    p.forEach { e in
        switch e {
        case .move(let a): print(String(format: "  M %.4f %.4f", a.x, a.y))
        case .line(let a): print(String(format: "  L %.4f %.4f", a.x, a.y))
        case .quadCurve(let a, let c): print(String(format: "  Q %.4f %.4f  c %.4f %.4f", a.x, a.y, c.x, c.y))
        case .curve(let a, let c1, let c2): print(String(format: "  C %.4f %.4f  c1 %.4f %.4f  c2 %.4f %.4f", a.x, a.y, c1.x, c1.y, c2.x, c2.y))
        case .closeSubpath: print("  Z")
        }
    }
}
dump(100, 100, 10)
dump(64, 40, 16)
dump(64, 40, 999)
dump(52, 52, 14.56)
dump(100, 40, 14)
