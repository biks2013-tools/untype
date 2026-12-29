import Foundation
import CryptoKit

func sha(_ text: String) -> String { SHA256.hash(data: Data(text.utf8)).map { String(format: "%02x", $0) }.joined() }

enum GoogleTranscriber { static let sampleRate = 16_000 }

struct Case: Decodable {
    let name: String
    let argv: [String]
    let shell: [String: String]
    let files: [String: String]
    let now: Double?
    let requireProtocolOutputForHybrid: Bool
    let validateLLMProviderConfig: Bool
}

func provider(_ p: ProviderConfig) -> [String: Any] {
    switch p {
    case let .azureOpenAI(apiKey, endpoint, deployment, apiVersion):
        return ["kind": "azureOpenAI", "apiKey": apiKey, "endpoint": endpoint, "deployment": deployment, "apiVersion": apiVersion]
    case let .google(apiKey): return ["kind": "google", "apiKey": apiKey]
    case let .anthropic(apiKey, baseURL): return ["kind": "anthropic", "apiKey": apiKey, "baseURL": baseURL]
    case let .openAICompatible(apiKey, baseURL): return ["kind": "openAICompatible", "apiKey": apiKey, "baseURL": baseURL]
    case let .unimplemented(provider): return ["kind": "unimplemented", "provider": provider.rawValue]
    }
}

func llm(_ l: LLMConfig?) -> Any {
    guard let l else { return NSNull() }
    return [
        "enabled": l.enabled, "provider": l.provider.rawValue, "model": l.model, "systemPrompt": sha(l.systemPrompt),
        "requestTimeoutMs": l.requestTimeoutMs, "providerConfig": provider(l.providerConfig), "verbose": l.verbose,
        "maxOutputTokens": l.maxOutputTokens ?? NSNull(), "reasoningEffort": l.reasoningEffort ?? NSNull(),
        "streamingEnabled": l.streamingEnabled, "askMaxOutputTokens": l.askMaxOutputTokens,
        "askRequestTimeoutMs": l.askRequestTimeoutMs,
    ] as [String: Any]
}

func digest(_ c: ResolvedConfig) -> [String: Any] {
    let p = c.protocolConfig
    let o = p.initialOperators
    let s = p.settingSources
    let pr = c.prompts
    return [
        "sttProvider": c.sttProvider.rawValue, "apiKey": c.apiKey, "apiKeyEnvName": c.apiKeyEnvName,
        "apiKeySource": c.apiKeySource.rawValue, "apiKeyExpiresAt": c.apiKeyExpiresAt ?? NSNull(),
        "model": c.model, "endpoint": c.endpoint, "languages": c.languages, "sampleRate": c.sampleRate,
        "enableEndpointDetection": c.enableEndpointDetection, "quickClose": c.quickClose,
        "outputMode": c.outputMode.rawValue, "guardPhrase": c.guardPhrase,
        "interactionMode": p.interactionMode.rawValue,
        "markers": [p.markers.commandPhrase, p.markers.sectionEndPhrase, p.markers.sectionEndAliases.joined(separator: "|"),
                    p.markers.sectionCancelPhrase, p.markers.literalNextPhrase, String(p.markers.voiceCommandsEnabled)],
        "operators": [o.refine, o.translate, o.clipboard, o.input, o.ask, o.followup, o.selection, o.alternative, o.screenshot, o.windowText],
        "translationPolicy": p.translationPolicy.rawValue, "protocolOutput": p.protocolOutput ?? NSNull(),
        "sources": [s.refine, s.translate, s.clipboard, s.input, s.ask, s.followup, s.selection, s.alternative, s.screenshot, s.windowText, s.translationPolicy].map(\.rawValue),
        "llm": llm(c.llm), "alternativeLLM": llm(c.alternativeLLM), "alternativeLLM2": llm(c.alternativeLLM2),
        "prompts": sha([pr.refinementSystemPrompt, pr.translationSystemPrompt, pr.translationUserPromptTemplate, pr.compositeSystemPrompt,
                    pr.compositeRefinementPromptTemplate, pr.compositeTranslationPromptTemplate, pr.askSystemPrompt, pr.askUserPromptTemplate,
                    pr.askTranslatedUserPromptTemplate, pr.selectionContextTemplate, pr.askSelectionTemplate, pr.askConversationTemplate,
                    pr.screenshotContextTemplate, pr.askScreenshotTemplate, pr.windowTextContextTemplate, pr.askWindowTextTemplate].joined(separator: "\u{0}")),
        "sonioxTranscriptionContext": pr.sonioxTranscriptionContext ?? NSNull(),
        "elevenLabsPreviousText": pr.elevenLabsPreviousText ?? NSNull(),
        "elevenLabsKeyterms": pr.elevenLabsKeyterms,
        "releaseLatencyLogging": [String(c.releaseLatencyLogging.enabled), c.releaseLatencyLogging.path, String(c.releaseLatencyLogging.resetOnStart)],
        "verbose": c.verbose, "warnings": c.warnings,
    ]
}

func tree(_ home: URL) -> [String] {
    var result: [String] = []
    let fm = FileManager.default
    guard let enumerator = fm.enumerator(atPath: home.path) else { return [] }
    for case let relative as String in enumerator {
        var st = stat()
        guard lstat(home.appendingPathComponent(relative).path, &st) == 0 else { continue }
        let isDir = (st.st_mode & S_IFMT) == S_IFDIR
        result.append("\(relative) \(isDir ? "d" : "f") \(String(st.st_mode & 0o777, radix: 8)) \(isDir ? 0 : st.st_size)")
    }
    return result.sorted { Array($0.utf8).lexicographicallyPrecedes(Array($1.utf8)) }
}

func hexData(_ hex: String) -> Data {
    var data = Data()
    var index = hex.startIndex
    while index < hex.endIndex {
        let next = hex.index(index, offsetBy: 2)
        data.append(UInt8(hex[index..<next], radix: 16)!)
        index = next
    }
    return data
}

let cases = try JSONDecoder().decode([Case].self, from: Data(contentsOf: URL(fileURLWithPath: CommandLine.arguments[1])))
var out: [[String: Any]] = []
let fm = FileManager.default
for item in cases {
    let home = URL(fileURLWithPath: NSTemporaryDirectory()).appendingPathComponent("untype-diff-\(UUID().uuidString)")
    let work = home.appendingPathComponent("work")
    try fm.createDirectory(at: work, withIntermediateDirectories: true)
    for (relative, content) in item.files {
        let url = home.appendingPathComponent(relative)
        try fm.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        let data = content.hasPrefix("hex:") ? hexData(String(content.dropFirst(4))) : Data(content.utf8)
        try data.write(to: url)
    }
    let homePath = home.path
    func scrub(_ text: String) -> String { text.replacingOccurrences(of: homePath, with: "<HOME>") }
    let resolver = ConfigResolver(
        cwd: work, home: home, shell: item.shell,
        now: item.now.map { Date(timeIntervalSince1970: $0) } ?? Date(),
        requireProtocolOutputForHybrid: item.requireProtocolOutputForHybrid,
        validateLLMProviderConfig: item.validateLLMProviderConfig
    )
    var record: [String: Any] = [
        "name": item.name, "argv": item.argv, "shell": item.shell, "files": item.files, "now": item.now ?? NSNull(),
        "requireProtocolOutputForHybrid": item.requireProtocolOutputForHybrid,
        "validateLLMProviderConfig": item.validateLLMProviderConfig,
    ]
    do {
        let config = try resolver.resolve(argv: item.argv)
        let data = try JSONSerialization.data(withJSONObject: digest(config), options: [.sortedKeys, .withoutEscapingSlashes])
        record["config"] = try JSONSerialization.jsonObject(with: Data(scrub(String(decoding: data, as: UTF8.self)).utf8))
    } catch let error as UntypeError {
        record["error"] = ["code": error.code, "message": scrub(error.message), "exitCode": Int(error.exitCode.rawValue)] as [String: Any]
    }
    record["tree"] = tree(home)
    out.append(record)
    try? fm.removeItem(at: home)
}
let data = try JSONSerialization.data(withJSONObject: out, options: [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes])
try data.write(to: URL(fileURLWithPath: CommandLine.arguments[2]))
print(out.count, "cases;", out.filter { $0["error"] != nil }.count, "errors")
