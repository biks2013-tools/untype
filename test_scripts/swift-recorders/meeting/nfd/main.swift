import Foundation
func q(_ s: String) -> String { s.unicodeScalars.map { $0.isASCII ? String($0) : "\\u{\(String($0.value, radix: 16))}" }.joined() }
let b = URL(fileURLWithPath: "/private/tmp/\u{3ac}")
print("fileURL", q(b.path), q(b.lastPathComponent))
print("append", q(URL(fileURLWithPath: "/tmp").appendingPathComponent("\u{3ac}").path), q(URL(fileURLWithPath: "/tmp").appendingPathComponent("\u{3ac}", isDirectory: true).path))
print("nonexist base", q(b.appendingPathComponent("x").path), q(b.deletingLastPathComponent().appendingPathComponent("\u{3ac}").path))
print("path:", q(URL(filePath: "/tmp/\u{3ac}").path), "abs", b.appendingPathComponent("\u{3ac}").absoluteString)
// which scalars does append change, and is the result NFD?
var kept: [UInt32] = [], odd: [String] = [], n = 0
let t = URL(fileURLWithPath: "/tmp")
for v in UInt32(0x80)...0x10FFFF { guard let s = Unicode.Scalar(v) else { continue }
  let c = String(s); let d = c.decomposedStringWithCanonicalMapping
  if Array(d.unicodeScalars) == [s] { continue }
  let g = String(t.appendingPathComponent(c).path.dropFirst(5)); n += 1
  if Array(g.unicodeScalars) == [s] { kept.append(v) } else if Array(g.unicodeScalars) != Array(d.unicodeScalars) { odd.append(String(v, radix: 16)) } }
func ranges(_ a: [UInt32]) -> String { var r: [(UInt32, UInt32)] = []; for v in a { if let l = r.last, l.1 + 1 == v { r[r.count-1].1 = v } else { r.append((v, v)) } }; return r.map { "\(String($0.0, radix: 16))-\(String($0.1, radix: 16))" }.joined(separator: " ") }
print("decomposable", n, "kept", ranges(kept), "odd", odd.prefix(50))
for c in ["a\u{301}\u{323}", "\u{1e69}", "a\u{315}\u{300}", "\u{37e}", "\u{387}"] { print(q(c), q(String(t.appendingPathComponent(c).path.dropFirst(5)))) }
