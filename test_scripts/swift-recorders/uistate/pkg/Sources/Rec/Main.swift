import AppKit
import Combine
import Foundation
import SwiftUI
@testable import UntypeCore
@testable import UntypeMac

struct Rng { var s: UInt64
    mutating func next() -> UInt64 { s = s &* 6364136223846793005 &+ 1442695040888963407; var x = s; x ^= x >> 33; x = x &* 0xff51afd7ed558ccd; x ^= x >> 33; return x }
    mutating func int(_ n: Int) -> Int { Int(next() % UInt64(n)) }
    mutating func bool(_ p: Double = 0.5) -> Bool { Double(next() % 10000) / 10000 < p }
    mutating func pick<T>(_ a: [T]) -> T { a[int(a.count)] } }

typealias J = [String: Any]
func j(_ v: Any?) -> Any { v ?? NSNull() }
func rect(_ r: CGRect) -> [Double] { [r.origin.x, r.origin.y, r.width, r.height] }
func bits(_ a: [Float]) -> [Int] { a.map { Int($0.bitPattern) } }
func take() -> [String] { let c = calls; calls = []; return c }

func settingsList() -> [UntypeUISettings] {
    var r = Rng(s: 7); var out: [UntypeUISettings] = [.default]
    for i in 0..<70 {
        var s = UntypeUISettings.default
        s.refine = r.bool(); s.translate = r.bool(); s.ask = r.bool(); s.followup = r.bool(); s.selection = r.bool(); s.alternative = r.bool(); s.screenshot = r.bool(); s.windowText = r.bool(); s.clipboard = r.bool(); s.focusedInput = r.bool()
        s.experimentalOperators = r.bool(); s.overlayAlwaysVisible = r.bool()
        s.provider = r.pick(["soniox", "elevenlabs", "google"]); s.model = r.pick(["stt-rt-v6", "stt-rt-v4", "scribe_v3_live", "mine"])
        s.languages = r.pick([["el", "en"], ["auto"], ["en"], ["el"], ["de", "fr"]])
        s.llmEnabled = r.bool(); s.llmProvider = r.pick(["azure-openai", "google", "openai"])
        s.altLlmProvider = r.pick(["", "anthropic", "ollama"]); s.altLlmModel = r.pick(["", "m-1"]); s.alt2LlmProvider = r.pick(["", "deepseek"]); s.alt2LlmModel = r.pick(["", "m-2"])
        s.hotkeyEnabled = r.bool(0.7); s.hotkey = r.pick(["Control+Space", "cmd-shift-d", "Option+F5"])
        s.voiceCommands = r.bool(); s.compactWindow = r.bool(0.2); s.appearance = r.pick(["system", "light", "dark"])
        s.microphoneStatus = r.pick(["granted", "denied", "not determined", "Authorized", "missing", "OK", "unknown"])
        s.accessibilityStatus = r.pick(["trusted", "not trusted", "denied", "granted", "missing", "?"])
        s.apiKeyStatus = r.pick(["configured", "missing", "ok", "", "Not configured"])
        s.translationPolicy = r.pick(["opposite", "to-en", "to-el"])
        s.pinnedOperators = r.pick([[], ["R", "I"], ["T"], ["X", "C", "A"]])
        s.overlayPosition = r.pick([nil, nil, UntypeOverlayPosition(x: 100.5, y: 200), UntypeOverlayPosition(x: -5000, y: 0), UntypeOverlayPosition(x: 2000, y: 300)])
        s.meeting.silenceMinutes = r.pick([0, 3, 12]); s.meeting.folder = r.pick([nil, "/tmp/x", NSHomeDirectory() + "/Meet"]); s.meeting.muteWhileDictating = r.pick([nil, true, false])
        if i % 9 == 0 { s.overlayPosition = nil }
        out.append(s)
    }
    return out
}
func enc<T: Encodable>(_ v: T) -> Any { let e = JSONEncoder(); e.dateEncodingStrategy = .iso8601; return try! JSONSerialization.jsonObject(with: e.encode(v), options: .fragmentsAllowed) }

let layouts: [[(CGRect, CGRect)]] = [
    [(CGRect(x: 0, y: 0, width: 1512, height: 982), CGRect(x: 0, y: 70, width: 1512, height: 875))],
    [(CGRect(x: 0, y: 0, width: 1512, height: 982), CGRect(x: 0, y: 70, width: 1512, height: 875)), (CGRect(x: 1512, y: -200, width: 2560, height: 1440), CGRect(x: 1512, y: -200, width: 2560, height: 1415))],
    [(CGRect(x: 0, y: 0, width: 1920, height: 1080), CGRect(x: 60, y: 0, width: 1860, height: 1055)), (CGRect(x: -1280, y: 100, width: 1280, height: 800), CGRect(x: -1280, y: 100, width: 1280, height: 775)), (CGRect(x: 100, y: 1080, width: 1441, height: 901), CGRect(x: 100, y: 1080, width: 1441, height: 876))],
    []]
func setLayout(_ i: Int) { NSScreen.screens = layouts[i].enumerated().map { NSScreen(i * 10 + $0.offset + 1, $0.element.0, $0.element.1) }; NSScreen.main = NSScreen.screens.last }
func text(_ t: (title: String, detail: String?)?) -> Any { t.map { [$0.title, j($0.detail)] as [Any] } ?? NSNull() }

@MainActor func overlay(_ settings: [UntypeUISettings]) async -> Any {
    typealias C = OV.UntypeOverlayController
    var out: [Any] = []
    let start = Date(timeIntervalSince1970: 1_790_000_000)
    for seq in 0..<48 {
        var r = Rng(s: UInt64(100 + seq))
        calls = []; windowNumber = 0; Timer.live = []; OV.Pending.last = nil; NSEvent.mouseLocation = CGPoint(x: 700, y: 400); OV.UntypeReturnEscapeKeyTap.allowed = true
        let si = r.int(settings.count), li = r.int(3)
        setLayout(li)
        let model = UntypeUIModel(settings: settings[si]); model.microphoneWaveform = r.bool(0.8) ? model.meetingNamer.waveform : nil
        let hasMic = model.microphoneWaveform != nil
        var pcm = Data(); for i in 0..<2400 { var v = Int16(truncatingIfNeeded: Int(sin(Double(i) * 0.07) * 900.0 * Double(1 + i / 400))).littleEndian; pcm.append(Data(bytes: &v, count: 2)) }
        for w in [model.meetingNamer.waveform, model.meetingRecorder.micWaveform, model.meetingRecorder.callWaveform] { w.configure(sampleRate: 16000); w.append(pcm: pcm, at: 10); w.append(pcm: pcm, at: 10.15) }
        let c = C(model: model); let view = OV.Rules(controller: c)
        _ = OV.UntypeReturnEscapeKeyTap.last
        let mouse = OV.UntypeOverlayHostingView(rootView: OV.UntypeOverlayView(controller: c)); mouse.controller = c
        let caret = Mirror(reflecting: c).children.first { $0.label == "caretIndicator" }!.value as! OV.CaretIndicatorController
        var steps: [Any] = []; var tm = 10.2
        func aim() -> CGPoint {  // mostly on the overlay
            let f = NSWindowLast.frame ?? .zero
            if r.bool(0.6), let q = r.bool() ? c.chipFrames["R"] : c.chipFrames.sorted(by: { $0.key < $1.key }).dropFirst(r.int(max(1, c.chipFrames.count))).first?.value { return CGPoint(x: f.minX + q.midX, y: f.maxY - q.midY) }
            switch r.int(6) {
            case 0: return CGPoint(x: 5, y: 5)
            case 1: return CGPoint(x: 2000, y: 500)
            case 2: return CGPoint(x: f.maxX, y: f.midY)
            default: return CGPoint(x: f.minX + CGFloat(r.int(275)), y: f.minY + CGFloat(r.int(85)))
            }
        }
        for k in 0..<70 {
            var o: [Any]
            switch seq % 2 == 0 && k < 4 ? [37, 35, 25, 32][k] : mouse.dragging && r.bool(0.7) ? r.pick([40, 40, 41]) : c.hoveredChip == "tray" && r.bool(0.7) ? 39 : c.trayOpen && r.bool(0.6) ? 32 : r.int(46) {
            case 0...2: let p = r.pick(["recording", "finalizing", "idle", "recording"]); o = ["show", p]; c.show(phase: p)
            case 4: o = ["applyAlways"]; c.applyAlwaysVisible()
            case 5: o = ["refreshOperators"]; c.refreshOperators()
            case 6: let h = r.pick([nil, "Enter sends", "Esc"]); o = ["hint", j(h)]; c.setHandsFreeHint(h)
            case 7, 8: let on = r.bool(); o = ["meeting", on]; c.setMeeting(start: on ? start : nil)
            case 9, 10: let d = r.pick([nil, "detail"]), s = r.pick([2.5, 6, 0.1, 12]), a = r.bool(), n = r.bool(); o = ["notice", "note", j(d), s, a, n]
                c.showNotice("note", detail: d, seconds: s, action: a ? { log("action") } : nil, renameAction: n ? { log("rename") } : nil, renameLabel: n ? "Rename" : "Name")
            case 11: o = ["rename"]; c.performRenameAction()
            case 12: o = ["reminder"]; c.showReminder(id: "m1", caption: "Starting now", title: "Budget", detail: "Eva and 3 others")
            case 13: let t = r.pick(["Starting now", "Started 2 min ago"]); o = ["caption", t]; c.updateReminderCaption(t)
            case 14: o = ["record"]; c.recordReminder()
            case 15: o = ["dismiss"]; c.dismissReminder()
            case 16, 17: o = ["naming"]; c.showNaming()
            case 18: let t = r.pick(["", "budget", "budget with Eva"]); o = ["heard", t]; c.setNamingHeard(t)
            case 19: o = ["working", "words"]; c.showNamingWorking(heard: "words")
            case 20: o = ["finishNaming"]; c.finishNaming()
            case 21: o = ["cancelNaming"]; c.cancelNaming()
            case 22: let b = r.bool(); o = ["key", b]; let ch = Mirror(reflecting: c).children.contains { ($0.label ?? "").contains("namingKeys") }; _ = ch; OV.UntypeReturnEscapeKeyTap.last!.on(b)
            case 23: o = ["noticeAction"]; c.performNoticeAction()
            case 24: o = ["hideAfterDelay"]; c.hideAfterDelay()
            case 25: o = ["hideNow"]; c.hideNow()
            case 26...28: o = ["fireHide"]
                if let p = OV.Pending.last, !p.done { while p.cont == nil { await _Concurrency.Task.yield() }; let k = p.cont!; p.cont = nil; OV.Pending.current = p; k.resume(); await p.real!.value }
            case 3, 29...33: NSEvent.mouseLocation = aim(); o = ["mouse", NSEvent.mouseLocation.x, NSEvent.mouseLocation.y]; for t in Timer.live { t.block(t) }
            case 34: let b = r.bool(); o = ["caret", b]; caret.show(b)
            case 35: let b = r.bool(k < 4 ? 1 : 0.6); o = ["always", b]; model.settings.overlayAlwaysVisible = b
            case 36: let i = r.int(4); o = ["screens", i]; setLayout(i)
            case 37, 38: var f: [String: CGRect] = [:]; var l: [Any] = []
                for k in ["R", "T", "I", "settings", "meeting", "translate:to-en", "transcription", "attach", "pin:R", "notice", "naming.done"] where r.bool(0.7) { let q = CGRect(x: r.int(250), y: r.int(70), width: 8 + r.int(40), height: 8 + r.int(20)); f[k] = q; l.append([k, rect(q)]) }
                o = ["frames", l]; c.chipFrames = f
            case 39: let e = NSEvent(); e.clickCount = r.pick([1, 1, 2]); o = ["down", e.clickCount]; mouse.mouseDown(with: e)
            case 40: NSEvent.mouseLocation.x += 17.5; NSEvent.mouseLocation.y -= 9; o = ["dragged", NSEvent.mouseLocation.x, NSEvent.mouseLocation.y]; mouse.mouseDragged(with: NSEvent())
            case 41: o = ["up"]; mouse.mouseUp(with: NSEvent())
            case 42: let l = r.pick(["R", "w", "z"]); o = ["toggle", l]; c.toggleOperator(letter: l); c.togglePin(letter: l)
            case 43: let p = r.pick(TranslationPolicy.allCases); let can = r.bool(0.7); o = ["policy", p.rawValue, can]; model.canReshapeSession = can; c.setTranslationPolicy(p)
            case 44: o = ["buttons"]; c.openSettings(); c.openTranscriptionWindow(); c.attachClipboard(); c.toggleMeeting()
            default: let b = r.bool(); o = ["keysAllowed", b]; OV.UntypeReturnEscapeKeyTap.allowed = b
            }
            drain()
            var hide: Any = NSNull()
            if let p = OV.Pending.last, !p.cancelled, !p.done { while p.ns == nil { await _Concurrency.Task.yield() }; hide = Double(p.ns!) / 1e9 }
            var st: J = ["phase": c.overlayPhase, "atCaret": c.processingShownAtCaret, "notice": j(c.notice), "version": Mirror(reflecting: c).children.count, "hovered": j(c.hoveredChip), "inside": c.pointerInside,
                "meeting": c.meetingStart != nil, "tray": c.trayOpen, "action": c.noticeAction != nil, "detail": j(c.noticeDetail), "rename": c.noticeRenameAction != nil, "renameLabel": c.noticeRenameLabel, "heard": c.namingHeard,
                "reminder": j(c.reminderMeetingID), "caption": c.reminderCaption, "title": c.reminderTitle, "rdetail": c.reminderDetail, "working": c.namingWorking, "cancelling": c.namingCancelling, "keys": c.namingKeysActive, "hint": j(c.handsFreeHint), "hide": hide, "timers": Timer.live.count]
            st["version"] = nil
            let v: J = ["content": view.content, "tooltip": text(view.tooltip), "status": text(view.trayStatus), "opacity": view.chipOpacity, "shown": view.shownOperators.map { "\($0.label)|\($0.name)|\($0.enabled)" }, "choices": view.offeredTranslationChoices.map { "\($0.label)|\($0.title)|\($0.detail)" }, "tray": view.showsTray, "collapsed": view.chipsCollapsed]
            var step: J = ["op": o, "calls": take(), "state": st, "view": v]
            if r.bool(0.12) { tm += 0.033; step["time"] = tm; step["traces"] = [bits(c.oscilloscopeTrace(count: 24, at: tm)), bits(c.meetingTrace(count: 24, at: tm)), bits(c.namingTrace(count: 24, at: tm))] }
            steps.append(step)
        }
        c.destroy(); drain()
        out.append(["settings": si, "layout": li, "mic": hasMic, "steps": steps, "destroy": take()])
    }
    var tips: [Any] = []
    setLayout(0); let c = C(model: UntypeUIModel(settings: settings[0])); let v = OV.Rules(controller: c); var r = Rng(s: 5)
    for _ in 0..<60 { let a = CGRect(x: Double(r.int(270)), y: Double(r.int(80)), width: Double(5 + r.int(60)), height: Double(5 + r.int(30))); let w = Double(20 + r.int(280)), h = Double(8 + r.int(30)); tips.append([rect(a), w, h, v.tooltipX(width: w, over: a), v.tooltipY(height: h, over: a)] as [Any]) }
    let el = [0, 1, 59, 60, 61, 3599, 3600, 3661, 36000, 100000].map { [$0, OV.Rules.elapsed($0)] as [Any] }
    return ["sequences": out, "tips": tips, "elapsed": el, "layouts": layouts.map { $0.map { [rect($0.0), rect($0.1)] } }]
}
@MainActor enum NSWindowLast { static var frame: CGRect? { lastPanel?.frame }; static weak var lastPanel: NSWindow? }

@MainActor func caret() -> Any {
    var out: [Any] = []
    for seq in 0..<25 {
        var r = Rng(s: UInt64(900 + seq)); calls = []; windowNumber = 0; let li = r.int(4); setLayout(li)
        let c = CA.CaretIndicatorController(); c.onVisibilityChange = { log("visible \($0)") }; var steps: [Any] = []
        for _ in 0..<40 { let o: [Any]
            switch r.int(8) {
            case 0, 1: o = ["start"]; c.start()
            case 2: o = ["stop"]; c.stop()
            case 3: let i = r.int(4); o = ["screens", i]; setLayout(i)
            case 4: let old = CA.T.last; CA.CaretLocator.rect = CGRect(x: 10, y: 10, width: 1, height: 14); o = ["late"]; old?.h?(); c.stop()
            default: let q: CGRect? = r.bool(0.2) ? nil : CGRect(x: Double(r.int(2200)) - 200, y: Double(r.int(1100)), width: 1, height: Double(10 + r.int(30))); o = ["tick", j(q.map(rect))]; CA.CaretLocator.rect = q; if let t = CA.T.last, t.on { t.h?() }
            }
            drain(); steps.append(["op": o, "calls": take(), "visible": c.isVisible, "running": c.isRunning]) }
        out.append(["layout": li, "steps": steps]); c.stop(); CA.T.last = nil }
    return out
}

@MainActor func push(_ settings: [UntypeUISettings]) -> Any {
    var out: [Any] = []; let texts = ["hello", "Γειά σου 👨‍👩‍👧 κόσμε", ""]
    for seq in 0..<60 {
        var r = Rng(s: UInt64(300 + seq)); calls = []; windowNumber = 0; setLayout(r.int(4)); let c = PU.PushToActPanelController(); var steps: [Any] = []
        for _ in 0..<30 { let o: [Any]
            switch r.int(10) {
            case 0, 1: let si = r.int(settings.count), t = r.int(3), w = r.pick([nil, "whole field"]), a = r.pick([nil, "alt-1"]), b = r.pick([nil, "alt-2"]); fakeFitting = CGSize(width: 440, height: Double(250 + r.int(200)) + 0.5); NSEvent.mouseLocation = r.pick([CGPoint(x: 100, y: 100), CGPoint(x: 1600, y: 0), CGPoint(x: -50, y: 300), CGPoint(x: 9999, y: 0)])
                o = ["show", si, texts[t], j(w), j(a), j(b), fakeFitting.height, NSEvent.mouseLocation.x, NSEvent.mouseLocation.y]
                c.show(choice: PushToActChoice(settings: settings[si], alternativeAvailable: a != nil, alternative2Available: b != nil), selectedText: texts[t], wholeFieldName: w, primaryModel: "p", alternativeModel: a, alternative2Model: b, onRun: { log("run \($0.refine),\($0.translate),\($0.ask),\($0.followup),\($0.clipboard),\($0.screenshot),\($0.model.rawValue),\($0.translationPolicy.rawValue)") }, onCancel: { log("cancelled") })
            case 2: o = ["cancel"]; c.cancel()
            case 3: o = ["resign"]; c.panel?.resign()
            default: let e = NSEvent(); let k = r.pick(["r", "T", "a", "f", "c", "w", "l", "1", "2", "3", "4", "x", "²", "٣", "", "L", "\r"]); e.keyCode = r.int(9) == 0 ? r.pick([36, 76, 53]) : 1; let m = r.int(12); if m < 3 { e.modifierFlags = [[.command], [.control], [.option]][m] } else if m == 3 { e.modifierFlags = [.shift] }
                e.charactersIgnoringModifiers = k; o = ["key", Int(e.keyCode), k, m]; c.panel?.sendEvent(e)
            }
            let s = c.state; let ch = s?.choice
            steps.append(["op": o, "calls": take(), "visible": c.isVisible, "choice": ch.map { "\($0.refine),\($0.translate),\($0.ask),\($0.followup),\($0.clipboard),\($0.screenshot),\($0.model.rawValue),\($0.translationPolicy.rawValue)" } as Any? ?? NSNull(), "line": s.map { PU.Labels.characterLine($0) } as Any? ?? NSNull(), "footer": s.map { PU.Labels.footer($0) } as Any? ?? NSNull()]) }
        out.append(["layout": NSScreen.screens.first.map { $0.id / 10 } ?? 3, "steps": steps]) }
    var flows: [Any] = []; var r = Rng(s: 77)
    for _ in 0..<60 { let sizes = (0..<r.int(12)).map { _ in CGSize(width: Double(20 + r.int(200)), height: Double(10 + r.int(20))) }; let w: CGFloat? = r.bool(0.2) ? nil : CGFloat(100 + r.int(400)); let subs = sizes.map(Sub.init); let f = PU.FlowRow(spacing: 6); var v: Void = (); let p = ProposedViewSize(width: w); let s = f.sizeThatFits(proposal: p, subviews: subs, cache: &v); let b = CGRect(x: 7, y: 11, width: w ?? s.width, height: s.height); f.placeSubviews(in: b, proposal: p, subviews: subs, cache: &v)
        flows.append([j(w.map(Double.init)), sizes.map { [$0.width, $0.height] }, [s.width, s.height], subs.map { [$0.at.x, $0.at.y] }] as [Any]) }
    var whole = ["", "", ""]; for v in UInt32(0x21)...0x10FFFF { if let u = UnicodeScalar(v) { if let n = Character(u).wholeNumberValue, (1...3).contains(n) { whole[n - 1].unicodeScalars.append(u) } } }
    return ["sequences": out, "flows": flows, "whole": whole, "labels": TranslationPolicy.allCases.map { PU.Labels.label($0) }, "width": PU.Labels.width]
}

@MainActor func menu(_ settings: [UntypeUISettings]) -> Any {
    var seqs: [Any] = []
    for seq in 0..<30 { var r = Rng(s: UInt64(500 + seq)); calls = []; windowNumber = 0; UserDefaults.standard = UserDefaults(); NSApp.isActive = false; NSApp.windows = []
        let was = r.bool(), kept = r.bool(); if was { UserDefaults.standard.d["untype.windowDetached"] = true }; savedFrames = kept ? ["untype.detachedWindow"] : []
        let w = NSWindow(contentRect: .zero, styleMask: [.titled], backing: .buffered, defer: false); NSApp.windows = [w]
        let c = MB.UntypeMenuBarController(window: w, model: UntypeUIModel(settings: settings[0]), openTab: { log("tab \($0)") }, openSettings: { log("settings") })
        let created = take(); var steps: [Any] = []; let pop = c.popover; let b = NSStatusBar.system.item.button!
        for _ in 0..<20 { let o: [Any]
            switch r.int(9) {
            case 0: let n = r.bool(); o = ["launch", n]; c.presentAtLaunch(needsSetup: n)
            case 1: let n = r.bool(); o = ["recording", n]; c.setRecording(n)
            case 2: o = ["window"]; c.showWindow()
            case 3: o = ["closeRequest"]; c.handleCloseRequest()
            case 4, 5: let k = r.int(4); o = ["click", k == 0, k == 1]; let e = NSEvent(); e.type = k == 0 ? .rightMouseUp : .leftMouseUp; e.modifierFlags = k == 1 ? [.control] : []; NSApp.currentEvent = e; c.statusItemClicked(b)
            case 6: o = ["history"]; (pop.contentViewController as! NSHostingController<MB.UntypeMenuBarPanel>?)?.root.openHistory(); if pop.contentViewController == nil { log("none") }
            case 7: o = ["didClose"]; c.popoverDidClose(Notification(name: .init("x")))
            default: o = ["menuItems"]; c.openHistoryFromMenu(); c.openSettingsFromMenu()
            }
            steps.append(["op": o, "calls": take()]) }
        seqs.append(["was": was, "kept": kept, "created": created, "steps": steps]) }
    var panels: [Any] = []; let states = ["recording", "finalizing", "warm", "listening", "idle", "other"]
    for (i, s) in settings.enumerated() { let m = UntypeUIModel(settings: s); m.captureState = states[i % 6]; m.isRunning = i % 4 == 0; let p = MB.Panel(model: m, selectedTab: .operators)
        panels.append([m.captureState, m.isRunning, p.tab == .operators, p.stateLabel, "\(p.stateTone)", p.hotkeyHint, p.operatorEntries.map { "\($0.key.rawValue)|\($0.letter)|\($0.title)|\($0.detail)|\($0.isOn)" }, p.operatorsTabTitle, p.providerLine, p.overlayNote, p.summary, p.preferredColorScheme.map { "\($0)" } ?? "nil"] as [Any]) }
    let words = ["granted", "Not granted", "denied", "missing", "authorized", "OK", "not trusted", "trusted", "configured", "not configured", "active 12%", "muted by push-to-talk 3%", "silent 0%", "", "token", "ACTIVE MUTED"]
    let tones = words.map { [$0, "\(UntypeStatusToneMap.microphone($0))", "\(UntypeStatusToneMap.accessibility($0))", "\(UntypeStatusToneMap.credential($0))", "\(UntypeStatusToneMap.audio($0))"] }
    let waves = [(28, 0), (18, 0), (5, 3)].map { [$0.0, $0.1, OT.Wave(barCount: $0.0, seed: $0.1).bars.map { Double($0) }] as [Any] }
    return ["sequences": seqs, "panels": panels, "tones": tones, "waves": waves]
}

@MainActor func pane(_ settings: [UntypeUISettings]) -> Any {
    var seqs: [Any] = []; let panes = UntypeSettingsPane.allCases
    for seq in 0..<30 { var r = Rng(s: UInt64(700 + seq)); calls = []; let store = PA.UntypePaneScrollStore(); let co = PA.UntypePaneScrollMemory.Coordinator(memory: store)
        let root = NSView(frame: .zero), leaf = NSView(frame: .zero); leaf.superview = root; let sv = NSScrollView(frame: .zero); sv.documentView = NSView(frame: .zero); sv.contentView.bounds.size.height = 500
        var steps: [Any] = []
        for _ in 0..<30 { let o: [Any]
            switch r.int(8) {
            case 0...3: let p = r.pick(panes); o = ["pane", p.rawValue]; co.paneChanged(to: p, from: leaf)
            case 4: let y = Double(r.int(900)); o = ["scrolled", y]; sv.contentView.bounds.origin.y = y
            case 5: let h = Double(r.int(1500)); o = ["height", h]; sv.documentView!.bounds.size.height = h
            case 6: if r.bool() { o = ["attach"]; root.subviews = [NSView(frame: .zero), sv, NSView(frame: .zero)] } else { o = ["reset"]; store.reset(); PA.UntypePaneScrollMemory.Coordinator.scrollToTop(in: root) }
            default: o = ["drain"]; drain() }
            steps.append(["op": o, "calls": take(), "offsets": panes.map { j(store.offset(for: $0).map(Double.init)) }]) }
        drain(); _ = take(); seqs.append(steps) }
    calls = []; windowNumber = 0; NSApp.isActive = false; savedFrames = []; let m = UntypeUIModel(settings: settings[0]); let c = PA.UntypeSettingsWindowController(model: m)
    c.show(tab: nil); c.show(tab: "speech"); c.windowWillClose(Notification(name: .init("x"))); c.show(tab: "prompts")
    let list = panes.map { [$0.rawValue, $0.title, $0.symbol, "\($0.color)", $0.summary, $0.locksWhileSessionActive] as [Any] }
    return ["sequences": seqs, "window": take(), "panes": list, "groups": UntypeSettingsPane.groups.map { $0.map(\.rawValue) }, "form": UntypeSettingsPane.formPanes.map(\.rawValue)]
}

@MainActor func settingsRules(_ settings: [UntypeUISettings]) -> Any {
    var rows: [Any] = []
    for (i, s) in settings.enumerated() { let m = UntypeUIModel(settings: s); m.hotkeyMonitorStatus = ["disabled", "listening"][i % 2]; let v = SE.Rules(model: m)
        let p = v.patch(for: \.provider, value: ["google", "soniox", "elevenlabs", "nope"][i % 4])
        rows.append([v.hotkeyStatus, v.selectionHotkeyCaption, v.speechProviderCaption, v.alternativeLLMCaption, v.alternative2LLMCaption, v.vc, v.ex, v.mute, v.folder, v.silence, v.position, v.meetingAudioSources, j(p.provider), j(p.model), v.languagesBinding.wrappedValue] as [Any]) }
    let langs = ["el, en", "el,,en", "", ",", " a ,b"].map { t -> [Any] in let m = UntypeUIModel(settings: settings[0]); let parts = t.split(separator: ",").map { String($0) }; _ = m; return [t, parts] }
    let options = ["", "ollama", "openai", "azure-openai", "zzz"].map { [$0, SE.options($0)] as [Any] }
    return ["rows": rows, "languages": langs, "options": options, "captions": [SE.Rules.c869, SE.Rules.c935, SE.Rules.c965]]
}

@MainActor func prompts() throws -> Any {
    var seqs: [Any] = []; let names = PromptFileStore.descriptors.map(\.name)
    for seq in 0..<12 { var r = Rng(s: UInt64(800 + seq)); let dir = FileManager.default.temporaryDirectory.appendingPathComponent("uistate-prompts-\(seq)"); try? FileManager.default.removeItem(at: dir)
        let store = PromptFileStore(directory: dir); let m = UntypeUIModel(settings: .default); m.promptStore = store; let e = PE.Editor(model: m); var steps: [Any] = []
        for k in 0..<40 { let o: [Any]; let file = r.pick(names)
            switch k == 0 ? 0 : r.int(11) {
            case 0: o = ["load"]; e.loadAll()
            case 1: o = ["reload"]; e.reloadFromDisk()
            case 2, 3: o = ["select", file]; e.selection = file
            case 4, 5: let t = r.pick(["", "hi {{x}}", "e\u{301}", "\u{e9}", String(repeating: "a", count: 3000)]); o = ["type", t]; e.draftBinding(e.selection).wrappedValue = t
            case 6: o = ["save"]; e.saveIt()
            case 7: o = ["reset"]; e.reset()
            case 8: o = ["revert"]; e.revert()
            case 9: let n = r.pick([file, e.selection]); let t = r.pick(["disk text", "\u{e9}"]); o = ["disk", n, t]; if let d = PromptFileStore.descriptor(named: n) { try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true); try? t.write(to: store.url(for: d), atomically: true, encoding: .utf8) }
            default: let b = r.bool(); o = ["block", b]; try? FileManager.default.removeItem(at: dir); if b { try? "x".write(to: dir, atomically: true, encoding: .utf8) } }
            let f = e.descriptor; let s = e.statusText(file: f, problem: PromptFileStore.validationError(e.drafts[f.name] ?? "", for: f))
            steps.append(["op": o, "file": f.name, "status": [s.0, s.1.replacingOccurrences(of: dir.path, with: "$DIR")], "flags": e.flags, "draft": e.drafts[f.name] ?? "", "saved": e.saved[f.name] ?? "", "last": j(e.lastSavedName)]) }
        try? FileManager.default.removeItem(at: dir); seqs.append(steps) }
    let e = PE.Editor(model: UntypeUIModel(settings: .default))
    return ["sequences": seqs, "files": PromptFileStore.descriptors.map { [$0.name, e.shortTitle($0), e.constraintNote($0)] }]
}

@MainActor func root(_ settings: [UntypeUISettings]) -> Any {
    let events = ["diagnostic.WARNING: x", "error in soniox", "Audio capture started", "mic", "PTT pressed", "hotkey push", "protocol operator", "Section done", "llm call", "STT", "plain", "ΠΡΟΒΛΗΜΑ", "ElevenLabs Provider"]
    var rows: [Any] = []
    for (i, s) in settings.enumerated() { let m = UntypeUIModel(settings: s); UntypeOnboardingView.skipped = i % 5 == 0; var v = RO.Root(model: m); v.evaluateOnboarding(); let a = v.showOnboarding; v.showOnboarding = true; v.evaluateOnboarding(); let b = v.showOnboarding; let o = RO.Onboarding(model: m)
        rows.append([i % 5 == 0, a, b, RO.needsSetup(s), v.appearanceIcon, s.appearance.capitalized, v.outputSymbol, v.outputLabel, "\(v.outputTone)", v.permissionLabel, "\(v.permissionTone)", o.hotkeyTokens, o.footerSummary, o.primaryActionTitle, j(o.primaryActionURL?.absoluteString)] as [Any]) }
    let v = RO.Root(model: UntypeUIModel(settings: settings[0]))
    let filters = ["all", "warnings", "provider", "audio", "hotkey", "protocol", "zzz"].map { [$0, v.filteredEvents(events, filter: $0)] as [Any] }
    func color(_ c: Color) -> String { c == UntypeDesignTokens.recordingRed ? "recording" : c == UntypeDesignTokens.warnGold ? "warn" : c == UntypeDesignTokens.accentAmber ? "accent" : "nil" }
    let lines = events.map { [$0, color(v.eventLineColor($0))] }, hist = ["Warned", "issue", "error", "closed", "DONE", "recorded", "live", ""].map { [$0, color(v.historyStatusColor($0))] }
    // Credentials
    var creds: [Any] = []; let keys = RO.Credentials.allKeys
    for seq in 0..<20 { var r = Rng(s: UInt64(1000 + seq)); calls = []; let m = UntypeUIModel(settings: settings[0]); for k in keys where r.bool(0.4) { m.credentials[k] = r.pick(["old", "", "e\u{301}"]) }; m.saveError = r.bool(0.3) ? UntypeError.invalidConfiguration("cannot write") : nil
        let e = RO.Credentials(model: m, onDismiss: { log("dismiss") }); e.load(); var steps: [Any] = []
        for _ in 0..<8 { if r.bool(0.7) { let k = r.pick(keys), t = r.pick(["new", "", "\u{e9}", "old"]); e.setValue(k, t); steps.append(["set", k, t, e.hasChanges, e.changedSummary] as [Any]) } else { e.save(); steps.append(["save", take(), j(e.errorMessage)] as [Any]) } }
        creds.append(["values": m.credentials, "fails": m.saveError != nil, "steps": steps]) }
    let fields = (RO.Credentials.speechFields + RO.Credentials.llmFields).map { [$0.key, $0.label, $0.secret, $0.hint] as [Any] }
    return ["rows": rows, "events": events, "filters": filters, "lines": lines, "history": hist, "credentials": creds, "fields": fields, "choices": RO.Root.eventsFilterChoices.map { [$0.label, $0.value] }]
}

@MainActor func other() -> Any {
    var a: [Any] = []; for i in 0..<4 { let s = AssistantStub(hasMeeting: i & 1 == 1, isRecording: i & 2 == 2, meetingName: "budget"); let v = OT.Assistant(model: s); a.append([s.hasMeeting, s.isRecording, v.headerText, v.emptyText] as [Any]) }
    let catalog = try! JSONDecoder().decode(MeetingAssistantCatalog.self, from: Data(#"{"providers":[{"id":"a","name":"A","configured":true,"models":[{"id":"m1","name":"m1"},{"id":"m2","name":"Two"}]},{"id":"b","name":"B","configured":false,"models":[{"id":"m1","name":"One"}]}]}"#.utf8))
    var picks: [Any] = []; var r = Rng(s: 55)
    for _ in 0..<20 { var stub = PickerStub(choice: nil, catalog: r.bool(0.7) ? catalog : nil); var steps: [Any] = []; let had = stub.catalog != nil; var p = OT.Picker(model: stub)
        for _ in 0..<10 { switch r.int(3) {
            case 0: let c = MeetingAssistantSettings.Choice(provider: r.pick(["a", "b", "c"]), model: r.pick(["m1", "m2"])); stub.choice = c; p.model = stub; let old = p.provider; p.syncFromChoice(); if p.provider != old { p.providerChanged() }; steps.append(["sync", c.provider, c.model, p.provider, p.modelID, p.isCurrent] as [Any])
            case 1: let n = r.pick(["a", "b", ""]); let old = p.provider; p.provider = n; if old != n { p.providerChanged() }; steps.append(["provider", n, "", p.provider, p.modelID, p.isCurrent] as [Any])
            default: let n = r.pick(["m1", "m2", ""]); p.modelID = n; steps.append(["model", n, "", p.provider, p.modelID, p.isCurrent] as [Any]) } }
        picks.append([had, steps] as [Any]) }
    var tr: [Any] = []
    for seq in 0..<120 { var r = Rng(s: UInt64(1200 + seq)); let f = MeetingTranscriptFeed(); var ops: [Any] = []
        if r.bool(0.8) { f.begin(meetingName: "sync-1"); ops.append(["begin"]) }
        for _ in 0..<r.int(6) { switch r.int(6) {
            case 0: let s = r.pick([MeetingSide.you, .call]), p = r.bool(); f.setPaused(p, side: s); ops.append(["pause", s.rawValue, p] as [Any])
            case 1: f.add(MeetingSegment(startMs: 1000, endMs: 2000, side: .you, speaker: nil, language: nil, text: "hello", english: nil)); ops.append(["add"])
            case 2: f.clear(); ops.append(["clear"])
            case 3: f.end(); ops.append(["end"])
            default: f.setInProgress("words", side: .call); ops.append(["progress"]) } }
        let ch = r.pick(TranscriptionChannel.allCases); let v = OT.Transcript(feed: f, channelValue: ch.rawValue)
        tr.append([ops, ch.rawValue, v.emptyText, v.statusText, j(v.pausableSide?.rawValue)] as [Any]) }
    var up: [Any] = []; let rel = UntypeRelease(tag: "v0.1.0-build.112", version: "0.1.0", build: 112, notes: "", page: URL(string: "https://x")!, archive: URL(string: "https://x/a.zip")!, archiveName: "a.zip", checksums: URL(string: "https://x/s")!)
    for (n, p) in [("idle", UntypeUpdateModel.Phase.idle), ("checking", .checking), ("upToDate", .upToDate), ("available", .available), ("installing", .installing("Downloading")), ("failed", .failed("bad"))] { for can in [true, false] { for has in [true, false] { up.append([n, can, has, OT.Update(model: UpdateStub(canUpdate: can, phase: p, release: has ? rel : nil)).statusText] as [Any]) } } }
    let md = ["plain", "**bold** and *it* `code`", "a [link](https://x.y/z?a=1) b", "- list\n- two  \n# not head", "***both***", "~~gone~~ end", "2 * 3 * 4", "<b>x</b>", "", "line\n\nline", "Γειά **σου** 👋", "[bad](", "\\*esc\\*", "`a` **b `c`**", "https://auto.link x"]
    let rendered = md.map { t -> [Any] in var runs: [[Any]] = []; let s = UntypeMac.UntypeAssistantView.rendered(t)
        for x in s.runs { let i = Int(x.inlinePresentationIntent?.rawValue ?? 0), l = x.link?.absoluteString, q = String(s[x.range].characters); if let last = runs.last, last[1] as! Int == i, (last[2] as? String) == l { runs[runs.count - 1][0] = (last[0] as! String) + q } else { runs.append([q, i, j(l)]) } }
        return [t, runs] }
    return ["assistant": a, "pickers": picks, "transcript": tr, "update": up, "rendered": rendered]
}

@MainActor func settle() async { for _ in 0..<200 { await _Concurrency.Task.yield() } }

@MainActor func digest() async throws -> Any {
    let fm = FileManager.default; var seqs: [Any] = []
    let bin = fm.temporaryDirectory.appendingPathComponent("uistate-tool"); try "#!/bin/sh\n".write(to: bin, atomically: true, encoding: .utf8); try fm.setAttributes([.posixPermissions: 0o755], ofItemAtPath: bin.path)
    let env = URL(fileURLWithPath: ProcessInfo.processInfo.environment["CFFIXED_USER_HOME"]!).appendingPathComponent(".tool-agents/untype/.env"); try fm.createDirectory(at: env.deletingLastPathComponent(), withIntermediateDirectories: true)
    setenv("SONIOX_API_KEY", "x", 1); let llm = try ConfigResolver().resolve(argv: ["--no-refine"]).llm; unsetenv("SONIOX_API_KEY")
    for seq in 0..<40 {
        var r = Rng(s: UInt64(1500 + seq)); calls = []; Timer.live = []; DI.Work.open = []
        let lib = fm.temporaryDirectory.appendingPathComponent("uistate-lib"); try? fm.removeItem(at: lib); try fm.createDirectory(at: lib, withIntermediateDirectories: true)
        // Folders: v0 done with page, v1 transcribed only, v2 stopped with an error
        for (i, stage) in ["done", "transcribed", "analyzed"].enumerated() { let f = lib.appendingPathComponent("recording-2026-12-01-10-0\(i)"); try fm.createDirectory(at: f, withIntermediateDirectories: true)
            let err = i == 2 ? #","error":"no net""# : ""
            try #"{"request":{"url":"https://youtu.be/aaaaaaaaaa\#(i)","docx":false,"output":"digest"},"stage":"\#(stage)"\#(err),"device":"mac","started":"2026-12-0\#(i + 1)T10:00:00Z","updated":"2026-12-0\#(i + 1)T11:00:00Z"}"#.write(to: f.appendingPathComponent("recording-2026-12-01-10-0\(i).video.json"), atomically: true, encoding: .utf8)
            if i == 0 { try "x".write(to: f.appendingPathComponent("recording-2026-12-01-10-00.digest.html"), atomically: true, encoding: .utf8); try "x".write(to: f.appendingPathComponent("recording-2026-12-01-10-00.full-transcript.html"), atomically: true, encoding: .utf8) } }
        let full = "UNTYPE_VIDEO_LIBRARY=\(lib.path)\nUNTYPE_YTDLP_PATH=\(bin.path)\nUNTYPE_FFMPEG_PATH=\(bin.path)\nUNTYPE_DENO_PATH=\(bin.path)\nSONIOX_API_KEY=\(seq % 2 == 0 ? "k" : "")\n"
        func setEnv(_ on: Bool) { try! (on ? full : "A=b\n").write(to: env, atomically: true, encoding: .utf8) }
        setEnv(true)
        let m = DI.VideoDigestModel(); m.onEvent = { log("event \($0)") }; let view = DI.Rules(model: m); var steps: [Any] = []; var results: [String] = []
        let all = VideoDigestEntry.all(in: lib).sorted { $0.folder.lastPathComponent < $1.folder.lastPathComponent }
        var made = 0
        for k in 0..<30 { let o: [Any]
            switch k == 0 ? 0 : r.int(22) {
            case 0: let mode = r.pick(["ok", "ok", "none", "throws"]); o = ["llm", mode]; m.llmConfig = mode == "none" ? nil : mode == "ok" ? { llm } : { throw UntypeError.invalidConfiguration("no key") }
            case 1: o = ["start"]; m.start()
            case 2: o = ["refresh"]; m.refresh()
            case 3, 4, 5: let a = r.pick(["https://www.youtube.com/watch?v=dQw4w9WgXcQ", " https://youtu.be/dQw4w9WgXcQ \n", "nonsense"]); let l = r.pick(["", "Greek"]); let d = r.bool(), t = r.pick(VideoDigestOutput.allCases); o = ["window", a, l, d, t.rawValue]; m.address = a; m.language = l; m.docx = d; m.output = t; m.startFromWindow()
            case 6: let i = r.int(3); o = ["resume", i]; m.resume(all[i])
            case 7: let i = r.int(3), t = r.pick([VideoDigestOutput.digest, .transcript]); o = ["add", i, t.rawValue]; m.add(t, to: all[i])
            case 8: let n = 1 + r.int(2); o = ["inbox", n]; let q = lib.appendingPathComponent("Requests"); try fm.createDirectory(at: q, withIntermediateDirectories: true); for _ in 0..<n { made += 1; try #"{"id":"r\#(made)","url":"https://youtu.be/bbbbbbbbbb\#(made % 10)","docx":true,"output":"transcript","requestedAt":"2026-12-01T10:00:00Z","from":"iPhone"}"#.write(to: q.appendingPathComponent("r\(made).json"), atomically: true, encoding: .utf8) }; for t in Timer.live { t.block(t) }
            case 9...12: let ok = r.bool(0.7), i = r.int(2), f = r.int(3); o = ["finish", i, ok, f]; if i < DI.Work.open.count { let w = DI.Work.open.remove(at: i); if ok { w.c.resume(returning: try VideoDigestFolder(url: lib.appendingPathComponent("recording-2026-12-01-10-0\(f)"))) } else { w.c.resume(throwing: VideoDigestError.source("yt-dlp: gone")) } }
            case 13: o = ["progress"]; DI.Work.open.first?.progress?("Half way")
            case 14: o = ["pipelineEvent"]; DI.Work.open.first?.event("counted 3")
            case 15: o = ["transcribe"]; let u = "https://youtu.be/cccccccccc1"; _Concurrency.Task { do { results.append("ok " + (try await m.transcribe(u)).lastPathComponent) } catch { results.append("error " + error.localizedDescription) } }
            case 16: let b = r.bool(0.7); o = ["env", b]; setEnv(b)
            case 17: let i = r.int(3); o = ["talk", i]; m.talk(about: all[i])
            case 18: o = ["agent"]; m.talkToAgent()
            case 19: let b = r.bool(); o = ["dictating", b]; m.dictating = b
            case 20: o = ["deleteMissing"]; m.delete(VideoDigestEntry(folder: lib.appendingPathComponent("gone"), title: "Gone", stage: .done, error: nil, updated: Date(timeIntervalSince1970: 0), html: nil, transcriptHTML: nil, output: .digest))
            default: o = ["library"]; log("library \(m.library()?.lastPathComponent ?? "nil")") }
            let now: [Any] = [j(m.running), m.waiting]
            await settle()
            func clean(_ s: String) -> String { s.replacingOccurrences(of: lib.path, with: "$LIB").replacingOccurrences(of: bin.path, with: "$BIN") }
            func names(_ d: String) -> [String] { ((try? fm.contentsOfDirectory(atPath: lib.appendingPathComponent("Requests/" + d).path)) ?? []).filter { $0.hasSuffix("json") }.sorted() }
            steps.append(["op": o, "now": now, "calls": take().map(clean), "running": j(m.running), "progress": m.progress, "waiting": m.waiting, "problem": j(m.problem.map(clean)), "address": m.address, "entries": m.entries.map { $0.folder.lastPathComponent }, "open": DI.Work.open.count, "line": view.progress, "results": results.map(clean), "done": names("done"), "failed": names("failed"), "timers": Timer.live.map(\.interval), "canStart": m.canStart,
                "talk": m.talkWindow.map { [j($0.model.entry?.folder.lastPathComponent), j($0.model.library?.lastPathComponent), $0.model.dictating, $0.model.wantsDocx()] as [Any] } as Any? ?? NSNull()]) }
        for w in DI.Work.open { w.c.resume(throwing: CancellationError()) }; await settle()
        seqs.append(steps) }
    var statuses: [Any] = []
    for (i, st) in [VideoDigestStage2.started, .transcribed, .analyzed, .done].enumerated() { for e in [nil, "bad"] as [String?] { for h in [false, true] { let en = VideoDigestEntry(folder: URL(fileURLWithPath: "/x"), title: "T", stage: st, error: e, updated: Date(timeIntervalSince1970: 0), html: h ? URL(fileURLWithPath: "/x/a.html") : nil, transcriptHTML: nil, output: .digest); statuses.append([st.rawValue, j(e), h, DI.Rules(model: DI.VideoDigestModel()).status(en)] as [Any]) } }; _ = i }
    let sizes = [0, 1, 999, 1000, 1234567, 734003200, 5368709120].map { [$0, ByteCountFormatter.string(fromByteCount: Int64($0), countStyle: .file)] as [Any] }
    var dates: [Any] = []; for loc in ["en_US", "en_GB", "el_GR", "en_GR", "de_DE", "fr_FR", "ja_JP", "ar_EG", "en_US@hours=h23"] { for t in [1_790_000_000.0, 1_798_000_123.0, 0] { for z in ["Europe/Athens", "America/New_York"] { var f = Date.FormatStyle(date: .abbreviated, time: .shortened, locale: Locale(identifier: loc)); f.timeZone = TimeZone(identifier: z)!; dates.append([loc, t, z, Date(timeIntervalSince1970: t).formatted(f)] as [Any]) } } }
    return ["sequences": seqs, "status": statuses, "sizes": sizes, "dates": dates]
}
typealias VideoDigestStage2 = VideoDigestJob.Stage

func talkStatus() -> Any { MainActor.assumeIsolated {
    var out: [Any] = []
    for (n, s) in [("idle", VideoConversation.State.idle), ("connecting", .connecting), ("listening", .listening), ("ended", .ended(nil)), ("endedWhy", .ended("lost"))] { for k in 0..<8 { let c = Convo(state: s, muted: k & 1 == 1, onDemand: k & 2 == 2, speaking: k & 4 == 4); let t = TA.Turns(conversation: c, level: 0, removesEcho: true); let col = t.color; out.append([n, c.muted, c.onDemand, c.speaking, t.status, col == .orange ? "Orange" : col == .green ? "Green" : col == .yellow ? "Yellow" : "Secondary"] as [Any]) } }
    return out } }

@MainActor func talk() async throws -> Any {
    let fm = FileManager.default; let home = URL(fileURLWithPath: ProcessInfo.processInfo.environment["CFFIXED_USER_HOME"]!); let env = home.appendingPathComponent(".tool-agents/untype/.env")
    let lib = fm.temporaryDirectory.appendingPathComponent("uistate-talk"); try? fm.removeItem(at: lib)
    for i in 0..<2 { let f = lib.appendingPathComponent("recording-2026-12-02-10-0\(i)"); try fm.createDirectory(at: f, withIntermediateDirectories: true)
        try #"{"side":"call","startMs":0,"endMs":4000,"text":"Hello there number \#(i)"}"#.write(to: f.appendingPathComponent("recording-2026-12-02-10-0\(i).segments.jsonl"), atomically: true, encoding: .utf8) }
    func entry(_ i: Int) -> VideoDigestEntry { VideoDigestEntry(folder: lib.appendingPathComponent("recording-2026-12-02-10-0\(i)"), title: "Video \(i)", stage: .done, error: nil, updated: Date(timeIntervalSince1970: 0), html: nil, transcriptHTML: nil, output: .digest) }
    let conv = lib.appendingPathComponent("recording-2026-12-02-10-01/recording-2026-12-02-10-01.conversations"); try fm.createDirectory(at: conv, withIntermediateDirectories: true)
    try #"{"provider":"gemini","model":"m","started":"2026-12-01T10:00:00Z","turns":[{"id":0,"role":"user","text":"hi","at":"2026-12-01T10:00:05Z"}]}"#.write(to: conv.appendingPathComponent("20261201-100000.json"), atomically: true, encoding: .utf8)
    try "<html>".write(to: conv.appendingPathComponent("20261201-100000-document-1.html"), atomically: true, encoding: .utf8)
    let base = "UNTYPE_VIDEO_TALK_PROVIDER=azure\nUNTYPE_VIDEO_TALK_AZURE_ENDPOINT=https://127.0.0.1:9\nUNTYPE_VIDEO_TALK_AZURE_DEPLOYMENT=d\nUNTYPE_VIDEO_TALK_AZURE_TRANSCRIPTION_DEPLOYMENT=t\nUNTYPE_VIDEO_TALK_AZURE_API_KEY=k\nTAVILY_API_KEY=t\nUNTYPE_WEB_SEARCH_RESULTS=5\nUNTYPE_WEB_SEARCH_CONTENTS=2\nUNTYPE_WEB_SEARCH_CONTENT_CHARACTERS=4000\n"
    try fm.createDirectory(at: env.deletingLastPathComponent(), withIntermediateDirectories: true)
    func put(_ s: String) throws { try s.write(to: env, atomically: true, encoding: .utf8) }
    try put(""); calls = []; UserDefaults.standard = UserDefaults(); UserDefaults.standard.d["untype.videoTalk.onDemand"] = true
    let m = TA.VideoTalkModel(); m.onEvent = { log("event \($0)") }; var steps: [Any] = []
    func snap(_ name: String) { steps.append(["op": name, "calls": take().map { $0.replacingOccurrences(of: lib.path, with: "$LIB") }, "title": m.title, "provider": j(m.provider?.rawValue), "numbers": [m.results, m.contents, m.characters], "problem": j(m.problem), "earlier": m.earlier.map { $0.file.lastPathComponent }, "documents": m.earlierDocuments.map(\.lastPathComponent), "reading": m.reading != nil, "onDemand": m.onDemand, "level": Double(m.level), "echo": m.removesEcho, "conversation": j(m.conversation.map { "\($0.state)" }), "turns": m.conversation?.turns.count ?? -1, "talking": m.isTalking, "env": (try? DotenvEditor.read(env))?["UNTYPE_VIDEO_TALK_PROVIDER"] as Any? ?? NSNull()]) }
    snap("new"); m.start(); snap("startNothing")
    m.open(entry(0)); snap("open0"); m.start(); snap("startUnset")
    m.provider = .gemini; snap("gemini"); m.provider = .gemini; m.start(); snap("startMissing")
    try put(base); m.open(entry(0)); snap("open0again")
    m.results = 50; m.applySearch(); m.start(); snap("startBadNumbers"); m.results = 5
    m.onDemand = false; m.dictating = true; snap("demand")
    func run(_ n: String) async { snap(n + "Now"); for _ in 0..<600 { await settle(); if let s = m.conversation?.state, case .ended = s { break }; try? await _Concurrency.Task.sleep(nanoseconds: 50_000_000) }; await settle(); TA.LiveVoiceMacAudio.last?.onLevel?(0.25); await settle(); snap(n + "Ended") }
    m.start(); await run("start")
    m.applySearch(); m.contents = 9; m.applySearch(); snap("badContents"); m.contents = 2; m.applySearch(); snap("goodContents")
    m.end(); snap("end")
    m.open(entry(1)); snap("open1"); m.reading = m.earlier.first; snap("reading"); m.start(continuing: m.reading); await run("continue")
    m.openAgent(library: lib); snap("agent"); m.start(); snap("agentNoTranscribe"); m.transcribe = { _ in throw CancellationError() }; m.start(); await run("agentStart"); m.openAgent(library: lib); snap("agentAgain")
    try fm.removeItem(at: lib); return ["steps": steps, "status": talkStatus()]
}

@main struct Main {
    @MainActor static func main() async throws {
        let which = CommandLine.arguments[1]; let s = settingsList(); var out: Any
        switch which {
        case "overlay": out = await overlay(s)
        case "small": out = ["settings": s.map { enc($0) }, "caret": caret(), "push": push(s), "menu": menu(s), "pane": pane(s), "rules": settingsRules(s), "prompts": try prompts(), "root": root(s), "other": other(), "home": NSHomeDirectory()] as [String: Any]
        case "digest": out = try await digest()
        default: out = try await talk() }
        try JSONSerialization.data(withJSONObject: out, options: [.sortedKeys]).write(to: URL(fileURLWithPath: CommandLine.arguments[2]))
    }
}
