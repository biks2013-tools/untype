import AppKit
import Combine
import Foundation
import UniformTypeIdentifiers
import UntypeCore

typealias J = [String: Any]

/// The script's settings and the one ordered log of everything the model did.
final class Rec: @unchecked Sendable {
    static let lock = NSRecursiveLock()
    static var lines: [String] = []
    static var cfg: J = [:]
    static var busy = 0
    static var epoch = 0
    static var waiting: [(String, CheckedContinuation<Any?, Never>)] = []
    static var home = ""
    weak static var model: UntypeUIModel?

    static func sync<T>(_ f: () -> T) -> T { lock.lock(); defer { lock.unlock() }; return f() }
    /// What a detached task does goes through the main queue too, so that its
    /// place against what the same task sends to the UI is always the same.
    static func log(_ s: String) {
        if !Thread.isMainThread { sync { epoch += 1 }; DispatchQueue.main.async { log(s) }; return }
        sync { lines.append(s.replacingOccurrences(of: home, with: "<home>").replacingOccurrences(of: #"\d\d:\d\d:\d\d"#, with: "<time>", options: .regularExpression)); epoch += 1 }
    }
    static func begin() { sync { busy += 1; epoch += 1 } }
    static func end() { sync { busy -= 1; epoch += 1 } }
    static func value(_ k: String) -> Any? {
        sync { let v = cfg[k]; return v is NSNull ? nil : v }
    }
    static func bool(_ k: String, _ d: Bool) -> Bool { value(k) as? Bool ?? d }
    static func string(_ k: String) -> String? { value(k) as? String }
    /// Takes the first of a list; the last one stays.
    static func next(_ k: String) -> Any? {
        sync {
            guard var list = cfg[k] as? [Any], let first = list.first else { return nil }
            if list.count > 1 { list.removeFirst(); cfg[k] = list }
            return first is NSNull ? nil : first
        }
    }
    static func gate(_ name: String) async -> Any? {
        if let auto = sync({ cfg["auto." + name] }) { return auto is NSNull ? nil : auto }
        return await withCheckedContinuation { c in
            sync { waiting.append((name, c)); busy -= 1; epoch += 1 }
        }
    }
    static func open(_ name: String, _ v: Any?) {
        let c: CheckedContinuation<Any?, Never>? = sync {
            guard let i = waiting.firstIndex(where: { $0.0 == name }) else { return nil }
            let c = waiting.remove(at: i).1
            busy += 1; epoch += 1
            return c
        }
        if let c { c.resume(returning: v is NSNull ? nil : v) } else { log("no \(name) waits") }
    }
}

struct RecError: LocalizedError { let text: String; var errorDescription: String? { text } }

func recError(_ v: Any?) -> Error? {
    guard let v = v as? J, let kind = v["fail"] as? String else { return nil }
    let m = v["message"] as? String ?? "it failed"
    switch kind {
    case "config": return UntypeError.missingConfiguration(m)
    case "auth": return UntypeError.sonioxAuth(m)
    case "billing": return UntypeError.sonioxBilling(m)
    case "network": return UntypeError.sonioxNetwork(m)
    case "microphone": return UntypeError.microphoneCapture(m)
    case "permission": return MeetingError.screenRecordingPermission
    default: return RecError(text: m)
    }
}

enum RecClock {
    static let base = Date(timeIntervalSince1970: 1_773_133_200) // 2026-03-10T09:00:00Z
    static var time: Double = 0
    static var seq = 0
    static var sleepers: [(Double, Int, () -> Void)] = []
    static func now() -> Date { Rec.sync { base.addingTimeInterval(time) } }
    static var uptime: TimeInterval { Rec.sync { 1000 + time } }
    static func at(_ due: Double, _ f: @escaping () -> Void) -> Int {
        Rec.sync { seq += 1; sleepers.append((due, seq, f)); return seq }
    }
    static func sleep(nanoseconds: UInt64) async throws { try await wait(Double(nanoseconds) / 1e9) }
    static func sleep(for d: Duration) async throws {
        try await wait(Double(d.components.seconds) + Double(d.components.attoseconds) / 1e18)
    }
    final class Box: @unchecked Sendable { var c: CheckedContinuation<Void, Error>?; var id = 0; var cancelled = false }
    static func wait(_ s: Double) async throws {
        let box = Box()
        try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { (c: CheckedContinuation<Void, Error>) in
                let dead: Bool = Rec.sync {
                    if box.cancelled { return true }
                    box.c = c
                    box.id = at(time + s) {
                        let c = Rec.sync { () -> CheckedContinuation<Void, Error>? in
                            let c = box.c; box.c = nil
                            if c != nil { Rec.busy += 1; Rec.epoch += 1 }
                            return c
                        }
                        c?.resume()
                    }
                    Rec.busy -= 1; Rec.epoch += 1
                    return false
                }
                if dead { c.resume(throwing: CancellationError()) }
            }
        } onCancel: {
            let c = Rec.sync { () -> CheckedContinuation<Void, Error>? in
                box.cancelled = true
                let c = box.c; box.c = nil
                if c != nil { Rec.busy += 1; Rec.epoch += 1; sleepers.removeAll { $0.1 == box.id } }
                return c
            }
            c?.resume(throwing: CancellationError())
        }
    }
}

enum RecTask {
    @discardableResult
    static func detached<T: Sendable>(_ op: @escaping @Sendable () async -> T) -> Task<T, Never> {
        Rec.begin()
        return Task.detached { let r = await op(); Rec.end(); return r }
    }
    @discardableResult
    static func main<T: Sendable>(@_implicitSelfCapture _ op: @escaping @MainActor @Sendable () async -> T) -> Task<T, Never> {
        Rec.begin()
        return Task { @MainActor in let r = await op(); Rec.end(); return r }
    }
}

final class RecTimer: @unchecked Sendable {
    let interval: Double
    let block: @Sendable (RecTimer) -> Void
    var valid = true
    init(timeInterval: Double, repeats: Bool, block: @escaping @Sendable (RecTimer) -> Void) { interval = timeInterval; self.block = block }
    static func scheduledTimer(withTimeInterval s: Double, repeats: Bool, block: @escaping @Sendable (RecTimer) -> Void) -> RecTimer {
        let t = RecTimer(timeInterval: s, repeats: repeats, block: block); t.start(); return t
    }
    func start() {
        _ = RecClock.at(Rec.sync { RecClock.time } + interval) { [self] in
            guard valid else { return }
            start()
            DispatchQueue.main.async { if self.valid { self.block(self) } }
        }
    }
    func invalidate() { valid = false }
}

// MARK: Apps

final class RecApp: @unchecked Sendable {
    let processIdentifier: pid_t
    let localizedName: String?
    let bundleIdentifier: String?
    var isTerminated = false
    init(_ p: pid_t, _ n: String?, _ b: String?) { processIdentifier = p; localizedName = n; bundleIdentifier = b }
    @discardableResult
    func activate(options: NSApplication.ActivationOptions) -> Bool {
        let name = localizedName ?? "nameless"
        Rec.log("activate \(name)\(options.contains(.activateAllWindows) ? " all windows" : "")")
        guard Rec.bool("activate." + name, true) else { return false }
        if Rec.bool("activate.moves", true) { RecWorkspace.shared.front = self }
        return true
    }
}

final class RecWorkspace: @unchecked Sendable {
    nonisolated(unsafe) static var shared = RecWorkspace()
    static let ownPID: pid_t = 1
    static let didActivateApplicationNotification = Notification.Name("activated")
    static let applicationUserInfoKey = "app"
    let notificationCenter = NotificationCenter()
    let apps: [String: RecApp] = [
        "Notes": RecApp(100, "Notes", "com.apple.Notes"), "Mail": RecApp(200, "Mail", "com.apple.mail"),
        "UTM": RecApp(300, "UTM", "com.utmapp.UTM"), "untype": RecApp(1, "untype", "com.local.untype"),
        "nameless": RecApp(400, nil, nil)
    ]
    var front: RecApp?
    var frontmostApplication: RecApp? { front }
    func open(_ url: URL) { Rec.log("open \(url.path)") }
    func activateFileViewerSelecting(_ urls: [URL]) { Rec.log("reveal \(urls.map(\.path).joined(separator: ","))") }
}

// MARK: Text

@MainActor enum RecReader {
    enum R { case selected(String), nothingSelected, unsupported }
    static func readAccessibility() -> R {
        let v = Rec.string("ax") ?? "unsupported"
        Rec.log("ax read")
        if v == "unsupported" { return .unsupported }
        if v == "nothing" { return .nothingSelected }
        return .selected(String(v.dropFirst("selected:".count)))
    }
    static func readByCopying() async -> String? { Rec.log("copy"); return await Rec.gate("copy") as? String }
    static func collapseSelectionToEnd() { Rec.log("collapse") }
    static func captureAnchor(expectedText: String) -> RecSelectionAnchor? {
        Rec.log("anchor? \(expectedText)")
        return Rec.bool("anchor", false) ? RecSelectionAnchor() : nil
    }
    static func selectWholeFocusedField() -> RecWholeField? { Rec.log("whole field?"); return Rec.string("whole").map(RecWholeField.init) }
    static func readTerminalPrompt() -> RecTerminalPrompt? { Rec.log("prompt?"); return Rec.string("prompt").map(RecTerminalPrompt.init) }
    static func pressBackspace(times: Int) async { Rec.log("backspace x\(times)") }
}
final class RecSelectionAnchor: @unchecked Sendable {
    func replace(with t: String) -> FocusedInputDeliveryResult? {
        Rec.log("anchor replace \(t)")
        return Rec.bool("anchor.replaces", true) ? .success(method: "ax-selection") : nil
    }
}
final class RecWholeField: @unchecked Sendable {
    let text: String
    init(_ t: String) { text = t }
    func restore() { Rec.log("whole field restore") }
}
final class RecTerminalPrompt: @unchecked Sendable {
    let text: String
    init(_ t: String) { text = t }
    func currentPrompt() -> String? { Rec.log("prompt now?"); return Rec.next("prompt.now") as? String }
}
@MainActor final class RecSentenceAnchor {
    enum Capture { case captured(RecSentenceAnchor), notCaptured(String) }
    enum Selection { case selected(String), failed(String) }
    let span: SentenceSpan
    init(_ s: SentenceSpan) { span = s }
    static func capture(in app: RecApp) -> Capture {
        Rec.log("sentence? \(app.processIdentifier)")
        guard let v = Rec.value("sentence") as? J else { return .notCaptured("the cursor is not inside a sentence") }
        return .captured(RecSentenceAnchor(SentenceSpan(location: v["location"] as? Int ?? 0, before: v["before"] as! String, after: v["after"] as! String)))
    }
    func valueLength() -> Int? { Rec.log("sentence length?"); return Rec.next("sentence.lengths") as? Int }
    func selectRegion() async -> Selection {
        Rec.log("sentence select")
        let v = Rec.string("sentence.select") ?? "accessibility"
        return v == "accessibility" || v == "keys" ? .selected(v) : .failed(v)
    }
}
@MainActor final class RecTurnField {
    let name: String
    init(_ n: String) { name = n }
    static func capture(in app: RecApp) -> RecTurnField? { Rec.log("field? \(app.processIdentifier)"); return Rec.string("field").map(RecTurnField.init) }
    static func reading(_ v: Any?) -> TurnFieldReading {
        if let v = v as? J {
            if let t = v["edited"] as? String { return .edited(t) }
            if let t = v["not"] as? String { return .notFollowed(t) }
        }
        return .asTyped
    }
    func read(typed: String, userTouched: Bool) -> TurnFieldReading {
        Rec.log("field read \(typed) \(userTouched)")
        return Self.reading(Rec.next("field.readings"))
    }
    func replace(with t: String) async -> TurnFieldReplacement {
        Rec.log("field replace \(t)")
        let v = Rec.string("field.replace") ?? "accessibility"
        if v == "typed" { return .typed }
        if v.hasPrefix("paste:") { return .paste(String(v.dropFirst(6))) }
        return v == "accessibility" || v == "keys" ? .selected(v) : .failed(v)
    }
}
@MainActor final class RecTyper {
    let pid: pid_t
    var words = LiveTranscriptText()
    var held = false
    var onCaretContext: ((String) -> Void)? { didSet { Rec.log("typer caret observer") } }
    init(targetPID: pid_t) { pid = targetPID; Rec.log("typer for \(targetPID)") }
    var typedText: String { Rec.string("typed") ?? (held ? "" : words.text) }
    var userTouchedField: Bool { Rec.bool("touched", false) }
    var isTargetFrontmost: Bool { RecWorkspace.shared.front?.processIdentifier == pid }
    var readingFromKeys: TurnFieldReading { Rec.log("typer keys?"); return RecTurnField.reading(Rec.value("keys.reading")) }
    func fieldConfirmedAsTyped() { Rec.log("typer confirmed") }
    func hold() { held = true; Rec.log("typer hold") }
    func resume() { held = false; Rec.log("typer resume") }
    func partial(_ t: String) { words.updatePartial(t); Rec.log("typer partial \(t)") }
    func final(_ t: String) { words.commitFinal(t); Rec.log("typer final \(t)") }
    func flush() async { Rec.log("typer flush") }
    func discard() { Rec.log("typer discard") }
    func userKeystroke(_ k: UserKeystroke) {
        let s: String
        switch k { case .text(let t): s = "text " + t; case .erase: s = "erase"; case .eraseWord: s = "erase word"; case .move: s = "move" }
        Rec.log("typer key \(s)")
    }
    func leavePunctuationToUser(pausePeriodSeconds: Double?) {
        Rec.log("typer punctuation \(pausePeriodSeconds.map { "\($0)" } ?? "nil")")
        onCaretContext?("the field reports its cursor")
    }
    func reconcile(with t: String) async -> LiveInputReconciliation {
        Rec.log("typer reconcile \(t)")
        words = LiveTranscriptText()
        let v = Rec.string("reconcile") ?? "completed"
        if v == "completed" { return .completed }
        if v == "notLive" { return .notLive }
        if v.hasPrefix("paste:") { return .paste(String(v.dropFirst(6))) }
        return .untouched(v)
    }
}
enum RecPoster { static func postReturn() { Rec.log("post return") } }
enum RecWindowText {
    static func capture(pid: pid_t, appName: String) throws -> WindowText {
        Rec.log("window text \(pid) \(appName)")
        let v = Rec.string("windowText") ?? "words of the window"
        if v.hasPrefix("fail:") { throw RecError(text: String(v.dropFirst(5))) }
        return WindowText(text: v, appName: appName, truncated: Rec.bool("windowText.cut", false))
    }
}
enum RecScreenshot {
    static func capture(pid: pid_t, appName: String) async throws -> WindowScreenshot {
        Rec.log("screenshot \(pid) \(appName)")
        if let e = recError(await Rec.gate("screenshot")) { throw e }
        return WindowScreenshot(image: LLMImageAttachment(data: Data(count: 5000), mediaType: "image/png", pixelWidth: 800, pixelHeight: 600), appName: appName)
    }
    static func copyToClipboard(_ s: WindowScreenshot) throws {
        Rec.log("screenshot to clipboard")
        if !Rec.bool("clipboard", true) { throw RecError(text: "Could not write the screenshot to the clipboard.") }
    }
}
@MainActor final class RecKeys {
    let fire: @Sendable (Bool) -> Void
    static var last: RecKeys?
    init(onKey: @escaping @Sendable (Bool) -> Void) { fire = onKey; Self.last = self; Rec.log("keys made") }
    var ignoredShortcutKey: Int64? { didSet { Rec.log("keys ignore \(ignoredShortcutKey.map { "\($0)" } ?? "nil")") } }
    var onUserKeystroke: (@Sendable (UserKeystroke) -> Void)? { didSet { Rec.log("keys watch \(onUserKeystroke != nil)") } }
    func start() -> Bool { Rec.log("keys start"); return Rec.bool("keys.allowed", true) }
    func stop() { Rec.log("keys stop") }
}

// MARK: The clipboard, the sound, notifications

enum RecClipboard {
    static func writeToSystemPasteboard(_ t: String) throws {
        Rec.log("clipboard write \(t.count) \(t.prefix(60))")
        if !Rec.bool("clipboard", true) { throw FocusedInputDeliveryError(message: "Could not write text to the macOS pasteboard.") }
    }
    static func readContent() -> MeetingClipboardContent {
        Rec.log("clipboard read")
        var c = MeetingClipboardContent()
        c.text = Rec.string("clipboard.text")
        return c
    }
}
enum RecVolume {
    static func get() -> Float? { let v = (Rec.value("volume") as? NSNumber)?.floatValue; Rec.log("volume?"); return v }
    @discardableResult static func set(_ v: Float) -> Bool {
        Rec.log("volume set \(Int((v * 100).rounded()))")
        guard Rec.bool("volume.settable", true) else { return false }
        Rec.sync { Rec.cfg["volume"] = Double(v) }
        return true
    }
}
final class RecNotifier: @unchecked Sendable {
    static let shared = RecNotifier()
    func post(title: String, body: String, identifier: String) { Rec.log("notify \(identifier): \(title) / \(body)") }
}
final class RecSavePanel {
    enum Response { case OK, cancel }
    var title = ""
    var nameFieldStringValue = ""
    var canCreateDirectories = false
    var allowedContentTypes: [UTType] = []
    var url: URL? { Rec.string("save").map { URL(fileURLWithPath: Rec.home + "/" + $0) } }
    func runModal() -> Response { Rec.log("save panel \(title) \(nameFieldStringValue)"); return url == nil ? .cancel : .OK }
}

// MARK: Collaborators

@MainActor final class RecOverlay {
    weak var model: UntypeUIModel?
    var phase = "idle"
    var overlayPhase: String { phase }
    var reminderMeetingID: String?
    var action: (() -> Void)?
    var rename: (() -> Void)?
    init(model: UntypeUIModel) { self.model = model }
    func note(_ s: String) {
        let m = model!
        Rec.log("overlay \(s) [\(m.sessionState) \(m.captureState) \(m.hotkeyPressed ? "down" : "up")\(m.hotkeyHandsFree ? " hands-free" : "")\(m.isRunning ? " running" : "")]")
    }
    func enter(_ p: String) { phase = p; reminderMeetingID = nil; action = nil; rename = nil }
    func show(phase p: String) { enter(p); note("show \(p)") }
    func applyAlwaysVisible() { note("always visible") }
    func refreshOperators() { note("operators") }
    func setHandsFreeHint(_ h: String?) { note("hint \(h ?? "nil")") }
    func setMeeting(start: Date?) { note("meeting \(start.map { "\(Int($0.timeIntervalSince(RecClock.base)))" } ?? "nil")") }
    func refreshTheme() { note("theme") }
    func showNotice(_ t: String, detail: String? = nil, seconds: Double = 2.5, action a: (() -> Void)? = nil, renameAction: (() -> Void)? = nil, renameLabel: String = "Name") {
        enter("notice")
        action = a; rename = renameAction
        note("notice \(t) | \(detail ?? "nil") | \(seconds) | \(a != nil) \(renameAction != nil) \(renameLabel)")
    }
    func showReminder(id: String, caption: String, title: String, detail: String) {
        enter("reminder"); reminderMeetingID = id
        note("reminder \(id) | \(caption) | \(title) | \(detail)")
    }
    func updateReminderCaption(_ c: String) { note("caption \(c)") }
    func showNaming() { enter("naming"); note("naming") }
    func setNamingHeard(_ t: String) { note("naming heard \(t)") }
    func showNamingWorking(heard: String) { phase = "naming"; note("naming working \(heard)") }
    func hideAfterDelay() { note("hide after delay") }
    func hideNow() { enter("idle"); note("hide now") }
    func resetPosition() { note("reset position"); model?.setOverlayPosition(nil) }
}
@MainActor final class RecHotkeyMonitor {
    func configure(settings: UntypeUISettings) { Rec.log("hotkey monitor configure \(settings.hotkeyEnabled) \(settings.hotkey) \(settings.selectionHotkeyEnabled) \(settings.selectionHotkey)") }
}
@MainActor final class RecPanel {
    static var last: RecPanel?
    var choice: PushToActChoice?
    var onRun: ((PushToActChoice) -> Void)?
    var onCancel: (() -> Void)?
    init() { Self.last = self }
    var isVisible: Bool { choice != nil }
    func show(choice c: PushToActChoice, selectedText: String, wholeFieldName: String?, primaryModel: String, alternativeModel: String?, alternative2Model: String?, onRun: @escaping (PushToActChoice) -> Void, onCancel: @escaping () -> Void) {
        choice = c; self.onRun = onRun; self.onCancel = onCancel
        Rec.log("panel \(Self.text(c)) | \(selectedText) | \(wholeFieldName ?? "nil") | \(primaryModel) | \(alternativeModel ?? "nil") | \(alternative2Model ?? "nil")")
    }
    static func text(_ c: PushToActChoice) -> String {
        "\(c.refine) \(c.translate) \(c.ask) \(c.followup) \(c.clipboard) \(c.screenshot) \(c.model.rawValue) \(c.translationPolicy.rawValue)"
    }
    func cancel() { guard choice != nil else { return }; choice = nil; let f = onCancel; onRun = nil; onCancel = nil; f?() }
    func run(_ keys: [String], _ model: String?) {
        guard var c = choice else { Rec.log("no panel"); return }
        for k in keys { _ = c.toggle(key: Character(k)) }
        if let model, let m = PushToActModel(rawValue: model) { _ = c.select(m) }
        guard c.canRun || Rec.bool("panel.force", false) else { Rec.log("beep"); choice = c; return }
        choice = nil; let f = onRun; onRun = nil; onCancel = nil
        f?(c)
    }
}
@MainActor final class RecVideoDigest {
    var dictating = false { didSet { Rec.log("video dictating \(dictating)") } }
}
final class RecPromptWatcher {
    nonisolated(unsafe) static var last: RecPromptWatcher?
    let onChange: ([String]) -> Void
    init(store: PromptFileStore, onChange: @escaping ([String]) -> Void) { self.onChange = onChange; Self.last = self }
    func start() {}
}

// MARK: Meetings

func recOptions(_ o: MeetingRecordingOptions) -> String {
    "\(o.apiKey) \(o.model) \(o.endpoint.absoluteString) \(o.folderRoot.path) \(o.silenceMinutes) \(o.language.rawValue) \(o.llm.provider.rawValue)/\(o.llm.model) \(o.audio.sources.rawValue)/\(o.audio.layout.rawValue) echo \(o.echoCancellation) sample \(o.voiceSample?.pcm.count ?? -1) room \(o.roomSpeakers)"
}
@MainActor final class RecMeetingRecorder {
    static var last: RecMeetingRecorder!
    init() { Self.last = self }
    var isRecording = false
    var startDate: Date?
    var folder: URL?
    var onEvent: (String) -> Void = { _ in }
    var onFinished: (MeetingStopReason, URL?) -> Void = { _, _ in }
    var onSegment: (MeetingSegment) -> Void = { _ in }
    var onInProgress: (MeetingSide, String) -> Void = { _, _ in }
    var onTranscriptionLost: (MeetingSide, Bool) -> Void = { _, _ in }
    func start(options: MeetingRecordingOptions) async throws {
        Rec.log("recorder start \(recOptions(options))")
        if let e = recError(await Rec.gate("recorder.start")) { throw e }
        isRecording = true
        startDate = RecClock.now()
        folder = URL(fileURLWithPath: Rec.home + "/meetings/" + (Rec.string("meeting.folder") ?? "2026-03-10 11.00"))
    }
    func stop(reason: MeetingStopReason) async {
        Rec.log("recorder stop")
        _ = await Rec.gate("recorder.stop")
        finish(reason)
    }
    func finish(_ reason: MeetingStopReason) {
        isRecording = false; startDate = nil
        onFinished(reason, Rec.bool("meeting.saved", true) ? folder : nil)
    }
    func attach(_ c: MeetingClipboardContent) async -> MeetingAttachmentResult? {
        Rec.log("recorder attach \(c.text ?? "nil") \(c.files.map(\.path))")
        guard let v = await Rec.gate("attach") as? J else { return nil }
        var r = MeetingAttachmentResult()
        for (i, k) in (v["added"] as? [String] ?? []).enumerated() {
            r.added.append(MeetingAttachment(id: i + 1, clip: 1, offsetMs: 61_000, time: "00:01:01", attachedAt: RecClock.now(), kind: MeetingAttachmentKind(rawValue: k)!, file: "attachments/\(i + 1)", bytes: 100 * (i + 1), originalName: nil, characters: k == "text" ? 12 : nil, width: k == "image" ? 10 : nil, height: k == "image" ? 20 : nil))
        }
        r.failures = v["failures"] as? [String] ?? []
        return r
    }
    func cutAtLastSentenceEnd() -> Int { Rec.log("recorder cut"); return Rec.value("cut") as? Int ?? 0 }
    func remove(_ s: MeetingSegment) -> Bool { Rec.log("recorder remove \(s.text)"); return Rec.bool("removes", true) }
    func removeAttachment(id: Int) async throws -> Bool {
        Rec.log("recorder remove attachment \(id)")
        let v = await Rec.gate("attachment.remove")
        if let e = recError(v) { throw e }
        return v as? Bool ?? true
    }
    func setMicrophoneMuted(_ m: Bool) { Rec.log("recorder muted \(m)") }
    func setPaused(_ p: Bool, side: MeetingSide) -> Bool { Rec.log("recorder paused \(p) \(side.rawValue)"); return isRecording && p }
}
@MainActor final class RecMeetingNamer {
    static var last: RecMeetingNamer!
    init() { Self.last = self }
    var isListening = false
    var onDone: (String?) -> Void = { _ in }
    var onHeard: (String) -> Void = { _ in }
    func start(options: MeetingRecordingOptions) async throws {
        Rec.log("namer start \(options.model)")
        if let e = recError(await Rec.gate("namer.start")) { throw e }
        isListening = true
    }
    func finish() async { Rec.log("namer finish") }
    func cancel() async { Rec.log("namer cancel") }
    static func title(from s: String, llm: LLMConfig) async -> String { Rec.log("title of \(s) \(llm.model)"); return await Rec.gate("title") as? String ?? "" }
}

// MARK: Network

final class RecModel: LLMTextRefiner_, @unchecked Sendable {}
class LLMTextRefiner_: TextRefining {
    func refine(_ t: String) async throws -> String {
        Rec.log("model asked \(t)")
        let v = await Rec.gate("translator")
        if let e = recError(v) { throw e }
        return v as? String ?? ""
    }
    func dispose() { Rec.log("model disposed") }
}
enum RecNet {
    static func fetch(apiKey: String) async throws -> SonioxBalance {
        Rec.log("balance \(apiKey)")
        let v = await Rec.gate("balance")
        if let e = recError(v) { throw e }
        let left = (v as? NSNumber)?.doubleValue ?? 0
        return SonioxBalance(availableUsd: left, exhausted: left <= 0)
    }
    static func check(settings: UntypeUISettings, slot: LLMSlot, resolve: @escaping ([String]) throws -> ResolvedConfig) async -> LLMConnectionCheck.Outcome {
        Rec.log("check \(slot.rawValue) \(settings.llmModel)")
        let v = await Rec.gate("check") as? String ?? "works"
        let id = LLMIdentity(slot: slot, provider: .anthropic, model: settings.llmModel)
        switch v {
        case "works": return .works(id, milliseconds: 1234)
        case "failed": return .failed(id, .keyRejected(status: 401), detail: "HTTP 401 no")
        case "notSetUp": return .notSetUp(provider: "anthropic", reason: "no key")
        default: return .notConfigured
        }
    }
    static func makeTranslator(config: LLMConfig, systemPrompt: String) throws -> LLMTextRefiner_? {
        Rec.log("translator \(config.model) \(systemPrompt.count)")
        return Rec.bool("translator", true) ? RecModel() : nil
    }
    static func meetings(_ c: CalendarCommand, on day: Date) async throws -> (me: String, meetings: [CalendarMeeting]) {
        Rec.log("calendar \(c.commandLine(from: day, to: day))")
        let v = await Rec.gate("calendar")
        if let e = recError(v) { throw e }
        let list = (v as? J)?["meetings"] as? [J] ?? []
        return ("me@bank.gr", list.map { m in
            CalendarMeeting(id: m["id"] as! String, subject: m["subject"] as! String, start: RecClock.base.addingTimeInterval((m["start"] as! NSNumber).doubleValue), end: RecClock.base.addingTimeInterval((m["end"] as! NSNumber).doubleValue), online: m["online"] as? Bool ?? true, organizerName: "Maria Papadaki", organizerAddress: "maria@bank.gr", attendees: [CalendarAttendee(name: "Nikos Ioannou", address: "nikos@bank.gr", required: true, response: "accepted")], myResponse: m["response"] as? String ?? "accepted")
        })
    }
    static func createNote(html: String) async throws {
        Rec.log("note \(html)")
        if let e = recError(await Rec.gate("note")) { throw e }
    }
}

// MARK: Sessions

final class RecRuntime: UntypeRuntimeSession, @unchecked Sendable {
    let id: Int
    var failure: Error?
    init(_ i: Int) { id = i }
    func start() async throws {
        Rec.log("rt\(id) start")
        if let e = recError(await Rec.gate("start")) { failure = e; throw e }
    }
    func submitPending() async throws {}
    func stop(reason: String, submitPending: Bool) async {
        Rec.log("rt\(id) stop \(reason) \(submitPending)")
        let v = await Rec.gate("stop")
        if let e = recError(v) { Rec.sync { failure = e } }
    }
    func recordedFailure() -> Error? { Rec.sync { failure } }
    func toggleOperator(_ k: OperatorKey) async throws {
        Rec.log("rt\(id) toggle \(k.rawValue)")
        if Rec.bool("toggle.fails", false) { throw UntypeError.sonioxNetwork("the operator could not change") }
    }
}
struct RecMade {
    let runtime: RecRuntime
    let gate: RuntimeAudioGate?
    let transcript: @Sendable (UITranscriptEvent) -> Void
    let protocolOutput: TextOutput
    let sink: @Sendable (TranscriptionSessionEvent) -> Void
    let preparation: @Sendable () async -> Void
    let completion: @Sendable (Bool) async -> Void
    let reconciliation: @Sendable (String) async -> LiveInputReconciliation
    let sentence: @Sendable (String) async -> SentenceDeliveryPlan
    let progress: (@Sendable (String) -> Void)?
    let context: UntypeTurnContext?
    let voice: (@Sendable (VoiceFilterEvent) -> Void)?
}
func recConfig(_ c: ResolvedConfig) -> String {
    let o = c.protocolConfig.initialOperators
    return "\(c.sttProvider.rawValue) \(c.model) \(c.apiKey) \(c.languages.joined(separator: ",")) \(c.sampleRate) \(c.quickClose) \(c.llm.provider.rawValue)/\(c.llm.model) alt \(c.alternativeLLM?.model ?? "nil") alt2 \(c.alternativeLLM2?.model ?? "nil") \(recOperators(o)) \(c.protocolConfig.translationPolicy.rawValue)"
}
func recOperators(_ o: OperatorState) -> String {
    [("refine", o.refine), ("translate", o.translate), ("clipboard", o.clipboard), ("input", o.input), ("ask", o.ask), ("followup", o.followup), ("selection", o.selection), ("alternative", o.alternative), ("screenshot", o.screenshot), ("windowText", o.windowText)].filter(\.1).map(\.0).joined(separator: "+")
}
enum RecFactory {
    nonisolated(unsafe) static var made: [RecMade] = []
    static func makeForUI(config: ResolvedConfig, audioGate: RuntimeAudioGate? = nil, transcript: @escaping @Sendable (UITranscriptEvent) -> Void, protocolOutput: TextOutput, diagnosticsOutput: TextOutput, eventSink: @escaping @Sendable (TranscriptionSessionEvent) -> Void, focusedInputPreparation: @escaping @Sendable () async -> Void, focusedInputCompletion: @escaping @Sendable (Bool) async -> Void, focusedInputReconciliation: @escaping @Sendable (String) async -> LiveInputReconciliation, focusedInputSentenceDelivery: @escaping @Sendable (String) async -> SentenceDeliveryPlan, streamingProgress: (@Sendable (String) -> Void)?, turnContext: UntypeTurnContext?, askConversation: AskConversation, voiceFilter: SonioxVoiceFilterMode?, voiceFilterEvents: (@Sendable (VoiceFilterEvent) -> Void)?, dictionary: UserDictionary) throws -> UntypeRuntimeSession {
        let mode: String
        switch voiceFilter { case nil: mode = "nil"; case .learn: mode = "learn"; case .filter(let s): mode = "filter \(s.pcm.count)" }
        let id: Int = Rec.sync { made.count + 1 }
        Rec.log("make rt\(id) \(recConfig(config)) gate \(audioGate.map { "\($0.isOpen())" } ?? "nil") voice \(mode) words \(dictionary.terms.joined(separator: ","))")
        if let e = recError(Rec.value("make")) { throw e }
        let r = RecRuntime(id)
        Rec.sync { made.append(RecMade(runtime: r, gate: audioGate, transcript: transcript, protocolOutput: protocolOutput, sink: eventSink, preparation: focusedInputPreparation, completion: focusedInputCompletion, reconciliation: focusedInputReconciliation, sentence: focusedInputSentenceDelivery, progress: streamingProgress, context: turnContext, voice: voiceFilterEvents)) }
        return r
    }
    static func runSelectionHotkey(config: ResolvedConfig, operators: OperatorState, translationPolicy: TranslationPolicy?, secondAlternative: Bool, selectedText: String, screenshot: WindowScreenshot?, askConversation: AskConversation, protocolOutput: TextOutput, diagnostics: @escaping @Sendable (String, Bool) -> Void, llmFailure: @escaping @Sendable (LLMOperatorFailure) -> Void, selectionReplacer: (@Sendable (String) async -> FocusedInputDeliveryResult?)?, focusedInputPreparation: @escaping @Sendable () async -> Void) async throws -> ProtocolSubmissionSummary? {
        Rec.log("selection run \(recConfig(config)) | \(recOperators(operators)) \(translationPolicy?.rawValue ?? "nil") \(secondAlternative) | \(selectedText) | \(screenshot?.appName ?? "nil") | \(selectionReplacer != nil)")
        let v = await Rec.gate("selection.run")
        if let e = recError(v) { throw e }
        let v2 = v as? J ?? [:]
        if let p = v2["protocol"] as? String { protocolOutput.write(p + "\n") }
        if let d = v2["diagnostic"] as? String { diagnostics(d + "\n", v2["warning"] as? Bool ?? false) }
        if let c = v2["llm"] as? String { llmFailure(recFailure(c)) }
        if let t = v2["text"] as? String {
            if let r = await selectionReplacer?(t) {
                Rec.log("selection replaced \(r.ok) \(r.method ?? "nil") \(r.code ?? "nil") \(r.message ?? "nil")")
            } else {
                await focusedInputPreparation()
                Rec.log("selection delivered \(t)")
            }
        }
        return nil
    }
}
func recFailure(_ c: String) -> LLMOperatorFailure {
    let id = LLMIdentity(slot: c == "notConfigured2" ? .alternative : .primary, provider: .anthropic, model: "claude-x")
    let cause: LLMFailureCause
    switch c {
    case "key": cause = .keyRejected(status: 401)
    case "model": cause = .modelNotFound
    case "timeout": cause = .timeout
    case "notConfigured", "notConfigured2": cause = .notConfigured
    default: cause = .unknown
    }
    return LLMOperatorFailure(steps: c == "key" ? [.refine, .translate] : .refine, llm: c == "none" ? nil : id, cause: cause, detail: "the detail")
}
extension NSWindow { func showOnActiveDesktop() {} }
