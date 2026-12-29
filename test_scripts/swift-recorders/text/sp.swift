import Foundation
func t(_ s: String) -> [String] {
  var native = s; native.makeContiguousUTF8()
  let u = Array(s.utf16)
  let cf = CFStringCreateWithCharacters(nil, u, u.count)! as String
  return [native, cf].map { x in
    let r = x.replacingOccurrences(of: "\u{0}", with: " ")
    return "\(x.components(separatedBy: "\n").count) \(r.components(separatedBy: "\n").count)"
  }
}
for s in ["ab \n\u{301}c", "a\0b \n\u{301}c", "a\0b \r\n\u{301}c", "ab \r\n\u{301}c", "é\0b \n\u{301}c", "é b \n\u{301}c", "a\0\u{301}b\n\u{301}c", "a\n\u{200D}b", "a\0\n\u{200D}b", "a\0\n\u{1F3FD}b"] { print(s.unicodeScalars.map{String($0.value,radix:16)}.joined(separator:" "), t(s)) }
