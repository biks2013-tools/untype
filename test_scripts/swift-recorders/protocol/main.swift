import Foundation
func esc(_ s: String) -> String { s.unicodeScalars.map { String($0.value, radix: 16) }.joined(separator: " ") }
let el = Locale(identifier: "el_GR")
var out = ""
for v in 0...0x10FFFF {
  guard let u = UnicodeScalar(UInt32(v)) else { continue }
  let gc = u.properties.generalCategory
  if gc == .privateUse { continue }
  let s = String(Character(u))
  let f = s.folding(options: [.diacriticInsensitive, .caseInsensitive], locale: el).replacingOccurrences(of: "ς", with: "σ")
  let al = CharacterSet.alphanumerics.contains(u) || CharacterSet.letters.contains(u)
  let l = s.lowercased()
  let a = ("a" + s).count, b = (s + "a").count
  let vs = "a" + s
  let f2 = vs.folding(options: [.diacriticInsensitive, .caseInsensitive], locale: el)
  if gc == .unassigned && f == s && !al && l == s && a == 2 && b == 2 { continue }
  out += "\(String(v, radix:16))\t\(esc(f))\t\(al ? 1 : 0)\t\(esc(l))\t\(a)\(b)\t\(esc(f2))\t\(Character(u).isWhitespace ? 1:0)\n"
}
try out.write(toFile: "scalars.tsv", atomically: true, encoding: .utf8)
func t(_ n: String, _ v: Any) { print(n, "=>", v) }
t("lower sigma", "ΤΕΛΟΣ ΟΣ Σ".lowercased())
t("lower İ", esc("İ".lowercased()))
let pairs = [("ß","ss"),("ß","ẞ"),("ﬁ","fi"),("ς","σ"),("Σ","ς"),("é","e\u{301}"),("É","e\u{301}"),("é","e"),("İ","i"),("ı","i"),("ŉ","ʼn"),("K","k"),("ſ","s"),("Å","å"),("ᾳ","αι"),("ΐ","ΐ"),("Ꭰ","ꭰ"),("ა","Ა"),("a\u{200d}","a"),("a\u{200b}","a"),("a\u{ad}b","ab"),("ａ","a"),("ア","あ"),("ǅ","ǆ"),("µ","μ"),("Ω","ω"),(";",";"),("α\u{301}\u{308}","α\u{308}\u{301}"),("ᾴ","ΆΙ"),("ΰ","Υ\u{308}\u{301}"),("\u{1c80}","в"),("a\0","a"),("a\r\n","a\n"),("","a"),("ﬀ","FF"),("ẞ","SS"),("ٱ","ا"),("가","가"),("\u{345}","ι"),("α\u{345}","ᾳ"),("α\u{345}","αι"),("ᾼ","ᾳ")]
for (a,b) in pairs {
  t("cmp \(a)|\(b)", a.compare(b, options:[.caseInsensitive]).rawValue)
  let w = b.lowercased()
  func r(_ x: Range<String.Index>?, _ s: String) -> String { x.map { "\($0.lowerBound.utf16Offset(in: s))..\($0.upperBound.utf16Offset(in: s))" } ?? "nil" }
  let h = "x" + a + "y"
  t("  ci-range \(a) in x_y for \(b)", w.isEmpty ? "-" : r(h.range(of: w, options:[.caseInsensitive], range: h.startIndex..<h.endIndex, locale:nil), h))
  t("  plain", b.isEmpty ? "-" : r(h.range(of: b), h))
}
for (h,n) in [("<end>\u{301}","<end>"),("a<end>\u{338}b","<end>"),("<<end>end>","<end>"),("a\u{301}<end>","<end>"),("\u{301}<end>","<end>"),("x\r\n<end>","<end>")] {
  t("repl \(esc(h))", esc(h.replacingOccurrences(of: n, with: ""))) }
t("sani", esc("a\r\nb\r\u{301}c\n\u{301}d\u{2028}e".replacingOccurrences(of: #"\r\n|\r|\n"#, with: " ", options: .regularExpression)))
t("trim", esc(" \u{301}a \u{301}".trimmingCharacters(in: .whitespacesAndNewlines)))
t("comps", "a \u{301}b\r\nc\u{200b}d".components(separatedBy: .whitespacesAndNewlines).map(esc))
// decoding
func dec<T: Decodable>(_ ty: T.Type, _ d: Data) { do { t("  ok", try JSONDecoder().decode(ty, from: d)) } catch let e as DecodingError {
  var k = "", c: DecodingError.Context? = nil
  switch e { case .typeMismatch(_, let x): k="typeMismatch"; c=x; case .valueNotFound(_, let x): k="valueNotFound"; c=x; case .keyNotFound(_, let x): k="keyNotFound"; c=x; case .dataCorrupted(let x): k="dataCorrupted"; c=x; @unknown default: break }
  t("  \(k)", "\(c!.debugDescription) ## \(e.localizedDescription)") } catch { t("  other", error) } }
let good = #"{"refine":true,"translate":false,"clipboard":true}"#
func st(_ v: String, _ s: String = "\"x\"", _ o: String = good, _ p: String = "\"opposite\"") -> String { "{\"version\":\(v),\"saved_at\":\(s),\"protocol\":{\"operators\":\(o),\"translation_policy\":\(p)}}" }
let home = FileManager.default.temporaryDirectory.appendingPathComponent("px-\(UUID().uuidString)")
let opt = ProtocolSettingsStoreOptions(home: home)
let sp = protocolSettingsPath(options: opt)
try FileManager.default.createDirectory(at: sp.deletingLastPathComponent(), withIntermediateDirectories: true)
var states: [String] = [st("1"),st("2"),st("1.0"),st("1.5"),st("1e0"),st("1e30"),st("99999999999999999999"),st("-0"),st("true"),st("null"),st("\"1\""),st("[]"),st("{}"),st("1","\"  \""),st("1","null"),st("1","3"),st("1","true"),st("1","\"\\ud800\""),st("1","\"a","{}"),
 st("1","\"x\"","null"),st("1","\"x\"","[]"),st("1","\"x\"","{}"),st("1","\"x\"","3"),st("1","\"x\"","\"s\""),st("1","\"x\"","true"),st("1","\"x\"",#"{"refine":1,"translate":false,"clipboard":true}"#),st("1","\"x\"",#"{"refine":null,"translate":false,"clipboard":true}"#),st("1","\"x\"",#"{"refine":true,"translate":false,"clipboard":true,"input":null,"ask":true}"#),st("1","\"x\"",#"{"refine":true,"translate":false,"clipboard":true,"input":"y"}"#),st("1","\"x\"",#"{"refine":true,"refine":false,"translate":false,"clipboard":true}"#),
 st("1","\"x\"",good,"\"nope\""),st("1","\"x\"",good,"null"),st("1","\"x\"",good,"4"),"","  ","null","[]","3","\"a\"","true","{","{}","{\"version\":1}","{\"version\":1,\"saved_at\":\"a\"}","{\"version\":1,\"saved_at\":\"a\",\"protocol\":[]}","{\"version\":1,\"saved_at\":\"a\",\"protocol\":null}","{\"version\":1,\"saved_at\":\"a\",\"protocol\":{}}",st("1")+"x",st("1")+" \n","\u{feff}"+st("1"),st("1,\"version\":2"),st("01"),st("1,"),"{\"version\":1,}"]
for s in states { t("STATE", s); try Data(s.utf8).write(to: sp)
  do { t("  ok", try loadPersistedProtocolSettings(options: opt)!) } catch { t("  err", (error as! UntypeError).message.replacingOccurrences(of: sp.path, with: "<P>")) } }
for d in [Data([0xff,0xfe]), Data([0x7b,0x22,0xff,0x22,0x3a,0x31,0x7d]), st("1").data(using: .utf16)!, st("1").data(using: .utf16LittleEndian)!] { try d.write(to: sp)
  do { t("  ok", try loadPersistedProtocolSettings(options: opt)!) } catch { t("  err", (error as! UntypeError).message.replacingOccurrences(of: sp.path, with: "<P>")) } }
try FileManager.default.removeItem(at: sp); try FileManager.default.createDirectory(at: sp, withIntermediateDirectories: true)
do { _ = try loadPersistedProtocolSettings(options: opt) } catch { t("dir read", error) }
do { try savePersistedProtocolSettings(ProtocolSettingsSnapshot(operators: OperatorState(refine: true, translate: false, clipboard: true, input: false), translationPolicy: .opposite), options: opt) } catch { t("dir write", error) }
let hf = home.appendingPathComponent("f"); try Data().write(to: hf)
do { try savePersistedProtocolSettings(ProtocolSettingsSnapshot(operators: OperatorState(refine: true, translate: false, clipboard: true, input: false), translationPolicy: .opposite), options: .init(home: hf)) } catch { t("file home", error) }
for s in ["{}","{\"entries\":null}","{\"entries\":[{\"term\":\"a\"}]}","{\"entries\":[{\"term\":\"a\",\"heardAs\":null}]}","{\"entries\":[{\"heardAs\":[]}]}","{\"entries\":[{\"term\":1}]}","{\"entries\":[{\"term\":\"a\",\"heardAs\":[1]}]}","{\"entries\":[{\"term\":\"a\",\"heardAs\":[null]}]}","{\"entries\":[null]}","{\"entries\":3}","[]","x",""] { t("DICT", s); dec(UserDictionary.self, Data(s.utf8)) }
t("exp err", UntypeUIExportActionError.emptyContent.localizedDescription)
t("escaped", NSRegularExpression.escapedPattern(for: "a.b*c+d?e(f)g[h]i{j}k|l^m$n\\o/p-q#r&s~t'u\"v"))
