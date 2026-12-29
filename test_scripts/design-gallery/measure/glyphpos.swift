import AppKit
let f = NSFont.systemFont(ofSize: 13)
let s = NSAttributedString(string: "Ag untype 0123", attributes: [.font: f])
let line = CTLineCreateWithAttributedString(s)
for run in CTLineGetGlyphRuns(line) as! [CTRun] {
    let n = CTRunGetGlyphCount(run)
    var pos = [CGPoint](repeating: .zero, count: n)
    CTRunGetPositions(run, CFRange(location: 0, length: n), &pos)
    print(pos.map { String(format: "%.4f(%.3f)", $0.x, ($0.x * 2).truncatingRemainder(dividingBy: 1)) }.joined(separator: " "))
}
