import Foundation
@testable import UntypeCore
@testable import UntypeMac

typealias J = [String: Any]
extension Dictionary where Key == String, Value == Any {
    func s(_ k: String) -> String? { self[k] as? String }
    func b(_ k: String) -> Bool { self[k] as? Bool ?? false }
    func i(_ k: String) -> Int? { self[k] as? Int }
    func o(_ k: String) -> J? { self[k] as? J }
    func l(_ k: String) -> [Any] { self[k] as? [Any] ?? [] }
}

final class Log: @unchecked Sendable {
    let lock = NSLock(); var lines: [String] = []
    func add(_ s: String) { lock.withLock { lines.append(s) } }
}
struct PlainError: LocalizedError { let message: String; var errorDescription: String? { message } }
func makeError(_ spec: String) -> Error {
    let p = spec.split(separator: ":", maxSplits: 2, omittingEmptySubsequences: false).map(String.init)
    switch p[0] {
    case "llm": return LLMRefinementError(p[2], kind: LLMRefinementFailureKind(rawValue: p[1])!)
    case "http": return LLMRefinementError.http(status: Int(p[1])!, body: p[2])
    case "untype": return UntypeError(code: p[1], message: p[2], exitCode: .providerNetwork)
    case "delivery": return FocusedInputDeliveryError(message: p[2], code: p[1].isEmpty ? nil : p[1])
    default: return PlainError(message: p[2])
    }
}
final class Out: TextOutput, @unchecked Sendable {
    let log: Log; let tag: String
    init(_ l: Log, _ t: String) { log = l; tag = t }
    func write(_ text: String) { log.add("\(tag) \(text)") }
}
func imageText(_ i: LLMImageAttachment?) -> String { i.map { "\($0.data.count)/\($0.mediaType)/\($0.pixelWidth)x\($0.pixelHeight)" } ?? "none" }

class Mock: TextRefining, @unchecked Sendable {
    let log: Log, name: String, spec: J
    init(_ l: Log, _ n: String, _ s: J) { log = l; name = n; spec = s }
    func answer(_ text: String, _ progress: ((String) -> Void)?) async throws -> String {
        if let d = spec.i("delay") { try? await Task.sleep(nanoseconds: UInt64(d) * 1_000_000) }
        for c in spec.l("chunks") { progress?(c as! String) }
        if let e = spec.s("error") { throw makeError(e) }
        return spec.s("reply")!.replacingOccurrences(of: "{in}", with: text)
    }
    func refine(_ text: String) async throws -> String { log.add("\(name).refine \(text)"); return try await answer(text, nil) }
    func dispose() { log.add("\(name).dispose") }
}
final class MockStream: Mock, StreamingTextRefining, @unchecked Sendable {
    func refine(_ text: String, onProgress: ((String) -> Void)?) async throws -> String { log.add("\(name).stream \(text)"); return try await answer(text, onProgress) }
}
final class MockImage: Mock, ImageInputRefining, @unchecked Sendable {
    func refine(_ text: String, image: LLMImageAttachment, onProgress: ((String) -> Void)?) async throws -> String { log.add("\(name).image \(imageText(image)) \(text)"); return try await answer(text, onProgress) }
}
final class MockBoth: Mock, StreamingTextRefining, ImageInputRefining, @unchecked Sendable {
    func refine(_ text: String, onProgress: ((String) -> Void)?) async throws -> String { log.add("\(name).stream \(text)"); return try await answer(text, onProgress) }
    func refine(_ text: String, image: LLMImageAttachment, onProgress: ((String) -> Void)?) async throws -> String { log.add("\(name).image \(imageText(image)) \(text)"); return try await answer(text, onProgress) }
}
func mock(_ l: Log, _ n: String, _ s: J?) -> TextRefining? {
    guard let s else { return nil }
    switch s.s("kind")! { case "stream": return MockStream(l, n, s); case "image": return MockImage(l, n, s); case "both": return MockBoth(l, n, s); default: return Mock(l, n, s) }
}
class CompositeBase: @unchecked Sendable {
    let log: Log, name: String, spec: J
    init(_ l: Log, _ n: String, _ s: J) { log = l; name = n; spec = s }
    func run(_ r: CompositeRefineTranslateRequest, _ how: String, _ p: ((String) -> Void)?) throws -> CompositeRefineTranslateResult {
        log.add("\(name).\(how) [\(r.targetLanguageName)] \(imageText(r.image)) \(r.rawText)")
        for c in spec.l("chunks") { p?(c as! String) }
        if let e = spec.s("error") { throw makeError(e) }
        return CompositeRefineTranslateResult(refinedText: spec.s("refined")!, translatedText: spec.s("reply")!)
    }
}
final class CompositePlain: CompositeBase, CompositeRefineTranslating, @unchecked Sendable {
    func refineAndTranslate(_ request: CompositeRefineTranslateRequest) async throws -> CompositeRefineTranslateResult { try run(request, "base", nil) }
    func dispose() { log.add("\(name).dispose") }
}
final class CompositeStream: CompositeBase, CompositeRefineTranslating, @unchecked Sendable {
    func refineAndTranslate(_ request: CompositeRefineTranslateRequest, onProgress: ((String) -> Void)?) async throws -> CompositeRefineTranslateResult { try run(request, "stream", onProgress) }
    func dispose() { log.add("\(name).dispose") }
}
func composite(_ l: Log, _ n: String, _ s: J?) -> CompositeRefineTranslating? {
    guard let s else { return nil }
    return s.s("kind") == "stream" ? CompositeStream(l, n, s) : CompositePlain(l, n, s)
}
func operators(_ names: [Any]) -> OperatorState {
    var o = OperatorState(refine: false, translate: false, clipboard: false, input: false)
    for n in names { o = o.setting(OperatorKey(rawValue: n as! String)!, to: true) }
    return o
}
func ms(_ name: String, _ v: Double?) -> String? { v.map { $0 == 0 ? "\(name)=0" : ($0 > 0 ? name : "\(name)<0") } }
func focused(_ f: ReleaseLatencyFocusedInput?) -> String {
    guard let f else { return "nil" }
    let e = JSONEncoder(); e.outputFormatting = [.sortedKeys, .withoutEscapingSlashes]
    return String(decoding: try! e.encode(f), as: UTF8.self)
}
func describe(_ s: ProtocolSubmissionSummary) -> String {
    let d = [ms("operators", s.operatorProcessingMs), ms("refine", s.refineMs), ms("translate", s.translateMs), ms("ask", s.askMs), ms("clipboard", s.clipboardMs), ms("input", s.focusedInputMs)].compactMap { $0 }
    return "sections=\(s.sectionsProcessed) ms=\(d.joined(separator: ",")) focused=\(focused(s.focusedInput))"
}
func describe(_ s: ProtocolSettingsSnapshot) -> String {
    "\(OperatorKey.allCases.filter { s.operators.value(for: $0) }.map(\.rawValue).joined(separator: ",")) \(s.translationPolicy.rawValue)"
}
func describe(_ f: LLMOperatorFailure) -> String {
    "steps=\(f.steps.rawValue) llm=\(f.llm.map { "\($0.slot.rawValue)/\($0.provider.rawValue)/\($0.model)" } ?? "nil") cause=\(f.cause.tag) detail=\(f.detail)"
}
final class Logger: ReleaseLatencyLogWriting, @unchecked Sendable {
    let log: Log; let fails: String?
    init(_ l: Log, _ f: String?) { log = l; fails = f }
    func append(_ r: ReleaseLatencyLogRecord) throws {
        let d = r.durationsMs
        let names = [ms("commit", d.providerCommitRequestMs), ms("final_wait", d.providerFinalWaitMs), ms("scheduling", d.runtimeSchedulingMs), ms("submission", d.protocolSubmissionMs), ms("operators", d.protocolOperatorProcessingMs), ms("refine", d.refineMs), ms("translate", d.translateMs), ms("ask", d.askMs), ms("clipboard", d.clipboardMs), ms("input", d.focusedInputMs)].compactMap { $0 }
        let idOK = r.turnId.count == 36 && r.turnId == r.turnId.uppercased()
        let stamp = r.releaseTimestamp == "MARK" ? "MARK" : "len\(r.releaseTimestamp.count)"
        log.add("latency v\(r.schemaVersion) id=\(idOK) at=\(stamp) trigger=\(r.trigger) stt=\(r.sttProvider) quick=\(r.quickClose) source=\(r.textSource) outcome=\(r.outcome) total=\(r.totalMs >= 0) ms=\(names.joined(separator: ",")) sections=\(r.sectionsProcessed) focused=\(focused(r.focusedInput)) error=\(r.errorCode ?? "nil")|\(r.errorMessage ?? "nil")")
        if let fails { throw makeError(fails) }
    }
}
final class Audio: RuntimeAudioSource, @unchecked Sendable {
    let log: Log, spec: J; var h: AudioSourceEventHandlers?
    init(_ l: Log, _ s: J) { log = l; spec = s }
    func start(handlers: AudioSourceEventHandlers) async throws {
        log.add("audio.start"); h = handlers
        if let d = spec.i("start_delay") { try? await Task.sleep(nanoseconds: UInt64(d) * 1_000_000) }
        if let e = spec.s("start_error") { throw makeError(e) }
        log.add("audio.started")
    }
    func stop() async throws { log.add("audio.stop"); if let e = spec.s("stop_error") { throw makeError(e) } }
}
final class STT: RuntimeTranscriber, @unchecked Sendable {
    let log: Log, spec: J; var h: TranscriberEventHandlers?
    init(_ l: Log, _ s: J) { log = l; spec = s }
    func setHandlers(_ handlers: TranscriberEventHandlers) { log.add("stt.handlers"); h = handlers }
    func start() async throws {
        log.add("stt.start")
        if let d = spec.i("start_delay") { try? await Task.sleep(nanoseconds: UInt64(d) * 1_000_000) }
        if let e = spec.s("start_error") { throw makeError(e) }
        log.add("stt.started")
    }
    func pushAudio(_ pcm: Data) async throws {
        log.add("stt.push \(pcm.map { String(format: "%02x", $0) }.joined())")
        if let e = spec.s("push_error") { throw makeError(e) }
    }
    func commit() async throws {
        log.add("stt.commit")
        if let e = spec.s("commit_error") { throw makeError(e) }
        let h = self.h
        if let t = spec.s("partial_after_commit") {
            let d = spec.i("partial_delay") ?? 0
            Task { try? await Task.sleep(nanoseconds: UInt64(d) * 1_000_000); h?.partial(t) }
        }
        if let t = spec.s("final_after_commit") {
            let d = spec.i("final_delay") ?? 0
            Task { try? await Task.sleep(nanoseconds: UInt64(d) * 1_000_000); await h?.final(t) }
        }
        if let t = spec.s("error_after_commit") {
            let d = spec.i("final_delay") ?? 0
            Task { try? await Task.sleep(nanoseconds: UInt64(d) * 1_000_000); await h?.error(makeError(t)) }
        }
    }
    func stop() async throws { log.add("stt.stop"); if let e = spec.s("stop_error") { throw makeError(e) } }
}
final class Gate: RuntimeAudioGate, @unchecked Sendable {
    let log: Log; var openState = true
    init(_ l: Log) { log = l }
    func isOpen() -> Bool { openState }
    func observeAudioSamples(_ pcm: Data) { log.add("gate.observe \(pcm.count)") }
}
final class Clock: @unchecked Sendable { var now = Date(timeIntervalSince1970: 1_700_000_000) }

func describe(_ e: TranscriptionSessionEvent) -> String {
    switch e {
    case .stateChanged(let s, let r): return "state \(s.rawValue) \(r ?? "nil")"
    case .ready(let m): return "ready \(m)"
    case .diagnostic(let m, let w): return "diagnostic \(w ? "w" : "i") \(m)"
    case .audioActivity(let a): return "audio \(Int((a.peak * 1_000_000).rounded())) \(a.byteCount) \(a.mutedByGate)"
    case .llmFailure(let f): return "llm \(describe(f))"
    }
}

func run(_ c: J) async -> [String] {
    let log = Log()
    let m = c.o("markers")!
    let markers = MarkerConfig(commandPhrase: m.s("command")!, sectionEndPhrase: m.s("end")!, sectionEndAliases: m.l("aliases").map { $0 as! String }, sectionCancelPhrase: m.s("cancel")!, literalNextPhrase: m.s("literal")!, voiceCommandsEnabled: !m.b("disabled"))
    var context: UntypeTurnContext?
    if let x = c.o("context") {
        let role = SelectionRole(rawValue: x.s("role") ?? "material")!
        let ctx = UntypeTurnContext(selectedText: x.s("selection"), selectionRole: role,
            screenshot: x.s("screenshot").map { WindowScreenshot(image: LLMImageAttachment(data: Data([1, 2, 3]), mediaType: "image/png", pixelWidth: 3, pixelHeight: 1), appName: $0) },
            windowText: x.s("window").map { WindowText(text: $0, appName: "Mail") })
        if let s = x.o("sentence") { ctx.setSentence(SentenceSpan(location: s.i("location")!, before: s.s("before")!, after: s.s("after")!)) }
        if x.b("reader") { let edited = x.s("edited"); ctx.setFieldTextReader { log.add("field.read"); return edited } }
        context = ctx
    }
    var conversation: AskConversation?
    if c["conversation"] is [Any] { conversation = AskConversation(); for q in c.l("conversation") { let p = q as! [String]; conversation!.append(AskExchange(request: p[0], answer: p[1])) } }
    var alternative: ProtocolLLMClients?
    if let a = c.o("alternative") {
        alternative = ProtocolLLMClients(refiner: mock(log, "alt.refiner", a.o("refiner")), translator: mock(log, "alt.translator", a.o("translator")), compositeRefineTranslator: composite(log, "alt.composite", a.o("composite")), asker: mock(log, "alt.asker", a.o("asker")), identity: a.b("identity") ? LLMIdentity(slot: .alternative, provider: .anthropic, model: "claude-x") : nil)
    }
    let def = c.b("default_templates")
    let inputSpec = c.o("input") ?? [:], clip = c.s("clipboard_error")
    let render = c.o("renderer")!
    let clipWriter: (String) async throws -> Void = { t in log.add("clipboard \(t)"); if let clip { throw makeError(clip) } }
    let inWriter: (String) async throws -> Void = { t in log.add("input \(t)"); if let e = inputSpec.s("error") { throw makeError(e) } }
    var focusedWriter: ((String) async throws -> FocusedInputDeliveryResult)?
    if inputSpec["ok"] != nil {
        focusedWriter = { (t: String) async throws -> FocusedInputDeliveryResult in
            log.add("focused \(t)")
            if let e = inputSpec.s("error") { throw makeError(e) }
            return FocusedInputDeliveryResult(ok: inputSpec.b("ok"), method: inputSpec.s("method"), code: inputSpec.s("code"), message: inputSpec.s("message"), targetRole: inputSpec.s("role"), accessibilityTrusted: inputSpec["trusted"] as? Bool, targetKind: inputSpec.s("target_kind"))
        }
    }
    var failureSink: ((LLMOperatorFailure) -> Void)?
    if !c.b("no_llm_sink") { failureSink = { f in log.add("llmfailure \(describe(f))") } }
    let diagnostics = ProtocolControllerDiagnostics(write: { l, w in log.add("diag \(w ? "w" : "i") \(l)") }, llmFailure: failureSink)
    var progressSink: (@Sendable (String) -> Void)?
    if c.b("progress") { progressSink = { t in log.add("progress \(t)") } }
    func tpl(_ d: String, _ short: String) -> String { def ? d : short }
    let ctl = VoiceAgentProtocolController(
        mode: InteractionMode(rawValue: c.s("mode")!)!,
        renderer: TranscriptRenderer(output: Out(log, "render"), mode: OutputMode(rawValue: render.s("mode")!)!, isTTY: render.b("tty")),
        writer: c.b("no_writer") ? nil : JsonlProtocolWriter(output: Out(log, "jsonl")),
        markers: markers, initialOperators: operators(c.l("operators")), translationPolicy: TranslationPolicy(rawValue: c.s("policy")!)!,
        translationUserPromptTemplate: tpl(UntypePromptDefaults.translationUserPromptTemplate, "T[{target_language}|{text}]"),
        verbose: c.b("verbose"),
        refiner: mock(log, "refiner", c.o("refiner")), translator: mock(log, "translator", c.o("translator")),
        compositeRefineTranslator: composite(log, "composite", c.o("composite")), asker: mock(log, "asker", c.o("asker")),
        alternativeLLM: alternative, primaryLLM: c.b("primary") ? LLMIdentity(slot: .primary, provider: .azureOpenAI, model: "gpt-4.1") : nil,
        askUserPromptTemplate: tpl(UntypePromptDefaults.askUserPromptTemplate, "A[{text}]"),
        askTranslatedUserPromptTemplate: tpl(UntypePromptDefaults.askTranslatedUserPromptTemplate, "AT[{target_language}|{text}]"),
        turnContext: context, askConversation: conversation,
        selectionContextTemplate: tpl(UntypePromptDefaults.selectionContextTemplate, "REF[{selection}]"),
        askSelectionTemplate: tpl(UntypePromptDefaults.askSelectionTemplate, "SEL[{selection}]"),
        askConversationTemplate: tpl(UntypePromptDefaults.askConversationTemplate, "HIST[{history}]"),
        screenshotContextTemplate: tpl(UntypePromptDefaults.screenshotContextTemplate, "SHOT[{app}]"),
        askScreenshotTemplate: tpl(UntypePromptDefaults.askScreenshotTemplate, "ASHOT[{app}]"),
        windowTextContextTemplate: tpl(UntypePromptDefaults.windowTextContextTemplate, "WIN[{app}|{text}]"),
        askWindowTextTemplate: tpl(UntypePromptDefaults.askWindowTextTemplate, "AWIN[{app}|{text}]"),
        clipboardWriter: clipWriter, inputWriter: inWriter, focusedInputWriter: focusedWriter, diagnostics: diagnostics,
        visibleOperatorDiagnostics: c.b("visible"),
        streamingProgress: progressSink
    )
    func attempt(_ name: String, _ body: () async throws -> String) async {
        do { let r = try await body(); log.add("< \(name) \(r)") } catch { log.add("! \(name) \(error.localizedDescription)") }
    }
    let rt = c.o("runtime")
    let audio = Audio(log, rt?.o("audio") ?? [:]), stt = STT(log, rt?.o("stt") ?? [:]), gate = Gate(log), clock = Clock()
    var runtime: TranscriptionSessionRuntime?
    if let rt {
        var corrector: (@Sendable (String) -> String)?
        if let p = rt["corrector"] as? [String] { corrector = { $0.replacingOccurrences(of: p[0], with: p[1]) } }
        runtime = TranscriptionSessionRuntime(audioSource: audio, transcriber: stt, protocolController: ctl, options: TranscriptionSessionRuntimeOptions(
            verbose: rt.b("verbose"), sttProviderLabel: rt.s("label") ?? "STT provider",
            diagnostics: ProtocolControllerDiagnostics(write: { l, w in log.add("rdiag \(w ? "w" : "i") \(l)") }),
            audioGate: rt.b("gate") ? gate : nil, finalTranscriptWaitNanoseconds: UInt64(rt.i("wait_ms") ?? 1500) * 1_000_000,
            quickClose: rt.b("quick"), submissionDiagnosticsEnabled: rt.b("submission"),
            releaseLatencyLogger: rt.b("logger") ? Logger(log, rt.s("logger_error")) : nil,
            audioActivityInterval: rt["interval"] as? Double ?? 0.25, audioActivityNow: { clock.now },
            emit: { log.add("event \(describe($0))") },
            saveProtocolSettings: { s in log.add("save \(describe(s))"); if let e = rt.s("save_error") { throw makeError(e) } },
            textCorrector: corrector))
    }
    var tasks: [String: Task<Void, Never>] = [:]
    func step(_ st: [Any]) async {
        let op = st[0] as! String
        func a(_ i: Int) -> String { st[i] as! String }
        switch op {
        case "wait": try? await Task.sleep(nanoseconds: UInt64(st[1] as! Int) * 1_000_000)
        case "actionable": log.add("< actionable \(ctl.partialContainsActionableCommand(a(1)))")
        case "pending": log.add("< pending \(ctl.hasPendingContent)")
        case "snapshot": log.add("< snapshot \(describe(ctl.settingsSnapshot()))")
        case "conversation": log.add("< conversation \(conversation?.rendered() ?? "nil")")
        case "delivery": log.add("< delivery \(context?.takeSentenceDelivery() ?? "nil")")
        default:
            if let runtime {
                switch op {
                case "start": await attempt(op) { try await runtime.start(); return "" }
                case "partial": stt.h?.partial(a(1))
                case "final": await stt.h?.final(a(1))
                case "stt_error": await stt.h?.error(makeError(a(1)))
                case "mic_error": await audio.h?.error(makeError(a(1)))
                case "mic_end": await audio.h?.end()
                case "audio":
                    let hex = Array(a(1)); await audio.h?.audio(Data(stride(from: 0, to: hex.count, by: 2).map { UInt8(String(hex[$0...($0 + 1)]), radix: 16)! }))
                case "submit": await attempt(op) { try await runtime.submitPending(); return "" }
                case "toggle": await attempt(op) { try await runtime.toggleOperator(OperatorKey(rawValue: a(1))!); return "" }
                case "stop":
                    if st.count > 3, st[3] as! Bool { await runtime.stop(reason: a(1), submitPending: st[2] as! Bool, releaseMarker: ReleaseLatencyReleaseMarker(releaseTimestamp: "MARK", detectedNanoseconds: DispatchTime.now().uptimeNanoseconds)) }
                    else { await runtime.stop(reason: a(1), submitPending: st[2] as! Bool) }
                    log.add("< stop")
                case "gate_open": gate.openState = true
                case "gate_close": gate.openState = false
                case "advance": clock.now = clock.now.addingTimeInterval(Double(st[1] as! Int) / 1000)
                case "failure": log.add("< failure \(runtime.recordedFailure()?.localizedDescription ?? "nil")")
                default: fatalError(op)
                }
            } else {
                switch op {
                case "start": await attempt(op) { try ctl.startSession(); return "" }
                case "partial": ctl.partial(a(1))
                case "final": await attempt(op) { try await ctl.final(a(1)); return "" }
                case "submit": await attempt(op) { describe(try await ctl.submitPending()) }
                case "submit_without": await attempt(op) { try await ctl.submitWithoutDictation().map { describe($0) } ?? "nil" }
                case "end": await attempt(op) { try await ctl.endSession(reason: a(1), options: EndProtocolSessionOptions(submitPending: st[2] as! Bool)); return "" }
                case "toggle": await attempt(op) { try await ctl.toggleOperator(OperatorKey(rawValue: a(1))!); return "" }
                case "dispose": ctl.dispose()
                default: fatalError(op)
                }
            }
        }
    }
    for raw in c.l("steps") {
        let st = raw as! [Any]
        // ["spawn", name, step…] runs a step beside the others; ["join", name].
        if st[0] as! String == "spawn" { tasks[st[1] as! String] = Task { await step(Array(st[2...])) } }
        else if st[0] as! String == "join" { await tasks[st[1] as! String]!.value }
        else if st[0] as! String == "cancel" { tasks[st[1] as! String]!.cancel() }
        else { await step(st) }
    }
    return log.lines
}

let args = CommandLine.arguments
let inputs = try JSONSerialization.jsonObject(with: Data(contentsOf: URL(fileURLWithPath: args[1]))) as! J
var outputs: [[String]] = []
for (n, c) in inputs.l("cases").enumerated() { if args.count > 3 { FileHandle.standardError.write("\(n)\n".data(using: .utf8)!) }; outputs.append(await run(c as! J)) }
let languages = inputs.l("languages").map { detectProtocolLanguage($0 as! String).rawValue }
let targets = ["el", "en"].flatMap { s in ["to-en", "to-el", "opposite"].map { p in targetLanguageFor(source: ProtocolLanguage(rawValue: s)!, policy: TranslationPolicy(rawValue: p)!).rawValue } }
var result = inputs
result["outputs"] = outputs; result["languages_out"] = languages; result["targets_out"] = targets
try JSONSerialization.data(withJSONObject: result, options: [.sortedKeys, .withoutEscapingSlashes]).write(to: URL(fileURLWithPath: args[2]))
