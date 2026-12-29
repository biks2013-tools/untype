import AppKit
import Foundation
import PDFKit
@testable import UntypeCore
@testable import UntypeMac

typealias O = [String: Any]
let root = try JSONSerialization.jsonObject(with: Data(contentsOf: URL(fileURLWithPath: CommandLine.arguments[1]))) as! O
let base = URL(fileURLWithPath: CommandLine.arguments[3], isDirectory: true)
let fm = FileManager.default
func n(_ v: Any?) -> Any { v ?? NSNull() }
func str(_ v: Any?) -> String? { v as? String }
func int(_ v: Any?) -> Int? { (v as? NSNumber)?.intValue }
func file(_ p: String) -> URL { URL(fileURLWithPath: p) }
func side(_ o: O) -> MeetingSide { MeetingSide(rawValue: o["side"] as! String)! }
func message(_ m: AssistantMessage) -> Any { [m.id, m.role.rawValue, m.text] as [Any] }
func event(_ e: MeetingAssistantEvent?) -> Any {
    guard let e else { return NSNull() }
    switch e {
    case .ready(let p, let m): return ["ready", p, m]
    case .opened(let k, let h): return ["opened", k, h.map(message)] as [Any]
    case .runStart: return ["runStart"]
    case .tool(let t): return ["tool", t]
    case .text(let d, let r): return ["text", d, r] as [Any]
    case .runEnd(let f): return ["runEnd", n(f)] as [Any]
    case .error(let m): return ["error", m]
    case .fatal(let m): return ["fatal", m]
    case .extract(let i, let p): return ["extract", i, p]
    }
}
func release(_ r: UntypeRelease?) -> Any {
    guard let r else { return NSNull() }
    return ["tag": r.tag, "version": r.version, "build": r.build, "notes": r.notes, "page": r.page.absoluteString, "archive": r.archive.absoluteString, "archiveName": r.archiveName, "checksums": r.checksums.absoluteString, "changes": r.changes] as O
}
func made(build: Int = 1, notes: String = "") -> UntypeRelease {
    let u = URL(string: "https://e/")!
    return UntypeRelease(tag: "t", version: "1", build: build, notes: notes, page: u, archive: u, archiveName: "a", checksums: u)
}
@MainActor func feed(_ ops: [O]) -> Any {
    let f = MeetingTranscriptFeed()
    var asked: [String] = []
    f.onPauseRequest = { asked.append("pause \($0.rawValue) \($1)"); f.setPaused($1, side: $0) }
    f.onDeleteRequest = { asked.append("delete \($0.id)") }
    f.onCutRequest = { asked.append("cut") }
    f.onAttachRequest = { asked.append("clip") }
    f.onAttachFilesRequest = { asked.append("files " + $0.map(\.path).joined(separator: "|")) }
    var out: [Any] = []
    for o in ops {
        var result: Any = NSNull()
        switch o["op"] as! String {
        case "add":
            var s = MeetingSegment(startMs: int(o["ms"])!, endMs: int(o["ms"])! + 5, side: side(o), speaker: str(o["speaker"]), language: nil, text: o["text"] as! String)
            s.english = str(o["english"])
            f.add(s)
        case "progress": f.setInProgress(o["text"] as! String, side: side(o))
        case "begin": f.begin(meetingName: o["name"] as! String)
        case "end": f.end()
        case "clear": f.clear()
        case "attach":
            f.noteAttach(added: (o["ids"] as! [Int]).map { MeetingAttachment(id: $0, clip: $0, offsetMs: 0, time: "00:00:00", attachedAt: Date(timeIntervalSince1970: 0), kind: .text, file: "attachments/\($0).txt") }, note: o["note"] as! String)
        case "paused": f.setPaused(o["on"] as! Bool, side: side(o))
        case "toggle": f.togglePause(side(o))
        case "delete", "removed":
            let rows = f.rows(for: .both), i = int(o["index"])!
            if i < rows.count { if o["op"] as! String == "delete" { f.delete(rows[i]) } else { f.removed(rows[i]) } }
        case "warning": f.setAccountWarning(str(o["text"]))
        case "dismiss": f.dismissAccountWarning()
        case "folder": f.setMeetingFolder(str(o["path"]).map(file))
        case "rename": f.folderRenamed(from: file(o["old"] as! String), to: file(o["new"] as! String))
        case "name": f.setMeetingName(o["text"] as! String)
        case "cut": f.cutAtLastSentenceEnd()
        case "clip": f.attachClipboard()
        case "files": result = f.attachFiles((o["urls"] as! [String]).map { URL(string: $0)! })
        default: fatalError()
        }
        var s: O = ["result": result, "recording": f.isRecording, "name": f.meetingName, "clearedBefore": f.clearedBefore, "attachmentCount": f.attachmentCount, "note": n(f.attachNote), "warning": n(f.accountWarning), "folder": n(f.meetingFolder?.path), "paused": f.paused.map(\.rawValue).sorted(), "progress": Dictionary(uniqueKeysWithValues: f.inProgress.map { ($0.key.rawValue, $0.value) }), "asked": asked]
        for c in TranscriptionChannel.allCases {
            s[c.rawValue] = ["rows": f.rows(for: c).map(\.id), "text": f.text(for: c), "sides": f.inProgressSides(for: c).map(\.rawValue)] as O
        }
        s["url"] = n(f.attachments.first.flatMap { f.url(of: $0.attachment)?.path })
        out.append(s)
    }
    return out
}
func program(_ url: URL, _ text: String) throws {
    try fm.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
    try Data(text.utf8).write(to: url)
    try fm.setAttributes([.posixPermissions: 0o755], ofItemAtPath: url.path)
}
func clean(_ text: String, _ replacements: [(String, String)]) -> String {
    var t = text
    for (a, b) in replacements { t = t.replacingOccurrences(of: a, with: b) }
    t = t.replacingOccurrences(of: #"/[^\s"]*untype-video-[0-9A-F-]{36}"#, with: "WORK", options: .regularExpression)
    t = t.replacingOccurrences(of: #"[0-9]+\.[0-9] s"#, with: "N s", options: .regularExpression)
    return t
}
func ytdlp(_ o: O, _ i: Int) async throws -> Any {
    let dir = base.appendingPathComponent("yt\(i)")
    let tool = root["ytdlp_tool"] as! String
    let s = VideoDigestMacSettings(library: dir, ytDlp: dir.appendingPathComponent("yt-dlp"), ffmpeg: dir.appendingPathComponent("ffmpeg"), deno: dir.appendingPathComponent("d/deno"))
    try program(s.ytDlp, tool); try program(s.ffmpeg, tool)
    let source = YtDlpMediaSource(settings: s)
    let video = VideoInfo(id: "i", url: o["url"] as! String, title: "t", channel: "c", durationSeconds: int(o["duration"])!, description: "", chapters: [], thumbnailURL: "")
    let to = dir.appendingPathComponent("audio.m4a")
    try Data("previous".utf8).write(to: to)
    var out: O = [:]
    do { try await source.downloadAudio(video, to: to); out["audio"] = try String(contentsOf: to, encoding: .utf8) } catch { out["audio_error"] = error.localizedDescription }
    do { out["frames"] = try await source.frames(video, around: int(o["seconds"])!).map { String(decoding: $0, as: UTF8.self) } } catch { out["frames_error"] = error.localizedDescription }
    out["log"] = clean(try String(contentsOf: dir.appendingPathComponent("log"), encoding: .utf8), [(dir.path, "DIR")])
    return out
}
@MainActor func conversation(_ o: O, _ i: Int) async throws -> Any {
    let dir = base.appendingPathComponent("conv\(i)"), app = dir.appendingPathComponent("app"), home = file(ProcessInfo.processInfo.environment["CFFIXED_USER_HOME"]!)
    let rec = dir.appendingPathComponent("recording-2026-11-20-10-10"), rec2 = dir.appendingPathComponent("Named-recording-2026-11-20-10-10")
    try fm.createDirectory(at: rec, withIntermediateDirectories: true)
    try Data((root["rtf"] as! String).utf8).write(to: rec.appendingPathComponent("note.rtf"))
    let env = DotenvEditor.userEnvURL(home: home)
    try? fm.removeItem(at: env)
    try MeetingAssistantSettings.save(.init(provider: "azure", model: "gpt-5.1"), home: home)
    let node = dir.appendingPathComponent("node")
    try program(node, root["node"] as! String)
    try fm.createDirectory(at: app, withIntermediateDirectories: true)
    for (name, text) in o["files"] as! [String: String] { try Data(text.replacingOccurrences(of: "REC", with: rec.path).utf8).write(to: app.appendingPathComponent(name)) }
    let model = MeetingAssistantModel(installation: .init(node: node, script: app.appendingPathComponent("main.js")))
    var events: [String] = []
    model.onEvent = { events.append($0) }
    model.beforeAsk = { events.append("before") }
    func folder(_ v: Any) -> URL? { str(v).map { $0 == "REC" ? rec : $0 == "REC2" ? rec2 : file($0) } }
    var out: [Any] = []
    for step in o["steps"] as! [[Any]] {
        switch step[0] as! String {
        case "ask": model.ask(step[1] as! String)
        case "start": model.start()
        case "stop": model.stop()
        case "shutdown": model.shutDown()
        case "meeting": model.setMeeting(folder: folder(step[1]), recording: step[2] as! Bool)
        case "rename": model.folderRenamed(from: folder(step[1])!, to: folder(step[2])!)
        case "choose": model.choose(provider: step[1] as! String, model: step[2] as! String)
        default: fatalError()
        }
        try await Task.sleep(nanoseconds: 1_200_000_000)
        let r = [(rec2.path, "REC2"), (rec.path, "REC"), (dir.path, "DIR")]
        out.append(["messages": model.messages.map(message), "streaming": model.streaming, "busy": model.isBusy, "activity": n(model.activity), "problem": n(model.problem), "name": model.meetingName, "recording": model.isRecording, "hasMeeting": model.hasMeeting, "label": model.modelLabel, "choice": n(model.choice.map { [$0.provider, $0.model] }), "events": events.map { clean($0, r) }] as O)
        events = []
    }
    var ids: [String: Int] = [:]
    let log = ((try? String(contentsOf: app.appendingPathComponent("log"), encoding: .utf8)) ?? "").split(separator: "\n").map { line -> Any in
        guard line.hasPrefix("in ") else { return clean(String(line), [(home.path, "HOME")]) }
        var object = try! JSONSerialization.jsonObject(with: Data(line.dropFirst(3).utf8)) as! O
        if object["type"] as! String == "ask" { ids[object["id"] as! String] = ids.count; object["id"] = "Q" }
        for (k, v) in object { if let v = v as? String { object[k] = clean(v, [(rec2.path, "REC2"), (rec.path, "REC")]) } }
        return object
    }
    model.shutDown()
    return ["steps": out, "log": log] as O
}
func describe(_ body: () throws -> Any) -> Any { do { return try body() } catch { return ["error": error.localizedDescription] } }
setvbuf(stdout, nil, _IOLBF, 0)
Task { @MainActor in
    var out: O = [:]
    func section(_ name: String, _ f: (Any) -> Any) { out[name] = (root[name] as! [Any]).map(f) }
    section("tag") { UntypeRelease.parse(tag: $0 as! String).map { [$0.version, $0.build] as [Any] } ?? NSNull() }
    section("changes") { made(notes: $0 as! String).changes }
    section("latest") { release(UntypeRelease.parse(latestRelease: Data(($0 as! String).utf8))) }
    section("checksum") { let o = $0 as! O; return n(UntypeRelease.checksum(of: o["name"] as! String, in: o["sums"] as! String)) }
    section("policy") {
        let o = $0 as! O
        let p = UntypeUpdatePolicy(lastCheck: int(o["last"]).map { Date(timeIntervalSince1970: Double($0)) }, skippedBuild: int(o["skipped"]), offeredBuild: int(o["offered"]))
        let r = made(build: int(o["build"])!)
        return [p.isCheckDue(now: Date(timeIntervalSince1970: Double(int(o["now"])!))), UntypeUpdatePolicy.isNewer(r, than: int(o["current"])), p.shouldOffer(r, currentBuild: int(o["current"]), busy: o["busy"] as! Bool)]
    }
    section("swap") { let o = $0 as! O; return UntypeUpdateInstaller.swapScript(pid: Int32(int(o["pid"])!), new: file(o["new"] as! String), installed: file(o["installed"] as! String), backup: file(o["backup"] as! String), log: file(o["log"] as! String)) }
    out["update_errors"] = [UntypeUpdateError.notAnApp, .notWritable("/x"), .network("n"), .checksum, .unpack("u"), .signature("s"), .notNewer, .busy("A meeting is being recorded.")].map(\.localizedDescription)
    section("event") { event(MeetingAssistantEvent.parse($0 as! String)) }
    section("catalog") { v in describe { try JSONDecoder().decode(MeetingAssistantCatalog.self, from: Data((v as! String).utf8)).providers.map { [$0.id, $0.name, $0.configured, $0.models.map { [$0.id, $0.name] }] as [Any] } } }
    section("key") { MeetingAssistantSettings.key(for: file($0 as! String)) }
    section("activity") { MeetingAssistantModel.activity(forTool: $0 as! String) }
    var count = 0
    section("environment") { v in
        let o = v as! O; count += 1
        let home = base.appendingPathComponent("home\(count)")
        if let text = str(o["file"]) {
            let env = DotenvEditor.userEnvURL(home: home)
            try! fm.createDirectory(at: env.deletingLastPathComponent(), withIntermediateDirectories: true)
            try! Data(text.utf8).write(to: env)
        }
        do {
            let e = try MeetingAssistantSettings.environment(shell: o["shell"] as! [String: String], home: home)
            return ["environment": e.mapValues { clean($0, [(home.path, "HOME")]) }, "choice": n(MeetingAssistantSettings.choice(in: e).map { [$0.provider, $0.model] })] as O
        } catch { return ["error": clean(error.localizedDescription, [(home.path, "HOME")])] }
    }
    section("feed") { feed($0 as! [O]) }
    section("video_settings") { v in
        describe { let s = try VideoDigestMacSettings.load(v as! [String: String]); return [s.library, s.ytDlp, s.ffmpeg, s.deno].map { clean($0.path, [(NSHomeDirectory(), "HOME")]) } }
    }
    // Documents, made here.
    let pdf = NSMutableData()
    var box = CGRect(x: 0, y: 0, width: 400, height: 300)
    let context = CGContext(consumer: CGDataConsumer(data: pdf)!, mediaBox: &box, nil)!
    for words in ["Quarterly budget", "", "Ξεχωριστή σελίδα\nδεύτερη γραμμή"] {
        context.beginPDFPage(nil)
        NSGraphicsContext.current = NSGraphicsContext(cgContext: context, flipped: false)
        (words as NSString).draw(at: CGPoint(x: 40, y: 150), withAttributes: [.font: NSFont.systemFont(ofSize: 18)])
        context.endPDFPage()
    }
    context.closePDF()
    let rich = NSAttributedString(string: "Συμφωνία: ship\non Friday\u{2028}end\t.")
    func data(_ t: NSAttributedString.DocumentType) -> Data { try! rich.data(from: NSRange(location: 0, length: rich.length), documentAttributes: [.documentType: t]) }
    let locked = PDFDocument(data: pdf as Data)!.dataRepresentation(options: [PDFDocumentWriteOption.userPasswordOption: "p", PDFDocumentWriteOption.ownerPasswordOption: "o"])!
    out["documents"] = [("a.pdf", pdf as Data), ("b.PDF", pdf as Data), ("c.rtf", data(.rtf)), ("d.doc", data(.docFormat)), ("e.pdf", Data("not a pdf".utf8)), ("f.rtf", Data("not rtf".utf8)), ("g.doc", Data("not doc".utf8)), ("h.zip", Data()), ("i", Data()), ("j.Zip", Data()), ("k.pdf", locked), ("l.rtf", Data()), ("m.pdf", nil), ("n.rtf", nil), ("o.doc", nil)].map { (name: String, bytes: Data?) -> Any in
        let url = base.appendingPathComponent(name)
        try! bytes?.write(to: url)
        return ["name": name, "data": n(bytes?.base64EncodedString()), "result": describe { try MeetingDocumentText.extract(url) }] as O
    }
    var y: [Any] = []
    for (i, v) in (root["ytdlp"] as! [O]).enumerated() { y.append(try! await ytdlp(v, i)) }
    out["ytdlp"] = y
    var c: [Any] = []
    for (i, v) in (root["conversation"] as! [O]).enumerated() { c.append(try! await conversation(v, i)) }
    out["conversation"] = c
    try! JSONSerialization.data(withJSONObject: ["inputs": root, "outputs": out], options: [.sortedKeys]).write(to: file(CommandLine.arguments[2]))
    exit(0)
}
RunLoop.main.run()
