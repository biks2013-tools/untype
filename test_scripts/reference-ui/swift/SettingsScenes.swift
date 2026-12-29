import AppKit
import SwiftUI
@testable import UntypeCore
@testable import UntypeMac

/// More scenes of the Settings window, for the parts of the panes the scenes in Scenes.swift do
/// not show: scrolled panes, rows that appear only with a setting on, locked panes, unsaved prompt
/// edits, another window size. `settings-typing` captures nothing of interest: its NOTE lines say
/// what a text field shows after each typed character (the text goes in through the field editor's
/// `insertText`, no keyboard event).
extension Scenes {
    /// `scroll`: the offset from the top (clamped to the end); `after`: runs with the window up.
    static func settingsPart(_ name: String, _ pane: UntypeSettingsPane, _ summary: String, scroll: CGFloat? = nil, settle: Double = 1.4,
                             size: NSSize? = nil, activates: Bool = true,
                             configure: @escaping @MainActor (UntypeUIModel) -> Void = { _ in },
                             after: (@MainActor (Harness, UntypeUIModel, NSWindow) -> Void)? = nil) -> Scene {
        Scene(name: name, summary: summary, settle: settle, activates: activates) { harness in
            let model = harness.makeModel()
            model.settingsTab = pane.rawValue
            configure(model)
            let window = showSettings(harness, model)
            if let size {
                window.setContentSize(size)
                window.center()
            }
            if let scroll {
                harness.after(0.7) {
                    guard let scrollView = UntypePaneScrollMemory.Coordinator.frontmostScrollView(in: window.contentView!) else {
                        print("NOTE no scroll view found")
                        return
                    }
                    let documentHeight = scrollView.documentView?.bounds.height ?? 0
                    let highest = max(0, documentHeight - scrollView.contentView.bounds.height)
                    let offset = min(scroll, highest)
                    scrollView.contentView.scroll(to: CGPoint(x: 0, y: offset))
                    scrollView.reflectScrolledClipView(scrollView.contentView)
                    print("NOTE scrolled to \(offset) of document height \(documentHeight), visible \(scrollView.contentView.bounds.height)")
                }
            }
            if let after {
                harness.after(0.7) { after(harness, model, window) }
            }
            harness.dumpSettings(model)
        }
    }

    static func views<T: NSView>(_ type: T.Type, in view: NSView) -> [T] {
        ((view as? T).map { [$0] } ?? []) + view.subviews.flatMap { views(type, in: $0) }
    }

    static func manualSession(_ model: UntypeUIModel) {
        model.sessionOwner = .manual
        model.isRunning = true
        model.sessionState = "listening"
        model.captureState = "listening"
        model.audioStatus = "active"
    }

    static func meetingsFilled(_ model: UntypeUIModel) {
        ReferenceHooks.screenRecordingGranted = false
        model.assistant.catalog = MeetingAssistantCatalog(providers: [
            .init(id: "azure", name: "Azure OpenAI", configured: true, models: [.init(id: "gpt-5.1", name: "GPT-5.1"), .init(id: "gpt-5.4", name: "gpt-5.4")]),
            .init(id: "google", name: "Google", configured: false, models: [.init(id: "gemini-3-pro", name: "Gemini 3 Pro")]),
        ])
        model.assistant.choice = .init(provider: "azure", model: "gpt-5.1")
        model.settings.meeting.audioSources = MeetingAudioSources.microphone.rawValue
        model.settings.meeting.muteWhileDictating = false
        model.settings.meeting.silenceMinutes = 0
        model.settings.meeting.folder = NSHomeDirectory() + "/Documents/Work/Projects/2026/Customers/Recorded meetings and calls"
        model.settings.meeting.calendarCommand = "/usr/local/bin/m365mail calendar export --from {from} --to {to}"
        model.calendarStatus = "3 online meetings today, read at 10:30"
        model.voiceSample = VoiceSample(pcm: Data(count: 16_000 * 2 * 4), sampleRate: 16_000)
        model.settings.meeting.onlyMyVoice = true
    }

    static func modelsFilled(_ model: UntypeUIModel) {
        model.settings.altLlmProvider = "anthropic"
        model.settings.altLlmModel = "claude-sonnet-4-6"
        model.settings.alt2LlmProvider = "openai"
        model.settings.alt2LlmModel = ""
        model.primaryDeploymentNote = "gpt-5.4-eu (from AZURE_OPENAI_DEPLOYMENT)"
        model.languageModelChecks[.primary] = .init(settingsKey: "azure-openai|gpt-5.4",
            outcome: .works(LLMIdentity(slot: .primary, provider: .azureOpenAI, model: "gpt-5.4-eu"), milliseconds: 840))
        model.languageModelChecks[.alternative] = .init(settingsKey: "anthropic|claude-sonnet-4-6",
            outcome: .failed(LLMIdentity(slot: .alternative, provider: .anthropic, model: "claude-sonnet-4-6"), .keyRejected(status: 401), detail: "invalid x-api-key"))
        model.languageModelChecks[.alternative2] = .init(settingsKey: "openai|", outcome: nil)
    }

    static func experimental(_ model: UntypeUIModel) {
        model.settings.experimentalOperators = true
        model.settings.refine = true
        model.settings.focusedInput = true
        model.settings.followup = true
    }

    static func handsFree(_ model: UntypeUIModel) {
        model.settings.hotkeyEnabled = true
        model.hotkeyMonitorStatus = "global event tap + carbon hotkey ready"
        model.settings.handsFree.userPunctuates = true
        model.settings.handsFree.periodAfterPause = true
    }

    static func typePrompt(_ text: String, replace: Bool = false) -> @MainActor (Harness, UntypeUIModel, NSWindow) -> Void {
        { _, _, window in
            guard let editor = views(NSTextView.self, in: window.contentView!).first(where: { $0.isEditable && !$0.isFieldEditor }) else {
                print("NOTE no text editor found")
                return
            }
            _ = window.makeFirstResponder(editor)
            editor.setSelectedRange(replace ? NSRange(location: 0, length: (editor.string as NSString).length) : NSRange(location: (editor.string as NSString).length, length: 0))
            editor.insertText(text, replacementRange: editor.selectedRange())
            _ = window.makeFirstResponder(nil)
        }
    }

    static let settingsMore: [Scene] = [
        settingsPart("settings-general-bottom", .general, "Settings window, General scrolled to its end", scroll: 10_000),
        settingsPart("settings-general-custom", .general, "Settings window, General scrolled to its end, a session running, the overlay moved and kept visible, Theme set", scroll: 10_000) { model in
            manualSession(model)
            model.settings.overlayPosition = UntypeOverlayPosition(x: 100, y: 100)
            model.settings.overlayAlwaysVisible = true
        },
        settingsPart("settings-general-sidebar-focus", .general, "Settings window, General, the sidebar list has the keyboard", after: { _, _, window in
            if let list = views(NSOutlineView.self, in: window.contentView!).first {
                print("NOTE makeFirstResponder(list) -> \(window.makeFirstResponder(list))")
            }
        }),
        settingsPart("settings-general-inactive", .general, "Settings window, General, while another app is active", activates: false),
        settingsPart("settings-push-to-talk-enabled", .pushToTalk, "Settings window, Push-to-Talk with the hotkey on and both hands-free switches on, scrolled to its end", scroll: 10_000, configure: handsFree),
        settingsPart("settings-push-to-act-listening", .pushToAct, "Settings window, Push-to-Act with the push-to-talk listener on (the long caption)", configure: handsFree),
        settingsPart("settings-push-to-act-locked", .pushToAct, "Settings window, Push-to-Act while a manual session runs", configure: manualSession),
        settingsPart("settings-meetings-middle", .meetings, "Settings window, Meetings scrolled by 560", scroll: 560),
        settingsPart("settings-meetings-bottom", .meetings, "Settings window, Meetings scrolled to its end", scroll: 10_000),
        settingsPart("settings-meetings-filled", .meetings, "Settings window, Meetings with an assistant model chosen, microphone only, no silence limit, a calendar command, Screen Recording off", configure: meetingsFilled),
        settingsPart("settings-meetings-filled-bottom", .meetings, "The same scrolled to its end", scroll: 10_000, configure: meetingsFilled),
        settingsPart("settings-speech-locked", .speech, "Settings window, Speech while a manual session runs", configure: manualSession),
        settingsPart("settings-speech-locked-bottom", .speech, "The same scrolled to its end", scroll: 10_000, configure: manualSession),
        settingsPart("settings-speech-filled-bottom", .speech, "Speech with two dictionary words, a learned voice, status lines, scrolled to its end", scroll: 10_000) { model in
            model.dictionary = UserDictionary(entries: [
                DictionaryEntry(term: "untype", heardAs: ["on type", "untied"]),
                DictionaryEntry(term: "Soniox"),
            ])
            model.dictionaryStatus = "Say “Soniox” now."
            model.dictionaryTeaching = "Soniox"
            model.voiceSample = VoiceSample(pcm: Data(count: 16_000 * 2 * 4), sampleRate: 16_000)
            model.voiceLearnStatus = "Your voice is learned."
            model.settings.voiceFilter.enabled = true
            model.settings.voiceCommands = false
        },
        settingsPart("settings-operators-bottom", .operators, "Settings window, Operators scrolled to its end", scroll: 10_000),
        settingsPart("settings-operators-experimental", .operators, "Settings window, Operators with the experimental ones on, scrolled to its end", scroll: 10_000, configure: experimental),
        settingsPart("settings-models-filled", .models, "Settings window, Language Models with both alternatives set, a check that works, one that failed and one running", configure: modelsFilled),
        settingsPart("settings-models-filled-bottom", .models, "The same scrolled to its end", scroll: 10_000, configure: modelsFilled),
        settingsPart("settings-prompts-edited", .prompts, "Settings window, Prompts with an unsaved edit in the first file", after: typePrompt(" Always.")),
        Scene(name: "settings-prompts-invalid", summary: "Settings window, Prompts, the third file without its placeholders", settle: 1.4) { harness in
            ReferenceHooks.values["prompts.selection"] = PromptFileStore.descriptors[2].name
            let model = harness.makeModel()
            model.settingsTab = UntypeSettingsPane.prompts.rawValue
            let window = showSettings(harness, model)
            harness.after(0.7) { typePrompt("Translate this.", replace: true)(harness, model, window) }
            harness.dumpSettings(model)
        },
        settingsPart("settings-general-long", .general, "Settings window, General with a long update message and long status values") { model in
            model.updater.phase = .failed("The update could not be installed: the downloaded app is not signed by the same developer as this one, so nothing was replaced.")
            model.settings.model = "a-very-long-model-name-that-somebody-typed-into-the-field-of-the-model-by-mistake"
            model.audioStatus = "an audio status that is much longer than any the app writes, to see what the row does with it"
        },
        settingsPart("settings-push-to-talk-long", .pushToTalk, "Settings window, Push-to-Talk with the hotkey on and no listener status, a long hotkey, scrolled to its end", scroll: 10_000) { model in
            model.settings.hotkeyEnabled = true
            model.settings.hotkey = "Control+Option+Shift+Command+`"
        },
        settingsPart("settings-speech-long", .speech, "Settings window, Speech with long status lines in every section, scrolled by 330", scroll: 330) { model in
            speechEnabled(model)
            model.balanceStatus = "The balance needs a Soniox organization API key; the transcription key cannot read it. An organization admin creates one at console.soniox.com."
            model.dictionaryStatus = "The dictionary file cannot be read and is not written over: /Users/reference/.tool-agents/untype/dictionary.json is not valid JSON, line 12."
            model.voiceLearnStatus = "Your voice was not learned: nothing was heard for eight seconds. Check the microphone in System Settings and press Learn again in a quiet place."
        },
        settingsPart("settings-models-long", .models, "Settings window, Language Models with failed checks that have long answers") { model in
            modelsFilled(model)
            model.languageModelChecks[.primary] = .init(settingsKey: "azure-openai|gpt-5.4", outcome: .notSetUp(provider: "azure-openai", reason: "AZURE_OPENAI_ENDPOINT is not set. Provide via <cwd>/.env, ~/.tool-agents/untype/.env, or shell environment."))
        },
        settingsPart("settings-meetings-long", .meetings, "Settings window, Meetings with a long calendar status, the list of assistant models that cannot be read, scrolled to its end", scroll: 10_000) { model in
            model.assistant.catalogProblem = "The list of models could not be read."
            model.calendarStatus = "The calendar could not be read: the command ended with status 1. Its last line: m365mail: you are not signed in; run m365mail login and try again (AADSTS700082: the refresh token has expired due to inactivity)."
        },
        settingsPart("settings-speech-wide", .speech, "Settings window 1000 x 700, Speech pane", size: NSSize(width: 1000, height: 700)),
        settingsPart("settings-prompts-wide", .prompts, "Settings window 1000 x 700, Prompts pane", size: NSSize(width: 1000, height: 700)),
        settingsPart("settings-typing", .speech, "What the Speech pane's text fields show after each typed character (NOTE lines)", configure: speechEnabled, after: { _, model, window in
            @MainActor func fields() -> [NSTextField] { views(NSTextField.self, in: window.contentView!).filter { $0.isEditable } }
            @MainActor func type(_ label: String, _ find: @MainActor (NSTextField) -> Bool, _ pieces: [String], selectAll: Bool, _ value: @MainActor () -> String) {
                guard let field = fields().first(where: find) else { print("NOTE \(label): no field"); return }
                _ = window.makeFirstResponder(field)
                if !selectAll { field.currentEditor()?.selectedRange = NSRange(location: (field.stringValue as NSString).length, length: 0) }
                for piece in pieces {
                    (field.currentEditor() as? NSTextView)?.insertText(piece, replacementRange: NSRange(location: NSNotFound, length: 0))
                    RunLoop.main.run(until: Date().addingTimeInterval(0.08))
                    print("NOTE \(label): typed \(piece.debugDescription) -> field \(field.stringValue.debugDescription), setting \(value())")
                }
                _ = window.makeFirstResponder(nil)
                RunLoop.main.run(until: Date().addingTimeInterval(0.08))
                print("NOTE \(label): editing ended -> field \(field.stringValue.debugDescription), setting \(value())")
            }
            print("NOTE fields \(fields().map { $0.stringValue })")
            type("languages", { $0.placeholderString == "el, en" }, [",", ",", " ", "f", "r", ",", "d"], selectAll: false) { "\(model.settings.languages)" }
            print("NOTE fields \(fields().map { $0.stringValue })")
            type("languages-2", { $0.placeholderString == "el, en" }, [",", ",", " ", "i"], selectAll: false) { "\(model.settings.languages)" }
            type("languages-3", { $0.placeholderString == "el, en" }, ["", "d", "e"], selectAll: true) { "\(model.settings.languages)" }
            type("model", { $0.stringValue.hasPrefix("stt-rt") }, ["", "x", " ", "y"], selectAll: true) { model.settings.model.debugDescription }
            if let field = fields().first(where: { $0.stringValue == model.settings.model }) {
                _ = window.makeFirstResponder(field)
                (field.currentEditor() as? NSTextView)?.insertText("q", replacementRange: NSRange(location: NSNotFound, length: 0))
                RunLoop.main.run(until: Date().addingTimeInterval(0.08))
                print("NOTE model typed q -> field \(field.stringValue.debugDescription), setting \(model.settings.model.debugDescription)")
                model.update(UntypeUISettingsPatch(model: "stt-rt-v6"))
                RunLoop.main.run(until: Date().addingTimeInterval(0.08))
                print("NOTE model set from outside while the field has the keyboard -> field \(field.stringValue.debugDescription), setting \(model.settings.model.debugDescription)")
                _ = window.makeFirstResponder(nil)
            }
            type("amount", { $0.stringValue == "5" }, ["7", ".", "2", "5", "5"], selectAll: true) { "\(String(describing: model.settings.balanceAlert.thresholdUsd))" }
            type("amount-comma", { $0.stringValue.hasPrefix("7") }, ["3", ",", "4", "9", "9"], selectAll: true) { "\(String(describing: model.settings.balanceAlert.thresholdUsd))" }
            type("amount-wrong", { $0.stringValue.hasPrefix("3") }, ["a", "8", "b"], selectAll: true) { "\(String(describing: model.settings.balanceAlert.thresholdUsd))" }
            print("NOTE locale \(Locale.current.identifier) decimal \(Locale.current.decimalSeparator ?? "-")")
            let style = FloatingPointFormatStyle<Double>.number.precision(.fractionLength(0...2))
            let formatter = NumberFormatter()
            formatter.numberStyle = .decimal; formatter.maximumFractionDigits = 2; formatter.isLenient = true
            for text in ["7", "7.", "7.2", "7.25", "7.255", "7,", "7,2", "7,255", "a7", "7a", " 7", "7 ", "-3", "+3", "", "1e2", ".5", ",5", "$7", "1.234,5", "0", "٣", "7,5,5"] {
                print("NOTE parse \(text.debugDescription) style \(String(describing: try? style.parseStrategy.parse(text))) formatter \(String(describing: formatter.number(from: text)))")
            }
            for value in [5, 7.255, 0.5, 7255, 1234567.891, 2.005, 0.125, 0.135] { print("NOTE format \(value) style \(style.format(value)) formatter \(formatter.string(from: NSNumber(value: value)) ?? "-")") }
            print("NOTE events \(model.events)")
        }),
        settingsPart("settings-typing-focus", .pushToTalk, "What a text field does when it only gets the keyboard, and with edits that come later (NOTE lines)", after: { _, model, window in
            @MainActor func wait(_ seconds: Double) { RunLoop.main.run(until: Date().addingTimeInterval(seconds)) }
            @MainActor func field() -> NSTextField? { views(NSTextField.self, in: window.contentView!).first(where: { $0.isEditable }) }
            @MainActor func say(_ label: String, _ value: String) {
                let field = field()
                print("NOTE \(label): field \((field?.stringValue ?? "-").debugDescription) selected \(String(describing: field?.currentEditor()?.selectedRange)) setting \(value.debugDescription) saved \(model.events.filter { $0.contains("config.saved") }.count) warned \(model.events.filter { $0.contains("warning") }.count)")
            }
            @MainActor func type(_ text: String, all: Bool) {
                guard let field = field(), let editor = field.currentEditor() as? NSTextView else { return }
                if all { editor.selectAll(nil) } else { editor.selectedRange = NSRange(location: (field.stringValue as NSString).length, length: 0) }
                editor.insertText(text, replacementRange: NSRange(location: NSNotFound, length: 0))
                wait(0.3)
            }
            say("hotkey before", model.settings.hotkey)
            _ = window.makeFirstResponder(field())
            wait(0.6)
            say("hotkey focused", model.settings.hotkey)
            type("x", all: false); say("hotkey x", model.settings.hotkey)
            type("z", all: false); say("hotkey z", model.settings.hotkey)
            _ = window.makeFirstResponder(nil); wait(0.3)
            say("hotkey left", model.settings.hotkey)
            _ = window.makeFirstResponder(field()); wait(0.6)
            type("", all: true); say("hotkey all deleted first", model.settings.hotkey)
            _ = window.makeFirstResponder(nil); wait(0.3)
            say("hotkey left again", model.settings.hotkey)
            model.settingsTab = UntypeSettingsPane.speech.rawValue
            model.settings.model = "stt-rt-v5"
            wait(0.6)
            say("model before", model.settings.model)
            _ = window.makeFirstResponder(field()); wait(0.6)
            say("model focused", model.settings.model)
            type("", all: true); say("model all deleted", model.settings.model)
            type("k", all: false); say("model k", model.settings.model)
            _ = window.makeFirstResponder(nil); wait(0.3)
            say("model left", model.settings.model)
        }),
        settingsPart("settings-typing-hotkey", .pushToTalk, "What the Hotkey field shows after each typed character (NOTE lines)", after: { _, model, window in
            guard let field = views(NSTextField.self, in: window.contentView!).first(where: { $0.isEditable }) else { print("NOTE no field"); return }
            _ = window.makeFirstResponder(field)
            for piece in ["", "o", "p", "t", "i", "o", "n", "+", "k"] {
                (field.currentEditor() as? NSTextView)?.insertText(piece, replacementRange: NSRange(location: NSNotFound, length: 0))
                RunLoop.main.run(until: Date().addingTimeInterval(0.08))
                print("NOTE hotkey: typed \(piece.debugDescription) -> field \(field.stringValue.debugDescription), setting \(model.settings.hotkey.debugDescription)")
            }
            _ = window.makeFirstResponder(nil)
            RunLoop.main.run(until: Date().addingTimeInterval(0.08))
            print("NOTE first edit wrong")
            _ = window.makeFirstResponder(field)
            for (piece, all) in [("x", false), ("z", false), ("", true), ("F", false), ("5", false), ("", true)] {
                if all { (field.currentEditor() as? NSTextView)?.selectAll(nil) } else { field.currentEditor()?.selectedRange = NSRange(location: (field.stringValue as NSString).length, length: 0) }
                (field.currentEditor() as? NSTextView)?.insertText(piece, replacementRange: NSRange(location: NSNotFound, length: 0))
                RunLoop.main.run(until: Date().addingTimeInterval(0.08))
                print("NOTE hotkey: \(all ? "all selected, " : "")typed \(piece.debugDescription) -> field \(field.stringValue.debugDescription), setting \(model.settings.hotkey.debugDescription)")
            }
            _ = window.makeFirstResponder(nil)
            RunLoop.main.run(until: Date().addingTimeInterval(0.08))
            print("NOTE hotkey: editing ended -> field \(field.stringValue.debugDescription), setting \(model.settings.hotkey.debugDescription)")
        }),
    ]
}
