import CoreGraphics
import Foundation
@testable import UntypeCore
@testable import UntypeMac

typealias O = [String: Any]
let root = try JSONSerialization.jsonObject(with: Data(contentsOf: URL(fileURLWithPath: CommandLine.arguments[1]))) as! [String: [Any]]
func s(_ t: String) -> String { String(decoding: Array(t.utf8), as: UTF8.self) }
func n(_ t: String?) -> Any { t.map { s($0) as Any } ?? NSNull() }
func str(_ v: Any?) -> String? { v as? String }
func int(_ v: Any?) -> Int { (v as! NSNumber).intValue }
func dbl(_ v: Any?) -> Double { (v as! NSNumber).doubleValue }
func span(_ x: SentenceSpan?) -> Any {
    guard let x else { return NSNull() }
    return ["location": x.location, "before": s(x.before), "after": s(x.after), "length": x.length] as O
}
func key(_ o: O) -> UserKeystroke {
    switch o["key"] as! String {
    case "text": return .text(o["text"] as! String)
    case "erase": return .erase
    case "eraseWord": return .eraseWord
    default: return .move
    }
}
func ctx(_ v: Any?) -> LiveCaretContext? {
    guard let o = v as? O else { return nil }
    return LiveCaretContext(before: o["before"] as! String, endsLine: o["endsLine"] as? Bool)
}
func node(_ v: Any) -> WindowTextNode {
    let o = v as! O
    return WindowTextNode(role: o["role"] as! String, subrole: str(o["subrole"]), value: str(o["value"]), children: (o["children"] as! [Any]).map(node))
}
func rect(_ v: Any) -> CGRect {
    let a = v as! [NSNumber]
    return CGRect(x: a[0].doubleValue, y: a[1].doubleValue, width: a[2].doubleValue, height: a[3].doubleValue)
}
func caught(_ body: () throws -> Any) -> Any {
    do { return try body() } catch let e as FocusedInputDeliveryError {
        return ["error": e.message, "code": n(e.code), "exit": e.helperExitCode.map { Int($0) as Any } ?? NSNull(), "diagnostics": n(e.diagnostics)] as O
    } catch { return ["other": true] as O }
}
@MainActor func run(_ section: String, _ v: Any) -> Any {
    let o = v as? O ?? [:]
    switch section {
    case "around": return span(SentenceSpan.around(caret: int(o["caret"]), in: o["text"] as! String))
    case "compose":
        let x = SentenceSpan(location: 0, before: o["before"] as! String, after: o["after"] as! String)
        return s(x.compose(dictation: o["text"] as! String))
    case "dictation_only":
        let x = SentenceSpan(location: 0, before: o["before"] as! String, after: o["after"] as! String)
        return n(x.dictationOnly(from: o["text"] as! String))
    case "in_field":
        guard let r = TurnFieldRegion.inField(o["value"] as! String, before: o["before"] as! String, after: o["after"] as! String) else { return NSNull() }
        return [r.location, r.length]
    case "in_prompt":
        let r = TurnFieldRegion.inPrompt(o["now"] as! String, atPress: o["press"] as! String)
        return [s(r.kept), s(r.text)]
    case "tail":
        var t = TypedTailModel(text: o["text"] as! String)
        return (o["ops"] as! [Any]).map { raw -> Any in
            let op = raw as! O
            if op["key"] != nil { t.note(key(op)) } else { t.typed(LiveInputEdit(deleteCount: int(op["delete"]), insert: op["insert"] as! String)) }
            return [n(t.text), t.touched] as [Any]
        }
    case "terminal":
        let t = v as! String
        return [n(TerminalPromptParser.box(in: t)), n(TerminalPromptParser.prompt(in: t)), s(TerminalPromptParser.spacesForEmptyCells(t))]
    case "edit":
        let e = LiveInputEdit.between(typed: o["typed"] as! String, target: o["target"] as! String)
        return [e.deleteCount, s(e.insert), e.isEmpty] as [Any]
    case "chunks": return LiveKeyboardPoster.unicodeChunks(v as! String).map { $0.map { Int($0) } }
    case "transcript":
        var t = LiveTranscriptText()
        return (v as! [Any]).map { raw -> Any in
            let op = raw as! [Any]
            if op[0] as! Bool { t.commitFinal(op[1] as! String) } else { t.updatePartial(op[1] as! String) }
            return [s(t.committed), s(t.partial), s(t.text)]
        }
    case "same_words": return LiveFocusedInputTyper.sameWords(o["a"] as! String, o["b"] as! String)
    case "shape":
        return s(LiveUtteranceShaper.shape(o["text"] as! String, context: ctx(o["context"]), periodFirst: o["period"] as! Bool))
    case "period": return s(LiveUtteranceShaper.withoutClosingPeriod(v as! String))
    case "erase_word": return s(UserTypingTrail.erasingWord(v as! String))
    case "trail":
        var t = UserTypingTrail()
        return (o["ops"] as! [Any]).map { raw -> Any in
            t.note(key(raw as! O))
            return [s(t.typed), t.moved, n(t.before(written: o["written"] as! String))] as [Any]
        }
    case "flow":
        var f = HandsFreeTextFlow(pausePeriodSeconds: (o["pause"] as? NSNumber)?.doubleValue)
        return (o["ops"] as! [Any]).map { raw -> Any in
            let op = raw as! O
            var reads = 0
            let read = { () -> LiveCaretContext? in reads += 1; return ctx(op["context"]) }
            if op["key"] != nil { f.note(key(op)) }
            else if op["final"] as! Bool { f.commitFinal(op["text"] as! String, now: dbl(op["now"]), context: read) }
            else { f.updatePartial(op["text"] as! String, now: dbl(op["now"]), context: read) }
            return [s(f.committed), s(f.text), reads] as [Any]
        }
    case "window":
        let r = WindowTextCollector.text(of: node(o["root"]!), maxCharacters: int(o["max"]))
        return [s(r.text), r.truncated] as [Any]
    case "own_text":
        let role = o["role"] as! String
        let own = WindowTextCollector.ownText(role: role, subrole: str(o["subrole"]), value: str(o["value"]))
        return [n(own), WindowTextCollector.descends(role: role, subrole: str(o["subrole"]), hasText: own != nil)] as [Any]
    case "frame":
        guard let f = CaretIndicatorLayout.frame(caret: rect(o["caret"]!), primaryHeight: dbl(o["height"]), screens: (o["screens"] as! [Any]).map(rect)) else { return NSNull() }
        return [f.origin.x, f.origin.y, f.size.width, f.size.height].map { Double($0) }
    case "usable": return CaretLocator.isUsable(rect(v))
    case "parse_result":
        return caught { s(FocusedInputHelperMain.encodeResult(try FocusedInputDelivery.parseHelperResult(v as! String))) }
    case "diagnostics": return n(FocusedInputDelivery.trimForDiagnostics(v as! String))
    case "bundled":
        return FocusedInputDelivery.isBundledApp(bundleURL: str(o["bundle"]).map { URL(fileURLWithPath: $0) }, executablePath: str(o["executable"]))
    case "command":
        return caught { let c = try FocusedInputHelperMain.parseCommand(v as! [String]); return [s(c.command), c.method.rawValue] }
    case "helper_path": return caught { try FocusedInputDelivery.resolveHelperPath(executablePath: (v as! String)) }
    case "browser": return FocusedInputHelperMain.isBrowserBundleIdentifier(v as! String)
    default: fatalError(section)
    }
}
var outputs: O = [:]
for (name, inputs) in root {
    var made: [Any] = []
    for input in inputs { made.append(await run(name, input)) }
    outputs[name] = made
}
let all: O = ["inputs": root, "outputs": outputs]
try JSONSerialization.data(withJSONObject: all, options: [.sortedKeys, .withoutEscapingSlashes, .fragmentsAllowed]).write(to: URL(fileURLWithPath: CommandLine.arguments[2]))
