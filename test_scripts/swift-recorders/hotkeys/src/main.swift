import AppKit
import Carbon.HIToolbox
import Foundation

func dispatchToUI(_ work: @escaping @MainActor @Sendable () -> Void) { MainActor.assumeIsolated { work() } }
struct UntypeUISettings { var hotkeyEnabled = true; var hotkey = ""; var selectionHotkeyEnabled = true; var selectionHotkey = "" }
nonisolated(unsafe) var out: [String] = []
@MainActor final class UntypeUIModel {
    var hotkeyMonitorStatus = "" { didSet { out.append("status|\(hotkeyMonitorStatus)") } }
    var events: [String] = [] { didSet { out.append("event|\(events.last!)") } }
    func appendEvent(_ s: String) { out.append("append|\(s)") }
    func handleHotkeyPress(source: String) { out.append("press|\(source)") }
    func handleHotkeyRelease(source: String) { out.append("release|\(source)") }
    func handleSelectionHotkey(source: String) { out.append("selection|\(source)") }
    func toggleOperator(_ k: OperatorKey) { out.append("toggle|\(k.rawValue)") }
}
func show(_ e: UntypeHotkeyEvent) {
    switch e {
    case .press(let s): out.append("press|\(s)")
    case .release(let s): out.append("release|\(s)")
    case .toggleOperator(let k, let s): out.append("toggle|\(k.rawValue)|\(s)")
    case .selectionHotkey(let s): out.append("selection|\(s)")
    case .warning(let s): out.append("warning|\(s)")
    case .trace(let s): out.append("trace|\(s)")
    }
}
struct RNG { var s: UInt64; mutating func n(_ m: Int) -> Int { s = s &* 6364136223846793005 &+ 1442695040888963407; return Int((s >> 33) % UInt64(m)) } 
    mutating func pick<T>(_ a: [T]) -> T { a[n(a.count)] } }
var r = RNG(s: 42)
var root: [String: Any] = [:]

// 1. descriptors
let names = UntypeHotkeyDescriptor.keyCodes.keys.sorted()
let aliases = ["space","spacebar","SPACE","grave","backquote","apostrophe","quote","singlequote","esc","ESC","escape","return","enter","RETURN","tab","del","delete","backspace","up","down","left","right","arrowup","ArrowDown","arrowleft","arrowright","pageup","PAGEDOWN","home","HOME","hOmE","end","END","f1","f12","F0","F01","F17","F20","F24","F25","f24","FF","é","E\u{301}","ω","Ω","ß","ﬁ","ŉ","ς","\u{1FEF}","\u{37E}","\u{212A}","\u{387}","`\u{301}","+\u{301}","İ","ı","👍🏽","§","±","«","\u{F714}","\u{200B}","\u{FEFF}","\u{0}","\r","\n","\t"," ","\r\n","\u{A0}","ab","12","shift","ctrl","fn","homes","Home ","num0","\u{E000}"]
var raws: [String] = names + aliases + names.map { $0.lowercased() }
for k in names + aliases { raws.append("Control+\(k)"); raws.append("Cmd-\(k)") }
let mods = [["CommandOrControl","cmdorctrl","CommandOrCtrl"],["Control","ctrl","CONTROL"],["Command","cmd","meta","Super"],["Option","alt","ALT"],["Shift","SHIFT","shift"]]
for m in 0..<32 { for k in ["`","A","F17","Space"] { for sep in ["+","-"," + "] {
    raws.append(((0..<5).filter { m & (1 << $0) != 0 }.map { r.pick(mods[$0]) } + [k]).joined(separator: sep)) }
    raws.append(((0..<5).filter { m & (1 << $0) != 0 }.map { mods[$0][0] }).joined(separator: "+")) } }
raws += ["","+","-","++","--","+-","Control++","Control+-","Control--","Control-+"," ","\n","Control","Control+","+A","A+Control","A+B","Control+A+B","Control+ctrl+A","Control + `"," control+` ","Con trol+A","Control+A+","cmd+cmd","shift+shift+shift","fn+A","CommandOrControl+Control+A","CommandOrControl+Command+A","⌘A","⌃⌥`","Control+Option+`","Control\u{301}+A","Contro\u{301}l+A","A\u{301}+B"]
let tokens = mods.flatMap { $0 } + names + aliases + ["+","-"," ","++","\n"]
for _ in 0..<1500 { raws.append((0..<(1 + r.n(5))).map { _ in r.pick(tokens) }.joined(separator: r.pick(["+","+","+","-","","+ "]))) }
root["descriptors"] = raws.map { raw -> [Any] in
    do { let d = try UntypeHotkeyDescriptor(raw)
        return [raw, [d.key, d.keyCode.map { Int($0) } as Any? ?? NSNull(), [d.commandOrControl,d.control,d.command,d.option,d.shift], d.carbonModifierCombinations.map { Int($0) }] as [Any]]
    } catch { return [raw, (error as! UntypeError).localizedDescription + "#\((error as! UntypeError).exitCode.rawValue)"] } }

// 2. operator keys
var ops: [[Any]] = []
for k in (0..<128).map({ String(UnicodeScalar(UInt8($0))) }) + ["ſ","\u{212A}","ß","ﬁ","AA","Space","á","İ","Α","Τ","Ι","Χ","Ｒ","R\u{301}",""] { ops.append([k, OperatorKey.hotkeyKey(k)?.rawValue ?? NSNull()]) }
root["operators"] = ops

// 3. streams of all listeners sharing one state
let combos: [(String, String?)] = [("Control+`","Control+Option+`"),("CommandOrControl+Space","Control+Option+Space"),("Option+Shift+R",nil),("F5","Shift+F5"),("Command+Control+Option+Shift+A","A"),("F17","F18"),("Ω","`"),("CommandOrControl+Shift+Enter","CommandOrControl+Enter")]
let flagBits: [UInt64] = [0x40000, 0x100000, 0x80000, 0x20000, 0x10000, 0x800000]
func cg(_ code: Int, _ down: Bool, _ flags: UInt64, _ rep: Bool, _ syn: Bool, _ ch: String?) -> CGEvent {
    let e = CGEvent(keyboardEventSource: nil, virtualKey: CGKeyCode(code), keyDown: down)!
    e.flags = CGEventFlags(rawValue: flags)
    e.setIntegerValueField(.keyboardEventAutorepeat, value: rep ? 1 : 0)
    if syn { e.setIntegerValueField(.eventSourceUserData, value: untypeSyntheticKeyboardEventMarker) }
    if let ch { let u = Array(ch.utf16); e.keyboardSetUnicodeString(stringLength: u.count, unicodeString: u) }
    return e
}
func carbon(_ kind: Int) -> EventRef { var e: EventRef?; CreateEvent(nil, OSType(kEventClassKeyboard), UInt32(kind), 0, 0, &e); return e! }
func opt(_ s: String?) -> Any { s ?? NSNull() }
var streams: [Any] = []
MainActor.assumeIsolated {
for i in 0..<480 {
    let (hk, sel) = combos[i % combos.count]
    let d = try! UntypeHotkeyDescriptor(hk), sd = try! sel.map { try UntypeHotkeyDescriptor($0) }
    let model = UntypeUIModel(); let mon = UntypeHotkeyMonitor(model: model)
    mon.descriptor = d; mon.selectionDescriptor = sd
    let st = mon.state
    let q = UntypeQuartzHotkeyEventTap(descriptor: d, selectionDescriptor: sd, state: st, emit: { show($0) })
    let c = UntypeCarbonHotkeyMonitor(descriptor: d, state: st, emit: { show($0) })
    func want(_ x: UntypeHotkeyDescriptor) -> UInt64 {
        var f: UInt64 = 0
        if x.commandOrControl { f |= r.pick([0x40000, 0x100000]) }
        if x.control { f |= 0x40000 }; if x.command { f |= 0x100000 }; if x.option { f |= 0x80000 }; if x.shift { f |= 0x20000 }
        return f }
    var steps: [Any] = []
    let weights = i % 3 // 0: quartz mostly, 1: appkit mostly, 2: mixed
    for _ in 0..<40 {
        out = []
        let x = r.n(20)
        if x == 0 { let v = r.n(2) == 1; st.setYielding(v); steps.append(["yield", v]); continue }
        if x == 1 { let v = r.n(2) == 1; st.setReleaseHookAvailable(v); steps.append(["hook", v]); continue }
        if x == 2 && r.n(3) == 0 { st.reset(); steps.append(["reset"]); continue }
        if x == 3 || (weights == 2 && x < 8) { let k = r.pick([5,6,5,6,9]); let s = c.handle(event: carbon(k)); steps.append(["carbon", k, Int(s), out, st.isPressed()]); continue }
        if x == 4 && r.n(2) == 0 { let t = r.n(2) == 0 ? CGEventType.tapDisabledByTimeout : .tapDisabledByUserInput
            let s = q.handle(type: t, event: cg(0, true, 0, false, false, nil)); steps.append(["quartz", Int(t.rawValue), 0, 0, false, false, s, out, st.isPressed()]); continue }
        let target = r.n(5) == 0 && sd != nil ? sd! : d
        let code: Int
        switch r.n(6) { case 0: code = r.pick([15,17,8,34,0,3,1,37,13,7]); case 1: code = r.n(130); default: code = Int(target.keyCode ?? r.pick([64, 79, 10])) }
        var f = want(target); if r.n(4) == 0 { f ^= r.pick(flagBits) }; if r.n(6) == 0 { f = 0 }
        let kind = r.pick([10,10,10,11,11,12]); let rep = r.n(6) == 0, syn = r.n(12) == 0
        let e = cg(kind == 12 ? r.pick([59,58,55,56]) : code, kind != 11, f, kind == 10 && rep, syn, r.n(3) == 0 ? r.pick(["Ω","ω","`","","é","r","ab","\u{F714}"]) : nil)
        let realCode = Int(e.getIntegerValueField(.keyboardEventKeycode))
        if kind == 12 { e.type = .flagsChanged }
        let useQuartz = weights == 0 ? r.n(6) > 0 : weights == 1 ? r.n(6) == 0 : r.n(2) == 0
        if useQuartz {
            let s = q.handle(type: CGEventType(rawValue: UInt32(kind))!, event: e)
            steps.append(["quartz", kind, realCode, Int(f), kind == 10 && rep, syn, s, out, st.isPressed()])
        } else {
            let n = NSEvent(cgEvent: e)!
            let ch: Any = n.type == .flagsChanged ? NSNull() : opt(n.charactersIgnoringModifiers ?? n.characters)
            let src = r.pick(["local-monitor","global-monitor"])
            let s = mon.handle(event: n, source: src, suppress: src == "local-monitor")
            let nk = Int(n.type.rawValue)
            steps.append(["appkit", nk, Int(n.keyCode), Int(n.modifierFlags.rawValue), nk == 10 && n.isARepeat, syn, ch, src, s, out, st.isPressed()])
        }
    }
    streams.append([hk, opt(sel), steps] as [Any])
} }
root["streams"] = streams

// 4. what a keystroke does
func ks(_ k: UserKeystroke?) -> Any { switch k { case nil: return NSNull(); case .text(let t): return "text|" + t; case .erase: return "erase"; case .eraseWord: return "eraseWord"; case .move: return "move" } }
let chars = ["a","Ω","ab","\r","\n","\r\n","\u{8}","\u{7F}","\u{1B}","","\u{F700}","\u{F8FF}","\u{F900}","a\u{F704}b","e\u{301}","\u{200D}","👍🏽","\u{85}","\u{AD}","a\u{0}b"," ","\u{F6FF}"]
var keystrokes: [Any] = []
for key in 0..<130 { for m in 0..<16 { let f = (0..<4).reduce(UInt64(0)) { $0 | (m & (1 << $1) != 0 ? flagBits[$1] : 0) }
    let ch = key < 2 ? nil : r.pick(chars)
    for c in ch.map({ [$0] }) ?? chars { keystrokes.append([key, Int(f), c, ks(UntypeReturnEscapeKeyTap.keystroke(key: Int64(key), flags: CGEventFlags(rawValue: f), characters: c))]) } } }
root["keystrokes"] = keystrokes

// 5. Return / Esc tap
var answers: [Any] = []
for i in 0..<200 {
    let tap = UntypeReturnEscapeKeyTap { out.append("key|\($0)") }
    let watch = i % 4 != 0; let ignored: Int64? = i % 2 == 0 ? nil : 50
    if watch { tap.onUserKeystroke = { out.append("keystroke|\(ks($0))") } }
    tap.ignoredShortcutKey = ignored
    var steps: [Any] = []
    for _ in 0..<40 {
        out = []
        let kind = r.pick([10,10,10,11,11,1,12]); let code = r.n(3) == 0 ? r.n(130) : r.pick([36,76,53,50,51,123,38,13,0])
        var f: UInt64 = r.n(2) == 0 ? 0 : r.pick(flagBits); if r.n(8) == 0 { f |= r.pick(flagBits) }
        let rep = r.n(5) == 0, syn = r.n(12) == 0, ch = r.pick(chars + ["12345678","123456789012"])
        let t = r.n(40) == 0 ? CGEventType.tapDisabledByTimeout : CGEventType(rawValue: UInt32(kind))!
        let s = tap.handle(type: t, event: cg(code, kind != 11, f, rep, syn, ch))
        steps.append([Int(t.rawValue), code, Int(f), rep, syn, ch, s, out])
    }
    answers.append([watch, ignored.map { Int($0) } as Any? ?? NSNull(), steps] as [Any])
}
root["answers"] = answers
root["constants"] = ["keyboard": Int(kEventClassKeyboard), "pressed": kEventHotKeyPressed, "released": kEventHotKeyReleased, "notHandled": eventNotHandledErr, "control": controlKey, "command": cmdKey, "option": optionKey, "shift": shiftKey, "marker": Int(untypeSyntheticKeyboardEventMarker), "signature": 0x554E5450]
root["uiDiagnostic"] = [uiDiagnosticLine(UntypeError.invalidConfiguration("x")), uiDiagnosticLine(CocoaError(.fileNoSuchFile))]
try JSONSerialization.data(withJSONObject: root, options: [.sortedKeys, .withoutEscapingSlashes]).write(to: URL(fileURLWithPath: CommandLine.arguments[1]))
