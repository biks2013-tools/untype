import Foundation
func h(_ s: String) -> String { s.unicodeScalars.map { String($0.value, radix: 16) }.joined(separator: " ") }
let t = URL(fileURLWithPath: "/tmp")
for v in [0x340, 0x341, 0x343, 0x344, 0x9cb, 0x9cc, 0xb48, 0xc48, 0xcc0, 0xccb, 0xd4a, 0xdda, 0xddd, 0xf73, 0xf75, 0xf81, 0x1b3b, 0x1112e, 0x1134b, 0x113c5, 0x114bb] as [UInt32] {
 let c = String(Unicode.Scalar(v)!); print(h(c), "| in x:", h(String(t.appendingPathComponent("x" + c).path.dropFirst(6))), "| nfd:", h(c.decomposedStringWithCanonicalMapping)) }
// fixture: random texts from decomposable scalars, marks and plain text
var s: UInt64 = 7; func r(_ n: Int) -> Int { s = s &* 6364136223846793005 &+ 1442695040888963407; return Int((s >> 33) % UInt64(n)) }
var pool: [Unicode.Scalar] = "aβ ε.-ώΐΰάέήίόύϊϋΆΈ·ΊéüñÅçṩ–“”가각힣한".unicodeScalars.map { $0 } + ([0x301,0x323,0x308,0x342,0x345,0x327,0x315,0x59a,0x5b0,0x3099,0x302a,0x37e,0x387,0x1fa7,0x1fee,0x2126,0x212b,0x2260,0xf900,0x2f800,0x1f468,0x200d,0xfb1d,0x95c,0x1d15e,0x64b,0x651,0x200b,0x1e9b] as [UInt32]).map { Unicode.Scalar($0)! }
var out: [[String]] = []
for _ in 0..<3000 { var u = String.UnicodeScalarView(); for _ in 0..<(1 + r(6)) { u.append(pool[r(pool.count)]) }; let x = String(u); if x.hasSuffix("/") { continue }; out.append([x, String(String.UnicodeScalarView(t.appendingPathComponent("x" + x).path.unicodeScalars.dropFirst(6)))]) }
try! JSONSerialization.data(withJSONObject: out, options: []).write(to: URL(fileURLWithPath: "nfd.json"))
