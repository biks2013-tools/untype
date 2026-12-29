import Foundation
import UntypeCore
import AVFoundation

enum HarnessClock {
    static let lock = NSLock()
    static var ns: Int64 = 0
    static var seq = 0
    static var waiters: [(at: Int64, seq: Int, go: CheckedContinuation<Void, Never>)] = []
    static var uptime: Double { lock.withLock { 1000 + Double(ns) / 1e9 } }
    static var date: Date { lock.withLock { Date(timeIntervalSince1970: 1_794_000_000.25 + Double(ns) / 1e9) } }
    static func sleep(nanoseconds: UInt64) async throws {
        await withCheckedContinuation { c in lock.withLock { seq += 1; waiters.append((ns + Int64(nanoseconds), seq, c)) } }
        try Task.checkCancellation()
    }
    static func reset() { lock.withLock { ns = 0; waiters.forEach { $0.go.resume() }; waiters = [] } }
    static func settle() async { try? await Task.sleep(nanoseconds: 20_000_000) }
    static func advance(_ seconds: Double) async {
        let target = lock.withLock { ns + Int64((seconds * 1e9).rounded()) }
        while true {
            let next: CheckedContinuation<Void, Never>? = lock.withLock {
                guard let i = waiters.indices.min(by: { (waiters[$0].at, waiters[$0].seq) < (waiters[$1].at, waiters[$1].seq) }), waiters[i].at <= target else { ns = target; return nil }
                let w = waiters.remove(at: i); ns = max(ns, w.at); return w.go
            }
            guard let next else { return }
            next.resume()
            await settle()
        }
    }
}
final class HarnessTimer {
    private var task: Task<Void, Never>?
    init(timeInterval: TimeInterval, repeats: Bool, block: @escaping (HarnessTimer?) -> Void) {
        task = Task.detached { while !Task.isCancelled { try? await HarnessClock.sleep(nanoseconds: UInt64(timeInterval * 1e9)); if Task.isCancelled { return }; block(nil) } }
    }
    func invalidate() { task?.cancel() }
}
struct Said: LocalizedError { let text: String; var errorDescription: String? { text } }
func fnv(_ d: Data) -> String { var h: UInt64 = 0xcbf29ce484222325; for b in d { h = (h ^ UInt64(b)) &* 0x100000001b3 }; return String(h, radix: 16) }

enum Harness {
    static let lock = NSLock()
    static var log: [String] = []
    static var sockets: [HarnessSocket] = []
    static var refuse: [String] = []
    static var failSystem = false, failMicrophone = false, failBinary = false, access = true
    static var microphone: HarnessMicrophone?
    static var system: HarnessSystemAudio?
    static func say(_ s: String) { let t = String(format: "%.3f ", HarnessClock.uptime - 1000); lock.withLock { log.append(t + s) } }
    static func reset() { lock.withLock { log = []; sockets = []; refuse = []; failSystem = false; failMicrophone = false; failBinary = false; access = true; microphone = nil; system = nil } }
}
final class HarnessSocket: RealtimeWebSocketClient, @unchecked Sendable {
    static func make(_ url: URL) -> HarnessSocket { let s = HarnessSocket(); Harness.lock.withLock { Harness.sockets.append(s) }; s.say("made " + url.absoluteString); return s }
    let lock = NSLock()
    var log: [String] = [], handlers = RealtimeWebSocketHandlers(), closed = false
    func say(_ s: String) { let t = String(format: "%.3f ", HarnessClock.uptime - 1000); lock.withLock { log.append(t + s) } }
    func setHandlers(_ h: RealtimeWebSocketHandlers) { lock.withLock { handlers = h } }
    func connect() async throws {
        let no: String? = Harness.lock.withLock { Harness.refuse.isEmpty ? nil : Harness.refuse.removeFirst() }
        say("connect" + (no == nil ? "" : " refused"))
        if let no { throw Said(text: no) }
    }
    func sendText(_ t: String) async throws { say("text " + t); if lock.withLock({ closed }) { throw Said(text: "closed") } }
    func sendBinary(_ d: Data) async throws {
        say("binary \(d.count) \(fnv(d))")
        if Harness.failBinary { throw Said(text: "cannot send") }
        if lock.withLock({ closed }) { throw Said(text: "closed") }
    }
    func close() { say("close"); lock.withLock { closed = true } }
    func current() -> RealtimeWebSocketHandlers? { lock.withLock { closed ? nil : handlers } }
}
final class HarnessMicrophone: @unchecked Sendable {
    var handlers: AudioSourceEventHandlers?
    init(options: AVFoundationAudioSourceOptions) { Harness.microphone = self }
    func start(handlers: AudioSourceEventHandlers) async throws {
        Harness.say("microphone start"); if Harness.failMicrophone { Harness.failMicrophone = false; throw Said(text: "no microphone") }; self.handlers = handlers }
    func stop() async throws { Harness.say("microphone stop"); handlers = nil }
}
final class HarnessSystemAudio: @unchecked Sendable {
    let onPCM: @Sendable (Data, TimeInterval) -> Void, onError: @Sendable (Error) -> Void
    var on = false
    init(sampleRate: Int, onPCM: @escaping @Sendable (Data, TimeInterval) -> Void, onError: @escaping @Sendable (Error) -> Void) { self.onPCM = onPCM; self.onError = onError; Harness.system = self }
    func start() async throws { Harness.say("system start"); if Harness.failSystem { throw MeetingError.screenRecordingPermission }; on = true }
    func stop() async { Harness.say("system stop"); on = false }
}
final class HarnessModel: TextRefining {
    var answers: [Any]
    init(_ a: [Any]) { answers = a }
    func refine(_ text: String) async throws -> String {
        Harness.say("model asked " + text)
        let a = answers.isEmpty ? "" : answers.removeFirst()
        if let d = a as? [String: Any] { throw Said(text: d["fail"] as! String) }
        let s = a as! String
        return s == "<echo>" ? text.split(separator: "\n").map { $0 + " EN" }.joined(separator: "\n") : s
    }
    func dispose() { Harness.say("model disposed") }
}
enum HarnessLLM {
    static var script: Any = NSNull()
    static func makeTranslator(config: LLMConfig, systemPrompt: String) throws -> TextRefining? {
        Harness.say("model made \(fnv(Data(systemPrompt.utf8)))")
        if script is String { throw UntypeError.invalidConfiguration("bad model") }
        guard let a = script as? [Any] else { return nil }
        return HarnessModel(a)
    }
}

@main struct Main {
    static func pcm(_ op: [String: Any]) -> Data {
        var d = Data(); let step = op["step"] as! Int
        for i in 0..<(op["samples"] as! Int) { let v = Int16((i * step) % 2000 - 1000); withUnsafeBytes(of: v.littleEndian) { d.append(contentsOf: $0) } }
        return d
    }
    static func snapshot(_ root: URL, _ clean: (String) -> String) -> [String: String] {
        var out: [String: String] = [:]
        let e = FileManager.default.enumerator(atPath: root.path)
        while let p = e?.nextObject() as? String {
            var dir: ObjCBool = false; let full = root.appendingPathComponent(p).path
            FileManager.default.fileExists(atPath: full, isDirectory: &dir); if dir.boolValue { continue }
            let data = FileManager.default.contents(atPath: full)!
            out[clean(p.precomposedStringWithCanonicalMapping)] = p.hasSuffix(".m4a") ? "audio" : clean(String(decoding: data, as: UTF8.self))
        }
        return out
    }
    @MainActor static func main() async {
        let scenarios = try! JSONSerialization.jsonObject(with: Data(contentsOf: URL(fileURLWithPath: CommandLine.arguments[1]))) as! [[String: Any]]
        var results: [[String: Any]] = []
        for scenario in scenarios { results.append(await run(scenario)); print(scenario["name"]!) }
        let all: [String: Any] = ["scenarios": scenarios, "results": results, "buffers": Buffers.run()]
        try! JSONSerialization.data(withJSONObject: all, options: [.sortedKeys, .withoutEscapingSlashes]).write(to: URL(fileURLWithPath: CommandLine.arguments[2]))
    }
    @MainActor static func run(_ scenario: [String: Any]) async -> [String: Any] {
        HarnessClock.reset(); await HarnessClock.settle(); Harness.reset()
        let root = URL(fileURLWithPath: NSTemporaryDirectory()).appendingPathComponent("rec-" + UUID().uuidString)
        try! FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        let base = MeetingTranscriptFormat.folderName(for: HarnessClock.date), stem = MeetingFileNames(start: HarnessClock.date).stem
        let clean: (String) -> String = { s in
            var t = s.replacingOccurrences(of: root.path, with: "<ROOT>").replacingOccurrences(of: base, with: "<FOLDER>").replacingOccurrences(of: stem, with: "<STEM>")
            t = t.replacingOccurrences(of: #""id":"[0-9A-F]{8}-[0-9A-F-]{27}""#, with: #""id":"<ID>""#, options: .regularExpression)
            t = t.replacingOccurrences(of: #"held [0-9]+ ms on average, [0-9]+ ms at most"#, with: "held <T>", options: .regularExpression)
            return t
        }
        let o = scenario["options"] as! [String: Any]
        HarnessLLM.script = o["llm"] ?? NSNull()
        let llm = LLMConfig(enabled: false, provider: .azureOpenAI, model: "m", systemPrompt: "", requestTimeoutMs: 1_000, providerConfig: .azureOpenAI(apiKey: "", endpoint: "", deployment: "m", apiVersion: "v"), verbose: false)
        let sample = (o["voice"] as? Int).map { VoiceSample(pcm: pcm(["samples": $0, "step": 13]), sampleRate: 16_000) }
        let options = MeetingRecordingOptions(apiKey: "key/1", model: "stt-rt-v3", endpoint: URL(string: "wss://example.invalid/transcribe")!, folderRoot: root, silenceMinutes: o["silence"] as? Int ?? 3,
            language: o["language"] as? String == "original" ? .original : .english, llm: llm,
            audio: MeetingAudioSettings(sources: MeetingAudioSources(rawValue: o["audio"] as? String ?? "none")!, layout: MeetingAudioLayout(rawValue: o["layout"] as? String ?? "separate")!),
            echoCancellation: o["echo"] as? Bool ?? false, voiceSample: sample, roomSpeakers: o["room"] as? Bool ?? false)
        let recorder = MeetingRecorder(), namer = MeetingNamer()
        var kept: [MeetingSegment] = []
        recorder.onEvent = { Harness.say("event " + $0) }
        recorder.onFinished = { Harness.say("finished \($0) \($1?.path ?? "-")") }
        let enc = JSONEncoder(); enc.outputFormatting = [.sortedKeys, .withoutEscapingSlashes]
        recorder.onSegment = { kept.append($0); Harness.say("segment " + String(decoding: try! enc.encode($0), as: UTF8.self)) }
        recorder.onInProgress = { Harness.say("progress \($0.rawValue) \($1)") }
        recorder.onTranscriptionLost = { Harness.say("lost \($0.rawValue) \($1)") }
        namer.onDone = { Harness.say("done \($0 ?? "-")") }
        namer.onHeard = { Harness.say("heard \($0)") }
        var snapshots: [[String: String]] = []
        func socket(_ op: [String: Any]) -> RealtimeWebSocketHandlers? {
            let i = op["socket"] as! Int, s = Harness.lock.withLock { Harness.sockets }
            guard i < s.count else { Harness.say("no socket \(i)"); return nil }
            return s[i].current()
        }
        for op in scenario["steps"] as! [[String: Any]] {
            switch op["op"] as! String {
            case "start": Task { do { try await recorder.start(options: options); Harness.say("start ok \(recorder.isRecording)") } catch { Harness.say("start failed \(error.localizedDescription)") } }
            case "stop": Task { await recorder.stop() }
            case "mic":
                let d = pcm(op), t = HarnessClock.uptime - Double(d.count / 2) / 16_000
                await Harness.microphone?.handlers?.timedAudio?(d, t)
            case "micUntimed": await Harness.microphone?.handlers?.audio(pcm(op))
            case "sys":
                let d = pcm(op); if let s = Harness.system, s.on { s.onPCM(d, HarnessClock.uptime - Double(d.count / 2) / 16_000) }
            case "advance": await HarnessClock.advance(op["seconds"] as! Double)
            case "say": await socket(op)?.text(op["text"] as! String)
            case "socketError": await socket(op)?.error(Said(text: op["message"] as! String))
            case "socketClose": await socket(op)?.closed()
            case "sysError": Harness.system?.onError(Said(text: op["message"] as! String))
            case "micError": await Harness.microphone?.handlers?.error(Said(text: op["message"] as! String))
            case "refuse": Harness.refuse = op["messages"] as! [String]
            case "noAccess": Harness.access = false
            case "failSystem": Harness.failSystem = true
            case "failMicrophone": Harness.failMicrophone = true
            case "failBinary": Harness.failBinary = true
            case "pause":
                let side = MeetingSide(rawValue: op["side"] as! String)!
                Harness.say("pause gives \(recorder.setPaused(op["on"] as! Bool, side: side)) \(recorder.isPaused(side))")
            case "mute": recorder.setMicrophoneMuted(op["on"] as! Bool)
            case "cut": Harness.say("cut \(recorder.cutAtLastSentenceEnd())")
            case "remove":
                let i = op["index"] as! Int
                let s = i < kept.count ? kept[i] : MeetingSegment(startMs: 0, endMs: 0, side: .you, speaker: nil, language: nil, text: "?")
                Harness.say("removed \(recorder.remove(s))")
            case "attach":
                let t = op["text"] as! String
                let r = await recorder.attach(MeetingClipboardContent(text: t.isEmpty ? nil : t))
                Harness.say("attached \(r.map { "\($0.added.map { "\($0.id) \($0.time) \($0.file)" }) \($0.failures)" } ?? "-")")
            case "detach": Harness.say("detached \((try? await recorder.removeAttachment(id: op["id"] as! Int)) == true)")
            case "files": snapshots.append(snapshot(root, clean))
            case "namerStart": Task { do { try await namer.start(options: options); Harness.say("namer ok \(namer.isListening)") } catch { Harness.say("namer failed \(error.localizedDescription)") } }
            case "namerFinish": Task { await namer.finish() }
            case "namerCancel": Task { await namer.cancel() }
            case "title":
                HarnessLLM.script = op["llm"] ?? NSNull()
                Harness.say("title " + (await MeetingNamer.title(from: op["spoken"] as! String, llm: llm)))
            default: fatalError()
            }
            await HarnessClock.settle()
        }
        return ["log": Harness.log.map(clean), "sockets": Harness.sockets.map(\.log), "files": snapshots]
    }
}
