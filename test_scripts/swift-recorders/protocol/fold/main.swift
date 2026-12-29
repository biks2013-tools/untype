import Foundation
let al = ["s","S","x","ß","ﬃ","f","i","é","e\u{301}","ŉ","n","ʼ"]
var all = [""]; var lv = [""]; for _ in 0..<3 { lv = lv.flatMap { a in al.map { a + $0 } }; all += lv }
var s: UInt64 = 5; func n(_ k: Int) -> Int { s = s &* 6364136223846793005 &+ 1442695040888963407; return Int((s >> 33) % UInt64(k)) }
var out = ""
func h(_ s: String) -> String { s.unicodeScalars.map { String($0.value, radix: 16) }.joined(separator: " ") }
let short = all.filter { $0.count <= 2 }
for a in short { for b in short { out += "\(h(a))\t\(h(b))\t\(a.compare(b, options: [.caseInsensitive]) == .orderedSame ? 1 : 0)\n" } }
for _ in 0..<300000 { let a = all[n(all.count)], b = all[n(all.count)]; out += "\(h(a))\t\(h(b))\t\(a.compare(b, options: [.caseInsensitive]) == .orderedSame ? 1 : 0)\n" }
try! out.write(toFile: "cmp.tsv", atomically: true, encoding: .utf8)
