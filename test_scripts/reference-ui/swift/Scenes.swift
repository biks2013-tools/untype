import AppKit
import SwiftUI
@testable import UntypeCore
@testable import UntypeMac

/// The scenes. Each builds the real window of the app (the controller's own `makeWindow()` where
/// there is one) and assigns the model state the capture shows. README.md lists them.
@MainActor
enum Scenes {
    static let all: [Scene] = mainWindow + settings + settingsMore + sheets + overlay + panels + meetingWindows + videoWindows + update

    /// The moment every scene's clock shows: 2026-12-27 10:30:00 in Athens.
    static let fixedDate = Date(timeIntervalSince1970: 1_798_360_200)
    /// The frozen `systemUptime` of the animated overlay views.
    static let fixedUptime: TimeInterval = 1000

    // MARK: - Main window (UntypeAppDelegate.applicationDidFinishLaunching, NativeUntypeUILauncher.swift:86-113, by hand)

    /// The app delegate also starts the hotkey monitor, the calendar and the balance watch; the
    /// scene builds the same window from the same lines without them.
    static func showMainWindow(_ harness: Harness, _ model: UntypeUIModel) -> NSWindow {
        let content = UntypeRootView(model: model)
        let compact = model.settings.compactWindow
        let miniSize = NSSize(width: 440, height: 260)
        let mainMinSize = NSSize(width: 860, height: 620)
        let window = NSWindow(
            contentRect: NSRect(
                x: 0, y: 0,
                width: compact ? miniSize.width : model.settings.windowWidth,
                height: compact ? miniSize.height : model.settings.windowHeight
            ),
            styleMask: [.titled, .closable, .miniaturizable, .resizable],
            backing: .buffered,
            defer: false
        )
        window.title = "untype"
        window.contentMinSize = compact ? miniSize : mainMinSize
        window.titleVisibility = .hidden
        window.titlebarAppearsTransparent = true
        window.styleMask.insert(.fullSizeContentView)
        window.contentView = NSHostingView(rootView: content)
        window.isReleasedWhenClosed = false
        window.center()
        harness.show(window)
        return window
    }

    static func mainScene(_ name: String, _ summary: String, settle: Double = 1.2, configure: @escaping @MainActor (UntypeUIModel) -> Void) -> Scene {
        Scene(name: name, summary: summary, settle: settle) { harness in
            let model = harness.makeModel()
            configure(model)
            _ = showMainWindow(harness, model)
            harness.dumpSettings(model, extra: [
                "timeline.turns=\(model.timeline.turns.count)", "timeline.partial=\(model.timeline.partial?.text ?? "")",
                "events=\(model.events.count)",
            ])
        }
    }

    static func historyRows(_ model: UntypeUIModel) {
        model.timeline.commitFinal("καλημέρα, στείλε μου το συμβόλαιο μέχρι την Παρασκευή", time: "10:24")
        model.timeline.commitProcessed("Καλημέρα, στείλε μου το συμβόλαιο μέχρι την Παρασκευή.", time: "10:24")
        model.timeline.sealCurrentTurn()
        model.timeline.commitFinal("what is the capital of australia", time: "10:26")
        model.timeline.commitProcessed("The capital of Australia is Canberra.", time: "10:26")
        model.timeline.sealCurrentTurn()
        model.timeline.commitFinal("remind the team that the release notes are due tomorrow and that the build number changes with every package", time: "10:28")
        model.timeline.sealCurrentTurn()
    }

    static let eventRows: [String] = [
        "diagnostic.info: [untype] running untype 0.1.0 · build 112",
        "session.state: starting",
        "session.ready: soniox stt-rt-v6 16000 Hz",
        "session.state: listening",
        "audio.activity: active",
        "transcript.final: καλημέρα, στείλε μου το συμβόλαιο μέχρι την Παρασκευή",
        "operator.refine: done in 412 ms",
        "focused_input.ok: 54 characters",
        "diagnostic.warning: [untype] the Soniox balance is low: $3.20 left",
        "session.state: stopping",
        "session.state: stopped",
        "config.saved: settings",
    ]

    static let mainWindow: [Scene] = [
        mainScene("main-idle", "Main window 1180 x 760, History, no session, nothing in History") { _ in },
        mainScene("main-history", "Main window, History with three turns, idle") { model in
            historyRows(model)
        },
        mainScene("main-events", "Main window, Events tab with twelve lines, idle") { model in
            model.settings.selectedMonitorTab = "events"
            model.events = eventRows
        },
        mainScene("main-warm", "Main window, push-to-talk session warm (hotkey enabled, not pressed)") { model in
            model.settings.hotkeyEnabled = true
            model.hotkeyMonitorStatus = "global event tap + carbon hotkey ready"
            model.sessionOwner = .hotkey
            model.isRunning = true
            model.sessionState = "listening"
            model.captureState = "warm"
            model.audioStatus = "silent"
            historyRows(model)
        },
        mainScene("main-recording", "Main window while the hotkey is held: recording, a live partial transcript") { model in
            model.settings.hotkeyEnabled = true
            model.hotkeyMonitorStatus = "global event tap + carbon hotkey ready"
            model.sessionOwner = .hotkey
            model.isRunning = true
            model.sessionState = "listening"
            model.captureState = "recording"
            model.audioStatus = "active"
            model.hotkeyPressed = true
            historyRows(model)
            model.timeline.updatePartial("and add the invoice number to the")
        },
        mainScene("main-finalizing", "Main window after release: finalizing, the turn's text committed, no output yet") { model in
            model.settings.hotkeyEnabled = true
            model.hotkeyMonitorStatus = "global event tap + carbon hotkey ready"
            model.sessionOwner = .hotkey
            model.isRunning = true
            model.sessionState = "listening"
            model.captureState = "finalizing"
            model.audioStatus = "silent"
            historyRows(model)
            model.timeline.commitFinal("and add the invoice number to the subject", time: "10:30")
        },
        mainScene("main-error", "Main window, a session issue row in History and the warning in Events, idle") { model in
            historyRows(model)
            model.timeline.commitFinal("translate this into english", time: "10:29")
            model.timeline.commitError("Translate did not run: the language model answered 401 (the API key was refused). The text was delivered as dictated.", time: "10:29")
            model.events = eventRows + ["diagnostic.warning: [untype] translate failed: HTTP 401"]
        },
        mainScene("main-sidebar-collapsed", "Main window with the monitor sidebar collapsed") { model in
            model.settings.monitorSidebarExpanded = false
            historyRows(model)
        },
        mainScene("main-compact", "Main window in the compact layout 440 x 260 (UntypeMiniView), idle") { model in
            model.settings.compactWindow = true
        },
        mainScene("main-compact-recording", "Compact layout while recording, live partial, Refine and Input on") { model in
            model.settings.compactWindow = true
            model.settings.refine = true
            model.settings.focusedInput = true
            model.sessionOwner = .hotkey
            model.isRunning = true
            model.sessionState = "listening"
            model.captureState = "recording"
            model.audioStatus = "active"
            model.hotkeyPressed = true
            model.timeline.updatePartial("and add the invoice number to the")
        },
        // The root view opens the onboarding sheet by itself when a permission or the key is missing.
        mainScene("main-onboarding", "Main window with microphone, Accessibility and key missing: the onboarding sheet opens by itself", settle: 2.0) { model in
            model.settings.microphoneStatus = "not determined"
            model.settings.accessibilityStatus = "not trusted"
            model.settings.apiKeyStatus = "missing"
            model.settings.storageStatus = "not found"
        },
    ]

    // MARK: - Settings window (UntypeSettingsWindowController.makeWindow, the real code)

    static func showSettings(_ harness: Harness, _ model: UntypeUIModel) -> NSWindow {
        let controller = UntypeSettingsWindowController(model: model)
        harness.keep.append(controller)
        let window = controller.makeWindow()
        controller.window = window
        harness.show(window)
        return window
    }

    static func settingsScene(_ pane: UntypeSettingsPane, name: String? = nil, summary: String? = nil, settle: Double = 1.0,
                              scrollToEnd: Bool = false, configure: @escaping @MainActor (UntypeUIModel) -> Void = { _ in }) -> Scene {
        Scene(name: name ?? "settings-\(pane.rawValue)", summary: summary ?? "Settings window 860 x 640, \(pane.title) pane, default settings, idle", settle: settle) { harness in
            let model = harness.makeModel()
            model.settingsTab = pane.rawValue
            configure(model)
            let window = showSettings(harness, model)
            if scrollToEnd {
                harness.after(0.5) {
                    guard let scrollView = UntypePaneScrollMemory.Coordinator.frontmostScrollView(in: window.contentView!) else {
                        print("NOTE no scroll view found")
                        return
                    }
                    let documentHeight = scrollView.documentView?.bounds.height ?? 0
                    let highest = max(0, documentHeight - scrollView.contentView.bounds.height)
                    scrollView.contentView.scroll(to: CGPoint(x: 0, y: highest))
                    scrollView.reflectScrolledClipView(scrollView.contentView)
                    print("NOTE scrolled to \(highest) of document height \(documentHeight), visible \(scrollView.contentView.bounds.height)")
                }
            }
            harness.dumpSettings(model)
        }
    }

    static let settings: [Scene] = [
        settingsScene(.general),
        settingsScene(.pushToTalk),
        settingsScene(.pushToAct),
        settingsScene(.meetings),
        settingsScene(.speech),
        settingsScene(.speech, name: "settings-speech-bottom", summary: "Settings window, Speech pane scrolled to its end", scrollToEnd: true),
        settingsScene(.speech, name: "settings-speech-enabled", summary: "Settings window, Speech pane with the balance warning on at $5 and the model stt-rt-v5, so that \"Latest\", \"Warn below\" and \"Check now\" are enabled", configure: speechEnabled),
        Scene(name: "settings-speech-focus", summary: "As settings-speech-enabled, with the Model text field made first responder (makeFirstResponder, no event): focus ring", settle: 1.6) { harness in
            let model = harness.makeModel()
            model.settingsTab = UntypeSettingsPane.speech.rawValue
            speechEnabled(model)
            let window = showSettings(harness, model)
            let wanted = model.settings.model
            harness.after(0.6) {
                func find(_ view: NSView) -> NSTextField? {
                    if let field = view as? NSTextField, field.isEditable, field.stringValue == wanted { return field }
                    for sub in view.subviews { if let found = find(sub) { return found } }
                    return nil
                }
                if let field = window.contentView.flatMap(find) {
                    print("NOTE makeFirstResponder(\(type(of: field))) -> \(window.makeFirstResponder(field)); first responder now \(window.firstResponder.map { String(describing: type(of: $0)) } ?? "-")")
                } else {
                    print("NOTE the Model text field was not found")
                }
            }
            harness.dumpSettings(model, extra: ["focused=Model text field (\(model.settings.model))"])
        },
        settingsScene(.speech, name: "settings-speech-filled", summary: "Settings window, Speech pane with two dictionary words, a learned voice and the balance warning on") { model in
            model.dictionary = UserDictionary(entries: [
                DictionaryEntry(term: "untype", heardAs: ["on type", "untied"]),
                DictionaryEntry(term: "Soniox"),
            ])
            model.voiceSample = VoiceSample(pcm: Data(count: 16_000 * 2 * 4), sampleRate: 16_000)
            model.settings.balanceAlert.thresholdUsd = 5
            model.balanceStatus = "Balance $12.40 · checked 10:30"
        },
        settingsScene(.operators),
        settingsScene(.models),
        settingsScene(.models, name: "settings-models-locked", summary: "Settings window, Language Models while a manual session runs: the session-shaping controls are disabled") { model in
            model.sessionOwner = .manual
            model.isRunning = true
            model.sessionState = "listening"
            model.captureState = "listening"
        },
        settingsScene(.prompts, summary: "Settings window, Prompts pane, first prompt file selected, built-in text"),
        Scene(name: "settings-prompts-selected", summary: "Settings window, Prompts pane with the third prompt file selected") { harness in
            ReferenceHooks.values["prompts.selection"] = PromptFileStore.descriptors[2].name
            let model = harness.makeModel()
            model.settingsTab = UntypeSettingsPane.prompts.rawValue
            _ = showSettings(harness, model)
            harness.dumpSettings(model, extra: ["prompts.selection=\(PromptFileStore.descriptors[2].name)"])
        },
        settingsScene(.permissions),
        settingsScene(.permissions, name: "settings-permissions-missing", summary: "Settings window, Permissions & Keys with the microphone denied, Screen Recording off and the key missing") { model in
            ReferenceHooks.screenRecordingGranted = false
            model.settings.microphoneStatus = "denied"
            model.settings.apiKeyStatus = "missing"
            model.settings.storageStatus = "not found"
        },
    ]

    static func speechEnabled(_ model: UntypeUIModel) {
        model.settings.model = "stt-rt-v5"
        model.settings.balanceAlert.thresholdUsd = 5
    }

    // MARK: - Sheets (real SwiftUI sheets on the real Settings window)

    static let sheets: [Scene] = [
        Scene(name: "credentials", summary: "Provider keys editor as the sheet on Settings (Permissions & Keys → Edit Keys…), no key stored", settle: 2.0) { harness in
            ReferenceHooks.flags.insert("settings.showCredentialsEditor")
            let model = harness.makeModel()
            model.settingsTab = UntypeSettingsPane.permissions.rawValue
            _ = showSettings(harness, model)
            harness.dumpSettings(model)
        },
        Scene(name: "credentials-filled", summary: "Provider keys editor with three keys stored in the temporary home's .env, secrets hidden", settle: 2.0) { harness in
            writeKeys()
            ReferenceHooks.flags.insert("settings.showCredentialsEditor")
            let model = harness.makeModel()
            model.settingsTab = UntypeSettingsPane.permissions.rawValue
            _ = showSettings(harness, model)
            harness.dumpSettings(model)
        },
        Scene(name: "credentials-revealed", summary: "Provider keys editor with three keys stored, \"Show keys\" on", settle: 2.0) { harness in
            writeKeys()
            ReferenceHooks.flags.insert("settings.showCredentialsEditor")
            ReferenceHooks.flags.insert("credentials.revealSecrets")
            let model = harness.makeModel()
            model.settingsTab = UntypeSettingsPane.permissions.rawValue
            _ = showSettings(harness, model)
            harness.dumpSettings(model)
        },
        Scene(name: "onboarding-granted", summary: "Onboarding as the sheet on Settings (Open Permission Setup…), everything granted", settle: 2.0) { harness in
            ReferenceHooks.flags.insert("settings.showOnboarding")
            let model = harness.makeModel()
            model.settingsTab = UntypeSettingsPane.permissions.rawValue
            _ = showSettings(harness, model)
            harness.dumpSettings(model)
        },
        Scene(name: "onboarding-missing", summary: "Onboarding sheet on Settings with microphone not determined, Accessibility not trusted, key missing: the permission guide is open", settle: 2.0) { harness in
            ReferenceHooks.flags.insert("settings.showOnboarding")
            let model = harness.makeModel()
            model.settingsTab = UntypeSettingsPane.permissions.rawValue
            model.settings.microphoneStatus = "not determined"
            model.settings.accessibilityStatus = "not trusted"
            model.settings.apiKeyStatus = "missing"
            model.settings.storageStatus = "not found"
            _ = showSettings(harness, model)
            harness.dumpSettings(model)
        },
        Scene(name: "onboarding-key-missing", summary: "Onboarding sheet on Settings with the permissions granted and only the key missing", settle: 2.0) { harness in
            ReferenceHooks.flags.insert("settings.showOnboarding")
            let model = harness.makeModel()
            model.settingsTab = UntypeSettingsPane.permissions.rawValue
            model.settings.apiKeyStatus = "missing"
            model.settings.storageStatus = "not found"
            _ = showSettings(harness, model)
            harness.dumpSettings(model)
        },
        Scene(name: "onboarding-credentials", summary: "Provider keys editor as a sheet on the onboarding sheet (a sheet on a sheet), on Settings", settle: 2.8) { harness in
            ReferenceHooks.flags.insert("settings.showOnboarding")
            ReferenceHooks.flags.insert("onboarding.showCredentials")
            let model = harness.makeModel()
            model.settingsTab = UntypeSettingsPane.permissions.rawValue
            model.settings.apiKeyStatus = "missing"
            model.settings.storageStatus = "not found"
            _ = showSettings(harness, model)
            harness.dumpSettings(model)
        },
    ]

    /// Three keys in the temporary home's `.tool-agents/untype/.env` (made-up values).
    static func writeKeys() {
        let file = DotenvEditor.userEnvURL()
        try? FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        let text = """
        SONIOX_API_KEY=reference-soniox-key-0000000000000000
        AZURE_OPENAI_API_KEY=reference-azure-key-1111111111111111
        AZURE_OPENAI_ENDPOINT=https://reference.openai.azure.com
        OPENAI_API_KEY=reference-openai-key-2222222222222222

        """
        try? text.write(to: file, atomically: true, encoding: .utf8)
    }

    // MARK: - Overlay (UntypeOverlayController, the real controller and panel)

    /// `prepare` runs before the panel is made, `after` once it is on screen. The controller's
    /// 30 Hz mouse poll is stopped, so that the pointer of this Mac does not change the capture,
    /// and the clock of the traces is frozen.
    /// Always label the closure: a trailing one without a label binds to `after`, and a setting
    /// changed there is not drawn (the view observes the controller, not the model).
    static func overlayScene(_ name: String, _ summary: String, phase: String,
                             prepare: @escaping @MainActor (UntypeUIModel, UntypeOverlayController) -> Void = { _, _ in },
                             after: @escaping @MainActor (UntypeUIModel, UntypeOverlayController) -> Void = { _, _ in }) -> Scene {
        Scene(name: name, summary: summary, settle: 1.0, activates: false) { harness in
            ReferenceHooks.frozenUptime = fixedUptime
            ReferenceHooks.frozenDate = fixedDate
            let model = harness.makeModel()
            let overlay = UntypeOverlayController(model: model)
            model.overlay = overlay
            harness.keep.append(overlay)
            prepare(model, overlay)
            // "finalizing" through show(phase:) would start the caret indicator, which asks the
            // Accessibility API of the app in front; the phase is assigned after the panel is up.
            overlay.show(phase: phase == "finalizing" || phase == "naming" ? "recording" : phase)
            overlay.stopFollowingMouse()
            if phase == "finalizing" || phase == "naming" {
                overlay.phase = phase
            }
            after(model, overlay)
            if let panel = overlay.panel {
                harness.track(panel, role: "overlay")
            }
            harness.dumpSettings(model, extra: [
                "overlay.phase=\(overlay.phase)", "overlay.notice=\(overlay.notice ?? "")", "overlay.trayOpen=\(overlay.trayOpen)",
                "overlay.hoveredChip=\(overlay.hoveredChip ?? "")", "overlay.pointerInside=\(overlay.pointerInside)",
                "overlay.meetingStart=\(overlay.meetingStart.map { "\($0.timeIntervalSince1970)" } ?? "")",
                "overlay.handsFreeHint=\(overlay.handsFreeHint ?? "")",
                "frozenUptime=\(fixedUptime)", "frozenDate=\(fixedDate.timeIntervalSince1970)",
            ])
        }
    }

    static let overlay: [Scene] = [
        overlayScene("overlay-idle", "Overlay kept on screen, idle, default operators (none on)", phase: "idle", prepare: { model, _ in
            model.settings.overlayAlwaysVisible = true
        }),
        overlayScene("overlay-idle-operators", "Overlay idle with Refine, Translate and Input on, Refine and Input pinned", phase: "idle", prepare: { model, _ in
            model.settings.overlayAlwaysVisible = true
            model.settings.refine = true
            model.settings.translate = true
            model.settings.focusedInput = true
            model.settings.pinnedOperators = ["R", "I"]
        }),
        overlayScene("overlay-recording", "Overlay while the hotkey is held: the recording trace (no microphone: the placeholder wave at the frozen time)", phase: "recording", prepare: { model, _ in
            model.settings.refine = true
            model.settings.focusedInput = true
        }),
        overlayScene("overlay-handsfree", "Overlay in a hands-free turn: the trace with the hint over it", phase: "recording", prepare: { model, _ in
            model.settings.focusedInput = true
        }, after: { _, overlay in
            overlay.setHandsFreeHint("⏎ send · ⌃` type · esc discard")
        }),
        overlayScene("overlay-processing", "Overlay while the turn is processed (phase finalizing, processing line not at the caret)", phase: "finalizing", prepare: { model, _ in
            model.settings.refine = true
            model.settings.focusedInput = true
        }),
        overlayScene("overlay-notice", "Overlay with a plain notice", phase: "notice", after: { _, overlay in
            overlay.notice = "Select some text first"
        }),
        overlayScene("overlay-notice-detail", "Overlay with a notice and a second line", phase: "notice", after: { _, overlay in
            overlay.notice = "Refine did not run"
            overlay.noticeDetail = "The language model's key was refused"
        }),
        overlayScene("overlay-saved", "Overlay's saved card after a meeting: link notice with the meeting's name and the Name button", phase: "notice", after: { _, overlay in
            overlay.notice = "Meeting saved"
            overlay.noticeDetail = "2026-12-27 10.30 Weekly sync"
            overlay.noticeAction = {}
            overlay.noticeRenameAction = {}
            overlay.noticeRenameLabel = "Rename"
        }),
        overlayScene("overlay-meeting", "Overlay idle while a meeting is recorded since 1 min 15 s: the red meeting card", phase: "idle", after: { _, overlay in
            overlay.meetingStart = fixedDate.addingTimeInterval(-75)
        }),
        overlayScene("overlay-reminder", "Overlay's calendar reminder card", phase: "reminder", after: { _, overlay in
            overlay.reminderCaption = "Starting now"
            overlay.reminderTitle = "Weekly sync with the platform team"
            overlay.reminderDetail = "10:30 – 11:00"
            overlay.reminderMeetingID = "reference-meeting"
        }),
        overlayScene("overlay-naming", "Overlay listening to a meeting's name, two words heard, Return and Esc caught", phase: "naming", after: { _, overlay in
            overlay.namingHeard = "Weekly sync"
            overlay.namingKeysActive = true
        }),
        overlayScene("overlay-tray", "Overlay idle with the hover tray open (mouse inside, no chip hovered)", phase: "idle", prepare: { model, _ in
            model.settings.overlayAlwaysVisible = true
            model.settings.refine = true
            model.settings.focusedInput = true
        }, after: { _, overlay in
            overlay.pointerInside = true
            overlay.trayOpen = true
        }),
        overlayScene("overlay-tray-hover", "Overlay tray open with the Refine chip hovered (its pin badge shows)", phase: "idle", prepare: { model, _ in
            model.settings.overlayAlwaysVisible = true
            model.settings.refine = true
            model.settings.focusedInput = true
        }, after: { _, overlay in
            overlay.pointerInside = true
            overlay.trayOpen = true
            overlay.hoveredChip = "R"
        }),
        overlayScene("overlay-tooltip", "Overlay recording with the Refine chip hovered: the drawn tooltip", phase: "recording", prepare: { model, _ in
            model.settings.refine = true
            model.settings.focusedInput = true
        }, after: { _, overlay in
            overlay.pointerInside = true
            overlay.hoveredChip = "R"
        }),
    ]

    // MARK: - Caret indicator, menu-bar dropdown, status-item menu, Push-to-Act

    static let panels: [Scene] = [
        // CaretIndicatorController.start() polls the Accessibility API of the app in front for the
        // text caret; the scene makes the real panel (makePanel) and places it with the real
        // layout function for a made-up caret rectangle instead.
        Scene(name: "caret-indicator", summary: "Caret indicator panel 44 x 14 under a caret at (600, 400), clock frozen", settle: 0.8, activates: false) { harness in
            ReferenceHooks.frozenDate = fixedDate
            let controller = CaretIndicatorController()
            harness.keep.append(controller)
            let panel = controller.makePanel()
            controller.panel = panel
            let caret = CGRect(x: 600, y: 400, width: 2, height: 18)
            if let primary = NSScreen.screens.first,
               let frame = CaretIndicatorLayout.frame(caret: caret, primaryHeight: primary.frame.height, screens: NSScreen.screens.map(\.visibleFrame)) {
                panel.setFrame(frame, display: true)
            }
            panel.orderFrontRegardless()
            harness.track(panel, role: "caret")
            harness.dumpState(["scene=caret-indicator", "caret=600 400 2 18 (top-left origin)", "frozenDate=\(fixedDate.timeIntervalSince1970)"])
        },
        menuBarScene("menubar-controls", "Menu-bar dropdown (real NSPopover under the real status item), Controls tab, idle") { _ in },
        menuBarScene("menubar-operators", "Menu-bar dropdown, Operators tab, Refine and Input on") { model in
            ReferenceHooks.flags.insert("menubar.operators")
            model.settings.refine = true
            model.settings.focusedInput = true
        },
        menuBarScene("menubar-recording", "Menu-bar dropdown, Controls tab, while a meeting is recorded and push-to-talk is warm") { model in
            model.settings.hotkeyEnabled = true
            model.sessionOwner = .hotkey
            model.isRunning = true
            model.sessionState = "listening"
            model.captureState = "warm"
            model.meetingRecording = true
        },
        menuBarScene("menubar-overlay-visible", "Menu-bar dropdown with \"Keep overlay visible\" on: no tab picker") { model in
            model.settings.overlayAlwaysVisible = true
        },
        Scene(name: "status-menu", summary: "Status-item right-click menu (History, Settings…, Quit untype), opened by the controller's own showMenu()", settle: 1.5, activates: false, modal: true) { harness in
            let model = harness.makeModel()
            let controller = makeMenuBarController(harness, model)
            // showMenu() runs the menu's tracking loop and returns only when the menu closes;
            // the harness' timers go on inside it and the process ends with the menu open.
            harness.after(0.4) {
                controller.showMenu()
            }
            harness.dumpSettings(model)
        },
        Scene(name: "push-to-act", summary: "Push-to-Act pop-up (PushToActPanelController.show) on a selected sentence, default choice", settle: 1.0, activates: false) { harness in
            let model = harness.makeModel()
            let controller = PushToActPanelController()
            harness.keep.append(controller)
            controller.show(
                choice: PushToActChoice(settings: model.settings, alternativeAvailable: false),
                selectedText: "Please find attached the revised offer. We kept the delivery date and changed the payment terms as discussed on Tuesday.",
                primaryModel: model.settings.llmModel,
                alternativeModel: nil,
                alternative2Model: nil,
                onRun: { _ in },
                onCancel: { print("NOTE push-to-act cancelled (the panel lost the keyboard)") }
            )
            if let panel = controller.panel {
                harness.track(panel, role: "panel")
                harness.keyWindow = panel
            }
            harness.dumpSettings(model)
        },
        Scene(name: "push-to-act-translate", summary: "Push-to-Act pop-up with Refine and Translate on, an alternative model available, whole field instead of a selection", settle: 1.0, activates: false) { harness in
            let model = harness.makeModel()
            model.settings.altLlmProvider = "anthropic"
            model.settings.altLlmModel = "claude-sonnet-4-5"
            let controller = PushToActPanelController()
            harness.keep.append(controller)
            var choice = PushToActChoice(settings: model.settings, alternativeAvailable: true)
            choice.refine = true
            choice.translate = true
            controller.show(
                choice: choice,
                selectedText: "Καλημέρα σας, σας στέλνω την αναθεωρημένη προσφορά.",
                wholeFieldName: "whole field",
                primaryModel: model.settings.llmModel,
                alternativeModel: model.settings.altLlmModel,
                alternative2Model: nil,
                onRun: { _ in },
                onCancel: { print("NOTE push-to-act cancelled (the panel lost the keyboard)") }
            )
            if let panel = controller.panel {
                harness.track(panel, role: "panel")
                harness.keyWindow = panel
            }
            harness.dumpSettings(model)
        },
    ]

    /// The real controller: it adds a status item to the menu bar for the seconds of the scene.
    static func makeMenuBarController(_ harness: Harness, _ model: UntypeUIModel) -> UntypeMenuBarController {
        // The main window the controller is given is made as the app makes it, but not shown.
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: model.settings.windowWidth, height: model.settings.windowHeight),
            styleMask: [.titled, .closable, .miniaturizable, .resizable],
            backing: .buffered,
            defer: false
        )
        window.isReleasedWhenClosed = false
        let controller = UntypeMenuBarController(window: window, model: model, openTab: { _ in }, openSettings: {})
        harness.keep.append(controller)
        harness.keep.append(window)
        return controller
    }

    static func menuBarScene(_ name: String, _ summary: String, configure: @escaping @MainActor (UntypeUIModel) -> Void) -> Scene {
        Scene(name: name, summary: summary, settle: 1.6) { harness in
            let model = harness.makeModel()
            configure(model)
            let controller = makeMenuBarController(harness, model)
            // The status item needs a moment to get its place in the menu bar.
            harness.after(0.4) {
                guard let button = controller.statusItem.button else {
                    print("NOTE the status item has no button")
                    return
                }
                // The button's own action, called directly (NSApp.currentEvent is nil: a left click).
                controller.statusItemClicked(button)
                if let window = controller.popover.contentViewController?.view.window {
                    harness.track(window, role: "popover")
                    harness.keyWindow = window
                }
            }
            harness.dumpSettings(model)
        }
    }

    // MARK: - Transcription and assistant windows (the controllers' own makeWindow)

    static func meetingFolder() -> URL {
        let folder = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Meetings/2026-12-27 10.30 Weekly sync")
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        return folder
    }

    static func transcriptLines() -> [TranscriptionLine] {
        let texts: [(MeetingSide, String?, String, String?)] = [
            (.call, "1", "Good morning everyone, shall we start with the release?", nil),
            (.you, nil, "Yes. Build 112 is packaged and notarized, the cask is updated.", nil),
            (.call, "2", "Το πρόγραμμα δοκιμών είναι έτοιμο για την Πέμπτη.", "The test plan is ready for Thursday."),
            (.you, nil, "Ωραία, στείλε μου τη λίστα μετά τη συνάντηση.", "Good, send me the list after the meeting."),
            (.call, "1", "One open point: the meeting recording should go on when the live transcription loses its connection.", nil),
        ]
        return texts.enumerated().map { index, item in
            TranscriptionLine(id: index + 1, segment: MeetingSegment(
                startMs: index * 9_000, endMs: index * 9_000 + 6_500, side: item.0, speaker: item.1,
                language: item.3 == nil ? "en" : "el", text: item.2, english: item.3
            ))
        }
    }

    static func transcriptionScene(_ name: String, _ summary: String, configure: @escaping @MainActor (MeetingTranscriptFeed) -> Void) -> Scene {
        Scene(name: name, summary: summary) { harness in
            let feed = MeetingTranscriptFeed()
            configure(feed)
            let controller = UntypeTranscriptionWindowController(feed: feed, openAssistant: {})
            harness.keep.append(controller)
            let window = controller.makeWindow()
            controller.window = window
            harness.show(window)
            harness.dumpState([
                "scene=\(name)", "isRecording=\(feed.isRecording)", "meetingName=\(feed.meetingName)", "lines=\(feed.lines.count)",
                "attachments=\(feed.attachments.count)", "inProgress=\(feed.inProgress)", "accountWarning=\(feed.accountWarning ?? "")",
            ] + feed.lines.map { "line \($0.id) \($0.segment.side.rawValue) \($0.segment.startMs) \($0.segment.speaker ?? "-") | \($0.segment.text) | \($0.segment.english ?? "-")" })
        }
    }

    static func textAttachment(in folder: URL) -> TranscriptionAttachment {
        let file = folder.appendingPathComponent("attachments/001-notes.txt")
        try? FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        try? "Release checklist\n- notarize\n- update the cask\n- verify focused input".write(to: file, atomically: true, encoding: .utf8)
        let attachment = MeetingAttachment(
            id: 1, clip: 1, offsetMs: 20_000, time: "00:20", attachedAt: fixedDate, kind: .text,
            file: "attachments/001-notes.txt", bytes: 71, originalName: nil, characters: 71, width: nil, height: nil
        )
        return TranscriptionAttachment(attachment: attachment, position: 2)
    }

    static let meetingWindows: [Scene] = [
        transcriptionScene("transcription-empty", "Transcription window 540 x 620, no meeting yet") { _ in },
        transcriptionScene("transcription-lines", "Transcription window after a meeting: five lines (two with an English line), a text attachment after the second") { feed in
            let folder = meetingFolder()
            feed.meetingName = folder.lastPathComponent
            feed.meetingFolder = folder
            feed.lines = transcriptLines()
            feed.attachments = [textAttachment(in: folder)]
        },
        transcriptionScene("transcription-recording", "Transcription window while recording: five lines, words in progress on both sides, the account warning banner") { feed in
            let folder = meetingFolder()
            feed.meetingName = folder.lastPathComponent
            feed.meetingFolder = folder
            feed.isRecording = true
            feed.lines = transcriptLines()
            feed.attachments = [textAttachment(in: folder)]
            feed.inProgress = [.you: "and I will send the", .call: "so the next step is"]
            feed.accountWarning = "The Soniox balance is low: $3.20 left."
        },
        assistantScene("assistant-empty", "Meeting assistant window 460 x 620, a model chosen, no meeting, no messages") { _ in },
        assistantScene("assistant-conversation", "Meeting assistant after a meeting: two questions, two answers (Markdown), a note") { model in
            model.hasMeeting = true
            model.meetingName = "2026-12-27 10.30 Weekly sync"
            model.modelLabel = "azure / gpt-5.1"
            model.messages = [
                AssistantMessage(id: 1, role: .user, text: "What was decided about the release?"),
                AssistantMessage(id: 2, role: .assistant, text: "Build **112** is packaged and notarized, and the Homebrew cask is updated.\n\n- The test plan is ready for Thursday.\n- One open point: recording must go on when live transcription loses its connection."),
                AssistantMessage(id: 3, role: .note, text: "The meeting ended; the full transcript was read."),
                AssistantMessage(id: 4, role: .user, text: "Who owns the open point?"),
                AssistantMessage(id: 5, role: .assistant, text: "Nobody was named. Speaker 1 raised it; you may want to assign it."),
            ]
        },
        assistantScene("assistant-busy", "Meeting assistant while recording: one question, the answer being written, an activity line") { model in
            model.hasMeeting = true
            model.isRecording = true
            model.meetingName = "2026-12-27 10.30 Weekly sync"
            model.messages = [AssistantMessage(id: 1, role: .user, text: "Summarise what was said so far.")]
            model.isBusy = true
            model.streaming = "So far the team confirmed that build 112 is"
            model.activity = "Reading the transcript…"
        },
        assistantScene("assistant-problem", "Meeting assistant with no model chosen: the problem notice and the model picker in the conversation") { model in
            model.choice = nil
            model.problem = "Choose a model for the assistant first."
        },
        assistantScene("assistant-model-popover", "Meeting assistant with the model popover open (provider and model pickers)", settle: 2.5) { model in
            model.problem = "__popover__"
        },
    ]

    static let catalogJSON = """
    {"providers":[
      {"id":"azure","name":"Azure OpenAI","configured":true,"models":[{"id":"gpt-5.1","name":"GPT-5.1"},{"id":"gpt-5.4","name":"GPT-5.4"}]},
      {"id":"anthropic","name":"Anthropic","configured":true,"models":[{"id":"claude-sonnet-4-5","name":"Claude Sonnet 4.5"}]},
      {"id":"openai","name":"OpenAI","configured":false,"models":[{"id":"gpt-5.1","name":"GPT-5.1"}]}
    ]}
    """

    /// The assistant's window starts the helper process in `show()`; the scene calls only
    /// `makeWindow()`. The model is given an installation (paths that are never run) so that the
    /// view is the one of the packaged app, and the catalog the helper would report.
    static func assistantScene(_ name: String, _ summary: String, settle: Double = 1.0, configure: @escaping @MainActor (MeetingAssistantModel) -> Void) -> Scene {
        Scene(name: name, summary: summary, settle: settle) { harness in
            let installation = MeetingAssistantInstallation(node: URL(fileURLWithPath: "/nonexistent/untype-node"), script: URL(fileURLWithPath: "/nonexistent/main.js"))
            let model = MeetingAssistantModel(installation: installation)
            model.catalog = try? JSONDecoder().decode(MeetingAssistantCatalog.self, from: Data(catalogJSON.utf8))
            model.choice = MeetingAssistantSettings.Choice(provider: "azure", model: "gpt-5.1")
            configure(model)
            let opensPopover = model.problem == "__popover__"
            if opensPopover { model.problem = nil }
            let controller = UntypeAssistantWindowController(model: model)
            harness.keep.append(controller)
            let window = controller.makeWindow()
            controller.window = window
            harness.show(window)
            if opensPopover {
                // A popover that opens before the app is in front closes at once. The view is
                // made again with the popover open as soon as the window is key (at most 2 s).
                @MainActor func open(_ tries: Int) {
                    if (NSApp.isActive && window.isKeyWindow) || tries == 0 {
                        ReferenceHooks.flags.insert("assistant.showsModel")
                        window.contentView = NSHostingView(rootView: UntypeAssistantView(model: model))
                    } else {
                        harness.after(0.1) { open(tries - 1) }
                    }
                }
                open(20)
            }
            harness.dumpState([
                "scene=\(name)", "hasMeeting=\(model.hasMeeting)", "isRecording=\(model.isRecording)", "meetingName=\(model.meetingName)",
                "choice=\(model.choice.map { "\($0.provider) / \($0.model)" } ?? "nil")", "isBusy=\(model.isBusy)", "streaming=\(model.streaming)",
                "activity=\(model.activity ?? "")", "problem=\(model.problem ?? "")", "catalog=\(catalogJSON.replacingOccurrences(of: "\n", with: " "))",
            ] + model.messages.map { "message \($0.id) \($0.role.rawValue) | \($0.text.replacingOccurrences(of: "\n", with: "\\n"))" })
        }
    }

    // MARK: - Video digest and conversation windows

    static func library() -> URL {
        let library = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Videos library")
        try? FileManager.default.createDirectory(at: library, withIntermediateDirectories: true)
        return library
    }

    static func digestEntries() -> [VideoDigestEntry] {
        let library = library()
        func entry(_ name: String, _ title: String, _ stage: VideoDigestJob.Stage, error: String? = nil, minutesAgo: Double, output: VideoDigestOutput, html: Bool) -> VideoDigestEntry {
            let folder = library.appendingPathComponent(name)
            try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            return VideoDigestEntry(
                folder: folder, title: title, stage: stage, error: error, updated: fixedDate.addingTimeInterval(-minutesAgo * 60),
                html: html ? folder.appendingPathComponent("digest.html") : nil,
                transcriptHTML: output == .digest || !html ? nil : folder.appendingPathComponent("transcript.html"), output: output
            )
        }
        return [
            entry("2026-12-27 How GPUI renders text", "How GPUI renders text", .done, minutesAgo: 12, output: .digest, html: true),
            entry("2026-12-26 Echo cancellation explained", "Echo cancellation explained, from the far end to the residual", .done, minutesAgo: 60 * 20, output: .both, html: true),
            entry("2026-12-25 Swift concurrency in practice", "Swift concurrency in practice", .analyzed, minutesAgo: 60 * 44, output: .transcript, html: false),
            entry("2026-12-24 A video that failed", "A video that failed", .transcribed, error: "The video has no captions and its sound could not be downloaded.", minutesAgo: 60 * 70, output: .digest, html: false),
        ]
    }

    static func digestScene(_ name: String, _ summary: String, settle: Double = 1.0, configure: @escaping @MainActor (VideoDigestModel) -> Void) -> Scene {
        Scene(name: name, summary: summary, settle: settle) { harness in
            let model = VideoDigestModel()
            configure(model)
            let controller = VideoDigestWindowController(model: model)
            harness.keep.append(controller)
            let window = controller.makeWindow()
            controller.window = window
            harness.show(window)
            harness.dumpState([
                "scene=\(name)", "address=\(model.address)", "language=\(model.language)", "docx=\(model.docx)", "output=\(model.output.rawValue)",
                "running=\(model.running ?? "")", "progress=\(model.progress)", "waiting=\(model.waiting)", "problem=\(model.problem ?? "")",
            ] + model.entries.map { "entry \($0.title) | \($0.stage.rawValue) | \($0.error ?? "-") | \($0.updated.timeIntervalSince1970) | \($0.output.rawValue) | html=\($0.html != nil)" })
        }
    }

    static func conversationScene(_ name: String, _ summary: String, configure: @escaping @MainActor (VideoTalkModel) -> Void) -> Scene {
        Scene(name: name, summary: summary) { harness in
            let controller = VideoConversationWindowController()
            harness.keep.append(controller)
            let model = controller.model
            // VideoTalkModel.open() reads the provider from the .env and the saved conversations;
            // the scene assigns the state it shows instead (`loading` keeps the provider's didSet
            // from writing the choice to the .env).
            model.loading = true
            model.entry = digestEntries()[0]
            model.results = 5
            model.contents = 2
            model.characters = 4000
            configure(model)
            model.loading = false
            let window = controller.makeWindow()
            controller.window = window
            window.title = "Talk about a video"
            harness.show(window)
            harness.dumpState([
                "scene=\(name)", "title=\(model.title)", "provider=\(model.provider?.rawValue ?? "nil")", "isTalking=\(model.isTalking)",
                "level=\(model.level)", "problem=\(model.problem ?? "")",
                "conversation.state=\(model.conversation.map { "\($0.state)" } ?? "nil")",
            ] + (model.conversation?.turns ?? []).map { "turn \($0.id) \($0.role.rawValue) | \($0.text)" })
        }
    }

    final class SilentAudio: LiveVoiceAudio, @unchecked Sendable {
        var isMuted = false
        func start(microphone: @escaping @Sendable (Data) -> Void) async throws {}
        func play(_ pcm: Data, item: String?) {}
        func interrupt() -> (item: String?, playedMilliseconds: Int) { (nil, 0) }
        func stop() async {}
    }

    /// A conversation object that is never started: no socket, no microphone.
    static func conversation(state: VideoConversation.State) -> VideoConversation? {
        guard let search = try? WebSearchSettings(results: 5, contents: 2, characters: 4000) else { return nil }
        let settings = VideoConversationSettings(provider: .gemini, model: "reference-live-model", apiKey: "", transcriptionModel: nil, searchKey: "", search: search)
        let tool = WebSearchTool(apiKey: "", settings: search)
        let kept = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Videos library/conversations")
        let conversation = VideoConversation(title: "How GPUI renders text", instruction: "", toolbox: tool, search: tool, keptIn: kept, settings: settings, audio: SilentAudio())
        conversation.turns = [
            VideoConversationTurn(id: 0, role: .user, text: "What does the video say about glyph caching?", at: fixedDate.addingTimeInterval(-40)),
            VideoConversationTurn(id: 1, role: .model, text: "It explains that glyphs are rasterised once per sub-pixel position and kept in an atlas on the GPU, so that a frame only draws quads.", at: fixedDate.addingTimeInterval(-30)),
            VideoConversationTurn(id: 2, role: .tool, text: "Searched the web: gpui glyph atlas", at: fixedDate.addingTimeInterval(-20)),
            VideoConversationTurn(id: 3, role: .user, text: "And how many positions are there?", at: fixedDate.addingTimeInterval(-10)),
        ]
        conversation.state = state
        return conversation
    }

    static let videoWindows: [Scene] = [
        digestScene("digest-empty", "Video digest window 640 x 560, no library entries, empty address") { _ in },
        digestScene("digest-list", "Video digest window with four entries (done, done with both outputs, analysed, failed), an address typed") { model in
            model.address = "https://www.youtube.com/watch?v=dQw4w9WgXcQ"
            model.entries = digestEntries()
        },
        digestScene("digest-running", "Video digest window while a digest is made: progress line, one waiting") { model in
            model.address = ""
            model.language = "Greek"
            model.docx = true
            model.output = .both
            model.entries = digestEntries()
            model.running = "How GPUI renders text"
            model.progress = "Analysing the transcript…"
            model.waiting = 1
        },
        digestScene("digest-problem", "Video digest window with a problem line") { model in
            model.address = "not an address"
            model.entries = digestEntries()
            model.problem = "This is not a YouTube address."
        },
        digestScene("digest-channels", "Channels and topics sheet (600 x 620) on the Video digest window, empty library", settle: 2.0) { model in
            ReferenceHooks.values["digest.channelsLibrary"] = library().path
            model.entries = digestEntries()
        },
        conversationScene("conversation-idle", "Video conversation window 600 x 560 on a video, no model chosen yet") { _ in },
        conversationScene("conversation-ready", "Video conversation window, Gemini chosen, not talking") { model in
            model.provider = .gemini
        },
        conversationScene("conversation-talking", "Video conversation window while talking: listening, level 0.4, four turns") { model in
            model.provider = .gemini
            model.level = 0.4
            model.conversation = conversation(state: .listening)
        },
        conversationScene("conversation-ended", "Video conversation window after the conversation ended") { model in
            model.provider = .gemini
            model.conversation = conversation(state: .ended(nil))
        },
    ]

    // MARK: - Update window (UntypeUpdateWindowController.makeWindow and its show rule)

    static let release = UntypeRelease(
        tag: "v0.1.0-b113", version: "0.1.0", build: 113,
        notes: "## What changed\n\n- A meeting recording goes on when its live transcription loses the connection.\n- The overlay shows the meeting's name while it is saved.\n- Fixes for the Homebrew cask.\n",
        page: URL(string: "https://example.invalid/release")!, archive: URL(string: "https://example.invalid/untype.zip")!,
        archiveName: "untype-0.1.0-b113.zip", checksums: URL(string: "https://example.invalid/checksums.txt")!
    )

    static func updateScene(_ name: String, _ summary: String, configure: @escaping @MainActor (UntypeUpdateModel) -> Void) -> Scene {
        Scene(name: name, summary: summary, settle: 1.0, activates: false) { harness in
            let model = UntypeUpdateModel()
            configure(model)
            let controller = UntypeUpdateWindowController(model: model)
            harness.keep.append(controller)
            // show(): in front without activating the app or taking the keyboard.
            controller.show()
            if let window = controller.window {
                harness.track(window)
            }
            harness.dumpState(["scene=\(name)", "phase=\(model.phase)", "release=\(model.release.map { "\($0.version) build \($0.build)" } ?? "nil")", "current=\(UntypeAppVersion.current.label)", "notes=\(release.notes.replacingOccurrences(of: "\n", with: "\\n"))"])
        }
    }

    static let update: [Scene] = [
        updateScene("update-available", "Update window: build 113 is available, with its notes") { model in
            model.release = release
            model.phase = .available
        },
        updateScene("update-installing", "Update window while the update downloads") { model in
            model.release = release
            model.phase = .installing("Downloading… 42%")
        },
        updateScene("update-failed", "Update window after a failed install") { model in
            model.release = release
            model.phase = .failed("The download's checksum does not match.")
        },
        updateScene("update-none", "Update window with no release known") { model in
            model.phase = .upToDate
        },
    ]
}
