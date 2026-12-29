import Foundation
struct RNG { var s: UInt64
  mutating func next() -> UInt64 { s &+= 0x9E3779B97F4A7C15; var z = s; z = (z ^ (z >> 30)) &* 0xBF58476D1CE4E5B9; z = (z ^ (z >> 27)) &* 0x94D049BB133111EB; return z ^ (z >> 31) }
  mutating func n(_ k: Int) -> Int { Int(next() % UInt64(k)) }
  mutating func pick<T>(_ a: [T]) -> T { a[n(a.count)] } }
var rg = SG()
var r = RNG(s: UInt64(CommandLine.arguments[2])!)
let N = Int(CommandLine.arguments[1])!
let el = Locale(identifier: "el_GR")
struct SG: RandomNumberGenerator { mutating func next() -> UInt64 { r.next() } }
func u(_ s: String.Index, _ t: String) -> Int { s.utf16Offset(in: t) < 0 ? 0 : t.utf8.distance(from: t.startIndex, to: s) }
let bases = "aAzZßẞſıİﬁǅΆάΑαΩώΐΰςσΣᾳᾼᾴἄῷϋйЙёЁїאبक़কதกกำขаガがハㄱᄀ한각漢1٣²½_#🙂👍🏽é".unicodeScalars.map { String($0) } + ["\u{1c80}","\u{0958}","\u{0f43}","\u{1fbe}","\u{37a}"]
let marks = ["\u{300}","\u{301}","\u{308}","\u{342}","\u{345}","\u{338}","\u{483}","\u{5b8}","\u{64e}","\u{93c}","\u{94d}","\u{93e}","\u{9be}","\u{e31}","\u{e33}","\u{3099}","\u{309a}","\u{20dd}","\u{20e3}","\u{fe0f}","\u{200d}","\u{200c}","\u{1f3fb}","\u{1161}","\u{11a8}","\u{ad}","\u{200b}","\u{600}","\u{1cd0}","\u{1dc0}"]
let words = ["command","Command","COMMAND","commands","send","SEND","cancel","literal","phrase","refine","translate","status","ask","windowtext","bogus","on","off","ON","Off","τέλος","Τέλος","ΤΕΛΟΣ","τελοσ","εντολής","ΕΝΤΟΛΗΣ","Εντολής","εντολη\u{301}ς","ακύρωση","ΑΚΥΡΩΣΗ","text","κείμενο","ΐδιο","café","naïve","/send","/SEND","/τέλος","/ΤΕΛΟΣ","x/send","/sender","/straße","/STRASSE","🙂","👨‍👩‍👧","🇬🇷","ᾳδω","ΑΔΩ","ΆΙΔΩ","ﬁnd","find","straße","Straße","STRASSE","1","2013"]
let seps = [" "," "," "," "," ",", ",". ","  ","\n","\r\n","\t","-","","\u{a0}","\u{200b}"," \u{301}","; ","\u{37e} ","… ","! ","·","'"]
func exotic(_ k: Int) -> String { var s = ""; for _ in 0..<(1 + r.n(k)) { s += r.n(5) < 3 ? r.pick(bases) : r.n(3) == 0 ? r.pick(seps) : r.pick(marks) }; return s }
func text(_ k: Int) -> String { var s = r.n(8) == 0 ? r.pick(seps) : ""; for _ in 0..<r.n(k + 1) { s += r.n(10) == 0 ? exotic(3) : r.pick(words); if r.n(12) == 0 { s += r.pick(marks) }; s += r.pick(seps) }; return s }
let markerSets = [
  MarkerConfig(commandPhrase: "command", sectionEndPhrase: "command send", sectionEndAliases: ["τέλος εντολής"], sectionCancelPhrase: "command cancel", literalNextPhrase: "literal phrase"),
  MarkerConfig(commandPhrase: " Command! ", sectionEndPhrase: "/send", sectionEndAliases: ["Τέλος", " /send ", "/ΤΈΛΟΣ", ""], sectionCancelPhrase: "ακύρωση", literalNextPhrase: "/literal"),
  MarkerConfig(commandPhrase: "/straße", sectionEndPhrase: "find", sectionEndAliases: ["άιδω", "ΆΔΩ", "send", "1"], sectionCancelPhrase: "τέλος-εντολής", literalNextPhrase: "café"),
  MarkerConfig(commandPhrase: "!!", sectionEndPhrase: "/", sectionEndAliases: ["กำ x"], sectionCancelPhrase: "straße", literalNextPhrase: "on"),
  MarkerConfig(commandPhrase: "command", sectionEndPhrase: "send", sectionEndAliases: [], sectionCancelPhrase: "cancel", literalNextPhrase: "literal", voiceCommandsEnabled: false)]
var last = ""
func trace(_ s: String) { last = s; if CommandLine.arguments.count > 4 { FileHandle.standardError.write((s.debugDescription + "\n").data(using: .utf8)!) } }
func ops(_ o: OperatorState) -> String { OperatorKey.allCases.map { o.value(for: $0) ? "1" : "0" }.joined() }
func act(_ a: ProtocolAction) -> [Any] { switch a {
  case .stateChanged(let k, let v, let t): return ["state", k.rawValue, v, (t?.rawValue as Any?) ?? NSNull()]
  case .statusReported(let s): return ["status", ops(s.operators), s.translationPolicy.rawValue, s.pendingSection]
  case .sectionSubmitted(let i, let t, let o): return ["submitted", i, t, o.map(\.rawValue)]
  case .sectionCancelled(let i, let q): return ["cancelled", i, q.rawValue]
  case .warning(let m): return ["warning", m]
  case .sectionEmpty: return ["empty"] } }
func event(_ a: ProtocolAction) -> ProtocolEvent? { switch a {
  case .stateChanged(let k, let v, let t): return .stateChanged(key: k, value: v, targetPolicy: t)
  case .statusReported(let s): return .statusReported(s)
  case .sectionSubmitted(let i, let t, _): return .sectionSubmitted(sectionId: i, rawText: t)
  case .sectionCancelled(let i, let q): return .sectionCancelled(sectionId: i, reason: q)
  case .warning(let m): return .warning(message: m)
  case .sectionEmpty: return nil } }
// A text on which the Swift code itself would trap is left out: a lone mark after a control character.
func stripFresh(_ text: String, _ d: [MarkerDefinition]) -> String { var o = text; var at = 0
  while at < o.utf8.count { guard let m = findFirstMarker(in: o, definitions: d, startAt: o.utf8.index(o.startIndex, offsetBy: at)) else { break }
    let e = m.kind == .stateCommand ? consumeCommandArgs(in: o, start: m.end).end : m.end; let a = u(m.start, o)
    o = String(decoding: Array(o.utf8.prefix(a)) + [32] + Array(o.utf8.dropFirst(u(e, o))), as: UTF8.self); at = a }
  return normalizePayloadWhitespace(o) }
var stale: [Any] = []
var root: [String: Any] = [:]
var norm: [Any] = [], find: [Any] = [], consume: [Any] = [], machine: [Any] = [], render: [Any] = [], dict: [Any] = [], clean: [Any] = [], heard: [Any] = [], events: [Any] = [], same: [Any] = [], timeline: [Any] = []
func norms(_ t: String) { norm.append([t, normalizeOrdinaryMarker(t), normalizePayloadWhitespace(t)]) }
for _ in 0..<N { norms(text(6)); norms(exotic(6)) }
func has(_ t: String) -> Bool { let s = Array(t.unicodeScalars); for i in s.indices { if (i == 0 || [0xa,0xd,0x9,0x2028,0x200b,0xad].contains(s[i-1].value) ), s[i].properties.isGraphemeExtend || [0x200d,0xe33,0x93e,0x1161].contains(s[i].value) { return true } }; return false }
for _ in 0..<(2*N) { let t = text(8); if has(t) { continue }; let k = r.n(markerSets.count); let d = markerDefinitions(for: markerSets[k])
  trace("find \(k) \(t)"); let m = findFirstMarker(in: t, definitions: d)
  let i = t.index(t.startIndex, offsetBy: r.n(t.count + 1)); let m2 = findFirstMarker(in: t, definitions: d, startAt: i)
  func e(_ m: MarkerMatch?) -> Any { m.map { [$0.kind.rawValue, $0.phrase, u($0.start, t), u($0.end, t)] as [Any] } ?? NSNull() }
  find.append([k, t, e(m), u(i, t), e(m2), stripFresh(t, d)]); let real = stripMarkersForDisplay(t, definitions: d); if real != stripFresh(t, d) { stale.append([k, t, real, stripFresh(t, d)]) }
  let c = consumeCommandArgs(in: t, start: i); consume.append([t, u(i, t), (c.operatorName as Any?) ?? NSNull(), (c.value as Any?) ?? NSNull(), u(c.end, t)]) }
for _ in 0..<N { let k = r.n(markerSets.count); let o = OperatorState(refine: r.n(2)==0, translate: false, clipboard: r.n(2)==0, input: false, windowText: r.n(2)==0); let p = r.pick(TranslationPolicy.allCases)
  let sm = VoiceCommandStateMachine(markers: markerSets[k], initialOperators: o, translationPolicy: p); let mo = MemoryOutput(); let w = JsonlProtocolWriter(output: mo); try w.write(.sessionStarted)
  var steps: [Any] = []; for _ in 0..<(1 + r.n(5)) { var t = text(7); while has(t) { t = text(7) }; trace("process \(k) \(t)"); let q = sm.processFinal(t); for a in q.actions { if let e = event(a) { try w.write(e) } }; let fr = stripFresh(t, sm.definitions); if fr != q.visibleText { stale.append([k, t, q.visibleText, fr]) }; steps.append([t, fr, q.actions.map(act), ops(sm.state), sm.statusReport.pendingSection]) }
  let submit = r.n(2) == 0; let dr = sm.drainForShutdown(options: .init(submitPending: submit)); for a in dr { if let e = event(a) { try w.write(e) } }
  try w.write(.sessionEnded(reason: "a/b \"q\"")); w.end(); try w.write(.sessionStarted)
  machine.append([k, ops(o), p.rawValue, steps, submit, dr.map(act), sm.makeSectionId(), mo.text]) }
for _ in 0..<(N/2) { let mo = MemoryOutput(); let mode = r.pick(OutputMode.allCases); let tty = r.n(4) != 0; let cols = r.pick([0, 5, 10, 80]); let q = TranscriptRenderer(output: mo, mode: mode, isTTY: tty, terminalColumns: cols)
  var steps: [Any] = []; for _ in 0..<(2 + r.n(7)) { let c = r.pick(["partial","partial","partial","final","turn","refined","dispose"]); if c == "dispose" && r.n(2) == 0 { continue }
    let t = r.pick(["","<end>"," ","a\r\nb\rc\n"]) + text(4) + r.pick(["","<end>","<fin>","<end>\u{301}","<end><fin>","\n"]); steps.append([c, t]); switch c { case "partial": q.partial(t); case "final": q.final(t); case "turn": q.turnBoundary(); case "refined": q.refined(t); default: q.dispose() } }
  render.append([mode.rawValue, tty, cols, steps, mo.text]) }
let dw = ["biks","Bix","μπικς","ΜΠΙΚΣ","BikS2013","bix 2013","cmux","see mux","straße","strasse","ﬁx","fix","café","cafe\u{301}","Τέλος","τελος","ΤΕΛΟΣ","İx","i\u{307}x","a.b","c++","(x)","ᾳ","αι","Ꭰ","ß","s","k","\u{212a}","o/p","#1","🙂","और"]
for i in 0..<N { var d = UserDictionary(); var log: [Any] = []
  for _ in 0..<(1 + r.n(6)) { let t = r.pick(dw) + (r.n(4) == 0 ? "  " + r.pick(dw) : ""); do { try d.add(t); log.append(["add", t, NSNull()]) } catch { log.append(["add", t, (error as! UntypeError).message]) }
    if r.n(2) == 0, let e = d.entries.randomElement(using: &rg) { let h = r.pick([""," ","“","("]) + r.pick(dw) + r.pick(["",".","!\n","”","\u{37e}"]); let q = d.noteHeard(h, for: e.term); log.append(["heard", h, e.term, "\(q)"]) } }
  if i % 40 == 0 { d = UserDictionary(entries: d.entries + [DictionaryEntry(term: "", heardAs: ["  "]), DictionaryEntry(term: "x", heardAs: [""])]); }
  let enc = JSONEncoder(); enc.outputFormatting = [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes]
  let c = DictionaryCorrector(d); var texts: [Any] = []
  for _ in 0..<4 { var t = ""; for _ in 0..<r.n(7) { t += r.n(4) == 0 ? r.pick(words) : r.n(2) == 0 ? r.pick(dw) : r.pick(dw).uppercased(); if r.n(9) == 0 { t += r.pick(marks) }; t += r.pick(seps) }; trace("apply \(t)"); texts.append([t, c.apply(t)]) }
  dict.append([log, String(data: try enc.encode(d), encoding: .utf8)!, texts]) }
for _ in 0..<N { let t = r.n(2) == 0 ? exotic(6) : text(3); clean.append([t, UserDictionary.cleaned(t), UserDictionary.cleanedHeard(t)])
  let a = r.n(2) == 0 ? r.pick(dw) : exotic(2), b = r.n(3) == 0 ? a.uppercased() : r.n(2) == 0 ? a.decomposedStringWithCanonicalMapping : r.pick(dw); same.append([a, b, a.compare(b, options: [.caseInsensitive]) == .orderedSame, a == b, a.lowercased()]) }
for _ in 0..<(N/2) { var t = UntypeUITimelineState(); var steps: [Any] = []
  for i in 0..<(2 + r.n(9)) { let c = r.pick(["partial","final","final","processed","error","seal","clearPartial","clear"]); if c == "clear" && r.n(3) != 0 { continue }; let x = r.n(6) == 0 ? r.pick([""," ","\n"]) : text(2); steps.append([c, x]); let z = "t\(i)"
    switch c { case "partial": t.updatePartial(x); case "final": t.commitFinal(x, status: "f", time: z); case "processed": t.commitProcessed(x, status: "p", time: z); case "error": t.commitError(x, status: "e", time: z); case "seal": t.sealCurrentTurn(); case "clear": t.clear(); default: t.clearPartial() }; steps[steps.count-1] = [c, x, z] }
  timeline.append([steps, t.exportPlainText(), t.visibleItemCount, t.conversationHistoryItemCount, t.conversationHistory.map { [$0.id, $0.title, $0.time, $0.status, ($0.userText as Any?) ?? NSNull(), $0.records.map { [$0.id, $0.kind.rawValue, $0.label, $0.status, $0.text] as [Any] }] as [Any] }]) }
let all: [ProtocolEvent] = [.sessionStarted, .sessionEnded(reason: "x\u{1}\u{7f}\u{2028}"), .stateChanged(key: .windowText, value: false, targetPolicy: nil), .stateChanged(key: .translate, value: true, targetPolicy: .toGreek), .statusReported(ProtocolStatusReport(operators: OperatorState(refine: true, translate: false, clipboard: true, input: false, windowText: true), translationPolicy: .opposite, pendingSection: true)), .sectionSubmitted(sectionId: "s", rawText: "α/β \"\\\n\t"), .sectionProcessed(sectionId: "s", operators: [.refine, .windowText], rawText: "r", refinedText: nil, sourceLanguage: nil, targetLanguage: nil, outputText: "o"), .sectionProcessed(sectionId: "s", operators: [], rawText: "r", refinedText: "q", sourceLanguage: .greek, targetLanguage: .english, outputText: "🙂"), .streamingProgress(sectionId: "s", accumulatedText: "e\u{301}"), .clipboardCopied(sectionId: "s"), .inputSent(sectionId: "s"), .sectionCancelled(sectionId: "s", reason: .spokenCancel), .warning(message: "w")]
let mo = MemoryOutput(); let w = JsonlProtocolWriter(output: mo); for e in all { try w.write(e) }
root = ["normalize": norm, "find": find, "consume": consume, "machine": machine, "renderer": render, "dictionary": dict, "cleaned": clean, "same": same, "timeline": timeline, "events": mo.text, "stale": stale]
// settings
let home = FileManager.default.temporaryDirectory.appendingPathComponent("px-\(UUID().uuidString)"); let opt = ProtocolSettingsStoreOptions(home: home); let sp = protocolSettingsPath(options: opt)
try savePersistedProtocolSettings(.init(operators: OperatorState(refine: true, translate: false, clipboard: true, input: false, screenshot: true), translationPolicy: .toGreek), options: opt)
root["stateFile"] = try String(contentsOf: sp, encoding: .utf8).replacingOccurrences(of: #""saved_at" : "[^"]*""#, with: #""saved_at" : "<DATE>""#, options: .regularExpression)
let good = #"{"refine":true,"translate":false,"clipboard":true}"#
func st(_ v: String, _ s: String = "\"x\"", _ o: String = good, _ p: String = "\"opposite\"") -> String { "{\"version\":\(v),\"saved_at\":\(s),\"protocol\":{\"operators\":\(o),\"translation_policy\":\(p)}}" }
let states: [String] = [st("1"),st("2"),st("1.0"),st("1.5"),st("1e0"),st("1e30"),st("99999999999999999999"),st("-0"),st("true"),st("null"),st("\"1\""),st("[]"),st("{}"),st("1","\"  \""),st("1","null"),st("1","3"),st("1","true"),st("1","\"\\ud800\""),st("1","\"a","{}"),st("1","\"x\"","null"),st("1","\"x\"","[]"),st("1","\"x\"","{}"),st("1","\"x\"","3"),st("1","\"x\"","\"s\""),st("1","\"x\"","true"),st("1","\"x\"",#"{"refine":1,"translate":false,"clipboard":true}"#),st("1","\"x\"",#"{"refine":null,"translate":false,"clipboard":true}"#),st("1","\"x\"",#"{"refine":true,"translate":false,"clipboard":true,"input":null,"ask":true,"windowText":true,"windowtext":false}"#),st("1","\"x\"",#"{"refine":true,"translate":false,"clipboard":true,"input":"y"}"#),st("1","\"x\"",#"{"refine":true,"refine":false,"translate":false,"clipboard":true}"#),st("1","\"x\"",good,"\"nope\""),st("1","\"x\"",good,"null"),st("1","\"x\"",good,"4"),"","  ","null","[]","3","\"a\"","true","{","{}","{\"version\":1}","{\"version\":1,\"saved_at\":\"a\"}","{\"version\":1,\"saved_at\":\"a\",\"protocol\":[]}","{\"version\":1,\"saved_at\":\"a\",\"protocol\":null}","{\"version\":1,\"saved_at\":\"a\",\"protocol\":{}}",st("1")+"x",st("1")+" \n","\u{feff}"+st("1"),st("1,\"version\":2"),st("01"),st("1,"),"{\"version\":1,}"]
var so: [Any] = []
for s in states { try Data(s.utf8).write(to: sp); do { let v = try loadPersistedProtocolSettings(options: opt)!; so.append([s, ops(v.operators), v.translationPolicy.rawValue]) } catch { so.append([s, (error as! UntypeError).message.replacingOccurrences(of: sp.path, with: "<P>")]) } }
root["states"] = so
var dl: [Any] = []; let du = home.appendingPathComponent("d.json")
for s in ["{}","{\"entries\":null}","{\"entries\":[{\"term\":\"a\"}]}","{\"entries\":[{\"term\":\"a\",\"heardAs\":null}]}","{\"entries\":[{\"heardAs\":[]}]}","{\"entries\":[{\"term\":1}]}","{\"entries\":[{\"term\":\"a\",\"heardAs\":[1]}]}","{\"entries\":[{\"term\":\"a\",\"heardAs\":[null]}]}","{\"entries\":[null]}","{\"entries\":3}","{\"entries\":[{\"term\":\"a\",\"heardAs\":[\"b\",],},],}","[]","x",""] { try Data(s.utf8).write(to: du)
  do { let v = try UserDictionaryStore.load(from: du); dl.append([s, v.entries.map { [$0.term, $0.heardAs] as [Any] }]) } catch { dl.append([s, (error as! UntypeError).message.replacingOccurrences(of: du.path, with: "<P>")]) } }
root["dictionaryFiles"] = dl
try FileManager.default.removeItem(at: home)
try JSONSerialization.data(withJSONObject: root, options: [.sortedKeys]).write(to: URL(fileURLWithPath: CommandLine.arguments[3]))
