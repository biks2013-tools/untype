import Foundation
var rows: [[Any]] = []
var seen = Set<String>()
func t(_ s: String) { guard seen.insert(s).inserted else { return }; rows.append([s, URL(string: s)?.absoluteString ?? NSNull()]) }
let ascii = (0..<128).map { String(Unicode.Scalar(UInt8($0))) }
for c in ascii + ["é", "\u{301}", "👩‍👩‍👧", "\u{a0}", "\u{2028}", "%20", "%zz", "%4", "%C3%A9"] {
    for (a, b) in [("https://e.com/p", "q/chat"), ("https://e.com/a b%20%zz", "q/chat"), ("https://e.com/p?x=", "&y"), ("https://e.com/p?x= %20", "&y"), ("https://e.com/p#f", "g"), ("https://e.com/p#f %20", "g"), ("https://us", "er:pw@e.com/p"), ("https://user:p", "w@e.com/p"), ("https://user:p w%20", "w@e.com/p"), ("https://e", "x.com/p"), ("https://", "/p"), ("ht", "tp://e.com/p"), ("p", "q/chat"), ("/p", "q/chat"), ("https://e.com:8", "0/p"), ("", "https://e.com/p"), ("https://e.com/p", ""), ("https:", "x")] { t(a + c + b) }
}
for s in ["https://EXAMPLÉ.com/p", "https://exämple.com:80/p", "https://faß.de/", "https://xn--bcher-kva.de/", "https://bücher.DE./p", "https://ü%41.de/", "https://e.com%/", "https://[::1]/p", "https://[::1]:80/p", "https://[::1%25en0]/p", "https://[::1%en0]/p", "https://[zz]/p", "https://[]/p", "https://[::1]x/p", "https://a:b:c/p", "https://a@b@c/p", "https://@e.com/p", "https://:pw@e.com/p", "https://:80/p", "https:///p", "//e.com/p", "//e com/p", "a:b/c", "a b:c/d", "a/b:c", "1a:b", ":b", "", "?", "#", "?q", "https://e.com?a?b", "https://é@e.com/", "https://例え.テスト/ü?ü#ü", "https://١٢.com/", "https://a..b/", "https://\u{200d}.com/", "https://ａ.com/", "https://e。com/", "https://-é.com/", "https://é_x.com/", "https://xn--zzzz é.com/", "https://é<.com/", "https://e.com:٣/", "https://e.com:-1/p", "https://e.com:+1/p", "https://e.com:080/p", "https://e.com:99999999999999999999/p", "mailto:a b", "https:a b", "https:/a b", "x+y-z.1:/p", "é://e.com/p", "https://e.com//p", "https://user@/p", "https://%zz/", "https://%20/", "https://e%20f/", "https://%C3%A9.com/", "https://é%C3%A9.com/"] { t(s) }
var headers: [[Any]] = []
for c in ascii + ["é", "\u{301}", "\u{85}", "\u{2028}", "\r\n"] { for v in [c, "a" + c + "b", "ab" + c, c + "ab"] { var r = URLRequest(url: URL(string: "http://a")!); r.setValue(v, forHTTPHeaderField: "x-api-key"); headers.append([v, r.value(forHTTPHeaderField: "x-api-key") ?? NSNull()]) } }
try JSONSerialization.data(withJSONObject: ["urls": rows, "headers": headers], options: [.withoutEscapingSlashes, .sortedKeys]).write(to: URL(fileURLWithPath: CommandLine.arguments[1]))
struct Any1: Decodable { let a: String? }
indirect enum J: Decodable { case s(String), b(Bool), n, a([J]), o([String: J]), d(Double), i(Int64)
    init(from d: Decoder) throws { let c = try d.singleValueContainer()
        if c.decodeNil() { self = .n } else if let x = try? c.decode(Bool.self) { self = .b(x) } else if let x = try? c.decode(String.self) { self = .s(x) } else if let x = try? c.decode(Int64.self) { self = .i(x) } else if let x = try? c.decode(Double.self) { self = .d(x) } else if let x = try? c.decode([J].self) { self = .a(x) } else { self = .o(try c.decode([String: J].self)) } } }
var js: [Any] = []
func esc(_ s: String) -> String { "{\"a\":\"" + s + "\"}" }
var texts = ["{\"a\":1,}", "[1,]", "[1,,2]", "[,]", "{,}", "{\"a\":1,,}", "[1 2]", "{\"a\" 1}", "{\"a\":}", "{a:1}", "[1", "[", "{\"a\":1", "[1]]", "[1] ", "\n\t\r [1]", "\u{0b}[1]", "\u{0c}[1]", "\u{a0}[1]", "[1]\u{0}", "/*c*/[1]", "[1]//c", "[tru]", "[true,false,null]", "[True]", "[nul]", "[truex]",
 "[-0]", "[0]", "[-1]", "[1.0]", "[1.5]", "[1e5]", "[1E+5]", "[1e-5]", "[.5]", "[1.]", "[+1]", "[-]", "[1e]", "[0x10]", "[00]", "[-01]", "[9223372036854775807]", "[9223372036854775808]", "[18446744073709551615]", "[18446744073709551616]", "[-9223372036854775809]", "[1e308]", "[1e309]", "[1e-400]", "[0.1]", "[123456789012345678901234567890]", "[Infinity]", "[1a]", "[1.5.5]",
 esc("\\u0000"), esc("\u{7f}"), esc("\\a"), esc("\\/"), esc("\\\\"), esc("\\'"), esc("\\u12"), esc("\\u12g4"), esc("\\uD83D\\uDE00"), esc("\\uD83D"), esc("\\uDE00"), esc("\\uD83D\\u0041"), esc("\\uD83Dx"), esc("\\uDE00\\uD83D"), esc("\t"), esc("\n"), esc("\u{1f}"), esc("\u{80}"), esc("\\U0041"), esc("\\u+041"), esc("é e\u{301}"), "{\"é\":1,\"e\u{301}\":2}", "{\"a\":1,\"a\":2}", "{\"\\u0061\":1,\"a\":2}", "{\"a\":\"x}", "['a']", "{1:2}", "{\"a\":1}{", "{} []", "{\"a\":{\"b\":[1,2,],},}", "[\"a\",\"b\",]", "[1 ,\n]", "{\"a\" : 1 ,\n}", "[-0.0]", "[1.0e0]", "[\"\\", "[\"", "[\"\\u", "[-1.5e+3]", "\u{FEFF}\u{FEFF}[1]"]
for n in [10, 127, 128, 511, 512, 513, 600] { texts.append(String(repeating: "[", count: n) + String(repeating: "]", count: n)) }
var datas = texts.map { Data($0.utf8) }
datas += [Data([0x5b, 0x22, 0xff, 0x22, 0x5d]), Data([0x5b, 0x22, 0xed, 0xa0, 0x80, 0x22, 0x5d]), Data([0x5b, 0x22, 0xc3, 0x22, 0x5d]), Data([0x5b, 0x31, 0x5d, 0xff])]
for e in [String.Encoding.utf16, .utf16LittleEndian, .utf16BigEndian, .utf32, .utf32LittleEndian, .utf32BigEndian] { datas.append("[\"é😀\"]".data(using: e)!); datas.append("[1]".data(using: e)!) }
datas += [Data([0xfe, 0xff]) + "[1]".data(using: .utf16BigEndian)!, Data([0xff, 0xfe, 0, 0]) + "[1]".data(using: .utf32LittleEndian)!, Data([0, 0, 0xfe, 0xff]) + "[1]".data(using: .utf32BigEndian)!, Data("[]".utf8), Data([0x5b, 0, 0x5d])]
for d in datas {
    var row: [String: Any] = ["data": d.base64EncodedString()]
    if let v = try? JSONSerialization.jsonObject(with: d) { row["value"] = String(decoding: try JSONSerialization.data(withJSONObject: v, options: [.sortedKeys, .withoutEscapingSlashes]), as: UTF8.self) }
    row["decodes"] = (try? JSONDecoder().decode(J.self, from: d)) != nil
    js.append(row)
}
try JSONSerialization.data(withJSONObject: js, options: [.withoutEscapingSlashes, .sortedKeys]).write(to: URL(fileURLWithPath: CommandLine.arguments[1] + ".json"))
