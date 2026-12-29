import Foundation
@testable import UntypeCore

final class Mock: LLMHTTPClient {
    var requests: [URLRequest] = []
    var status = 200
    var body = Data()
    var error: Error?
    var payloads: [String] = []
    func perform(_ request: URLRequest, timeoutMs: Int) async throws -> LLMHTTPResponse {
        requests.append(request)
        if let error { throw error }
        return LLMHTTPResponse(statusCode: status, body: body)
    }
    func stream(_ request: URLRequest, timeoutMs: Int) -> AsyncThrowingStream<String, Error> {
        requests.append(request)
        let p = payloads, e = error
        return AsyncThrowingStream { c in
            for x in p { c.yield(x) }
            if let e { c.finish(throwing: e) } else { c.finish() }
        }
    }
}
func N(_ v: Any?) -> Any { v ?? NSNull() }
func errorJSON(_ e: Error) -> [String: Any] {
    if let e = e as? LLMRefinementError {
        return ["kind": e.kind.rawValue, "message": e.message, "status": N(e.statusCode), "localized": e.localizedDescription]
    }
    return ["other": e.localizedDescription]
}
struct Cfg {
    var kind = "azure"           // azure | compat | google | anthropic
    var provider: LLMProvider = .azureOpenAI
    var key = "the-key"
    var base = "https://example.com"
    var model = "m-1"
    var apiVersion = "2024-10-21"
    var system = "Sys/tem \"prompt\"\nγεια 👩‍👩‍👧"
    var maxTokens: Int? = nil
    var effort: String? = nil
    var streaming = false
    var thinking = true
    var json: [String: Any] {
        ["kind": kind, "provider": provider.rawValue, "key": key, "base": base, "model": model, "api_version": apiVersion,
         "system": system, "max_tokens": N(maxTokens), "effort": N(effort), "streaming": streaming, "thinking": thinking]
    }
    func make(_ http: LLMHTTPClient) throws -> TextRefining & StreamingTextRefining & ImageInputRefining {
        let pc: ProviderConfig
        switch kind {
        case "azure": pc = .azureOpenAI(apiKey: key, endpoint: base, deployment: model, apiVersion: apiVersion)
        case "compat": pc = .openAICompatible(apiKey: key, baseURL: base)
        case "google": pc = .google(apiKey: key)
        default: pc = .anthropic(apiKey: key, baseURL: base)
        }
        let c = LLMConfig(enabled: true, provider: provider, model: model, systemPrompt: system, requestTimeoutMs: 1000, providerConfig: pc,
                          verbose: false, maxOutputTokens: maxTokens, reasoningEffort: effort, streamingEnabled: streaming)
        switch kind {
        case "azure", "compat": return try AzureOpenAIRefiner(config: c, thinking: thinking, httpClient: http)
        case "google": return try GoogleRefiner(config: c, thinking: thinking, httpClient: http)
        default: return try AnthropicMessagesRefiner(config: c, httpClient: http)
        }
    }
}
let okBodies: [String: String] = [
    "azure": #"{"choices":[{"message":{"content":"ok"}}]}"#, "compat": #"{"choices":[{"message":{"content":"ok"}}]}"#,
    "google": #"{"candidates":[{"content":{"parts":[{"text":"ok"}]}}]}"#, "anthropic": #"{"content":[{"type":"text","text":"ok"}]}"#]
let kinds: [(String, LLMProvider)] = [("azure", .azureOpenAI), ("compat", .deepseek), ("google", .google), ("anthropic", .azureAnthropic)]
var out: [String: Any] = [:]

// 1. requests
var requests: [Any] = []
func request(_ c: Cfg, text: String, image: LLMImageAttachment?) async {
    let m = Mock(); m.body = Data(okBodies[c.kind]!.utf8)
    m.payloads = [#"{"choices":[{"delta":{"content":"ok"}}]}"#]
    if c.kind == "google" { m.payloads = [okBodies["google"]!] }
    if c.kind == "anthropic" { m.payloads = [#"{"type":"content_block_delta","delta":{"type":"text_delta","text":"ok"}}"#] }
    var row: [String: Any] = ["config": c.json, "text": text, "image": image != nil]
    do {
        let r = try c.make(m)
        if let image { _ = try await r.refine(text, image: image, onProgress: nil) }
        else { _ = try await r.refine(text, onProgress: nil) }
        let q = m.requests[0]
        row["url"] = q.url!.absoluteString; row["method"] = q.httpMethod!; row["headers"] = q.allHTTPHeaderFields!
        row["body"] = String(decoding: try JSONSerialization.data(withJSONObject: JSONSerialization.jsonObject(with: q.httpBody!), options: [.sortedKeys]), as: UTF8.self)
    } catch { row["error"] = errorJSON(error) }
    requests.append(row)
}
let ascii = String(String.UnicodeScalarView((32..<127).map { Unicode.Scalar($0)! }))
let img = LLMImageAttachment(data: Data((0..<70).map { UInt8($0 * 3) }), mediaType: "image/png", pixelWidth: 2, pixelHeight: 1)
for (k, p) in kinds {
    for streaming in [false, true] { for thinking in [false, true] { for image in [nil, img] {
        for effort in [nil, "none", "minimal", "low", "medium", "high", ""] as [String?] {
            await request(Cfg(kind: k, provider: p, maxTokens: effort == "low" ? 700 : nil, effort: effort, streaming: streaming, thinking: thinking), text: "raw / «κείμενο»\u{2028}\u{1}\t\u{7f}", image: image)
        }
    } } }
    for s in [ascii, "weird name", "a/b", "μοντέλο é e\u{301}", "👩‍👩‍👧%20", "", "tab\tnl\n"] {
        await request(Cfg(kind: k, provider: p, model: s), text: "t", image: nil)
        await request(Cfg(kind: k, provider: p, key: s), text: "t", image: nil)
        await request(Cfg(kind: k, provider: p, model: "x", apiVersion: s, streaming: true), text: "", image: nil)
    }
    for b in ["https://example.com///", "https://EXAMPLE.com:443/", "http://localhost:1234/v1", "https://exa mple.com", "https://παράδειγμα.gr/a", "https://e.com/a b/ü/%zz/%20", "https://e.com/a?b=c", "https://e.com/a#frag", "", "/", "example.com", "https://", "https://[::1", "https://e.com:99999", "https://e.com:abc", "https://e.com/a/../b/./c", "https://user:pa ss@e.com", "https://e.com/{x}|^`\"<>\\", "ht tp://e.com", "1http://e.com", "://e.com", "https://e.com/[a]", " https://e.com", "https://e.com ", "https://e.com/#a#b", "https://e.com?x=[1]", "https://e%2Ecom", "https://a_b.com", "https://exa<mple.com", "https://例え.jp", "https://e.com\u{301}/", "https://e.com/\u{301}", "https://e.com:/", "https://bücher.de:8080/x"] {
        if k != "google" { await request(Cfg(kind: k, provider: p, base: b), text: "t", image: nil) }
    }
}
out["requests"] = requests

// 2. answers
var answers: [Any] = []
func answer(_ k: String, _ p: LLMProvider, status: Int, body: Data) async {
    let m = Mock(); m.status = status; m.body = body
    var row: [String: Any] = ["kind": k, "provider": p.rawValue, "status": status, "body": body.base64EncodedString()]
    do { row["output"] = try await Cfg(kind: k, provider: p).make(m).refine("x") } catch { row["error"] = errorJSON(error) }
    answers.append(row)
}
let common = ["", " ", "nope", "{", "{}", "[]", "null", "5", "\"x\"", "{\"a\":1}x", "{'a':1}", "{\"a\":1,}", "[1,]", "{\"choices\":\"\u{1}\"}", "\u{FEFF}{}", "{\"a\":NaN}", "{\"a\":01}", "{\"a\":\"\\ud83d\"}", "{\"a\":1e999}"]
func openAI(_ choice: String) -> String { "{\"choices\":[\(choice)]}" }
let openAIBodies = [
    openAI(#"{"message":{"content":"  a\n"}}"#), openAI(#"{"message":{"content":"\u00a0\u200b x \u2028\u0085\u3000"}}"#), openAI(#"{"message":{"content":""}}"#), openAI(#"{"message":{"content":" \n"},"finish_reason":"length"}"#),
    openAI(#"{"message":{"content":null},"finish_reason":"length"}"#), openAI(#"{"message":{},"finish_reason":"length"}"#), openAI(#"{"finish_reason":"length"}"#), openAI(#"{"finish_reason":"stop"}"#),
    openAI(#"{"message":{"content":"half"},"finish_reason":"length"}"#), openAI(#"{"message":{"content":"a"}},5"#), openAI(#"{"message":{"content":"a"}},{}"#), openAI(""), openAI(#"{"finish_reason":"length"},null"#),
    openAI(#"{"message":{"content":5}}"#), openAI(#"{"message":{"content":["a"]}}"#), #"{"choices":{}}"#, #"{"choices":[{"message":{"content":"a"}}],"choices":[{"message":{"content":"b"}}]}"#, "\u{FEFF}" + openAI(#"{"message":{"content":"bom"}}"#),
    openAI(#"{"message":{"content":"\ud83d\ude00 é"}}"#)]
func gem(_ parts: String, _ extra: String = "") -> String { "{\"candidates\":[{\"content\":{\"parts\":[\(parts)]}\(extra)}]}" }
let geminiBodies = [gem(#"{"text":" a "},{"text":"b "}"#), gem(#"{"text":"x","thought":true},{"text":"b"}"#), gem(#"{"text":"x","thought":1},{"text":"b"}"#), gem(#"{"text":"x","thought":1.0},{"text":"b"}"#),
    gem(#"{"text":"x","thought":2},{"text":"b"}"#), gem(#"{"text":"x","thought":"true"},{"text":"b"}"#), gem(#"{"text":"x","thought":0}"#), gem(#"{"text":"x","thought":null}"#), gem(#"{"text":5},{"text":"b"}"#), gem("5"), gem(""),
    gem(#"{"text":"half"}"#, #","finishReason":"MAX_TOKENS""#), gem("", #","finishReason":"MAX_TOKENS""#), gem(#"{"text":" "}"#, #","finishReason":"SAFETY""#), gem(#"{"text":"ok"}"#, #","finishReason":"SAFETY""#),
    #"{"candidates":[]}"#, #"{"candidates":[{"finishReason":"MAX_TOKENS"}]}"#, #"{"candidates":[{"content":{}}]}"#, #"{"promptFeedback":{"blockReason":"SAFETY"}}"#]
let claudeBodies = [#"{"content":[{"type":"text","text":" a "},{"type":"text","text":"b "}]}"#, #"{"content":[]}"#, #"{"content":[],"stop_reason":"refusal"}"#, #"{"content":[{"type":"text","text":"a"}],"stop_reason":"max_tokens"}"#,
    #"{"content":[{"type":"text","text":"a"}],"stop_reason":"end_turn"}"#, #"{"content":[{"type":"text","text":"a"}],"stop_reason":5}"#, #"{"content":[{"type":"thinking","text":"z"},{"text":"q"},{"type":"text","text":"a"}]}"#, #"{"content":[5]}"#, #"{"content":"a"}"#, #"{"stop_reason":"refusal"}"#, #"{"content":[{"type":"text","text":" "}]}"#, #"{"content":[{"type":"text"}]}"#]
for (k, p) in kinds {
    for b in common + openAIBodies + geminiBodies + claudeBodies { await answer(k, p, status: 200, body: Data(b.utf8)) }
    for s in [199, 200, 204, 299, 300, 400, 401, 402, 403, 404, 429, 500, 503] { await answer(k, p, status: s, body: Data("πρόβλημα".utf8)) }
}
for b in [Data(), Data([0xff, 0xfe, 0x41]), Data([0xEF, 0xBB, 0xBF, 0x41]), Data(String(repeating: "e\u{301}", count: 200).utf8), Data(String(repeating: "e\u{301}", count: 201).utf8), Data(String(repeating: "👩‍👩‍👧\r\n", count: 150).utf8), Data([0x41, 0, 0x42])] {
    await answer("azure", .azureOpenAI, status: 500, body: b)
}
await answer("azure", .azureOpenAI, status: 200, body: Data([0x7b, 0x22, 0xff, 0x22, 0x3a, 0x31, 0x7d]))
await answer("azure", .azureOpenAI, status: 200, body: openAIBodies[0].data(using: .utf16)!)
await answer("azure", .azureOpenAI, status: 200, body: openAIBodies[0].data(using: .utf16LittleEndian)!)
out["answers"] = answers

// 3. transport errors
var transports: [Any] = []
let codes = [-1, -999, -1000, -1001, -1002, -1003, -1004, -1005, -1009, -1200]
for c in codes {
    for (d, e) in [(nil, URLError(URLError.Code(rawValue: c))), ("Custom text.", URLError(URLError.Code(rawValue: c), userInfo: [NSLocalizedDescriptionKey: "Custom text."]))] as [(String?, URLError)] {
        for streaming in [false, true] {
            let m = Mock(); m.error = e
            do { _ = try await Cfg(streaming: streaming).make(m).refine("x", onProgress: nil) } catch {
                transports.append(["code": c, "description": N(d), "streaming": streaming, "error": errorJSON(error)]) }
        }
    }
}
for t in ["Connection TIMED OUT", "timed  out", "boom", "it tímed out", "ΤIMED OUT timed out"] {
    let m = Mock(); m.error = NSError(domain: "x", code: 1, userInfo: [NSLocalizedDescriptionKey: t])
    do { _ = try await Cfg().make(m).refine("x") } catch { transports.append(["text": t, "error": errorJSON(error)]) }
}
out["transport_errors"] = transports
let cf = Bundle(identifier: "com.apple.CFNetwork")
var strings: [String: Any] = [:]
for c in -1210 ... -995 { let s = cf?.localizedString(forKey: "Err\(c)", value: "", table: nil) ?? ""; if !s.isEmpty, s != "Err\(c)" { strings["\(c)"] = s } }
out["cfnetwork_strings"] = strings

// 4. streams
var streams: [Any] = []
func stream(_ k: String, _ p: LLMProvider, _ payloads: [String]) async {
    let m = Mock(); m.payloads = payloads
    var progress: [String] = []
    var row: [String: Any] = ["kind": k, "provider": p.rawValue, "payloads": payloads]
    do { row["output"] = try await Cfg(kind: k, provider: p, streaming: true).make(m).refine("x") { progress.append($0) } } catch { row["error"] = errorJSON(error) }
    row["progress"] = progress
    streams.append(row)
}
func d(_ s: String) -> String { "{\"choices\":[{\"delta\":\(s)}]}" }
let openAIStreams: [[String]] = [[], [d(#"{"content":"a"}"#), "junk", d(#"{"role":"assistant","content":null}"#), d(#"{"content":""}"#), d("{}"), d(#"{"content":" b "}"#), #"{"choices":[]}"#, #"{"usage":{}}"#],
    [d(#"{"content":5}"#), d(#"{"role":5,"content":"x"}"#), d(#"{"content":"y"}"#)], [d(#"{"content":" "}"#)], [#"{"choices":[{"delta":{"content":"a"},"finish_reason":5}]}"#], [#"{"choices":[{"delta":{"content":"a"}},{}]}"#], [#"{"choices":[{"finish_reason":"stop"}]}"#],
    [#"{"choices":[{"delta":{"content":"a"},"finish_reason":"length"}]}"#], [#"{"choices":[{"delta":{"content":"a","content":"b"}}]}"#], [#"{"choices":[{"delta":{"content":"\ud83d"}}]}"#, d(#"{"content":"z"}"#)], [d(#"{"content":"e"}"#), d("{\"content\":\"\u{301}\"}")], ["\u{FEFF}" + d(#"{"content":"bom"}"#)], [d("{\"content\":\"a\tb\"}")], [d(#"{"content":"q"},"#)], ["[1]", "null", "5", ""]]
let geminiStreams: [[String]] = [[], [gem(#"{"text":"a"},{"text":" b"}"#), gem(#"{"text":"t","thought":true},{"text":"c","thought":false},{"text":""}"#), #"{"usageMetadata":{}}"#, gem("", #","finishReason":"STOP""#)],
    [gem(#"{"text":"a"}"#), #"{"promptFeedback":{"blockReason":"SAFETY"}}"#], [#"{"promptFeedback":{}}"#, gem(#"{"text":"a"}"#)], [gem(#"{"text":"a"}"#, #","finishReason":"MAX_TOKENS""#)], [gem(#"{"text":"a"}"#, #","finishReason":"MAX_TOKENS""#), gem("", #","finishReason":"STOP""#)],
    [gem("", #","finishReason":"SAFETY""#)], [gem("", #","finishReason":"STOP""#)], [gem(#"{"text":" "}"#, #","finishReason":"RECITATION""#)], [gem(#"{"text":"a"}"#, #","finishReason":"SAFETY""#)], [gem(#"{"text":"a","thought":1}"#)], [#"{"candidates":[{"finishReason":"OTHER"}]}"#], [#"{"candidates":[{"content":{}}]}"#], [#"{"candidates":[]}"#], [#"{"candidates":null,"promptFeedback":null}"#], [gem(#"{"text":"a"}"#), "[]", "x", gem(#"{"text":5}"#)]]
let claudeStreams: [[String]] = [[], [#"{"type":"message_start"}"#, #"{"type":"content_block_delta","delta":{"type":"text_delta","text":"a "}}"#, #"{"type":"content_block_delta","delta":{"type":"thinking_delta","text":"zz"}}"#, #"{"type":"content_block_delta","delta":{"type":"text_delta","text":""}}"#, #"{"type":"content_block_delta"}"#, #"{"type":"message_delta","delta":{"stop_reason":"end_turn"}}"#],
    [#"{"type":"content_block_delta","delta":{"type":"text_delta","text":"a"}}"#, #"{"type":"message_delta","delta":{"stop_reason":"max_tokens"}}"#], [#"{"type":"message_delta","delta":{"stop_reason":"refusal"}}"#], [#"{"type":"message_delta","delta":{"stop_reason":"refusal"}}"#, #"{"type":"message_delta","delta":{"stop_reason":null}}"#], [#"{"type":"error"}"#], [#"{"type":"error","error":{"type":"overloaded_error"}}"#], [#"{"type":"error","error":{"message":"m"}}"#], [#"{"delta":{"type":"text_delta","text":"a"}}"#], [#"{"type":"content_block_delta","delta":{"type":"text_delta","text":"a"},"error":5}"#], [#"{"type":"content_block_delta","delta":{"type":"text_delta","text":"  "}}"#]]
for s in openAIStreams { await stream("azure", .azureOpenAI, s) }
for s in geminiStreams { await stream("google", .google, s) }
for s in claudeStreams { await stream("anthropic", .anthropic, s) }
out["streams"] = streams

// 5. partial strings
var partials: [Any] = []
let docs = [#"{"refined_text":"He\"l\\l\/o\n\t\r\b\f\u0041\u00e9\ud83d\ude00 \x é","translated_text" : "Γειά \u03b1!"}"#, "```json\n{ \"translated_text\"\n:\t\"x\" , \"refined_text\":\"y\"}\n```", #"{"a":"refined_text","refined_text":5,"translated_text":"\u+041\u-000\u12g4k"}"#, #"{"refined_text" "translated_text":"z""#, "{\"refined_text\":\"e\u{301}👩‍👩‍👧\r\n\"}", #"x"refined_text":"1","refined_text":"2""#, #"{"refined\u005ftext":"esc"}"#, #""""refined_text":"q""#]
for doc in docs { let u = Array(doc.unicodeScalars); for n in 0...u.count { for k in ["refined_text", "translated_text"] {
    let j = String(String.UnicodeScalarView(u[0..<n])); partials.append([k, j, N(partialStringValue(forKey: k, in: j))]) } } }
partials.append(["é", "{\"e\u{301}\":\"v\"}", N(partialStringValue(forKey: "é", in: "{\"e\u{301}\":\"v\"}"))])
partials.append(["", "{\"\":\"v\"}", N(partialStringValue(forKey: "", in: "{\"\":\"v\"}"))])
out["partials"] = partials

// 6. parseResponse
var parses: [Any] = []
let good = #"{"refined_text":" R ","translated_text":"\nT"}"#
for t in ["", good, "  \(good)\n", "```json\n\(good)\n```", "Here: \(good) done", "a } b { c", "{", "}", "{}", "no", good + good, "x {\"a\":{}} y", #"{"refined_text":"a"}"#, #"{"refined_text":"a","translated_text":5}"#, #"{"refined_text":"a","translated_text":" "}"#, #"{"refined_text":"","translated_text":"b"}"#, "{\u{301}\"refined_text\":\"a\",\"translated_text\":\"b\"}", good + "\u{301}", "\u{301}" + good, "\r\n" + good + "\r\n", "[\(good)]", "\u{FEFF}" + good, "{\"refined_text\":\"a\nb\",\"translated_text\":\"c\"}", #"{"refined_text":"a","translated_text":"b","translated_text":"c"}"#, "«\(good)»", "{x} \(good)"] {
    do { let r = try LLMCompositeRefineTranslator.parseResponse(t); parses.append(["text": t, "refined": r.refinedText, "translated": r.translatedText]) } catch { parses.append(["text": t, "error": errorJSON(error)]) }
}
out["parses"] = parses

// 7. prompts
final class Capture: TextRefining { var seen = ""; func refine(_ t: String) async throws -> String { seen = t; return #"{"refined_text":"a","translated_text":"b"}"# } }
var prompts: [Any] = []
for raw in ["raw words", "", "with {text} and {target_language}", "γειά\r\nσου \\ $1 & \"q\"", "\u{301}x", "{text"] {
    for (r, t) in [("REFINE {text}", "TRANSLATE {target_language}: {text}"), ("{text}{text}", "{target_language}{target_language} {TEXT}"), ("{text}\u{301} é{text}", "\u{301}{target_language}\u{301}"), ("", ""), ("{{text}}", "{target_language}}{text}"), ("{te\u{200d}xt}\u{200d}{text}\u{200d}", "a\r\n{text}\r\nb")] {
        for lang in ["Greek", "{text}", ""] {
            let c = Capture()
            _ = try await LLMCompositeRefineTranslator(refiner: c, refinementPromptTemplate: r, translationPromptTemplate: t).refineAndTranslate(CompositeRefineTranslateRequest(rawText: raw, targetLanguageName: lang))
            prompts.append(["raw": raw, "refine": r, "translate": t, "language": lang, "prompt": c.seen])
        }
    }
}
for x in ["\u{fe0f}", "\u{200d}", "\u{200c}", "\u{903}", "\u{20e3}", "\u{1f3fb}", "\u{3099}", "\u{e33}", "\u{1160}", "\u{e0061}", "\u{ad}", "\u{345}", "\u{1d165}", "\u{ff9e}", "\u{600}", "\u{0}", "\u{e0100}", "\u{102b}", "\u{1031}", "\u{a67c}", "\u{302a}", "\u{fe20}"] {
    let c = Capture(); let r = "{text}\(x)a", t = "\(x){text}|{text\(x)}|e{target_language}\(x)\(x)"
    _ = try await LLMCompositeRefineTranslator(refiner: c, refinementPromptTemplate: r, translationPromptTemplate: t).refineAndTranslate(CompositeRefineTranslateRequest(rawText: "RAW", targetLanguageName: "LANG"))
    prompts.append(["raw": "RAW", "refine": r, "translate": t, "language": "LANG", "prompt": c.seen])
}
out["prompts"] = prompts

// 8. lines
struct Bytes: AsyncSequence { typealias Element = UInt8; let d: [UInt8]; struct AsyncIterator: AsyncIteratorProtocol { var i: IndexingIterator<[UInt8]>; mutating func next() async -> UInt8? { i.next() } }; func makeAsyncIterator() -> AsyncIterator { AsyncIterator(i: d.makeIterator()) } }
var lines: [Any] = []
let pieces: [[UInt8]] = [[0x61], [0x0a], [0x0d], [0x0b], [0x0c], [0xc2, 0x85], [0xc2], [0xe2, 0x80, 0xa8], [0xe2, 0x80, 0xa9], [0xe2, 0x80], [0xe2], [0xe2, 0x80, 0xa6], [0xff], [0xc2, 0xa0]]
for a in pieces { for b in pieces { for c in pieces { let d = [0x78] + a + b + c; var l: [String] = []; for await x in Bytes(d: d).lines { l.append(x) }; lines.append([Data(d).base64EncodedString(), l]) } } }
out["lines"] = lines

// 9. notices
var providers: [Any] = []
for p in LLMProvider.allCases { providers.append(["raw": p.rawValue, "implemented": p.isImplemented, "name": p.displayName, "key": N(p.apiKeyName), "phrase": LLMIdentity(slot: .primary, provider: p, model: "m").modelPhrase]) }
out["providers"] = providers
func alertJSON(_ a: ProviderAccountAlert?) -> Any { guard let a else { return NSNull() }; return ["title": a.title, "body": a.body, "short": a.short, "key": a.key, "detail": N(a.detail), "notifies": a.notifies] }
let causes: [(String, Int?, LLMFailureCause)] = [("key_rejected", nil, .keyRejected(status: nil)), ("key_rejected", 401, .keyRejected(status: 401)), ("model_not_found", nil, .modelNotFound), ("rate_limited", nil, .rateLimited), ("request_rejected", 418, .requestRejected(status: 418)), ("provider_error", nil, .providerError(status: nil)), ("provider_error", 503, .providerError(status: 503)), ("timeout", nil, .timeout), ("network", nil, .network), ("unexpected_answer", nil, .unexpectedAnswer), ("not_configured", nil, .notConfigured), ("unknown", nil, .unknown)]
var alerts: [Any] = []
for (tag, st, cause) in causes { for steps in 0...7 { for p in [nil, .azureOpenAI, .deepseek, .openAI] as [LLMProvider?] { for problem in [nil, LLMSetupProblem(slot: .alternative2, provider: "openai", reason: "Why.")] as [LLMSetupProblem?] {
    let f = LLMOperatorFailure(steps: LLMOperatorSteps(rawValue: steps), llm: p.map { LLMIdentity(slot: .primary, provider: $0, model: "gpt x") }, cause: cause, detail: "the detail")
    alerts.append(["tag": tag, "status": N(st), "steps": steps, "provider": N(p?.rawValue), "problem": problem != nil, "alert": alertJSON(.make(for: f, setupProblem: problem))])
} } } }
out["operator_alerts"] = alerts
out["setup_alerts"] = LLMSlot.allCases.map { ["slot": $0.rawValue, "alert": alertJSON(.make(forSetupProblem: LLMSetupProblem(slot: $0, provider: "openai", reason: "Why.")))] }
out["setup_problem_localized"] = (LLMSetupProblem(slot: .primary, provider: "openai", reason: "Why.") as Error).localizedDescription
out["error_alerts"] = [("soniox_auth", UntypeError.sonioxAuth("m")), ("soniox_billing", .sonioxBilling("m")), ("elevenlabs_auth", .elevenLabsAuth("m")), ("missing_configuration", .missingConfiguration("K is not set.")), ("invalid_configuration", .invalidConfiguration("bad.")), ("soniox_network", .sonioxNetwork("m")), ("google_speech_auth", UntypeError(code: "google_speech_auth", message: "m", exitCode: .providerAuth)), ("google_billing", UntypeError(code: "google_billing", message: "m", exitCode: .providerAuth)), ("other_billing", UntypeError(code: "other_billing", message: "m", exitCode: .providerAuth))].map { ["code": $0.0, "exit": $0.1.exitCode.rawValue, "message": $0.1.message, "alert": alertJSON(.make(for: $0.1))] }
var hints: [String: Any] = [:]
for p in LLMProvider.allCases { do { _ = try LLMRefinerFactory.makeRefiner(config: LLMConfig(enabled: true, provider: p, model: "m", systemPrompt: "", requestTimeoutMs: 1, providerConfig: .unimplemented(provider: p), verbose: false)) } catch { hints[p.rawValue] = error.localizedDescription } }
out["hints"] = hints

// 10. the real client, against server.py
if CommandLine.arguments.count > 2 {
    let base = CommandLine.arguments[2]
    var live: [Any] = []
    func desc(_ e: Error) -> [String: Any] { var d = errorJSON(e); if let u = e as? URLError { d["code"] = u.code.rawValue }; return d }
    for path in ["/sse", "/sse-odd", "/err401", "/err500", "/slow", "/cut", "/cutsse", "/redirect307", "/redirect302", "/redirect-loop", "/empty", "/close", "/slowdrip", "/nolength-cut", "/chunk-cut-data", "/chunk-cut-end", "/chunk-cut-size", "/chunk-bad-size", "/garbage"] {
        for mode in ["perform", "stream"] {
            var q = URLRequest(url: URL(string: base + path)!); q.httpMethod = "POST"; q.httpBody = Data("{}".utf8); q.setValue("application/json", forHTTPHeaderField: "Content-Type"); q.setValue("Bearer k", forHTTPHeaderField: "Authorization")
            var row: [String: Any] = ["path": path, "mode": mode]
            let c = URLSessionLLMHTTPClient()
            if mode == "perform" { do { let r = try await c.perform(q, timeoutMs: 1000); row["status"] = r.statusCode; row["body"] = r.body.base64EncodedString() } catch { row["error"] = desc(error) } }
            else { var got: [String] = []; do { for try await x in c.stream(q, timeoutMs: 1000) { got.append(x) } } catch { row["error"] = desc(error) }; row["payloads"] = got }
            live.append(row)
        }
    }
    for u in ["http://127.0.0.1:1/", "https://no-such-host.invalid/", "nope/x", "ftp://127.0.0.1:1/x", base.replacingOccurrences(of: "http:", with: "https:") + "/sse", "foo://x/y"] {
        for mode in ["perform", "stream"] {
            let q = URLRequest(url: URL(string: u)!); let c = URLSessionLLMHTTPClient(); var row: [String: Any] = ["url": u, "mode": mode]
            do { if mode == "perform" { _ = try await c.perform(q, timeoutMs: 1000) } else { for try await _ in c.stream(q, timeoutMs: 1000) {} } } catch { row["error"] = desc(error) }
            live.append(row)
        }
    }
    // cancelAll
    do { let c = URLSessionLLMHTTPClient(); let q = URLRequest(url: URL(string: base + "/slow")!)
        Task { try? await Task.sleep(nanoseconds: 200_000_000); c.cancelAll() }
        do { _ = try await c.perform(q, timeoutMs: 5000) } catch { live.append(["cancel": "perform", "error": desc(error)]) }
        Task { try? await Task.sleep(nanoseconds: 200_000_000); c.cancelAll() }
        var got: [String] = []; do { for try await x in c.stream(URLRequest(url: URL(string: base + "/slowdrip")!), timeoutMs: 5000) { got.append(x) }; live.append(["cancel": "stream", "payloads": got]) } catch { live.append(["cancel": "stream", "error": desc(error)]) } }
    try JSONSerialization.data(withJSONObject: live, options: [.sortedKeys, .prettyPrinted, .withoutEscapingSlashes]).write(to: URL(fileURLWithPath: CommandLine.arguments[1] + ".live.json"))
}
try JSONSerialization.data(withJSONObject: out, options: [.sortedKeys, .withoutEscapingSlashes]).write(to: URL(fileURLWithPath: CommandLine.arguments[1]))
