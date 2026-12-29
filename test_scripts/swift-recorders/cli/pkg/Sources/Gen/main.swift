import Foundation
@testable import UntypeCore
@testable import UntypeMac

typealias JSON = [String: Any]

final class Channels: @unchecked Sendable {
    private let lock = NSLock()
    private var lines: [String: [Any]] = [:]
    func add(_ channel: String, _ value: Any) { lock.withLock { lines[channel, default: []].append(value) } }
    func count(_ channel: String) -> Int { lock.withLock { lines[channel]?.count ?? 0 } }
    func contains(_ channel: String, _ text: String) -> Bool {
        lock.withLock { (lines[channel] ?? []).contains { ($0 as? String)?.contains(text) ?? false } }
    }
    var all: JSON { lock.withLock { lines } }
}

final class ChannelOutput: TextOutput, @unchecked Sendable {
    let channels: Channels, name: String
    init(_ channels: Channels, _ name: String) { self.channels = channels; self.name = name }
    func write(_ text: String) { channels.add(name, text) }
}

struct PlainError: LocalizedError { let errorDescription: String? }

func describe(_ error: Error) -> String {
    if let error = error as? UntypeError { return "UntypeError \(error.exitCode.rawValue) \(error.diagnosticLine)" }
    return "other \(error.localizedDescription)"
}

func madeError(_ text: String) -> Error {
    text.hasPrefix("untype:") ? UntypeError.invalidConfiguration(String(text.dropFirst(7))) : PlainError(errorDescription: text)
}

func operators(_ names: [String]) -> OperatorState {
    func on(_ name: String) -> Bool { names.contains(name) }
    return OperatorState(refine: on("refine"), translate: on("translate"), clipboard: on("clipboard"), input: on("input"), ask: on("ask"), followup: on("followup"), selection: on("selection"), alternative: on("alternative"), screenshot: on("screenshot"), windowText: on("windowText"))
}

func describe(_ failure: LLMOperatorFailure) -> String {
    let llm = failure.llm.map { "\($0.slot) \($0.provider.rawValue) \($0.model)" } ?? "none"
    return "failure steps=\(failure.steps.rawValue) llm=\(llm.lowercased()) cause=\(failure.cause.tag) detail=\(failure.detail)"
}

func describe(_ event: UITranscriptEvent) -> String {
    switch event {
    case .partial(let text): return "partial:\(text)"
    case .final(let text): return "final:\(text)"
    case .turnBoundary: return "boundary"
    case .processed(let text): return "processed:\(text)"
    }
}

func describe(_ result: FocusedInputDeliveryResult) -> String {
    FocusedInputHelperMain.encodeResult(result)
}

func tone(_ amplitude: Double, _ ms: Int) -> Data {
    var data = Data()
    for index in 0..<(16 * ms) {
        let value = Int16((index % 2 == 0 ? 1.0 : -1.0) * amplitude * 32767)
        withUnsafeBytes(of: value.littleEndian) { data.append(contentsOf: $0) }
    }
    return data
}

final class ScriptedAudio: RuntimeAudioSource, @unchecked Sendable {
    let channels: Channels
    var handlers: AudioSourceEventHandlers?
    init(_ channels: Channels) { self.channels = channels }
    func start(handlers: AudioSourceEventHandlers) async throws { channels.add("calls", "audio.start"); self.handlers = handlers }
    func stop() async throws { channels.add("calls", "audio.stop") }
}

final class Gate: RuntimeAudioGate, @unchecked Sendable {
    let open: Bool
    init(_ open: Bool) { self.open = open }
    func isOpen() -> Bool { open }
}

final class FakeSession: UntypeRuntimeSession, @unchecked Sendable {
    let output: TextOutput, startError: String?, failure: String?
    init(_ output: TextOutput, startError: String?, failure: String?) { self.output = output; self.startError = startError; self.failure = failure }
    func start() async throws { output.write("start\n"); if let startError { throw madeError(startError) } }
    func submitPending() async throws { output.write("submit\n") }
    func stop(reason: String, submitPending: Bool) async { output.write("stop \(reason) \(submitPending)\n") }
    func recordedFailure() -> Error? { failure.map(madeError) }
    func toggleOperator(_ key: OperatorKey) async throws {}
}

func plan(_ text: String?) -> (String, String) {
    let parts = (text ?? "").split(separator: ":", maxSplits: 1, omittingEmptySubsequences: false).map(String.init)
    return (parts.first ?? "", parts.count > 1 ? parts[1] : "")
}

func sentencePlan(_ text: String?) -> SentenceDeliveryPlan {
    let (name, rest) = plan(text)
    switch name {
    case "dictationOnly": return .dictationOnly(rest)
    case "typed": return .typed
    case "untouched": return .untouched(rest)
    default: return .notUsed
    }
}

func reconciliation(_ text: String?) -> LiveInputReconciliation {
    let (name, rest) = plan(text)
    // Never .notLive: that would type into the focused application.
    return name == "untouched" ? .untouched(rest) : .completed
}

func dictionary(_ entries: [JSON]) -> UserDictionary {
    UserDictionary(entries: entries.map { DictionaryEntry(term: $0["term"] as! String, heardAs: $0["heard"] as? [String] ?? []) })
}

func run(_ input: JSON) async -> JSON {
    let argv = input["argv"] as? [String] ?? []
    let channels = Channels()
    switch input["kind"] as! String {
    case "command":
        let stdout = MemoryOutput()
        let fake = input["session"] as? JSON
        let ui = input["ui"] as? JSON
        let command = UntypeCommand(
            stdout: stdout,
            stderr: StandardStreamWriter(file: stderr),
            stdoutIsTTY: input["tty"] as? Bool ?? false,
            runtimeFactory: { config, stdout, stderr, tty in
                stdout.write("factory \(config.sttProvider.rawValue) \(config.model) tty=\(tty)\n")
                if let error = fake?["make"] as? String { throw madeError(error) }
                return FakeSession(stdout, startError: fake?["start"] as? String, failure: fake?["failure"] as? String)
            },
            waitForShutdown: { "signal-test" },
            uiLauncher: {
                if let error = ui?["error"] as? String { throw madeError(error) }
                return Int32(ui?["code"] as? Int ?? 0)
            }
        )
        let code = await command.run(argv)
        return ["code": Int(code), "stdout": stdout.text]

    case "make":
        let (out, err) = (MemoryOutput(), MemoryOutput())
        func result(_ more: JSON) -> JSON { more.merging(["stdout": out.text, "stderr": err.text]) { $1 } }
        let config: ResolvedConfig
        do { config = try ConfigResolver().resolve(argv: argv) } catch { return result(["config": describe(error)]) }
        do {
            let audio = AVFoundationAudioSourceOptions(config: config)
            channels.add("audio", "\(audio.sampleRate) \(audio.bufferFrameCount)")
            let session = try UntypeRuntimeFactory.make(config: config, stdout: out, stderr: err, stdoutIsTTY: input["tty"] as? Bool ?? false)
            for name in input["toggles"] as? [String] ?? [] {
                do { try await session.toggleOperator(OperatorKey(rawValue: name)!) } catch { channels.add("errors", describe(error)) }
            }
            do { try await session.submitPending() } catch { channels.add("errors", describe(error)) }
            await session.stop(reason: "fixture", submitPending: input["submitPending"] as? Bool ?? false)
            if let failure = session.recordedFailure() { channels.add("errors", describe(failure)) }
        } catch { channels.add("errors", describe(error)) }
        return result(["channels": channels.all])

    case "ui":
        let config: ResolvedConfig
        do { config = try ConfigResolver(requireProtocolOutputForHybrid: false).resolve(argv: argv) } catch { return ["config": describe(error)] }
        let audio = ScriptedAudio(channels)
        var turn: UntypeTurnContext?
        if let selection = input["selection"] as? String {
            turn = UntypeTurnContext(selectedText: selection, selectionRole: input["selectionIsContext"] as? Bool == true ? .context : .material)
        }
        let asked = AskConversation()
        for exchange in input["exchanges"] as? [[String]] ?? [] { asked.append(AskExchange(request: exchange[0], answer: exchange[1])) }
        var filter: SonioxVoiceFilterMode?
        if let voice = input["voiceFilter"] as? String {
            filter = voice == "learn" ? .learn : .filter(sample: VoiceSample(pcm: tone(0.2, 2_000), sampleRate: 16_000))
        }
        let seen = NSLock()
        nonisolated(unsafe) var levels: Set<String> = []
        do {
            let session = try UntypeRuntimeFactory.makeForUI(
                config: config,
                audioGate: (input["gate"] as? Bool).map(Gate.init),
                audioSource: audio,
                transcript: { channels.add("transcript", describe($0)) },
                protocolOutput: ChannelOutput(channels, "protocol"),
                diagnosticsOutput: ChannelOutput(channels, "diagnostics"),
                eventSink: { event in
                    switch event {
                    case .ready(let message): channels.add("events", "ready:\(message)")
                    case .stateChanged(let state, let reason): channels.add("events", "state:\(state.rawValue):\(reason ?? "nil")")
                    case .diagnostic(let message, let warning): channels.add("events", "diagnostic:\(warning):\(message)")
                    case .audioActivity(let activity):
                        let line = "\(String(format: "%.4f", activity.peak)) \(activity.byteCount) \(activity.mutedByGate)"
                        if seen.withLock({ levels.insert(line).inserted }) { channels.add("activity", line) }
                    case .llmFailure(let failure): channels.add("events", describe(failure))
                    }
                },
                focusedInputPreparation: { channels.add("delivery", "prepare") },
                focusedInputCompletion: { channels.add("delivery", "complete:\($0)") },
                focusedInputReconciliation: { channels.add("delivery", "reconcile:\($0)"); return reconciliation(input["reconcile"] as? String) },
                focusedInputSentenceDelivery: { channels.add("delivery", "sentence:\($0)"); return sentencePlan(input["sentence"] as? String) },
                streamingProgress: { channels.add("progress", $0) },
                turnContext: turn,
                askConversation: asked,
                voiceFilter: filter,
                voiceFilterEvents: { event in
                    switch event {
                    case .summary(let text): channels.add("voice", "summary:\(text)")
                    case .learned(let sample, let words): channels.add("voice", "learned:\(sample.pcm.count):\(words)")
                    case .notLearned(let words): channels.add("voice", "notLearned:\(words)")
                    }
                },
                dictionary: dictionary(input["dictionary"] as? [JSON] ?? [])
            )
            for step in input["steps"] as? [JSON] ?? [] {
                do {
                    if step["start"] != nil { try await session.start() }
                    if let ms = step["audio"] as? Int { await audio.handlers?.audio(tone(step["level"] as? Double ?? 0.3, ms)) }
                    if let channel = step["wait"] as? String {
                        for _ in 0..<1_000 {
                            if let text = step["contains"] as? String {
                                if channels.contains(channel, text) { break }
                            } else if channels.count(channel) >= (step["count"] as? Int ?? 1) { break }
                            try await Task.sleep(nanoseconds: 5_000_000)
                        }
                    }
                    if let ms = step["pause"] as? Int { try await Task.sleep(nanoseconds: UInt64(ms) * 1_000_000) }
                    if let key = step["toggle"] as? String { try await session.toggleOperator(OperatorKey(rawValue: key)!) }
                    if step["submit"] != nil { try await session.submitPending() }
                    if let reason = step["stop"] as? String { await session.stop(reason: reason, submitPending: step["submitPending"] as? Bool ?? false) }
                } catch { channels.add("errors", describe(error)) }
            }
            if let failure = session.recordedFailure() { channels.add("errors", "recorded \(describe(failure))") }
        } catch { channels.add("errors", "make \(describe(error))") }
        var result: JSON = ["channels": channels.all]
        result["exchanges"] = asked.exchanges.map { [$0.request, $0.answer] }
        return result

    case "hotkey":
        let config: ResolvedConfig
        do { config = try ConfigResolver(requireProtocolOutputForHybrid: false).resolve(argv: argv) } catch { return ["config": describe(error)] }
        let asked = AskConversation()
        var screenshot: WindowScreenshot?
        if input["screenshot"] != nil {
            screenshot = WindowScreenshot(image: LLMImageAttachment(data: Data([1, 2, 3, 4]), mediaType: "image/png", pixelWidth: 10, pixelHeight: 20), appName: "Mail")
        }
        let replacement = input["replacer"] as? String ?? "ok"
        do {
            let summary = try await UntypeRuntimeFactory.runSelectionHotkey(
                config: config,
                operators: operators(input["operators"] as? [String] ?? []),
                translationPolicy: (input["policy"] as? String).flatMap(TranslationPolicy.init(rawValue:)),
                secondAlternative: input["second"] as? Bool ?? false,
                selectedText: input["selected"] as? String ?? "",
                screenshot: screenshot,
                askConversation: asked,
                protocolOutput: ChannelOutput(channels, "protocol"),
                diagnostics: { channels.add("diagnostics", "\($1):\($0)") },
                llmFailure: { channels.add("failures", describe($0)) },
                selectionReplacer: { text in
                    channels.add("delivery", "replace:\(text)")
                    return replacement == "ok" ? .success(method: "selection") : .failure(code: replacement, message: "no")
                },
                focusedInputPreparation: { channels.add("delivery", "prepare") },
                streamingProgress: { channels.add("progress", $0) }
            )
            if let summary {
                channels.add("summary", "sections=\(summary.sectionsProcessed) refine=\(summary.refineMs != nil) translate=\(summary.translateMs != nil) ask=\(summary.askMs != nil) clipboard=\(summary.clipboardMs != nil) input=\(summary.focusedInputMs != nil) ok=\(summary.focusedInput?.ok.map(String.init) ?? "nil")")
            } else { channels.add("summary", "nil") }
        } catch { channels.add("errors", describe(error)) }
        return ["channels": channels.all, "exchanges": asked.exchanges.map { [$0.request, $0.answer] }]

    case "renderer":
        var results: [[String]] = []
        for sequence in input["sequences"] as! [[[String]]] {
            nonisolated(unsafe) var lines: [String] = []
            let renderer = UITranscriptRenderer(emit: { lines.append(describe($0)) })
            for call in sequence {
                switch call[0] {
                case "partial": renderer.partial(call[1])
                case "final": renderer.final(call[1])
                case "refined": renderer.refined(call[1])
                case "boundary": renderer.turnBoundary()
                default: renderer.dispose()
                }
            }
            results.append(lines)
        }
        return ["results": results]

    default: fatalError()
    }
}

let environment = ProcessInfo.processInfo.environment
let input = try JSONSerialization.jsonObject(with: Data(contentsOf: URL(fileURLWithPath: environment["DRIVER_IN"]!))) as! JSON
let output = await run(input)
try JSONSerialization.data(withJSONObject: output, options: [.sortedKeys]).write(to: URL(fileURLWithPath: environment["DRIVER_OUT"]!))
exit(0)
