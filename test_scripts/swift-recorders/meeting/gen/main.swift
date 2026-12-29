import Foundation

struct RNG: RandomNumberGenerator { var s: UInt64
  mutating func next() -> UInt64 { s &+= 0x9E3779B97F4A7C15; var z = s; z = (z ^ (z >> 30)) &* 0xBF58476D1CE4E5B9; z = (z ^ (z >> 27)) &* 0x94D049BB133111EB; return z ^ (z >> 31) } }
var r = RNG(s: 20261227)
func n(_ a: Int, _ b: Int) -> Int { Int.random(in: a...b, using: &r) }
func pick<T>(_ a: [T]) -> T { a[n(0, a.count - 1)] }
func o(_ v: Any?) -> Any { v ?? NSNull() }
func cal(_ z: String) -> Calendar { var c = Calendar(identifier: .gregorian); c.timeZone = TimeZone(identifier: z)!; return c }
func bits(_ d: Date) -> String { String(d.timeIntervalSinceReferenceDate.bitPattern) }
func jt(_ t: MeetingToken) -> [String: Any] { ["text": t.text, "final": t.isFinal, "speaker": o(t.speaker), "language": o(t.language), "start": o(t.startMs), "end": o(t.endMs)] }
let enc: JSONEncoder = { let e = JSONEncoder(); e.outputFormatting = [.sortedKeys, .withoutEscapingSlashes]; return e }()
func js<T: Encodable>(_ v: T) -> String { String(data: try! enc.encode(v), encoding: .utf8)! }
var out: [String: Any] = [:]

// --- streams
let words = [" Hello", " world", "Yes", ",", ".", " agreed", " Γεια", " σου", "Συμ", "φωνώ", ";", "\u{37E}", "?", "!", "…", " 3", ".5", ". ", " e.g", " e", ".g", "", " ", "\n", "  two  spaces ", " καφέ\u{301}", " \u{1F468}\u{200D}\u{1F469}", " –", "a\u{200B}", "\u{200B}", " 12", " \u{301}x", ".\u{301}", " path/to", " \"q\"", "\r\n", " <tag>", " ΤΕΛΟΣ.", " Ελλάδα", "·", " ½", " 東京", "。"]
let speakerSets: [[String?]] = [["1"], ["1", "2"], ["1", "2", nil], ["3", "1", "5", "10", "2"], [nil], ["spk:1", "spk:2", ""], ["1", "1", "1", "2"]]
let langs: [String?] = ["en", "el", "en", "el", nil, "fr"]
func frame(_ clock: inout Int, _ sp: [String?], _ current: inout String?) -> [MeetingToken] {
  (0..<n(0, 9)).map { _ in
    let k = n(0, 19)
    if k == 0 { return MeetingToken(text: "<end>", isFinal: true) }
    if k == 1 { return MeetingToken(text: "<fin>", isFinal: n(0, 3) > 0) }
    if n(0, 4) == 0 { current = pick(sp) }
    let s = clock; clock += n(0, 6) == 0 ? n(1_000, 9_000) : n(20, 500)
    let timed = n(0, 5) > 0
    return MeetingToken(text: pick(words), isFinal: n(0, 3) > 0, speaker: n(0, 9) == 0 ? nil : current, language: pick(langs), startMs: timed ? s : nil, endMs: timed && n(0, 9) > 0 ? s + n(10, 400) : nil)
  }
}
var streams: [Any] = []; var allSegments: [MeetingSegment] = []
for _ in 0..<500 {
  let side: MeetingSide = pick([.you, .call]); let offset = pick([0, 1_000, 754_321, -300]); let room = pick([true, false])
  let lead: Int? = pick([nil, 1_200, 4_200, 0]); let keeps = pick([true, false]); let sp = pick(speakerSets)
  var agg = MeetingTokenAggregator(side: side, offsetMs: offset, roomSpeakers: room); var live = MeetingLiveText()
  var filter = lead.map { MeetingUserVoiceFilter(leadMs: $0, keepsOthers: keeps) }
  var clock = 0; var current: String? = pick(sp); var frames: [Any] = []
  for _ in 0..<n(1, 8) {
    let tokens = frame(&clock, sp, &current); var f: [String: Any] = ["tokens": tokens.map(jt)]
    var used = tokens
    if filter != nil { used = filter!.filter(tokens); f["filtered"] = used.map(jt); f["user"] = o(filter!.userSpeaker); f["counts"] = [filter!.keptWords, filter!.droppedWords, filter!.roomSpeakerCount] }
    let done = agg.add(used); allSegments += done
    f["done"] = done.map(js); f["progress"] = agg.inProgressText(with: used); f["live"] = live.add(used)
    if n(0, 2) == 0 { let s = agg.flushThroughLastSentenceEnd(); f["sentence"] = o(s.map(js)); f["after"] = agg.inProgressText(with: used); if let s { allSegments.append(s) } }
    frames.append(f)
  }
  let last = agg.flush(); if let last { allSegments.append(last) }
  streams.append(["side": side.rawValue, "offset": offset, "room": room, "lead": o(lead), "keeps": keeps, "frames": frames, "last": o(last.map(js))])
}
out["streams"] = streams

// --- lines
for i in allSegments.indices where i % 3 == 0 { allSegments[i].english = pick(["I agree.", "a/b \"x\"\n", "", "Καλημέρα"]) }
let extra = [-5, 0, 999, 1_000, 59_999, 60_000, 3_599_999, 3_600_000, 86_400_000, 359_999_000, 360_000_000, 9_000_000_000_000_000, Int.max, Int.min].map { MeetingSegment(startMs: $0, endMs: 0, side: .call, speaker: pick(["spk:", "spk:4", "spk:\u{301}4", "SPK:1", "", "Μαρία", nil]), language: pick(["", "el", nil]), text: "x") }
out["lines"] = (Array(allSegments.prefix(900)) + extra).map { ["segment": js($0), "original": MeetingTranscriptFormat.originalLine($0), "english": MeetingTranscriptFormat.englishLine($0)] }
out["ordered"] = (0..<40).map { _ in
  let list = (0..<n(0, 14)).map { i in MeetingSegment(startMs: n(0, 5), endMs: i, side: pick([.you, .call]), speaker: nil, language: nil, text: "\(i)") }
  return ["in": list.map(js), "out": MeetingTranscriptFormat.ordered(list).map(\.text)] }

// --- sidecar
let zero = #""id":""#
func noID(_ s: String) -> String { s.replacingOccurrences(of: #""id":"[0-9A-F-]{36}""#, with: #""id":"ID""#, options: .regularExpression) }
var side: [Any] = []
for i in 0..<60 {
  let d = Date(timeIntervalSince1970: Double(n(1_600_000_000, 1_900_000_000)) + Double(n(0, 999_999)) / 1e6)
  let list = (0..<8).map { allSegments[(i * 8 + $0) % allSegments.count] }
  side.append(["start": bits(d), "segments": list.map(js), "you": noID(MeetingSidecarLine.file(list, side: .you, meetingStart: d)), "call": noID(MeetingSidecarLine.file(list, side: .call, meetingStart: d))])
}
out["sidecar"] = side
var times: [Any] = []
for i in 0..<6000 {
  let base = Double(pick([n(1_500_000_000, 2_000_000_000), n(-1_000_000_000, 978_307_300), 978_307_200, 0]))
  let frac: Double = i % 3 == 0 ? Double(n(0, 1999)) / 2000 : i % 3 == 1 ? Double(n(0, 999)) / 1000 : Double.random(in: 0..<1, using: &r)
  let d = Date(timeIntervalSince1970: base + frac); let ms = pick([0, n(0, 20_000_000), n(-1000, 1000)])
  let line = MeetingSidecarLine(segment: MeetingSegment(startMs: ms, endMs: ms + n(-5, 90_000), side: .you, speaker: nil, language: nil, text: "t"), meetingStart: d, id: "i")
  times.append([bits(d), ms, line.timestamp])
}
out["times"] = times

// --- names and dates
let zones = ["Europe/Athens", "UTC", "America/New_York", "Asia/Kathmandu", "Asia/Beirut", "Africa/Cairo", "America/Santiago", "America/Havana", "Australia/Lord_Howe", "Pacific/Apia", "America/Sao_Paulo", "Pacific/Chatham"]
var stems: [Any] = []
for i in 0..<800 { let z = pick(zones); let d = Date(timeIntervalSince1970: Double(n(-2_500_000_000, 4_000_000_000)) + (i % 2 == 0 ? 0 : 0.999)); stems.append([z, bits(d), MeetingFileNames(start: d, calendar: cal(z)).stem]) }
out["stems"] = stems
let f = MeetingFileNames(stem: "recording-2026-11-11-14-30")
out["files"] = [f.microphoneAudio, f.systemAudio, f.mixedAudio, f.mainTranscript, f.originalTranscript, f.microphoneTranscript, f.systemTranscript, f.segments, f.attachments, f.studioMetadata]
var dates: [Any] = []
func p2(_ v: Int) -> String { String(format: "%02d", v) }
let special = [("2026", "03", "29"), ("2026", "10", "25"), ("2026", "03", "08"), ("2026", "11", "01"), ("2026", "04", "24"), ("2026", "09", "06"), ("2026", "10", "04"), ("2026", "04", "05"), ("2011", "12", "30"), ("2018", "11", "04"), ("2026", "02", "31"), ("2028", "02", "30"), ("1900", "02", "29"), ("2026", "00", "10"), ("2026", "13", "10"), ("2026", "04", "31"), ("2026", "04", "32"), ("2026", "01", "00"), ("٢٠٢٦", "1١", "०1"), ("1916", "07", "28"), ("9998", "12", "31"), ("2026", "03", "28"), ("2026", "10", "31")]
for i in 0..<3000 {
  let z = pick(zones); let c = cal(z)
  let s: (String, String, String) = i % 2 == 0 ? pick(special) : (String(n(1890, 2060)), p2(n(1, 12)), p2(n(1, 31)))
  let h = p2(n(0, 9) == 0 ? n(23, 26) : pick([0, 1, 2, 3, n(0, 23)])), m = p2(n(0, 20) == 0 ? n(59, 62) : n(0, 59))
  let name = pick(["recording-\(s.0)-\(s.1)-\(s.2)-\(h)-\(m)", "\(s.0)-\(s.1)-\(s.2) \(h).\(m)", "Budget-recording-\(s.0)-\(s.1)-\(s.2)-\(h)-\(m)", "\(s.0)-\(s.1)-\(s.2) \(h).\(m) – Τίτλος"]) + (n(0, 40) == 0 ? "\u{301}" : "")
  let d = MeetingNaming.date(of: name, calendar: c)
  let now = d.map { $0.addingTimeInterval(Double(n(-260_000, 400_000))) } ?? Date(timeIntervalSince1970: 1_800_000_000)
  dates.append([z, name, bits(now), o(d.map(bits)), o(MeetingNaming.friendlyDate(of: name, now: now, calendar: c)), MeetingNaming.folderName(current: name, title: "New title", calendar: c)])
}
for (z, day) in [("Europe/Athens", "2026-10-25"), ("Europe/Athens", "2026-03-29"), ("America/New_York", "2026-11-01"), ("America/New_York", "2026-03-08"), ("America/Havana", "2026-11-01"), ("America/Havana", "2026-10-31"), ("America/Havana", "2026-03-08"), ("Asia/Beirut", "2026-03-29"), ("Asia/Beirut", "2026-10-24"), ("Africa/Cairo", "2026-04-24"), ("Africa/Cairo", "2026-10-29"), ("America/Santiago", "2026-09-06"), ("America/Santiago", "2026-04-04"), ("Australia/Lord_Howe", "2026-04-05"), ("Australia/Lord_Howe", "2026-10-04"), ("Pacific/Apia", "2011-12-29"), ("Pacific/Chatham", "2026-04-05"), ("America/Sao_Paulo", "2018-11-04"), ("America/Sao_Paulo", "2018-02-17")] {
  let c = cal(z)
  for h in ["00", "01", "02", "03", "23", "24"] { for m in ["00", "20", "45"] { for shift in [-90_000, 0, 50_000, 86_400, 120_000, 172_800, 259_200] {
    let name = "recording-\(day)-\(h)-\(m)"; let d = MeetingNaming.date(of: name, calendar: c); let now = d!.addingTimeInterval(Double(shift))
    dates.append([z, name, bits(now), o(d.map(bits)), o(MeetingNaming.friendlyDate(of: name, now: now, calendar: c)), MeetingNaming.folderName(current: name, title: "New title", calendar: c)])
  } } }
}
out["dates"] = dates

let pieces = ["recording-2026-11-11-14-30", "2026-11-11 14.30", "recording-2025-01-02-03-04", " – ", "–", "-", " ", "\n", "\r", "\u{B}", "\u{2028}", "\u{85}", "\u{301}", "Budget", "Συνάντηση", "·", "\u{387}", "\"", ":", "/", ".", "'", "—", "\u{200D}", "\u{200B}", "\u{FE0F}", "x", " (2)", "“q”", "`", "\u{AD}", "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F466}", "e\u{301}", "\r\n", "\t", "\u{A0}", "recording-2026-11-1", "|", "5", "٣", "<", "&", "\u{338}", ">"]
var names: [Any] = []
for _ in 0..<4000 { let t = (0..<n(0, 7)).map { _ in pick(pieces) }.joined()
  names.append([t, o(MeetingNaming.stem(of: t)), o(MeetingNaming.datePrefix(of: t)), o(MeetingNaming.title(of: t)), MeetingNaming.slug(t), MeetingNaming.sanitize(t), MeetingNaming.sanitize(t, maxLength: 7), MeetingNaming.folderName(current: "recording-2026-11-11-14-30", title: t), AppleNotesHTML.body(title: t, transcript: t), MeetingTranslationChunks.request([t, "b"])]) }
out["names"] = names
out["long"] = [98, 99, 100, 101, 150].map { k -> [String] in let t = String(repeating: "λέ ", count: k / 3) + String(repeating: "e\u{301}", count: k % 3) + " τέλος"; return [t, MeetingNaming.sanitize(t), MeetingNaming.slug(t)] }
var forb: [Int] = []
for v in 0...0x10FFFF { if let s = Unicode.Scalar(v), MeetingNaming.sanitize("a\(s)b") == "a b" { forb.append(v) } }
out["spaced"] = forb

// --- chunks
out["chunks"] = (0..<150).map { _ -> [String: Any] in
  let l = (0..<n(0, 30)).map { _ in (0..<n(0, 6)).map { _ in pick(words) }.joined() }; let c = pick([1, 8, 20, 60, 2_500]), m = pick([1, 3, 10, 40])
  return ["lines": l, "chars": c, "max": m, "out": MeetingTranslationChunks.chunks(l, maxCharacters: c, maxLines: m), "request": MeetingTranslationChunks.request(l)] }
let long = (0..<130).map { "γραμμή \($0) " + String(repeating: "α", count: $0) }
out["default_chunks"] = ["lines": long, "out": MeetingTranslationChunks.chunks(long)]
let ap = ["1|Hello", "2| How are you ", "3|a|b", "\n", "\n", "\n", "\r\n", " 1 |x", "+2|y", "-1|z", "٣|w", "0|n", "4|over", "|", "1|", "1|\u{301}q", "3\t|t", "text", "\u{200B}2|zw", "99999999999999999999|big", "2|\u{A0}nb\u{A0}", "3|\n", " 1|"]
out["parse"] = (0..<1500).map { _ -> [Any] in let t = (0..<n(0, 9)).map { _ in pick(ap) + (n(0, 1) == 0 ? "\n" : "") }.joined(); let c = n(1, 3); return [t, c, o(MeetingTranslationChunks.parse(t, count: c))] }
out["silence"] = (0..<200).map { _ -> [Any] in let l = Double(pick([0, 60, 180])), s = Double(n(0, 100)); var m = MeetingSilenceMonitor(limit: l, start: s); let h = Double(n(0, 200)) + 0.5; m.speechHeard(at: h); let t = Double(n(0, 400)); return [l, s, h, t, m.shouldStop(at: t), m.lastSpeech] }

let raw = [#"[{"text":"a","is_final":1,"speaker":3,"start_ms":1.9,"end_ms":-1.9},{"text":"b","is_final":2,"speaker":2.0,"start_ms":1e30,"end_ms":18446744073709551615},{"text":"c","is_final":"true","speaker":2.5,"start_ms":"5","end_ms":true},{"text":"d","is_final":null,"speaker":true,"start_ms":9223372036854775808,"end_ms":-1e30},{"text":5},{"is_final":true},{"text":"e","speaker":"","start_ms":null,"language":7},{"text":"f","is_final":1.0,"start_ms":9.3e18,"end_ms":1.1e19}]"#,
 #"[{"text":"Γεια","is_final":true,"speaker":"2","language":"el","start_ms":120,"end_ms":480,"confidence":0.9},{"text":"<end>","is_final":true}]"#, "[]"]
out["tokens"] = raw.map { ["json": $0, "out": MeetingToken.parse(try! JSONSerialization.jsonObject(with: Data($0.utf8)) as! [[String: Any]]).map(jt)] }
out["decode"] = [#"{"startMs":1.0,"endMs":2,"side":"you","text":"a"}"#, #"{"startMs":1,"endMs":2,"side":"call","text":"a","speaker":null,"extra":1}"#, #"{"startMs":1.5,"endMs":2,"side":"you","text":"a"}"#, #"{"startMs":1,"endMs":2,"side":"me","text":"a"}"#, #"{"startMs":1,"side":"you","text":"a"}"#, #"{"startMs":true,"endMs":2,"side":"you","text":"a"}"#, #"{"startMs":1,"endMs":2,"side":"you","text":"a","language":3}"#].map { j -> [Any] in [j, o((try? JSONDecoder().decode(MeetingSegment.self, from: Data(j.utf8))).map(js))] }
out["prompts"] = [MeetingTranslationChunks.systemPrompt, MeetingNaming.titlePrompt]
out["languages"] = MeetingTranscriptLanguage.allCases.map { [$0.rawValue, $0.title] }

try! JSONSerialization.data(withJSONObject: out, options: [.sortedKeys, .withoutEscapingSlashes]).write(to: URL(fileURLWithPath: CommandLine.arguments[1]))
