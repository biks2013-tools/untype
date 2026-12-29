import Foundation
@testable import UntypeCore
@testable import UntypeMac

typealias J = [String: Any]
let inputs = try! JSONSerialization.jsonObject(with: Data(contentsOf: URL(fileURLWithPath: CommandLine.arguments[1]))) as! J
var out: J = [:]
let null = NSNull()
func S(_ v: Any?) -> String? { v as? String }
let base = FileManager.default.temporaryDirectory.appendingPathComponent("untype-data-gen-\(getpid())")
var serial = 0
func temp() -> URL {
    serial += 1
    let u = base.appendingPathComponent("\(serial)")
    try! FileManager.default.createDirectory(at: u, withIntermediateDirectories: true)
    return u
}
func mask(_ s: String, _ t: URL) -> String {
    s.replacingOccurrences(of: t.path, with: "<T>").replacingOccurrences(of: #""saved_at" : "[^"]*""#, with: #""saved_at" : "<now>""#, options: .regularExpression)
}
func enc<T: Encodable>(_ v: T) -> String {
    let e = JSONEncoder(); e.outputFormatting = [.sortedKeys, .withoutEscapingSlashes]
    return String(decoding: try! e.encode(v), as: UTF8.self)
}
func err(_ e: Error) -> J { ["error": (e as? UntypeError)?.diagnosticLine ?? "OTHER " + e.localizedDescription] }
func attempt(_ f: () throws -> Any) -> Any { do { return try f() } catch { return err(error) } }
func ops(_ o: OperatorState?) -> Any { o.map { enc($0) } ?? null }
func apply(_ seq: [J]) throws -> UntypeUISettings {
    var s = UntypeUISettings.default
    for p in seq { s = try s.merged(patch(p)) }
    return s
}
let perms: @Sendable () -> UntypePermissionStatus = { UntypePermissionStatus(microphone: "authorized", accessibility: "not trusted") }

out["patches"] = (inputs["patches"] as! [[J]]).map { seq in
    attempt {
        let s = try apply(seq)
        let t = temp()
        try UntypeUISettingsStore.save(s, home: t)
        let file = try String(contentsOf: UntypeUISettingsStore.path(home: t), encoding: .utf8)
        let again = try UntypeUISettingsStore.load(home: t)
        return ["settings": enc(s), "file": mask(file, t), "args": try s.sessionArguments(), "reloads": enc(again) == enc(s)]
    }
}
out["hotkeys"] = (inputs["hotkeys"] as! [String]).map { h in
    attempt { try UntypeUISettings.default.merged(UntypeUISettingsPatch(hotkey: h, selectionHotkeyEnabled: false)).hotkey }
}
out["hotkey_pairs"] = (inputs["hotkey_pairs"] as! [[Any]]).map { h in
    attempt { try UntypeUISettings.default.merged(UntypeUISettingsPatch(hotkey: h[0] as? String, selectionHotkeyEnabled: h[2] as? Bool, selectionHotkey: h[1] as? String)).selectionHotkey }
}
func writeState(_ text: String, _ t: URL) {
    let u = UntypeUISettingsStore.path(home: t)
    try! FileManager.default.createDirectory(at: u.deletingLastPathComponent(), withIntermediateDirectories: true)
    try! Data(text.utf8).write(to: u)
}
out["files"] = (inputs["files"] as! [String]).map { text -> Any in
    let t = temp(); writeState(text, t)
    do { return enc(try UntypeUISettingsStore.load(home: t)) } catch { return ["error": mask((err(error)["error"] as! String), t)] }
}
out["load_for_ui"] = (inputs["load_for_ui"] as! [J]).map { c -> Any in
    let home = temp(), cwd = temp()
    let conf = home.appendingPathComponent(".tool-agents/untype")
    try! FileManager.default.createDirectory(at: conf, withIntermediateDirectories: true)
    if let e = S(c["cwd_env"]) { try! e.write(to: cwd.appendingPathComponent(".env"), atomically: true, encoding: .utf8) }
    if let e = S(c["user_env"]) { try! e.write(to: conf.appendingPathComponent(".env"), atomically: true, encoding: .utf8) }
    if let e = S(c["protocol"]) { try! e.write(to: conf.appendingPathComponent("state.json"), atomically: true, encoding: .utf8) }
    if let e = S(c["state"]) { writeState(e, home) }
    var given: Any = null
    if let p = c["patches"] as? [J] {
        guard let s = try? apply(p) else { return null }
        try! UntypeUISettingsStore.save(s, home: home)
        given = mask(mask(enc(s.refreshingCredentialStatus(cwd: cwd, home: home, shell: c["shell"] as! [String: String], permissionStatus: perms)), home), cwd)
    }
    let shell = c["shell"] as! [String: String]
    let r = UntypeUISettingsStore.loadForUI(cwd: cwd, home: home, shell: shell, permissionStatus: perms)
    let m = { (s: String) in s.replacingOccurrences(of: home.path, with: "<H>").replacingOccurrences(of: cwd.path, with: "<C>") }
    let d = UntypeUISettings.default.refreshingCredentialStatus(cwd: cwd, home: home, shell: shell, permissionStatus: perms)
    return ["settings": m(enc(r.settings)), "error": r.errorMessage.map(m) ?? null, "given": given, "default": m(enc(d))]
}
func choice(_ c: PushToActChoice) -> J {
    ["preferences": enc(c.preferences), "operators": ops(c.operators), "models": c.availableModels.map(\.rawValue)]
}
out["push_to_act"] = (inputs["push_to_act"] as! [J]).map { c -> Any in
    let s = try! UntypeUISettings.default.merged(patch(c["patch"] as! J))
    var p = PushToActChoice(settings: s, alternativeAvailable: c["alt"] as! Bool, alternative2Available: c["alt2"] as! Bool)
    let start = choice(p)
    let toggled = (c["keys"] as! String).map { p.toggle(key: $0) }
    let keyed = choice(p)
    p.cycleTranslationPolicy()
    return ["start": start, "toggled": toggled, "keyed": keyed, "cycled": choice(p), "plan": ops(SelectionHotkeyPlan.operators(for: s))]
}
out["per_turn"] = (inputs["per_turn"] as! [J]).map { c -> Any in
    let s = try! UntypeUISettings.default.merged(patch(c))
    var reset: Any = null
    if let p = s.perTurnResetPatch() { reset = enc(try! s.merged(p)) }
    return ["settings": enc(s), "reset": reset,
            "on": OperatorKey.allCases.map { s.settingPerTurn($0, true) }, "off": OperatorKey.allCases.map { s.settingPerTurn($0, false) }]
}
out["folders"] = (inputs["folders"] as! [Any]).map { MeetingPreferences(folder: $0 as? String).folderURL.path }
out["cwd"] = FileManager.default.currentDirectoryPath
out["home"] = NSHomeDirectory()
out["prefs"] = (inputs["prefs"] as! [J]).map { c -> Any in
    let p = MeetingPreferences(language: S(c["language"])!, calendarCommand: S(c["calendarCommand"]), audioSources: S(c["audioSources"]), audioLayout: S(c["audioLayout"]))
    return ["audio": attempt { let a = try p.audioSettings; return [a.sources.rawValue, a.layout.rawValue, a.summary, "\(a.isMixed)"] },
            "language": attempt { try p.transcriptLanguage.rawValue }, "line": p.calendarCommandLine ?? null]
}
var athens = Calendar(identifier: .gregorian); athens.timeZone = TimeZone(identifier: "Europe/Athens")!
let now = Date(timeIntervalSince1970: 1_794_384_000 + 7 * 60 + 59)
func person(_ a: CalendarAttendee) -> [Any] { [a.name, a.address, a.required, a.response] }
out["calendar_docs"] = (inputs["calendar_docs"] as! [String]).map { text in
    attempt {
        let d = try MeetingCalendar.parseDocument(Data(text.utf8))
        return ["me": d.me, "meetings": d.meetings.map { m -> J in
            ["id": m.id, "subject": m.subject, "start": m.start.timeIntervalSince1970, "end": m.end.timeIntervalSince1970, "online": m.online, "organizer": [m.organizerName, m.organizerAddress],
             "attendees": m.attendees.map(person), "myResponse": m.myResponse ?? null, "answer": MeetingCalendar.myResponse(m, me: d.me), "cancelled": MeetingCalendar.isCancelled(m), "isOrganizer": MeetingCalendar.isOrganizer(m, me: d.me),
             "others": MeetingCalendar.others(m, me: d.me).map(person), "attended": MeetingCalendar.isAttended(m, me: d.me), "participants": MeetingCalendar.participants(m, me: d.me),
             "title": MeetingCalendar.plainTitle(m, me: d.me), "request": MeetingCalendar.titleRequest(m, me: d.me), "header": MeetingCalendar.transcriptHeader(m, me: d.me, calendar: athens),
             "caption": MeetingCalendar.reminderCaption(m, now: now), "detail": MeetingCalendar.reminderDetail(m, me: d.me), "json": enc(m)]
        }]
    }
}
out["title_prompt"] = MeetingCalendar.titlePrompt
out["names"] = (inputs["names"] as! [String]).map { [MeetingCalendar.displayName($0), MeetingCalendar.cleanSubject($0)] }
out["dates"] = (inputs["dates"] as! [String]).map { MeetingCalendar.date($0)?.timeIntervalSince1970 as Any? ?? null }
var ranges: [[Int]] = []
for v in 0...0x10FFFF {
    guard let s = Unicode.Scalar(v) else { continue }
    if s.properties.isEmojiPresentation || (s.properties.isEmoji && s.value > 0x238C) || s.value == 0xFE0F || s.value == 0x200D {
        if ranges.last?[1] == v - 1 { ranges[ranges.count - 1][1] = v } else { ranges.append([v, v]) }
    }
}
out["emoji"] = ranges
out["templates"] = (inputs["templates"] as! [String]).map { t in
    attempt { let c = try CalendarCommand(template: t); return c.commandLine(from: Date(timeIntervalSince1970: 1_794_384_000), to: Date(timeIntervalSince1970: 1_800_000_000), calendar: athens) }
}
final class Box: @unchecked Sendable { var v: Any = "" }
func wait(_ f: @escaping @Sendable (Box) async -> Void) -> Any {
    let b = Box(); let s = DispatchSemaphore(value: 0)
    Task.detached { await f(b); s.signal() }
    s.wait(); return b.v
}
out["commands"] = (inputs["commands"] as! [[Any]]).map { c -> Any in
    let line = c[0] as! String, limit = c[1] as! Double
    return wait { b in
        do { let d = try await CalendarCommand.run(line, timeout: limit); b.v = d.count > 5000 ? "#\(d.count)" : String(decoding: d, as: UTF8.self) } catch { b.v = err(error) }
    }
}
print("pgid", wait { b in b.v = String(decoding: try! await CalendarCommand.run("ps -o pid=,ppid=,pgid= -p $$; trap", timeout: 5), as: UTF8.self) }, getpgrp())
out["apps"] = (inputs["apps"] as! [Any]).map { KeystrokeForwardingApps.contains(bundleIdentifier: $0 as? String) }
out["paths"] = (inputs["paths"] as! [String]).map { URL(fileURLWithPath: $0).standardizedFileURL.path }
func D(_ v: Any?) -> Double? { (v as? NSNumber)?.doubleValue }
out["latency"] = (inputs["latency"] as! [J]).map { c -> Any in
    let d = c["durations"] as! [Any], f = c["focused"] as! [Any]
    let r = ReleaseLatencyLogRecord(turnId: S(c["turnId"])!, releaseTimestamp: S(c["releaseTimestamp"])!, trigger: S(c["trigger"])!, sttProvider: S(c["sttProvider"])!, quickClose: c["quickClose"] as! Bool, textSource: S(c["textSource"])!, outcome: S(c["outcome"])!, totalMs: D(c["totalMs"])!,
        durationsMs: ReleaseLatencyDurations(providerCommitRequestMs: D(d[0]), providerFinalWaitMs: D(d[1]), runtimeSchedulingMs: D(d[2]), protocolSubmissionMs: D(d[3]), protocolOperatorProcessingMs: D(d[4]), refineMs: D(d[5]), translateMs: D(d[6]), askMs: D(d[7]), clipboardMs: D(d[8]), focusedInputMs: D(d[9])),
        sectionsProcessed: c["sectionsProcessed"] as! Int,
        focusedInput: ReleaseLatencyFocusedInput(attempted: f[0] as! Bool, ok: f[1] as? Bool, method: S(f[2]), code: S(f[3]), accessibilityTrusted: f[4] as? Bool, focusedElementAvailable: f[5] as? Bool, targetRole: S(f[6]), targetSubrole: S(f[7]), targetKind: S(f[8])), errorCode: S(c["errorCode"]), errorMessage: S(c["errorMessage"]))
    let t = temp(); let p = t.appendingPathComponent("a/log.jsonl").path
    try! ReleaseLatencyJsonlLogger(path: p).append(r)
    return try! String(contentsOfFile: p, encoding: .utf8)
}
// errors of non-finite numbers, and of files that cannot be written
do {
    var e: J = [:]
    let t = temp()
    var s = UntypeUISettings.default; s.windowWidth = .infinity
    e["save_inf"] = attempt { try UntypeUISettingsStore.save(s, home: t); return "saved" }.self
    if let x = e["save_inf"] as? J { e["save_inf"] = mask(x["error"] as! String, t) }
    s = .default; s.overlayPosition = UntypeOverlayPosition(x: .nan, y: 0)
    e["save_nan"] = mask((attempt { try UntypeUISettingsStore.save(s, home: t); return ["error": "saved"] } as! J)["error"] as! String, t)
    let t2 = temp(); try! "x".write(to: t2.appendingPathComponent(".tool-agents"), atomically: true, encoding: .utf8)
    e["save_blocked"] = mask((attempt { try UntypeUISettingsStore.save(.default, home: t2); return ["error": "saved"] } as! J)["error"] as! String, t2)
    let t3 = temp(); try! FileManager.default.createDirectory(at: UntypeUISettingsStore.path(home: t3), withIntermediateDirectories: true)
    e["save_onto_folder"] = mask((attempt { try UntypeUISettingsStore.save(.default, home: t3); return ["error": "saved"] } as! J)["error"] as! String, t3)
    e["load_folder"] = mask((attempt { _ = try UntypeUISettingsStore.load(home: t3); return ["error": "loaded"] } as! J)["error"] as! String, t3)
    let t4 = temp(); writeState("{}", t4); chmod(UntypeUISettingsStore.path(home: t4).path, 0)
    e["load_unreadable"] = mask((attempt { _ = try UntypeUISettingsStore.load(home: t4); return ["error": "loaded"] } as! J)["error"] as! String, t4)
    let t5 = temp()
    let r = ReleaseLatencyLogRecord(turnId: "t", releaseTimestamp: "", trigger: "", sttProvider: "", quickClose: false, textSource: "", outcome: "", totalMs: .nan, durationsMs: ReleaseLatencyDurations(), sectionsProcessed: 0, focusedInput: .notAttempted())
    e["append_nan"] = (attempt { try ReleaseLatencyJsonlLogger(path: t5.path + "/l").append(r); return ["error": "ok"] } as! J)["error"]
    e["append_folder"] = ((attempt { try ReleaseLatencyJsonlLogger(path: t5.path).append(ReleaseLatencyLogRecord(turnId: "t", releaseTimestamp: "", trigger: "", sttProvider: "", quickClose: false, textSource: "", outcome: "", totalMs: 1, durationsMs: ReleaseLatencyDurations(), sectionsProcessed: 0, focusedInput: .notAttempted())); return ["error": "ok"] } as! J)["error"] as! String).replacingOccurrences(of: t5.lastPathComponent, with: "<N>").replacingOccurrences(of: base.lastPathComponent, with: "<B>")
    e["reset_folder"] = ((attempt { try ReleaseLatencyJsonlLogger.resetOnStartIfNeeded(path: t5.path); return ["error": "ok"] } as! J)["error"] as! String).replacingOccurrences(of: t5.lastPathComponent, with: "<N>").replacingOccurrences(of: base.lastPathComponent, with: "<B>")
    e["failure_plain"] = enc(ReleaseLatencyFocusedInput.failure(error: UntypeError.invalidConfiguration("x")))
    e["failure_coded"] = enc(ReleaseLatencyFocusedInput.failure(error: FocusedInputDeliveryError(message: "m", code: "c")))
    e["failure_uncoded"] = enc(ReleaseLatencyFocusedInput.failure(error: FocusedInputDeliveryError(message: "m")))
    out["errors"] = e
}
out["file_names"] = (inputs["file_names"] as! [[Any]]).map { MeetingAttachmentStore.fileName(id: $0[0] as! Int, time: $0[1] as! String, name: $0[2] as! String) }
out["index_files"] = (inputs["index_files"] as! [String]).map { text -> Any in
    do { return String(decoding: try MeetingAttachmentIndex.decode(Data(text.utf8)).encoded(), as: UTF8.self) } catch {
        if let d = error as? DecodingError { switch d { case .typeMismatch(_, let c), .valueNotFound(_, let c), .keyNotFound(_, let c), .dataCorrupted(let c): return ["error": error.localizedDescription, "debug": c.debugDescription]; @unknown default: return null } }
        return ["error": error.localizedDescription]
    }
}
out["attachment_store"] = wait { b in
    let folder = temp(), src = temp()
    let start = Date(timeIntervalSince1970: 1_800_000_000)
    try! Data([1, 2, 3]).write(to: src.appendingPathComponent("a:b.pdf"))
    try! FileManager.default.createDirectory(at: src.appendingPathComponent("dir/sub"), withIntermediateDirectories: true)
    try! Data("x".utf8).write(to: src.appendingPathComponent("dir/sub/f.txt"))
    try! FileManager.default.createSymbolicLink(atPath: src.appendingPathComponent("link").path, withDestinationPath: "a:b.pdf")
    try! FileManager.default.createSymbolicLink(atPath: src.appendingPathComponent("dirlink").path, withDestinationPath: "dir")
    let store = MeetingAttachmentStore(folder: folder, names: MeetingFileNames(stem: "recording-x"), start: start)
    var results: [Any] = []
    func note(_ r: MeetingAttachmentResult) { results.append(["added": r.added.map { enc($0) }, "failures": r.failures, "summary": r.summary]) }
    note(await store.add(MeetingClipboardContent(files: ["a:b.pdf", "missing.bin", "dir", "link", "dirlink", "άλφα.txt"].map { src.appendingPathComponent($0) }), offsetMs: 754_300, at: start.addingTimeInterval(1.7)))
    note(await store.add(MeetingClipboardContent(image: .init(png: Data([9, 9]), width: 3, height: 4), text: "Γειά 👩‍👩‍👧\r\n"), offsetMs: -5, at: start))
    results.append(try! await store.remove(id: 2)); results.append(try! await store.remove(id: 2)); results.append(await store.count)
    note(await store.add(MeetingClipboardContent(text: "t"), offsetMs: 3_600_000 * 100, at: start))
    let blocked = temp(); try! Data().write(to: blocked.appendingPathComponent("attachments"))
    let s2 = MeetingAttachmentStore(folder: blocked, names: MeetingFileNames(stem: "r"), start: start)
    note(await s2.add(MeetingClipboardContent(text: "t"), offsetMs: 0, at: start))
    results.append(String(decoding: try! Data(contentsOf: folder.appendingPathComponent("recording-x.attachments.json")), as: UTF8.self).replacingOccurrences(of: folder.path, with: "<T>"))
    results.append((FileManager.default.subpaths(atPath: folder.path) ?? []).sorted())
    b.v = results
}
var summaries: [String: [String]] = [:]
for policy in ["opposite", "to-en", "to-el", "x"] {
    summaries[policy] = (0..<512).map { n in
        let f = { (i: Int) in n >> i & 1 == 1 }
        let s = UntypeOverlaySummary(refine: f(0), translate: f(1), ask: f(2), followup: f(3), selection: f(4), alternative: f(5), screenshot: f(6), clipboard: f(7), focusedInput: f(8), translationPolicy: policy)
        return s.action + "|" + s.detail
    }
}
out["summaries"] = summaries
let defaultLayout = UntypeOverlayLayout()
let fr = defaultLayout.panelFrame(in: CGRect(x: -1440.5, y: 33.25, width: 1439, height: 900)); out["frame"] = [fr.origin.x, fr.origin.y, fr.width, fr.height]
out["waveform"] = (inputs["waveform"] as! [J]).map { c -> Any in
    let b = UntypeWaveformBuffer(duration: D(c["duration"])!); b.configure(sampleRate: c["rate"] as! Int)
    var r: [Any] = []
    for o in c["ops"] as! [[Any]] {
        switch o[0] as! String {
        case "append":
            var d = Data(); for v in o[1] as! [Int] { let u = UInt16(bitPattern: Int16(v)); d.append(UInt8(u & 255)); d.append(UInt8(u >> 8)) }
            if o[3] as! Bool { d.append(7) }
            b.append(pcm: d, at: D(o[2])!)
        case "window": r.append(b.window(count: o[1] as! Int, at: D(o[2])!).map { Int($0.bitPattern) })
        default: b.clear()
        }
    }
    return r
}
out["gain"] = (inputs["gain"] as! [Any]).map { Int(UntypeWaveform.gain(forPeak: Float(D($0)!)).bitPattern) }
out["smooth"] = (inputs["smooth"] as! [[Any]]).map { Int(UntypeWaveform.smoothed(previous: Float(D($0[0])!), target: Float(D($0[1])!), elapsed: D($0[2])!).bitPattern) }
func one(_ c: LLMConfig?) -> Any { c.map { ["\($0.enabled)", $0.provider.rawValue, $0.model] } ?? null }
func prob(_ p: LLMSetupProblem) -> [String] { [p.slot.rawValue, p.provider, p.reason] }
out["llm"] = (inputs["llm"] as! [J]).map { c -> Any in
    var s = UntypeUISettings.default
    s.llmEnabled = c["llmEnabled"] as! Bool; s.llmProvider = S(c["llmProvider"])!; s.llmModel = S(c["llmModel"])!
    s.altLlmProvider = S(c["altLlmProvider"])!; s.altLlmModel = S(c["altLlmModel"])!; s.alt2LlmProvider = S(c["alt2LlmProvider"])!; s.alt2LlmModel = S(c["alt2LlmModel"])!
    let t = temp()
    let resolve: ([String]) throws -> ResolvedConfig = { try ConfigResolver(cwd: t, home: t, shell: c["shell"] as! [String: String], requireProtocolOutputForHybrid: false).resolve(argv: $0) }
    let session = attempt { let (r, p) = try LLMSetup.sessionConfig(settings: s, resolve: resolve); return ["llm": one(r.llm), "alt": one(r.alternativeLLM), "alt2": one(r.alternativeLLM2), "problems": p.map(prob)] }
    let ids = LLMSlot.allCases.map { slot -> Any in
        switch LLMConnectionCheck.identity(settings: s, slot: slot, resolve: resolve) {
        case .success(let i): return i.map { [$0.slot.rawValue, $0.provider.rawValue, $0.model] } ?? null
        case .failure(let p): return ["problem": prob(p)]
        }
    }
    return ["session": session, "identities": ids]
}
let causes: [LLMFailureCause] = [.keyRejected(status: 401), .keyRejected(status: nil), .modelNotFound, .rateLimited, .requestRejected(status: 400), .providerError(status: 500), .providerError(status: nil), .timeout, .network, .unexpectedAnswer, .notConfigured, .unknown]
var outcomes: [LLMConnectionCheck.Outcome] = [.notConfigured, .notSetUp(provider: "p", reason: "r")]
for ms in [0, 49, 50, 149, 150, 250, 1234, 1250, 12345] { outcomes.append(.works(LLMIdentity(slot: .primary, provider: .google, model: "g"), milliseconds: ms)) }
for p in [LLMProvider.azureOpenAI, .google, .openAI] { for c in causes { outcomes.append(.failed(LLMIdentity(slot: .primary, provider: p, model: "m"), c, detail: "raw")) } }
out["outcomes"] = outcomes.map { [LLMConnectionCheck.summary($0), LLMConnectionCheck.advice($0) ?? null] as [Any] }
let timestamps: [Double] = [0, 1_800_000_000.1234, 1_794_384_000.9996]
out["timestamps"] = timestamps.map { releaseLatencyTimestamp(Date(timeIntervalSince1970: $0)) }
out["patch_dumps_default"] = enc(UntypeUISettings.default)
try! JSONSerialization.data(withJSONObject: ["inputs": inputs, "outputs": out], options: [.withoutEscapingSlashes, .sortedKeys]).write(to: URL(fileURLWithPath: CommandLine.arguments[2]))
try? FileManager.default.removeItem(at: base)
