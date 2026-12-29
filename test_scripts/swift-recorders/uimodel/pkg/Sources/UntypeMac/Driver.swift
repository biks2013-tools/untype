import AppKit
import Combine
import Foundation
import UntypeCore

public enum RecDriver {
    public static func start(cases: String, output: String) {
        Task { @MainActor in
            let all = try! JSONSerialization.jsonObject(with: Data(contentsOf: URL(fileURLWithPath: cases))) as! [J]
            var results: [Any] = []
            for c in all { results.append(await run(c)) }
            let data = try! JSONSerialization.data(withJSONObject: results, options: [.sortedKeys, .withoutEscapingSlashes])
            try! data.write(to: URL(fileURLWithPath: output))
            exit(0)
        }
    }

    @MainActor static func settle() async {
        var quiet = 0
        var last = -1
        var still = 0
        while true {
            await withCheckedContinuation { c in DispatchQueue.main.async { c.resume() } }
            let (busy, epoch) = Rec.sync { (Rec.busy, Rec.epoch) }
            if epoch != last { last = epoch; quiet = 0; still = 0; continue }
            if busy == 0 { quiet += 1; if quiet >= 4 { return } } else {
                still += 1
                if still > 300 { return }
                try? await Task.sleep(nanoseconds: 500_000)
            }
        }
    }

    @MainActor static func advance(_ s: Double) async {
        let target = RecClock.time + s
        while true {
            await settle()
            let next: (Double, Int, () -> Void)? = Rec.sync {
                guard let i = RecClock.sleepers.indices.min(by: { (RecClock.sleepers[$0].0, RecClock.sleepers[$0].1) < (RecClock.sleepers[$1].0, RecClock.sleepers[$1].1) }), RecClock.sleepers[i].0 <= target + 1e-9 else { return nil }
                return RecClock.sleepers.remove(at: i)
            }
            guard let next else { break }
            Rec.sync { RecClock.time = max(RecClock.time, next.0) }
            next.2()
        }
        Rec.sync { RecClock.time = target }
    }

    static func patch(_ p: J) -> UntypeUISettingsPatch {
        var r = UntypeUISettingsPatch()
        func s(_ k: String) -> String? { p[k] as? String }
        func b(_ k: String) -> Bool? { p[k] as? Bool }
        r.provider = s("provider"); r.model = s("model"); r.languages = p["languages"] as? [String]; r.sampleRate = p["sampleRate"] as? Int
        r.quickClose = b("quickClose"); r.refine = b("refine"); r.translate = b("translate"); r.clipboard = b("clipboard"); r.focusedInput = b("focusedInput")
        r.ask = b("ask"); r.followup = b("followup"); r.selection = b("selection"); r.alternative = b("alternative"); r.screenshot = b("screenshot"); r.windowText = b("windowText")
        r.selectionRole = s("selectionRole"); r.perTurnOperators = p["perTurnOperators"] as? [String]; r.translationPolicy = s("translationPolicy")
        r.llmEnabled = b("llmEnabled"); r.llmProvider = s("llmProvider"); r.llmModel = s("llmModel")
        r.altLlmProvider = s("altLlmProvider"); r.altLlmModel = s("altLlmModel"); r.alt2LlmProvider = s("alt2LlmProvider"); r.alt2LlmModel = s("alt2LlmModel")
        r.hotkeyEnabled = b("hotkeyEnabled"); r.hotkey = s("hotkey"); r.selectionHotkeyEnabled = b("selectionHotkeyEnabled")
        r.overlayAlwaysVisible = b("overlayAlwaysVisible"); r.experimentalOperators = b("experimentalOperators"); r.appearance = s("appearance"); r.compactWindow = b("compactWindow")
        r.selectedMonitorTab = s("selectedMonitorTab"); r.windowWidth = (p["windowWidth"] as? NSNumber)?.doubleValue
        if let v = p["handsFree"] as? J { r.handsFree = HandsFreePreferences(userPunctuates: v["user"] as? Bool, periodAfterPause: v["pause"] as? Bool) }
        if let v = p["voiceFilter"] as? Bool { r.voiceFilter = VoiceFilterPreferences(enabled: v) }
        if let v = p["balance"] as? NSNumber { r.balanceAlert = BalanceAlertPreferences(thresholdUsd: v.doubleValue) }
        if let v = p["meeting"] as? J { r.meeting = meeting(v, MeetingPreferences()) }
        return r
    }
    static func meeting(_ v: J, _ from: MeetingPreferences) -> MeetingPreferences {
        var m = from
        m.folder = Rec.home + "/meetings"
        if let x = v["calendar"] as? String { m.calendarCommand = x }
        if let x = v["mute"] as? Bool { m.muteWhileDictating = x }
        if let x = v["onlyMe"] as? Bool { m.onlyMyVoice = x }
        if let x = v["notes"] as? Bool { m.appleNotes = x }
        if let x = v["language"] as? String { m.language = x }
        if let x = v["silence"] as? Int { m.silenceMinutes = x }
        return m
    }

    @MainActor static func snapshot(_ m: UntypeUIModel) -> [String: String] {
        let e = JSONEncoder(); e.outputFormatting = [.sortedKeys, .withoutEscapingSlashes]
        var settings = try! JSONSerialization.jsonObject(with: e.encode(m.settings)) as! J
        settings["microphoneStatus"] = nil; settings["accessibilityStatus"] = nil
        let text = String(data: try! JSONSerialization.data(withJSONObject: settings, options: [.sortedKeys, .withoutEscapingSlashes]), encoding: .utf8)!
        let turns = m.timeline.turns.map { t in "\(t.id) \(t.sealed) " + t.bubbles.map { "\($0.id) \($0.kind.rawValue) \($0.label) \($0.status) \($0.text)" }.joined(separator: " / ") }
        let checks = LLMSlot.allCases.compactMap { s in m.languageModelChecks[s].map { "\(s.rawValue)=\($0.settingsKey):\($0.outcome.map(LLMConnectionCheck.summary) ?? "nil")" } }
        return [
            "settings": text, "session": m.sessionState, "capture": m.captureState, "latest": m.latestTranscript,
            "timeline": (turns + [m.timeline.partial.map { "\($0.id) \($0.status) \($0.text)" } ?? "-"]).joined(separator: "\n"),
            "events": "\(m.events.count)", "running": "\(m.isRunning)", "pressed": "\(m.hotkeyPressed)", "monitor": m.hotkeyMonitorStatus, "audio": m.audioStatus,
            "prompts": "\(m.promptRevision)", "tab": m.settingsTab, "recording": "\(m.meetingRecording)", "busy": "\(m.meetingBusy)", "folder": m.lastMeetingFolder?.path ?? "nil",
            "calendar": m.calendarStatus, "handsFree": "\(m.hotkeyHandsFree)", "learning": "\(m.voiceLearnPending)", "voice": m.voiceSample.map { "\($0.pcm.count)@\($0.sampleRate)" } ?? "nil", "voiceStatus": m.voiceLearnStatus,
            "dictionary": m.dictionary.entries.map { "\($0.term)=\($0.heardAs.joined(separator: ","))" }.joined(separator: ";"), "dictionaryStatus": m.dictionaryStatus, "teaching": m.dictionaryTeaching ?? "nil",
            "balance": m.balanceStatus, "checking": "\(m.balanceChecking)", "checks": checks.joined(separator: ";"), "deployment": m.primaryDeploymentNote ?? "nil",
            "reshape": "\(m.canReshapeSession)", "button": m.primarySessionButtonTitle, "updateBusy": m.updateBusyReason ?? "nil", "problems": m.llmSetupProblems.map { "\($0.slot.rawValue) \($0.provider) \($0.reason)" }.joined(separator: ";"),
            "gate": m.microphoneWaveform == nil ? "nil" : "\(m.hotkeySessionControl!.isOpen())",
            "feed": "\(m.transcriptFeed.lines.map { $0.segment.text }) \(m.transcriptFeed.isRecording) \(m.transcriptFeed.attachments.count) \(m.transcriptFeed.attachNote ?? "nil") \(m.transcriptFeed.accountWarning ?? "nil") \(m.transcriptFeed.paused.map(\.rawValue).sorted()) \(m.transcriptFeed.inProgress.map { "\($0.key.rawValue)=\($0.value)" }.sorted()) \(m.transcriptFeed.meetingFolder?.path ?? "nil") \(m.transcriptFeed.meetingName)",
            "assistant": "\(m.assistant.hasMeeting) \(m.assistant.isRecording) \(m.assistant.meetingName)"
        ].mapValues { $0.replacingOccurrences(of: Rec.home, with: "<home>") }
    }

    @MainActor static func run(_ c: J) async -> Any {
        let fm = FileManager.default
        let home = fm.untypeHomeDirectory
        for f in (try? fm.contentsOfDirectory(atPath: home.path)) ?? [] { try? fm.removeItem(at: home.appendingPathComponent(f)) }
        let dir = home.appendingPathComponent(".tool-agents/untype")
        try! fm.createDirectory(at: dir, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
        fm.changeCurrentDirectoryPath(home.path)
        Rec.home = home.path
        try! (c["env"] as? String ?? "SONIOX_API_KEY=sk-soniox\nANTHROPIC_API_KEY=sk-ant\n").write(to: dir.appendingPathComponent(".env"), atomically: true, encoding: .utf8)
        for (p, t) in c["files"] as? [String: String] ?? [:] {
            let u = home.appendingPathComponent(p)
            try! fm.createDirectory(at: u.deletingLastPathComponent(), withIntermediateDirectories: true)
            try! t.write(to: u, atomically: true, encoding: .utf8)
        }
        if let rate = c["voice"] as? Int { try! VoiceSampleStore.save(VoiceSample(pcm: Data(count: rate * 2 * 3), sampleRate: rate)) }
        if !(c["raw"] as? Bool ?? false) {
            var base: J = ["llmProvider": "anthropic", "llmModel": "claude-x", "hotkeyEnabled": true, "focusedInput": true]
            for (k, v) in c["settings"] as? J ?? [:] { base[k] = v }
            try! UntypeUISettingsStore.save(try! UntypeUISettings.default.merged(patch(base)))
        }
        Rec.sync {
            Rec.lines = []; Rec.busy = 0; Rec.cfg = ["auto.start": NSNull(), "auto.stop": NSNull()]
            for (k, v) in c["cfg"] as? J ?? [:] { Rec.cfg[k] = v }
            for g in Rec.cfg["gated"] as? [String] ?? [] { Rec.cfg["auto." + g] = nil }
            RecClock.time = 0; RecClock.sleepers = []; RecFactory.made = []
        }
        RecPanel.last = nil; RecKeys.last = nil
        RecWorkspace.shared = RecWorkspace()
        RecWorkspace.shared.front = RecWorkspace.shared.apps[c["front"] as? String ?? "Notes"]
        let m = UntypeUIModel()
        Rec.model = m
        var seen = 0
        let sink = m.$events.sink { new in
            if new.count > seen, let l = new.last { Rec.log("> " + l) }
            seen = new.count
        }
        let overlay = RecOverlay(model: m)
        if c["overlay"] as? Bool ?? true { m.overlay = overlay }
        m.hotkeyMonitor = RecHotkeyMonitor()
        m.assistantWindowIsKey = { Rec.bool("assistant.key", false) }
        var state: [String: String] = [:]
        var out: [Any] = []
        func record() {
            let s = snapshot(m)
            var d: [String: String] = [:]
            for (k, v) in s where state[k] != v { d[k] = v }
            state = s
            let lines = Rec.sync { () -> [String] in let l = Rec.lines; Rec.lines = []; return l }
            out.append(["log": lines, "state": d])
        }
        await settle()
        record()
        for step in c["steps"] as! [J] {
            await perform(step, m, overlay)
            await settle()
            record()
        }
        sink.cancel()
        m.eventLogFile.flush()
        // What still waits is let go, so nothing of this case runs into the next.
        let left = Rec.sync { () -> [CheckedContinuation<Any?, Never>] in let l = Rec.waiting.map(\.1); Rec.waiting = []; Rec.cfg = Rec.cfg.merging(["auto.start": NSNull(), "auto.stop": NSNull(), "auto.copy": NSNull(), "auto.screenshot": NSNull()]) { $1 }; return l }
        for l in left { l.resume(returning: nil) }
        m.settings.hotkeyEnabled = false
        for _ in 0..<5 { await withCheckedContinuation { c in DispatchQueue.main.async { c.resume() } } }
        try? await Task.sleep(nanoseconds: 1_000_000)
        Rec.model = nil
        return out
    }

    static func files(_ s: J) -> [URL] { (s["files"] as? [String] ?? []).map { URL(fileURLWithPath: Rec.home + "/" + $0) } }

    @MainActor static func perform(_ s: J, _ m: UntypeUIModel, _ overlay: RecOverlay) async {
        let op = s["op"] as! String
        let text = s["text"] as? String ?? ""
        let source = s["source"] as? String ?? "tap"
        func key(_ k: String = "key") -> OperatorKey { OperatorKey(rawValue: s[k] as! String)! }
        func made() -> RecMade? {
            let all = Rec.sync { RecFactory.made }
            guard !all.isEmpty else { Rec.log("no runtime"); return nil }
            let i = s["rt"] as? Int ?? all.count
            return i >= 1 && i <= all.count ? all[i - 1] : nil
        }
        switch op {
        case "cfg": for (k, v) in s["set"] as! J { Rec.sync { Rec.cfg[k] = v } }
        case "front": RecWorkspace.shared.front = (s["app"] as? String).flatMap { RecWorkspace.shared.apps[$0] }
        case "activated": let w = RecWorkspace.shared; w.front = w.apps[s["app"] as! String]; w.notificationCenter.post(name: RecWorkspace.didActivateApplicationNotification, object: nil, userInfo: [RecWorkspace.applicationUserInfoKey: w.front!])
        case "terminate": RecWorkspace.shared.apps[s["app"] as! String]!.isTerminated = true
        case "advance": await advance((s["s"] as! NSNumber).doubleValue)
        case "open": Rec.open(s["gate"] as! String, s["value"])
        case "configure": m.configureHotkeyServices()
        case "calendarWatch": m.startCalendarWatch()
        case "balanceWatch": m.startBalanceWatch()
        case "press": m.handleHotkeyPress(source: source)
        case "release": m.handleHotkeyRelease(source: source)
        case "selection": m.handleSelectionHotkey(source: source)
        case "toggle": m.toggleOperator(key())
        case "perTurn": m.setOperatorPerTurn(key(), s["value"] as! Bool)
        case "update": m.update(patch(s["patch"] as! J))
        case "enter": if let k = RecKeys.last { k.fire(true) } else { Rec.log("no keys") }
        case "esc": if let k = RecKeys.last { k.fire(false) } else { Rec.log("no keys") }
        case "keystroke":
            let k: UserKeystroke = text == "" ? .erase : text == "move" ? .move : .text(text)
            if let f = RecKeys.last?.onUserKeystroke { f(k) } else { Rec.log("no watcher") }
        case "state": made()?.sink(.stateChanged(TranscriptionSessionState(rawValue: s["state"] as! String)!, reason: s["reason"] as? String))
        case "fails": if let e = recError(s) { let r = made()?.runtime; Rec.sync { r?.failure = e } }
        case "ready": made()?.sink(.ready(message: text))
        case "diag": made()?.sink(.diagnostic(message: text, warning: s["warning"] as? Bool ?? false))
        case "audio": made()?.sink(.audioActivity(AudioActivitySnapshot(peak: (s["peak"] as! NSNumber).doubleValue, byteCount: 3200, mutedByGate: s["muted"] as? Bool ?? false)))
        case "llm": made()?.sink(.llmFailure(recFailure(s["cause"] as! String)))
        case "partial": made()?.transcript(.partial(text))
        case "final": made()?.transcript(.final(text))
        case "boundary": made()?.transcript(.turnBoundary)
        case "processed": made()?.transcript(.processed(text))
        case "protocol": made()?.protocolOutput.write(text + "\n")
        case "progress": made()?.progress?(text)
        case "voice":
            if let w = s["learned"] as? Int { made()?.voice?(.learned(sample: VoiceSample(pcm: Data(count: 96_000), sampleRate: 16_000), words: w)) }
            else if let w = s["notLearned"] as? Int { made()?.voice?(.notLearned(words: w)) }
            else { made()?.voice?(.summary(text)) }
        case "process":
            guard let r = made() else { return }
            RecTask.detached {
                let edited = await r.context?.editedFieldText()
                Rec.log("edited text \(edited ?? "nil")")
                let span = r.context?.takeSentence(dictation: text)
                Rec.log("sentence \(span.map { "\($0.before)|\($0.after)" } ?? "nil")")
            }
        case "captured":
            guard let r = made() else { return }
            RecTask.detached {
                let shot = await r.context?.screenshot()
                let window = await r.context?.windowText()
                Rec.log("captured \(shot?.appName ?? "nil") \(window?.text ?? "nil") \(r.context?.selectedText ?? "nil") \(r.context?.selectionRole.rawValue ?? "nil")")
            }
        case "deliver":
            guard let r = made() else { return }
            RecTask.detached {
                await r.preparation()
                Rec.log("prepared")
                let plan = await r.sentence(text)
                Rec.log("plan \(plan)")
                var part: String? = text
                switch plan { case .notUsed: break; case .dictationOnly(let p): part = p; default: part = nil }
                if let part { Rec.log("reconciled \(await r.reconciliation(part))") }
                await r.completion(s["ok"] as? Bool ?? true)
                Rec.log("completed")
            }
        case "panel":
            if let p = RecPanel.last { if s["cancel"] as? Bool ?? false { p.cancel() } else { p.run(s["keys"] as? [String] ?? [], s["model"] as? String) } } else { Rec.log("no panel") }
        case "clock": Rec.sync { RecClock.time += (s["s"] as! NSNumber).doubleValue }
        case "burst": for x in s["ops"] as! [J] { await perform(x, m, overlay) }
        case "getters": Rec.log("getters \(m.askConversationLength) \(m.canExportTranscript) \(m.canExportEvents) \(m.languageModelCheck(.primary)?.settingsKey ?? "nil") \((try? m.videoDigestLLMConfig())?.model ?? "nil")")
        case "manual": m.startManualSession()
        case "manualStop": m.stopManualSession()
        case "primaryStop": m.stopPrimarySession()
        case "click": if let a = overlay.action { a() } else { Rec.log("no action") }
        case "rename": if let a = overlay.rename { a() } else { Rec.log("no action") }
        case "meeting": m.toggleMeetingRecording()
        case "meetingEnds":
            let r: MeetingStopReason = (s["silence"] as? Int).map { .silence(minutes: $0) } ?? (s["failure"] as? String).map { .failure($0) } ?? .user
            RecMeetingRecorder.last.finish(r)
        case "meetingEvent": RecMeetingRecorder.last.onEvent(text)
        case "segment": RecMeetingRecorder.last.onSegment(MeetingSegment(startMs: 61_000, endMs: 62_000, side: MeetingSide(rawValue: s["side"] as! String)!, speaker: nil, language: "en", text: text))
        case "inProgress": RecMeetingRecorder.last.onInProgress(MeetingSide(rawValue: s["side"] as! String)!, text)
        case "lost": RecMeetingRecorder.last.onTranscriptionLost(MeetingSide(rawValue: s["side"] as! String)!, s["value"] as! Bool)
        case "pause": m.transcriptFeed.togglePause(MeetingSide(rawValue: s["side"] as! String)!)
        case "attach": m.attachClipboardToMeeting()
        case "feedAttach": m.transcriptFeed.attachClipboard()
        case "attachFiles": _ = m.transcriptFeed.attachFiles(files(s))
        case "cut": m.transcriptFeed.cutAtLastSentenceEnd()
        case "delete":
            let rows = m.transcriptFeed.rows(for: .both)
            if let r = rows.first { m.transcriptFeed.delete(r) } else { Rec.log("no row") }
        case "beforeAsk": m.assistant.beforeAsk()
        case "assistantMeeting": m.prepareAssistantMeeting()
        case "openMeetings": m.openMeetingsFolder()
        case "named": RecMeetingNamer.last.isListening = false; RecMeetingNamer.last.onDone(s["text"] as? String)
        case "heard": RecMeetingNamer.last.onHeard(text)
        case "namingFinish": m.finishMeetingNaming()
        case "namingCancel": m.cancelMeetingNaming()
        case "remindRecord": m.recordRemindedMeeting()
        case "remindDismiss": m.dismissReminder()
        case "calendarCommand": m.setCalendarCommand(text)
        case "threshold": m.setBalanceAlertThreshold((s["value"] as? NSNumber)?.doubleValue)
        case "balance": m.checkSonioxBalance(force: s["force"] as? Bool ?? false)
        case "check": m.checkLanguageModel(LLMSlot(rawValue: s["slot"] as! String)!)
        case "deployment": m.refreshPrimaryDeploymentNote()
        case "dictAdd": Rec.log("added \(m.addDictionaryWord(text))")
        case "dictRemove": m.removeDictionaryWord(text)
        case "dictForget": m.removeDictionaryHeardForm(text, of: s["of"] as! String)
        case "teach": m.teachDictionaryWord(text)
        case "learn": m.learnVoiceLevel()
        case "handsFree": m.setHandsFreePreferences(HandsFreePreferences(userPunctuates: s["user"] as? Bool, periodAfterPause: s["pause"] as? Bool))
        case "meetingPrefs": m.setMeetingPreferences(meeting(s, m.settings.meeting))
        case "voiceFilter": m.setVoiceFilterPreferences(VoiceFilterPreferences(enabled: s["value"] as? Bool))
        case "position": m.setOverlayPosition((s["x"] as? NSNumber).map { UntypeOverlayPosition(x: $0.doubleValue, y: (s["y"] as! NSNumber).doubleValue) })
        case "resetPosition": m.resetOverlayPosition()
        case "pin": m.togglePinnedOperator(text)
        case "layout": let p = patch(s["patch"] as! J); m.updateLayout(windowWidth: p.windowWidth, selectedMonitorTab: p.selectedMonitorTab, compactWindow: p.compactWindow, appearance: p.appearance, overlayAlwaysVisible: p.overlayAlwaysVisible)
        case "credentials": do { try m.saveCredentials(s["values"] as! [String: String]) } catch { Rec.log("threw \(error.localizedDescription)") }; Rec.log("values \(m.loadCredentialValues().sorted { $0.key < $1.key }.map { "\($0.key)=\($0.value)" })")
        case "copyTranscript": m.copyTranscriptExport()
        case "copyEvents": Rec.sync { Rec.cfg["quiet"] = true }; m.copyEventsExport()
        case "saveTranscript": m.saveTranscriptExport(); if let f = Rec.string("save") { Rec.log("saved \(((try? String(contentsOfFile: Rec.home + "/" + f, encoding: .utf8)) ?? "nil").count > 0)") }
        case "saveEvents": m.saveEventsExport()
        case "copySection": m.copyTranscriptSection(text, kind: s["raw"] as? Bool ?? true ? .raw : .processed)
        case "clear": m.clearTranscriptTimeline()
        case "newAsk": m.startNewAskConversation()
        case "quit": m.stopFromApplicationQuit()
        case "restoreVolume": m.restoreOutputVolume()
        case "prompts": RecPromptWatcher.last?.onChange(s["names"] as! [String])
        case "mkfile":
            let u = URL(fileURLWithPath: Rec.home + "/" + (s["path"] as! String))
            try! FileManager.default.createDirectory(at: u.deletingLastPathComponent(), withIntermediateDirectories: true)
            try! text.write(to: u, atomically: true, encoding: .utf8)
        case "cat": Rec.log("file \((try? String(contentsOfFile: Rec.home + "/" + (s["path"] as! String), encoding: .utf8)) ?? "nil")")
        case "gone": try? FileManager.default.removeItem(atPath: Rec.home + "/" + (s["path"] as! String))
        default: fatalError(op)
        }
    }
}
