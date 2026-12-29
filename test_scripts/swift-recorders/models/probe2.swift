import Foundation
func j(_ s: String?) -> String { guard let s else {return "nil"}; return String(data: try! JSONSerialization.data(withJSONObject:[s], options:[.withoutEscapingSlashes]), encoding:.utf8)! }
for g in ["1 (12)", "1 (12)\n","1 (12)\r\n","1 (12)\u{2028}","1a\u{301} (12)","1 (12)\u{301}","1 \u{301}(12)","1 (1\u{301}2)","1 (٣)","1 (12) (3)","x (12)\n\n"] { print(j(g), j(g.range(of:#" \(\d+\)$"#, options:.regularExpression).map{String(g[$0])})) }
func ch(_ notes: String) -> String {
  var text = notes
  if let start = notes.range(of: #"(?m)^## Changes in build \d+\s*$"#, options: .regularExpression) {
            text = String(notes[start.upperBound...])
            if let next = text.range(of: #"(?m)^## "#, options: .regularExpression) {
                text = String(text[..<next.lowerBound])
            }
  }
  return text.trimmingCharacters(in: .whitespacesAndNewlines)
}
for n in ["a\n## Changes in build 9\nx\n## y","a\r\n## Changes in build 9\r\n\r\nx\r\n## y","a\r## Changes in build 9\rx\r## y","a\u{85}## Changes in build 9\u{85}x\u{2028}## y","a\u{b}## Changes in build 9 \u{b} x\u{c}## y","a\n## Changes in build 9 b\n## Changes in build 7","## Changes in build 9  \n\n\n x","## Changes in build ٣\nx","## Changes in build 9\n## z\nq","## Changes in build 9","\u{301}\n## Changes in build 9\u{301}\nz","## Changes in build 9\u{1c}\nz","## Changes in build 9\n\u{301}z\n\u{301}## k","## Changes in build 9\n##  z\n##\u{301} k","a\r\n\u{301}## Changes in build 9\r\nz"] { print(j(n), j(ch(n))) }
for t in ["v1.2-b3\n","v1.2-b3","1.2-b٣","v1.2-b3\r\n","v1.2-b٣","v٣.2-b3","vv1.2-b3","v1-b3","v1.2.3.4-b0009","v1.2-b99999999999999999999","V1.2-b3","v1.2-b3-b4"] { 
  let m = t.range(of: #"^v?(\d+(?:\.\d+)+)-b(\d+)$"#, options: .regularExpression); print(j(t), m.map{$0 == t.startIndex..<t.endIndex} as Any) }
