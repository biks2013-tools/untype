import Foundation
import CryptoKit
var rngState: UInt64 = 42
func rnd(_ n: Int) -> Int { rngState = rngState &* 6364136223846793005 &+ 1442695040888963407; return Int((rngState >> 33) % UInt64(n)) }
func pick<T>(_ a: [T]) -> T { a[rnd(a.count)] }
func js(_ s: String) -> String { String(data: try! JSONSerialization.data(withJSONObject: s, options: [.fragmentsAllowed, .withoutEscapingSlashes]), encoding: .utf8)! }
func err(_ e: Error) -> String { if let u = e as? UntypeError { return "\(u.code)|\(u.message)|\(u.exitCode.rawValue)" }; return "other|\(e.localizedDescription)" }
var out: [String: Any] = [:]
struct Plain: LocalizedError { let t: String; var errorDescription: String? { t } }
final class Sock: RealtimeWebSocketClient, @unchecked Sendable {
  var log: [String] = []; var h = RealtimeWebSocketHandlers(); var autoSetup = false
  func setHandlers(_ x: RealtimeWebSocketHandlers) { h = x }
  func connect() async throws { log.append("connect") }
  func sendText(_ t: String) async throws { log.append("send:" + t); if autoSetup, t.contains("\"setup\"") { await h.text("{\"setupComplete\":{}}") } }
  func sendBinary(_ d: Data) async throws { log.append("bin:\(d.count):" + SHA256.hash(data: d).map { String(format: "%02x", $0) }.joined()) }
  func close() { log.append("close") }
}
func tone(_ a: Double, _ ms: Int) -> Data { var d = Data(); for i in 0..<(16*ms) { let v = Int16((i % 2 == 0 ? 1.0 : -1.0) * a * 32767); withUnsafeBytes(of: v.littleEndian) { d.append(contentsOf: $0) } }; return d }
func handlers(_ s: Sock) -> TranscriberEventHandlers { TranscriberEventHandlers(partial: { s.log.append("partial:" + $0) }, final: { s.log.append("final:" + $0) }, error: { s.log.append("error:" + err($0)) }) }
func run(_ t: RuntimeTranscriber, _ s: Sock, _ steps: [[String: Any]], text: (String) async -> Void) async -> [String] {
  t.setHandlers(handlers(s))
  for st in steps {
    do {
      if st["start"] != nil { try await t.start() }
      if let a = st["audio"] as? [Double] { try await t.pushAudio(tone(a[0], Int(a[1]))) }
      if let b = st["raw"] as? String { try await t.pushAudio(Data(base64Encoded: b)!) }
      if let x = st["text"] as? String { await text(x) }
      if st["commit"] != nil { try await t.commit() }
      if st["stop"] != nil { try await t.stop() }
      if let e = st["socketError"] as? String { await s.h.error(Plain(t: e)) }
      if let e = st["closeError"] as? String { await s.h.error(RealtimeWebSocketCloseError(code: 1008, reason: e)) }
      if let e = st["untypeError"] as? String { await s.h.error(UntypeError.sonioxProtocol(e)) }
      if st["closed"] != nil { await s.h.closed() }
    } catch { s.log.append("threw:" + err(error)) }
  }
  return s.log
}
let oddFrames = ["", "  \n", "not json", "[1]", "\"x\"", "5", "null", "{}", "\u{FEFF}{\"tokens\":[{\"text\":\"bom\"}]}", "{\"a\":1,}", "{'a':1}", "{\"a\":NaN}", "{\"tokens\":[{\"text\":\"\\ud83d\",\"is_final\":true}]}", "{\"tokens\":[{\"text\":\"\\ud83d\\ude00\",\"is_final\":true}]}",
 "{\"tokens\":[{\"text\":\"dup1\",\"text\":\"dup2\"}]}", "{\"tokens\":[{\"text\":\"a\"},5]}", "{\"tokens\":[{\"text\":\"a\"},null]}", "{\"tokens\":{\"text\":\"a\"}}", "{\"tokens\":[{\"text\":5}, {\"text\":\"ok\",\"is_final\":1}]}", "{\"tokens\":[{\"text\":\"one\",\"is_final\":1.0}]}", "{\"tokens\":[{\"text\":\"two\",\"is_final\":2}]}", "{\"tokens\":[{\"text\":\"s\",\"is_final\":\"true\"}]}", "{\"tokens\":[{\"text\":\"n\",\"is_final\":null},{\"text\":\"<fin>\"}]}",
 "{\"error_code\":null}", "{\"error_message\":null}", "{\"error_code\":\"401\",\"error_message\":\"text code\"}", "{\"error_code\":401.0}", "{\"error_code\":401.5}", "{\"error_code\":true}", "{\"error_code\":403,\"error_message\":\"no\"}", "{\"error_code\":402}", "{\"error_code\":503}", "{\"error_code\":4.01e2,\"error_message\":\"e\"}", "{\"error_code\":99999999999999999999}", "{\"error_code\":9223372036854775808}", "{\"error_code\":1e300}", "{\"error_code\":-0.0}", "{\"error_code\":400,\"error_message\":\"INSUFFICIENT FUNDS\"}", "{\"error_code\":400,\"error_message\":\"please Add Funds\"}", "{\"error_message\":\"only\"}", "{\"error_message\":5}",
 "{\"finished\":true}", "{\"finished\":1}", "{\"finished\":\"yes\"}", "{\"a\":1} x", "{\"a\":\"\u{1}\"}", "{\"a\":\"tab\there\"}", "{\"a\":01}", "{\"a\":+1}", "{\"a\":.5}", "{\"a\":1.}", "// c\n{}", "{\"a\":\"\\x\"}", "{\"a\":1e999}", "{\"a\":\"\u{0}\"}"]
let words = ["hi ", "there", " my", "Καλη", "μέρα", " ", ".", ",", "e\u{301}", "\u{301}", "é", "a", "ab", "ba", "aba", "<end>", "<fin>", "", "👩‍👩‍👧", "\u{1F468}", "\u{200D}", "\r", "\n", " 5", "½", " 東京", "Hello world", " world", "\u{200B}", "🇬", "🇷"]
func sonioxOptions(_ i: Int, vf: SonioxVoiceFilterMode?) -> (SonioxTranscriberOptions, [String: Any]) {
  let langs = pick([["auto"], ["el", "en"], ["en"], [], ["auto", "en"]]); let ctx: String? = pick([nil, "", "  \n", "About a/b \"q\" \\ κα\u{1}\u{7f}\u{2028}\t"]); let terms = pick([[], ["BikS2013", "a/b", "é"]]); let ed = rnd(2) == 0
  let o = SonioxTranscriberOptions(apiKey: "k/é\"", model: "stt-rt-v6", endpoint: "wss://x/", languages: langs, sampleRate: 16000, enableEndpointDetection: ed, transcriptionContext: ctx, finalizeDrainNanoseconds: 0, voiceFilter: vf, terms: terms)
  var d: [String: Any] = ["languages": langs, "endpointDetection": ed, "terms": terms]; if let ctx { d["context"] = ctx }
  return (o, d)
}
func tokensFrame(_ filter: Bool, _ clock: inout Int) -> String {
  let n = 1 + rnd(5); var ts: [String] = []
  for _ in 0..<n {
    var f = ["\"text\":" + js(pick(words))]
    let k = rnd(6); if k < 3 { f.append("\"is_final\":true") } else if k < 5 { f.append("\"is_final\":false") }
    if filter { if rnd(5) > 0 { let e = clock + rnd(400); f.append("\"start_ms\":\(clock)"); if rnd(6) > 0 { f.append("\"end_ms\":\(e)") }; clock = e + rnd(100) }
      let sp = rnd(8); if sp < 3 { f.append("\"speaker\":\"1\"") } else if sp < 5 { f.append("\"speaker\":\"2\"") } else if sp == 5 { f.append("\"speaker\":2") } else if sp == 6 { f.append("\"speaker\":null") } }
    ts.append("{" + f.joined(separator: ",") + "}")
  }
  return "{\"tokens\":[" + ts.joined(separator: ",") + "]}"
}
let sample = VoiceSample(pcm: tone(0.1, 1000), sampleRate: 16000)
var soniox: [[String: Any]] = []
func addSoniox(_ i: Int, _ vfName: String, _ steps: [[String: Any]]) async {
  let vf: SonioxVoiceFilterMode? = vfName == "none" ? nil : vfName == "learn" ? .learn : .filter(sample: vfName == "wrong" ? VoiceSample(pcm: sample.pcm, sampleRate: 8000) : sample)
  let (o, d) = sonioxOptions(i, vf: vf); let s = Sock(); let t = SonioxTranscriber(options: o, socket: s)
  t.onVoiceFilterEvent = { e in switch e { case .summary(let x): s.log.append("vf:" + x); case .learned(let p, let w): s.log.append("learned:\(w):\(p.sampleRate):\(p.pcm.count):" + SHA256.hash(data: p.pcm).map { String(format: "%02x", $0) }.joined()); case .notLearned(let w): s.log.append("notLearned:\(w)") } }
  let log = await run(t, s, steps) { await t.handleTextFrame($0) }
  soniox.append(["voiceFilter": vfName, "options": d, "steps": steps, "log": log])
}
await addSoniox(0, "wrong", [["start": 1], ["stop": 1]])
await addSoniox(0, "none", [["raw": "AAEC"], ["commit": 1], ["stop": 1], ["start": 1], ["start": 1], ["raw": "AAEC"], ["closed": 1], ["raw": "AAEC"], ["commit": 1]])
await addSoniox(0, "none", [["start": 1], ["socketError": "The network connection was lost."], ["raw": "AAEC"], ["stop": 1], ["closeError": "bye"], ["untypeError": "u"]])
for f in oddFrames { await addSoniox(0, "none", [["start": 1], ["text": f], ["raw": "AAEC"], ["text": "{\"tokens\":[{\"text\":\"<end>\"}]}"], ["stop": 1]]) }
for i in 0..<240 { let vf = pick(["none", "none", "filter", "learn"]); var c = pick([0, 0, 1000]); var st: [[String: Any]] = [["start": 1]]
  for _ in 0..<(3 + rnd(8)) { if rnd(4) == 0 { st.append(["audio": [Double(pick([1, 10, 100, 500])) / 1000.0, Double(100 + rnd(1500))]]) }; if rnd(12) == 0 { st.append(["commit": 1]) }; st.append(["text": tokensFrame(vf != "none", &c)]) }
  st.append(["stop": 1]); await addSoniox(i, vf, st) }
out["soniox"] = soniox
// ElevenLabs
var el: [[String: Any]] = []
func addEl(_ prev: String?, _ steps: [[String: Any]]) async { let s = Sock(); let t = ElevenLabsTranscriber(options: ElevenLabsTranscriberOptions(apiKey: "k", model: "m", endpoint: "wss://x", languages: ["en"], sampleRate: 16000, enableEndpointDetection: true, previousText: prev, commitDrainNanoseconds: 0), socket: s)
  let log = await run(t, s, steps) { await t.handleTextFrame($0) }; var d: [String: Any] = ["steps": steps, "log": log]; if let prev { d["previousText"] = prev }; el.append(d) }
await addEl("a/b \"κ\"", [["raw": "AA=="], ["commit": 1], ["start": 1], ["start": 1], ["raw": ""], ["raw": "+/+/AQ=="], ["raw": "AQ=="], ["commit": 1], ["stop": 1], ["stop": 1], ["raw": "AQ=="]])
await addEl(nil, [["start": 1], ["raw": "AQID"], ["closed": 1], ["raw": "AQID"], ["stop": 1]])
for e in ["The network connection was lost.", "HTTP 401", "Forbidden", "API Key bad", "unauthorised", "author"] { await addEl("", [["start": 1], ["socketError": e], ["raw": "AQ=="], ["closeError": e], ["untypeError": e], ["stop": 1]]) }
let elFrames = oddFrames + ["{\"message_type\":\"session_started\"}", "{\"message_type\":\"partial_transcript\",\"text\":\"\"}", "{\"message_type\":\"partial_transcript\",\"text\":\" x \"}", "{\"type\":\"partial_transcript\",\"text\":\"via type\"}", "{\"message_type\":5,\"type\":\"partial_transcript\",\"text\":\"num\"}", "{\"message_type\":\"committed_transcript\",\"text\":\" \\u200b hi \\n\"}", "{\"message_type\":\"committed_transcript\",\"text\":\"  \"}", "{\"message_type\":\"committed_transcript\"}", "{\"message_type\":\"committed_transcript_with_timestamps\",\"text\":\"ts\"}", "{\"message_type\":\"error\"}", "{\"message_type\":\"error\",\"error\":\"quota\"}", "{\"message_type\":\"error\",\"error\":\"quota\",\"detail\":\"d\"}", "{\"type\":\"error\",\"error_type\":\"t\",\"message\":\"m 403\"}", "{\"message_type\":\"error\",\"error_type\":\"x\",\"message\":7,\"detail\":\"api key\"}", "{\"message_type\":\"auth_error\",\"error\":\"no\"}"]
for f in elFrames { await addEl(nil, [["start": 1], ["text": f]]) }
out["elevenLabs"] = el
// Google
var goo: [[String: Any]] = []
func addG(_ langs: [String], _ ed: Bool, _ model: String, _ steps: [[String: Any]]) async { let s = Sock(); s.autoSetup = true; let t = GoogleTranscriber(options: GoogleTranscriberOptions(apiKey: "k", model: model, endpoint: "wss://x", languages: langs, sampleRate: 16000, enableEndpointDetection: ed, commitDrainNanoseconds: 0), makeSocket: { s }, now: { Date(timeIntervalSince1970: 0) })
  let log = await run(t, s, steps) { await t.handleTextFrame($0) }; goo.append(["languages": langs, "endpointDetection": ed, "model": model, "steps": steps, "log": log]) }
for ed in [true, false] { for l in [["auto"], ["el", "en"], [], ["auto", "el"]] { await addG(l, ed, pick(["m/x", "models/y", "é"]), [["raw": "AQI="], ["commit": 1], ["start": 1], ["start": 1], ["raw": ""], ["raw": "AAAA"], ["commit": 1], ["raw": "AQI/+w=="], ["raw": "AAAA"], ["commit": 1], ["commit": 1], ["raw": "AQ=="], ["stop": 1], ["stop": 1], ["raw": "AQ=="]]) } }
let gFrames = oddFrames + ["{\"setupComplete\":null}", "{\"error\":{\"message\":\"API key not valid\"}}", "{\"error\":{}}", "{\"error\":\"x\"}", "{\"error\":{\"message\":\"thing is not found\"}}", "{\"error\":{\"message\":\"Permission denied\"}}", "{\"error\":{\"message\":\"Request contains an invalid argument.\"}}", "{\"serverContent\":5}", "{\"serverContent\":{\"interimInputTranscription\":{\"text\":\"\"},\"inputTranscription\":{\"text\":\" \\n\"}}}", "{\"serverContent\":{\"interimInputTranscription\":{\"text\":\"in\"},\"inputTranscription\":{\"text\":\" fin \"}}}", "{\"serverContent\":{\"interimInputTranscription\":null}}"]
for f in gFrames { await addG(["el"], true, "m", [["start": 1], ["text": f], ["raw": "AQ=="], ["stop": 1]]) }
for e in ["The network connection was lost.", "API key", "is not supported"] { await addG(["el"], true, "m", [["start": 1], ["socketError": e], ["closed": 1], ["raw": "AQ=="], ["commit": 1], ["stop": 1]]); await addG(["el"], true, "m", [["start": 1], ["closeError": e], ["closed": 1]]) }
out["google"] = goo
out["classify"] = ["API KEY", "permission", "Unauthenticated", "unauthorized", "forbidden", "x IS NOT FOUND", "not supported", "Invalid Argument", "other", ""].map { [$0, err(GoogleTranscriber.classify($0))] }
// Requests
let endpoints = ["wss://api.elevenlabs.io/v1/speech-to-text/realtime", "ws://localhost:8080", "ws://localhost:8080/", "WSS://x.com/a", "https://x.com", "wss://", "wss:///p", "wss:x", "", "x", "wss://h/p?model_id=old&z=1&language_code=fr&keep=a%20b%26c+d", "wss://h/p?", "wss://h/p?a", "wss://h/p?a=", "wss://h/p?=b", "wss://h/p?&&", "wss://h/p?a=b=c", "wss://h/p#frag", "wss://h/p?x=1#frag", "wss://h/a b", "wss://h/κ?q=κ", "wss://user:pw@h:99/p", "wss://h:abc/p", "wss://h/%zz", "wss://h/%41%2f", "wss://ex ample.com/", "wss://[::1]:80/x", " wss://h/p", "wss://h/p ", "wss://h/a/../b/./c", "wss://h?x=y", "wss://κόσμος.gr/x", "wss://h/a|b\"c<d>", "wss://h/p?q=a|b\"[]{}'", "wss://H.COM/P", "wss://h/p?q=%zz", "wss://:80/x", "wss://h:/x", "wss://h:99999/x", "wss://user@/x", "wss//h", "://h", "1ss://h", "wss://h/%41 b", "wss://h/p?q=%20 x", "wss://h/p?q=%20%zz", "wss://h/p?a=%FF", "wss://h/p?a%3Db=%26", "wss://h/p#a b", "wss://h/p#a#b", "wss://h/p?a#b?c", "wss://h/[x]", "wss://h/p?[x]", "wss://a:b:c@h/", "wss://us er@h/", "wss://h%41/x", "wss://h_x/", "wss://h\\x/p", "wss://h/a\\b", "wss://[::1/x", "wss://::1/x", "wss://h.com./", "wss://h:-1/", "wss://h/é", "wss://É.com/", "wss://h/p?a=é&b=%C3%A9", "wss://h/a:b@c;d=e,f!$'()*+~", "wss://h/p?a='!$()*,;:@/?+~", "wss://a@b@h/", "wss://h/p/%4", "wss://h\n/p", "wss://h/p\n", "wss://h<x>/", "wss://ex%20ample/x", "wss://h:80:90/", "wss://h/p?model_id&keyterms=x&language_code"]
let terms = ["Untype", "a b", "a&b", "a=b", "a+b", "a;b", "a/b?c", "é", "e\u{301}", "κ", "👍", "a%20b", "a#b", "it's", "[]{}|\\^`\"<>", "!$()*,:@-._~", "\n\t", ""]
var reqs: [[String: Any]] = []
func er(_ e: String, _ langs: [String], _ kt: [String], _ ed: Bool) { var d: [String: Any] = ["endpoint": e, "languages": langs, "keyterms": kt, "endpointDetection": ed]
  do { let r = try ElevenLabsTranscriber.request(options: ElevenLabsTranscriberOptions(apiKey: "k", model: "m odel/1", endpoint: e, languages: langs, sampleRate: 24000, enableEndpointDetection: ed, keyterms: kt)); d["elevenLabs"] = r.url!.absoluteString } catch { d["elevenLabs"] = "ERR " + err(error) }
  do { let r = try GoogleTranscriber.request(options: GoogleTranscriberOptions(apiKey: "k", model: "m", endpoint: e, languages: langs, sampleRate: 16000, enableEndpointDetection: ed)); d["google"] = r.url!.absoluteString } catch { d["google"] = "ERR " + err(error) }
  do { _ = try SonioxTranscriber(options: SonioxTranscriberOptions(apiKey: "k", model: "m", endpoint: e, languages: langs, sampleRate: 16000, enableEndpointDetection: ed)); d["soniox"] = URL(string: e)!.absoluteString } catch { d["soniox"] = "ERR " + err(error) }
  reqs.append(d) }
for e in endpoints { er(e, ["en"], [], true) }
er("wss://h/p", ["auto"], terms, false); er("wss://h/p", [], terms, false); er("wss://h/p", ["auto", "el"], [], false); er("wss://h/p", ["e l"], [], true)
do { _ = try GoogleTranscriber.request(options: GoogleTranscriberOptions(apiKey: "k", model: "m", endpoint: "wss://h", languages: [], sampleRate: 24000, enableEndpointDetection: true)) } catch { out["googleRate"] = err(error) }
out["requests"] = reqs
let dict = (0..<60).map { "t\($0)" }
out["keyterms"] = [([], dict), (["a", "b"], ["b", "é", "e\u{301}", "12345678901234567890", "123456789012345678901", "👩‍👩‍👧👩‍👩‍👧👩‍👩‍👧"]), ((0..<55).map { "f\($0)" }, ["x"]), (["e\u{301}"], ["é"])].map { ["file": $0.0, "dictionary": $0.1, "result": ElevenLabsTranscriberOptions.keyterms(file: $0.0, dictionary: $0.1)] }
// Balance
let bal = ["{}", "[]", "x", "", "{\"available_balance_usd\":\"3.40\"}", "{\"available_balance_usd\":3.4}", "{\"available_balance_usd\":\" 3.4 \"}", "{\"available_balance_usd\":\"\\n3.4\"}", "{\"available_balance_usd\":\"0\"}", "{\"available_balance_usd\":-1}", "{\"available_balance_usd\":true}", "{\"available_balance_usd\":null}", "{\"available_balance_usd\":\"\"}", "{\"available_balance_usd\":\"5.\"}", "{\"available_balance_usd\":\".5\"}", "{\"available_balance_usd\":\"+5\"}", "{\"available_balance_usd\":\"1e2\"}", "{\"available_balance_usd\":\"1,5\"}", "{\"available_balance_usd\":\"$5\"}", "{\"available_balance_usd\":\"inf\"}", "{\"available_balance_usd\":\"1 \",\"balance_exhausted\":1,\"autopay_enabled\":0}", "{\"available_balance_usd\":2,\"balance_exhausted\":\"true\",\"autopay_enabled\":\"true\"}", "{\"available_balance_usd\":0,\"balance_exhausted\":false,\"autopay_enabled\":true}", "{\"available_balance_usd\":2,\"balance_exhausted\":2,\"autopay_enabled\":1.0}", "\u{FEFF}{\"available_balance_usd\":2}"]
out["balance"] = bal.map { b -> [String: Any] in do { let x = try SonioxBalance.parse(Data(b.utf8)); return ["in": b, "available": "\(x.availableUsd)", "exhausted": x.exhausted, "autopay": x.autopayEnabled] } catch { return ["in": b, "error": err(error)] } }
let amounts = [0, 0.004, 0.005, 0.015, 0.125, 0.375, 1.005, 2.5, 3.4, 4.999, 5, 9.02, 12.345, 1234567.891, -1, -0.001, 0.12, 0.119, 0.24, 1.08]
out["usd"] = amounts.map { ["value": $0, "text": BalanceWarningPolicy.formatUsd($0)] as [String: Any] }
var msgs: [[String: Any]] = []
for a in amounts { for t in [nil, 0, 5, 2000000] as [Double?] { for f in [(false, false), (true, false), (false, true)] { var d: [String: Any] = ["available": a, "exhausted": f.0, "autopay": f.1]; if let t { d["threshold"] = t }; if let n = BalanceWarningPolicy.lowBalanceNotice(for: SonioxBalance(availableUsd: a, exhausted: f.0, autopayEnabled: f.1), thresholdUsd: t) { d["notice"] = n }; msgs.append(d) } } }
out["notices"] = msgs
out["balanceTexts"] = [SonioxBalanceClient.endpoint.absoluteString, SonioxBalanceClient.organizationKeyName, SonioxBalanceClient.howToGetKey]
out["balancePrefs"] = ["{}", "{\"thresholdUsd\":5}", "{\"thresholdUsd\":null}", "{\"thresholdUsd\":0}", "{\"thresholdUsd\":2.5,\"x\":1}", "{\"thresholdUsd\":\"5\"}"].map { s -> [String: Any] in if let p = try? JSONDecoder().decode(BalanceAlertPreferences.self, from: Data(s.utf8)) { return ["in": s, "on": p.isOn, "out": String(data: try! JSONEncoder().encode(p), encoding: .utf8)!] }; return ["in": s] }
out["voicePrefs"] = ["{}", "{\"enabled\":true}", "{\"enabled\":false}", "{\"enabled\":null}", "{\"enabled\":1}"].map { s -> [String: Any] in if let p = try? JSONDecoder().decode(VoiceFilterPreferences.self, from: Data(s.utf8)) { return ["in": s, "on": p.isOn, "out": String(data: try! JSONEncoder().encode(p), encoding: .utf8)!] }; return ["in": s] }
// Voice sample
var samples: [[String: Any]] = []
for (n, r) in [(0, 16000), (3, 16000), (32000, 16000), (100, 0), (1000, 11025), (1001, 44100), (10, 7)] { let v = VoiceSample(pcm: Data(count: n), sampleRate: r); samples.append(["bytes": n, "rate": r, "seconds": "\(v.seconds)", "lead": v.lead.count, "leadMs": v.leadMs]) }
out["samples"] = samples
let tmp = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
let wav = tmp.appendingPathComponent("a/voice-sample.wav")
try VoiceSampleStore.save(VoiceSample(pcm: Data([1, 2, 3, 4, 5]), sampleRate: 44100), to: wav)
let good = try Data(contentsOf: wav); out["wav"] = good.base64EncodedString()
var loads: [[String: Any]] = []
func ld(_ d: Data) { try! d.write(to: wav); do { let v = try VoiceSampleStore.load(from: wav)!; loads.append(["data": d.base64EncodedString(), "pcm": v.pcm.base64EncodedString(), "rate": v.sampleRate]) } catch { loads.append(["data": d.base64EncodedString(), "error": err(error).replacingOccurrences(of: wav.path, with: "<P>")]) } }
ld(good); ld(good.prefix(44)); ld(good.prefix(45)); ld(Data()); for i in [0, 8, 12, 15, 20, 21, 22, 34, 36, 24, 27, 4, 40] { var g = good; g[i] = g[i] &+ 1; ld(g) }
out["loads"] = loads
out["samplePath"] = VoiceSampleStore.path(home: URL(fileURLWithPath: "/h/x")).path
try FileManager.default.setAttributes([.posixPermissions: 0], ofItemAtPath: wav.path); do { _ = try VoiceSampleStore.load(from: wav) } catch { out["loadDenied"] = err(error) }
try FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: wav.path)
do { _ = try VoiceSampleStore.load(from: tmp.appendingPathComponent("a")) } catch { out["loadFolder"] = err(error) }
do { try VoiceSampleStore.save(sample, to: wav.appendingPathComponent("x/y.wav")) } catch { out["saveUnderFile"] = err(error) }
// Meter
var meters: [[String: Any]] = []
for r in [16000, 8000, 44100, 50] { var m = StreamLevelMeter(sampleRate: r); let au: [[Double]] = [[0.1, 333], [0.01, 501], [0, 20], [1, 45]]; for a in au { m.append(tone(a[0], Int(a[1]))) }; m.append(Data([1])); m.append(Data([1, 2, 3]))
  var q: [[String: Any]] = []; for _ in 0..<40 { let f = rnd(2500) - 100, t = f + rnd(900) - 50; var d: [String: Any] = ["from": f, "to": t]; if let l = m.levelDb(fromMs: f, toMs: t) { d["db"] = "\(l)" }; q.append(d) }; meters.append(["rate": r, "audio": au, "queries": q]) }
do { var m = StreamLevelMeter(sampleRate: 100); var d = Data(); for i in 0..<34000 { let v = Int16(truncatingIfNeeded: i); withUnsafeBytes(of: v.littleEndian) { d.append(contentsOf: $0) } }; m.append(d); var q: [[String: Any]] = []; for f in [0, 39990, 40000, 40010, 100000, 339900, 340000] { var x: [String: Any] = ["from": f, "to": f + 100]; if let l = m.levelDb(fromMs: f, toMs: f + 100) { x["db"] = "\(l)" }; q.append(x) }; out["longMeter"] = q }
out["meters"] = meters
var ranges: [[Int]] = []; var st = -1
for v in 0...0x110000 { var on = false; if v < 0x110000, let u = Unicode.Scalar(UInt32(v)) { let c = Character(u); on = c.isLetter || c.isNumber }; if on, st < 0 { st = v } else if !on, st >= 0 { ranges.append([st, v - 1]); st = -1 } }
out["spokenRanges"] = ranges
let data = try JSONSerialization.data(withJSONObject: out, options: [.sortedKeys, .withoutEscapingSlashes]); try data.write(to: URL(fileURLWithPath: CommandLine.arguments[1])); print(data.count)
exit(0)
