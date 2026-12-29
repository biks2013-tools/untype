import AppKit
import ApplicationServices
import Carbon.HIToolbox
import Combine
import Foundation
import SwiftUI
import UniformTypeIdentifiers
import UntypeCore

func dispatchToUI(_ work: @escaping @MainActor @Sendable () -> Void) {
    DispatchQueue.main.async {
        MainActor.assumeIsolated {
            work()
        }
    }
}

@MainActor
enum UntypeUISessionOwner {
    case manual
    case hotkey
}

final class HotkeySessionControl: RuntimeAudioGate, @unchecked Sendable {
    let lock = NSLock()
    var gateOpen = false
    /// Recent microphone samples while the gate is open, for the overlay trace.
    let waveform = UntypeWaveformBuffer()

    func isOpen() -> Bool {
        lock.lock()
        defer { lock.unlock() }
        return gateOpen
    }

    func open() {
        waveform.clear()
        lock.lock()
        gateOpen = true
        lock.unlock()
    }

    func close() {
        lock.lock()
        gateOpen = false
        lock.unlock()
    }

    func observeAudioSamples(_ pcm: Data) {
        guard isOpen() else {
            return
        }
        waveform.append(pcm: pcm, at: RecClock.uptime)
    }
}

@MainActor
final class UntypeUIModel: ObservableObject {
    @Published var settings: UntypeUISettings
    @Published var sessionState = "idle"
    @Published var captureState = "idle"
    @Published var latestTranscript = ""
    @Published var timeline = UntypeUITimelineState()
    @Published var events: [String] = []
    @Published var isRunning = false
    @Published var hotkeyPressed = false {
        didSet {
            updateMeetingMicrophoneMute()
            // A spoken conversation about a video must not hear the dictation (FR-90).
            videoDigest.dictating = hotkeyPressed
            if hotkeyPressed != oldValue {
                updateOutputVolumeDuck()
            }
        }
    }
    /// The Mac's sound, lowered while the user dictates to the assistant.
    var outputVolumeDuck = OutputVolumeDuck()
    @Published var hotkeyMonitorStatus = "disabled"
    @Published var audioStatus = "idle"
    /// Bumped whenever a prompt file changes on disk, so open editors refresh.
    @Published var promptRevision = 0
    /// Opens the main window at a monitor tab ("history", "events").
    var showMainWindow: ((String) -> Void)?
    /// Opens the Settings window, optionally at a tab ("general", "prompts").
    var showSettingsWindow: ((String?) -> Void)?
    /// Selected tab of the Settings window.
    @Published var settingsTab = "general"

    var overlay: RecOverlay?
    var hotkeyMonitor: RecHotkeyMonitor?
    var pushToActPanel: RecPanel?
    let promptStore = PromptFileStore(directory: PromptFileStore.userDirectory())
    var promptWatcher: RecPromptWatcher?

    var runtime: UntypeRuntimeSession?
    var sessionTask: Task<Void, Never>?
    var sessionOwner: UntypeUISessionOwner?
    /// Which session start is the current one. A start that was given up or
    /// replaced finds another number and leaves the model alone.
    var sessionGeneration = 0
    var hotkeySessionControl: HotkeySessionControl?

    /// Meeting recording (both sides of a call, separate from push-to-talk).
    let meetingRecorder = RecMeetingRecorder()
    /// The running session takes its audio from the meeting's microphone.
    /// The live transcript of the meeting, for the transcription window.
    let transcriptFeed = MeetingTranscriptFeed()
    var showTranscriptionWindow: (() -> Void)?
    /// The meeting assistant: answers questions about the meeting being
    /// recorded, or the last one (plan-078).
    let assistant = MeetingAssistantModel()
    var showAssistantWindow: (() -> Void)?
    /// Digests of videos (plan-080): the window's and the iPhone's requests.
    let videoDigest = RecVideoDigest()
    var showVideoDigestWindow: (() -> Void)?
    /// Looks for newer releases of untype and installs them (plan-079).
    let updater = UntypeUpdateModel()
    /// Why an update cannot be offered or installed right now (nil: it can).
    var updateBusyReason: String? {
        if meetingRecorder.isRecording || meetingBusy {
            return "A meeting is being recorded."
        }
        if hotkeyPressed {
            return "A dictation is in progress."
        }
        return nil
    }
    /// Whether the assistant window is the one the user types in now.
    var assistantWindowIsKey: (() -> Bool)?
    @Published var meetingRecording = false
    /// Starting, or saving the transcript after the stop.
    @Published var meetingBusy = false
    @Published var lastMeetingFolder: URL?
    /// Listens to the spoken name of a saved meeting.
    let meetingNamer = RecMeetingNamer()
    var namingFolder: URL?
    var namingLLM: LLMConfig?

    /// Today's meetings from the calendar command (Settings → Meetings →
    /// Calendar), refreshed every few minutes.
    var calendarMeetings: [CalendarMeeting] = []
    /// What the calendar is doing, for Settings ("6 meetings today", an error).
    @Published var calendarStatus = ""
    var calendarMe: String?
    var calendarTimer: RecTimer?
    var calendarRefreshedAt: Date?
    var calendarRefreshing = false
    var reminderQueue = MeetingReminderQueue()
    /// The calendar meeting the current recording was started for (from
    /// the reminder's Record), and when the recording started.
    var recordingCalendarMeeting: CalendarMeeting?
    var recordingStartedAt: Date?
    static let calendarRefreshInterval: TimeInterval = 5 * 60

    /// Microphone samples of the current push-to-talk turn, for the overlay trace.
    var microphoneWaveform: UntypeWaveformBuffer? {
        hotkeySessionControl?.waveform
    }
    var warmSessionRecycleTask: Task<Void, Never>?
    var restartWarmSessionAfterStop = false
    var warmSessionRecycleInFlight = false
    /// The UI is stopping the runtime (release, warm recycle); a press now
    /// cannot use it.
    var runtimeStopInFlight = false
    /// A press that arrived while `runtimeStopInFlight`: it starts its turn
    /// as soon as the previous one is delivered, instead of being lost.
    var hotkeyPressQueued = false
    /// When the hotkey went down (system uptime), to tell a tap from a hold.
    var hotkeyPressedAt: TimeInterval?
    /// A tap started this turn: it records hands-free until Enter (type and
    /// send), the hotkey again (type only) or Esc (discard).
    @Published var hotkeyHandsFree = false
    /// The turn was finished with Enter: Return is pressed in the field once
    /// its text is delivered.
    var sendAfterDelivery = false
    lazy var handsFreeKeys = RecKeys { [weak self] confirm in
        dispatchToUI { [weak self] in
            self?.finishHandsFreeTurn(confirm ? .typeAndSend : .discard, source: confirm ? "enter" : "esc")
        }
    }
    /// A Push-to-Act run is reading the selection, showing its pop-up or processing.
    var selectionHotkeyInFlight = false
    var lastAudioEventCategory: String?
    var lastAudioEventLoggedAt = Date.distantPast
    var workspaceActivationObserver: NSObjectProtocol?
    var lastExternalFocusedInputApplication: RecApp?
    var sessionFocusedInputApplication: RecApp?
    /// The app the user was in when a turn's text was delivered to the app
    /// the dictation started in; it gets the focus back after delivery.
    var focusedInputReturnApplication: RecApp?
    /// Types the current push-to-talk turn into the focused control live.
    var liveTyper: RecTyper?
    /// untype is listening to learn the user's voice.
    @Published var voiceLearnPending = false
    /// The saved sample of the user's voice (nil: not learned yet).
    @Published var voiceSample: VoiceSample? = UntypeUIModel.savedVoiceSample()
    /// What the learning is doing, or how it ended, for Settings.
    @Published var voiceLearnStatus = ""
    /// The user's dictionary (plan-073): words speech recognition is told
    /// to expect, and what is written for what it wrote instead.
    @Published var dictionary: UserDictionary = (try? UserDictionaryStore.load()) ?? .empty
    @Published var dictionaryStatus = UntypeUIModel.dictionaryFileProblem() ?? ""
    /// The word untype is listening to right now (Teach).
    @Published var dictionaryTeaching: String?
    /// The dictionary file cannot be read: it is not written over.
    var dictionaryFileUnreadable = UntypeUIModel.dictionaryFileProblem() != nil
    /// The dictionary the running session was built with.
    var sessionDictionary = UserDictionary.empty
    var teachTranscript = LiveTranscriptText()
    /// The voice-filter mode the running session was built with.
    var sessionVoiceFilter: SonioxVoiceFilterMode?
    /// The sentence around the caret at press time (see `SentenceAnchor`).
    var sentenceAnchor: RecSentenceAnchor?
    /// Where this turn's text goes, to read it back when the turn ends: the
    /// user may edit it in the field while dictating (plan-071).
    var turnFieldAnchor: RecTurnField?
    /// The turn's text was edited in the field and is what the model
    /// processed: the delivery replaces it there.
    var replacesEditedFieldText = false
    /// Refine, Translate or Ask processes this turn's text (the field was
    /// asked for it).
    var turnTextIsProcessed = false
    let warmSessionRecycleNanoseconds: UInt64 = 5 * 60 * 1_000_000_000
    /// Per-turn inputs (the selected text) and the Ask conversation; both
    /// outlive the per-turn runtimes, which read them.
    let turnContext = UntypeTurnContext()
    /// The ⌘C selection read of this turn; it restores the clipboard, so the
    /// screenshot is copied only after it.
    var selectionCopyTask: Task<Void, Never>?
    let askConversation = AskConversation()
    /// Session and diagnostic events, persisted (see `UntypeEventLogFile`).
    let eventLogFile = UntypeEventLogFile(url: UntypeEventLogFile.userFile())
    /// Re-warm after the hotkey runtime ended on its own (the provider closed
    /// the socket, a network or microphone error); `WarmSessionRecovery` sets
    /// the backoff.
    var warmSessionRewarmTask: Task<Void, Never>?
    var warmSessionRewarmAttempts = 0
    var providerAlertThrottle = AlertThrottle()
    /// Low Soniox balance warning (Settings → Speech → Soniox balance).
    @Published var balanceStatus = ""
    @Published var balanceChecking = false
    /// Settings → Language Models → Check (plan-085): the last result of
    /// each slot, with the settings it was for.
    @Published var languageModelChecks: [LLMSlot: LanguageModelCheck] = [:]
    /// Settings → Language Models: the deployment the primary model calls
    /// when it is not the model typed there (AZURE_OPENAI_DEPLOYMENT).
    @Published var primaryDeploymentNote: String?
    /// The overlay notice of the turn being delivered (plan-085).
    var pendingTurnNotice: ProviderAccountAlert?
    /// Language models the session runs without (plan-085).
    var llmSetupProblems: [LLMSetupProblem] = []
    var balanceWarningPolicy = BalanceWarningPolicy()
    var lastBalanceCheck: Date?
    var balanceTimer: RecTimer?
    var warmSessionListeningSince: Date?
    let audioEventInterval: TimeInterval = 2

    init() {
        let result = UntypeUISettingsStore.loadForUI()
        settings = result.settings
        if let errorMessage = result.errorMessage {
            appendEvent("diagnostic.warning: \(errorMessage)")
        }
        installFocusedInputApplicationTracker()
        installPromptWatcher()
    }

    /// Session-shaping settings (provider, protocol mode, LLM, hotkey) can be
    /// changed while idle or while the hotkey session is only warm; `update`
    /// restarts the warm session. They stay locked during a push-to-talk turn
    /// and during a manual session.
    var canReshapeSession: Bool {
        !isRunning || (sessionOwner == .hotkey && captureState == "warm" && !hotkeyPressed)
    }

    func installPromptWatcher() {
        let watcher = RecPromptWatcher(store: promptStore) { [weak self] names in
            self?.promptFilesChanged(names)
        }
        watcher.start()
        promptWatcher = watcher
    }

    /// Hot reload: sessions read the prompts when they start, so an idle warm
    /// push-to-talk session is recycled at once and the next turn uses the new
    /// prompts. A turn in progress is never interrupted — the warm session is
    /// restarted after release anyway and re-reads the prompts then.
    func promptFilesChanged(_ names: [String]) {
        promptRevision += 1
        appendEvent("prompts.reloaded: \(names.joined(separator: ", "))")
        if sessionOwner == .hotkey, runtime != nil, captureState == "warm", !hotkeyPressed {
            appendEvent("diagnostic.info: [untype] restarting warm push-to-talk session to apply the prompts")
            stopHotkeyWarmSession(restartAfterStop: true)
        } else if sessionOwner == .manual {
            appendEvent("diagnostic.info: [untype] the running session keeps its prompts; they apply from the next session")
        }
    }

    func configureHotkeyServices() {
        hotkeyMonitor?.configure(settings: settings)
        reconcileHotkeyWarmSession()
    }

    func installFocusedInputApplicationTracker() {
        rememberFocusedInputCandidate(RecWorkspace.shared.frontmostApplication)
        workspaceActivationObserver = RecWorkspace.shared.notificationCenter.addObserver(
            forName: RecWorkspace.didActivateApplicationNotification,
            object: nil,
            queue: .main
        ) { [weak self] notification in
            guard let application = notification.userInfo?[RecWorkspace.applicationUserInfoKey] as? RecApp else {
                return
            }
            RecTask.main { @MainActor [weak self] in
                self?.rememberFocusedInputCandidate(application)
            }
        }
    }

    func rememberFocusedInputCandidate(_ application: RecApp?) {
        // untype itself (its assistant window) is never the app to go back to.
        guard let application, isExternalFocusedInputApplication(application),
              application.processIdentifier != RecWorkspace.ownPID else {
            return
        }
        lastExternalFocusedInputApplication = application
    }

    func captureFocusedInputTarget(reason: String) {
        guard settings.focusedInput else {
            sessionFocusedInputApplication = nil
            return
        }
        let frontmost = RecWorkspace.shared.frontmostApplication
        rememberFocusedInputCandidate(frontmost)
        sessionFocusedInputApplication = isExternalFocusedInputApplication(frontmost)
            ? frontmost
            : lastExternalFocusedInputApplication
        if let name = sessionFocusedInputApplication?.localizedName {
            appendEvent("diagnostic.info: [untype] focused-input target captured: \(name) (\(reason))")
        }
    }

    /// Reads the selection of the app in front before anything is typed
    /// (typing would replace it). Accessibility always (no side effects);
    /// the ⌘C fallback only with the Selection operator on. Live typing is
    /// held meanwhile. Only the length is logged, never the text.
    func captureSelectedText() {
        let frontmost = RecWorkspace.shared.frontmostApplication
        guard isExternalFocusedInputApplication(frontmost) else {
            return
        }
        switch RecReader.readAccessibility() {
        case .selected(let text):
            applyCapturedSelection(text, via: "accessibility")
        case .nothingSelected:
            captureSentenceAroundCaret(in: frontmost)
        case .unsupported:
            // No readable selection; the control may still report its text
            // and caret.
            captureSentenceAroundCaret(in: frontmost)
            guard settings.selection else {
                return
            }
            liveTyper?.hold()
            selectionCopyTask = RecTask.main { @MainActor [weak self] in
                let text = await RecReader.readByCopying()
                self?.applyCapturedSelection(text, via: "copy")
            }
        }
    }

    /// Screenshot operator: captures the front window of the app in front
    /// for this turn and copies it to the clipboard. The turn waits for the
    /// capture before its LLM call; a failure is logged and the turn is not
    /// sent to the LLM.
    func captureWindowScreenshot() {
        guard settings.screenshot else {
            return
        }
        let frontmost = RecWorkspace.shared.frontmostApplication
        guard let app = frontmost, isExternalFocusedInputApplication(app) else {
            appendEvent("diagnostic.warning: [untype] screenshot: no app window in front to capture")
            return
        }
        let selectionCopy = selectionCopyTask
        turnContext.setScreenshotCapture(RecTask.main { @MainActor [weak self] in
            let screenshot = await self?.captureScreenshot(of: app)
            // The ⌘C selection read restores the clipboard when it finishes.
            await selectionCopy?.value
            if let screenshot {
                self?.copyScreenshotToClipboard(screenshot)
            }
            return screenshot
        })
    }

    /// Window text operator: reads the text of the front window of the app
    /// in front for this turn (off the main thread; the turn waits for it
    /// before its LLM call). A failure is logged and the turn is not sent
    /// to the LLM. Only the length is logged, never the text.
    func captureWindowText() {
        guard settings.windowText else {
            return
        }
        let frontmost = RecWorkspace.shared.frontmostApplication
        guard let app = frontmost, isExternalFocusedInputApplication(app) else {
            appendEvent("diagnostic.warning: [untype] window text: no app window in front to read")
            return
        }
        let pid = app.processIdentifier
        let name = app.localizedName ?? "the active app"
        let modelBox = WeakUntypeUIModelBox(self)
        turnContext.setWindowTextCapture(RecTask.detached {
            let started = RecClock.now()
            do {
                let captured = try RecWindowText.capture(pid: pid, appName: name)
                let milliseconds = Int(RecClock.now().timeIntervalSince(started) * 1000)
                dispatchToUI { [modelBox] in
                    modelBox.model?.appendEvent("diagnostic.info: [untype] window text captured (\(name), \(captured.text.count) characters\(captured.truncated ? ", cut at the limit" : ""), \(milliseconds) ms)")
                }
                return captured
            } catch {
                let message = error.localizedDescription
                dispatchToUI { [modelBox] in
                    modelBox.model?.appendEvent("diagnostic.warning: [untype] window text: \(message)")
                }
                return nil
            }
        })
    }

    /// nil (logged) when the window could not be captured.
    func captureScreenshot(of app: RecApp) async -> WindowScreenshot? {
        let name = app.localizedName ?? "the active app"
        do {
            let screenshot = try await RecScreenshot.capture(pid: app.processIdentifier, appName: name)
            let image = screenshot.image
            appendEvent("diagnostic.info: [untype] screenshot captured (\(name), \(image.pixelWidth)×\(image.pixelHeight), \(image.data.count / 1024) KB)")
            return screenshot
        } catch {
            appendEvent("diagnostic.warning: [untype] screenshot: \(error.localizedDescription)")
            return nil
        }
    }

    func copyScreenshotToClipboard(_ screenshot: WindowScreenshot) {
        do {
            try RecScreenshot.copyToClipboard(screenshot)
            appendEvent("diagnostic.info: [untype] screenshot copied to the clipboard")
        } catch {
            appendEvent("diagnostic.warning: [untype] screenshot: \(error.localizedDescription)")
        }
    }

    func applyCapturedSelection(_ text: String?, via method: String) {
        turnContext.setSelection(text)
        if let text, settings.selection {
            appendEvent("diagnostic.info: [untype] selected text captured (\(text.count) characters, \(method), \(settings.selectionRole))")
            if settings.selectionRoleValue == .context, settings.focusedInput {
                // Context: the result goes after the selection, not over it.
                RecReader.collapseSelectionToEnd()
            }
        } else if settings.selection, method == "copy" {
            appendEvent("diagnostic.info: [untype] no selected text found")
        }
        liveTyper?.resume()
    }

    /// Dictation in the middle of a sentence: remembers the sentence around
    /// the caret, so Refine processes the whole sentence and the result
    /// replaces it. Only lengths are logged, never the text.
    func captureSentenceAroundCaret(in app: RecApp?) {
        guard settings.focusedInput, let app else {
            return
        }
        let anchor: RecSentenceAnchor
        switch RecSentenceAnchor.capture(in: app) {
        case .captured(let captured):
            anchor = captured
        case .notCaptured(let reason):
            appendEvent("diagnostic.info: [untype] sentence around the cursor not captured: \(reason)")
            return
        }
        sentenceAnchor = anchor
        turnContext.setSentence(anchor.span)
        appendEvent("diagnostic.info: [untype] sentence around the cursor captured (\(anchor.span.before.count) characters before, \(anchor.span.after.count) after)")
    }

    /// Called by focused-input delivery with the final (processed) text.
    /// When that text is a whole sentence (the dictation refined with the
    /// sentence around the caret), selects the sentence in the field so the
    /// insertion replaces it. When the sentence cannot be selected, the
    /// dictation part alone is delivered instead.
    func prepareSentenceDelivery(_ text: String) async -> SentenceDeliveryPlan {
        if replacesEditedFieldText {
            // The model processed the turn's text as the user left it in
            // the field: the result replaces it there.
            replacesEditedFieldText = false
            guard let anchor = turnFieldAnchor else {
                return .notUsed
            }
            await liveTyper?.flush()
            let replacement = await anchor.replace(with: text)
            liveTyper?.discard()
            switch replacement {
            case .selected(let method):
                appendEvent("diagnostic.info: [untype] the edited text in the field is replaced with the processed text (selected with \(method))")
                return .regionSelected
            case .typed:
                appendEvent("diagnostic.info: [untype] the edited text in the \(anchor.name) was erased and the processed text typed")
                return .typed
            case .paste(let rest):
                appendEvent("diagnostic.info: [untype] the edited text in the \(anchor.name) was erased; the processed text has a line break and is pasted")
                return .paste(rest)
            case .failed(let reason):
                noteEditedTextLeft(reason)
                return .untouched(reason)
            }
        }
        guard let dictation = turnContext.takeSentenceDelivery() else {
            return .notUsed
        }
        let anchor = sentenceAnchor
        sentenceAnchor = nil
        if let anchor {
            // Every live keystroke must have landed in the field first.
            await liveTyper?.flush()
            var length = anchor.valueLength()
            for _ in 0..<6 {
                try? await RecClock.sleep(for: .milliseconds(50))
                let next = anchor.valueLength()
                if next == length {
                    break
                }
                length = next
            }
            switch await anchor.selectRegion() {
            case .selected(let method):
                liveTyper?.discard()
                appendEvent("diagnostic.info: [untype] the sentence around the cursor is replaced with the refined sentence (selected with \(method))")
                return .regionSelected
            case .failed(let reason):
                appendEvent("diagnostic.info: [untype] sentence not selected: \(reason)")
            }
        }
        if let part = anchor?.span.dictationOnly(from: text) {
            appendEvent("diagnostic.warning: [untype] the sentence around the cursor could not be selected in the field; only the dictated part is delivered")
            return .dictationOnly(part)
        }
        appendEvent("diagnostic.warning: [untype] the sentence around the cursor could not be selected in the field; the dictation is delivered as spoken")
        return .dictationOnly(dictation)
    }

    /// Live typing needs focused-input delivery on and an external app in
    /// front at press time; that app is the only one ever typed into.
    func startLiveTyping() {
        liveTyper = nil
        guard settings.focusedInput else {
            return
        }
        let frontmost = RecWorkspace.shared.frontmostApplication
        guard let frontmost, isExternalFocusedInputApplication(frontmost) else {
            return
        }
        if KeystrokeForwardingApps.contains(bundleIdentifier: frontmost.bundleIdentifier) {
            // A virtual machine or remote desktop drops the text of typed
            // keystrokes; the text is pasted at release instead.
            appendEvent("diagnostic.info: [untype] a virtual machine or remote desktop is in front: the text is pasted at release, not typed live")
            return
        }
        liveTyper = RecTyper(targetPID: frontmost.processIdentifier)
        turnFieldAnchor = RecTurnField.capture(in: frontmost)
        appendEvent("diagnostic.info: [untype] the dictated text can\(turnFieldAnchor.map { " be read back from the field (\($0.name))" } ?? "not be read back from the field")")
    }

    /// Called before a turn's text is processed: the turn's text as it
    /// stands in the field, when the user changed it or moved the caret
    /// while dictating (plan-071). nil: the field holds what was dictated,
    /// or the field cannot tell. Only lengths are logged, never the text.
    func editedTurnText() async -> String? {
        replacesEditedFieldText = false
        turnTextIsProcessed = true
        // In another app the live text is not up to date; the delivery
        // brings the app back and writes it the regular way.
        guard sessionOwner == .hotkey, let typer = liveTyper, !typer.typedText.isEmpty, typer.isTargetFrontmost else {
            return nil
        }
        await typer.flush()
        var reading: TurnFieldReading = .notFollowed("the field cannot be read")
        if let anchor = turnFieldAnchor {
            // The last keystrokes may still be on their way into the field:
            // read until it holds what was typed, or stops changing.
            reading = anchor.read(typed: typer.typedText, userTouched: typer.userTouchedField)
            var unchanged = 0
            for _ in 0..<12 where reading != .asTyped && unchanged < 2 {
                try? await RecClock.sleep(for: .milliseconds(50))
                let next = anchor.read(typed: typer.typedText, userTouched: typer.userTouchedField)
                unchanged = next == reading ? unchanged + 1 : 0
                reading = next
            }
            switch reading {
            case .asTyped:
                typer.fieldConfirmedAsTyped()
                return nil
            case .edited(let text):
                replacesEditedFieldText = true
                appendEvent("diagnostic.info: [untype] the text was edited in the field during the dictation: the field's text is processed (\(anchor.name), \(text.count) characters; \(typer.typedText.count) were dictated)")
                return text
            case .notFollowed(let reason):
                appendEvent("diagnostic.info: [untype] the dictated text was not read back from the field: \(reason)")
            }
        }
        // A field that cannot be read: what the keys tell.
        if case .edited(let text) = typer.readingFromKeys {
            appendEvent("diagnostic.info: [untype] the text was typed over during the dictation: the text as typed is processed (\(text.count) characters; \(typer.typedText.count) were dictated)")
            return text
        }
        return nil
    }

    /// The edited text in the field could not be replaced: it stays as the
    /// user left it, and the overlay says so.
    func noteEditedTextLeft(_ reason: String) {
        appendEvent("diagnostic.warning: [untype] the text edited during the dictation was left as it is in the field: \(reason)")
        overlay?.showNotice("Edited by hand: left as it is", seconds: 3)
    }

    /// Called by focused-input delivery with the final (processed) text:
    /// edits the live text in place when this turn was typed live.
    func reconcileLiveInput(_ text: String) async -> LiveInputReconciliation {
        guard let liveTyper else {
            return .notLive
        }
        let reconciliation = await liveTyper.reconcile(with: text)
        if case .untouched(let reason) = reconciliation {
            guard turnTextIsProcessed else {
                // Nothing processed the text: the field as the user has it
                // is the result.
                appendEvent("diagnostic.info: [untype] the text was edited by hand during the dictation and nothing processes it: the field is left as it is")
                return .completed
            }
            noteEditedTextLeft(reason)
        }
        return reconciliation
    }

    /// Before a turn's text is delivered: makes sure the right app is in
    /// front. A push-to-talk turn goes to the app it started in, even when
    /// the user moved to another app meanwhile; that other app is returned,
    /// to get the focus back after delivery (`finishFocusedInputDelivery`).
    /// Returns whether an app was activated (the caller waits for it).
    @discardableResult
    func prepareFocusedInputDelivery() -> Bool {
        focusedInputReturnApplication = nil
        guard settings.focusedInput else {
            return false
        }
        let frontmost = RecWorkspace.shared.frontmostApplication
        rememberFocusedInputCandidate(frontmost)
        if sessionOwner == .hotkey,
           let origin = sessionFocusedInputApplication,
           isExternalFocusedInputApplication(origin) {
            if frontmost?.processIdentifier == origin.processIdentifier {
                return false
            }
            let name = origin.localizedName ?? "external app"
            guard origin.activate(options: []) else {
                appendEvent("diagnostic.warning: [untype] could not bring back the app the dictation started in: \(name)")
                return false
            }
            if isExternalFocusedInputApplication(frontmost) {
                focusedInputReturnApplication = frontmost
            }
            appendEvent("diagnostic.info: [untype] focused-input target brought back (dictation started there): \(name)")
            return true
        }
        if isExternalFocusedInputApplication(frontmost) {
            return false
        }
        guard let target = sessionFocusedInputApplication ?? lastExternalFocusedInputApplication,
              isExternalFocusedInputApplication(target)
        else {
            appendEvent("diagnostic.warning: [untype] focused-input target unavailable; focus the target edit control before releasing push-to-talk")
            return false
        }
        let activated = target.activate(options: [.activateAllWindows])
        if activated {
            appendEvent("diagnostic.info: [untype] focused-input target restored: \(target.localizedName ?? "external app")")
        } else {
            appendEvent("diagnostic.warning: [untype] could not restore focused-input target: \(target.localizedName ?? "external app")")
        }
        return activated
    }

    /// Whether the app a push-to-talk turn started in is in front.
    var focusedInputOriginIsFrontmost: Bool {
        guard let origin = sessionFocusedInputApplication else {
            return true
        }
        return RecWorkspace.shared.frontmostApplication?.processIdentifier == origin.processIdentifier
    }

    /// After delivery: a turn finished with Enter gets Return pressed in the
    /// field (sending the message), then the app the user had moved to gets
    /// the focus back.
    func finishFocusedInputDelivery(delivered: Bool) {
        if sendAfterDelivery {
            sendAfterDelivery = false
            if delivered, focusedInputOriginIsFrontmost {
                RecPoster.postReturn()
                appendEvent("diagnostic.info: [untype] Return pressed after delivery (turn finished with Enter)")
            } else {
                appendEvent("diagnostic.warning: [untype] Return not pressed: the text was not delivered to the app the dictation started in")
            }
        }
        guard let application = focusedInputReturnApplication else {
            return
        }
        focusedInputReturnApplication = nil
        guard !application.isTerminated else {
            return
        }
        if application.activate(options: []) {
            appendEvent("diagnostic.info: [untype] focus returned to \(application.localizedName ?? "the app in use")")
        }
    }

    func isExternalFocusedInputApplication(_ application: RecApp?) -> Bool {
        guard let application else {
            return false
        }
        if application.processIdentifier == RecWorkspace.ownPID {
            // untype's own windows are not a place to dictate into, except
            // the assistant window: its question field takes dictation like
            // any other app's field (plan-078).
            return assistantWindowIsKey?() ?? false
        }
        return !application.isTerminated
    }

    func update(_ patch: UntypeUISettingsPatch) {
        do {
            let previous = settings
            settings = try settings.merged(patch).refreshingCredentialStatus()
            try UntypeUISettingsStore.save(settings)
            if UntypeUISettings.hotkeyMonitorConfigurationChanged(previous: previous, next: settings) {
                hotkeyMonitor?.configure(settings: settings)
            }
            applyRuntimeOperatorChanges(previous: previous, next: settings)
            reconcileHotkeyWarmSession(restartExistingHotkeySession: !isProtocolSwitchOnlyChange(previous: previous, next: settings))
            overlay?.refreshOperators()
            appendEvent("config.saved: settings updated")
        } catch {
            appendEvent("diagnostic.warning: \(error.localizedDescription)")
        }
    }

    func updateLayout(
        windowWidth: Double? = nil,
        windowHeight: Double? = nil,
        monitorSidebarExpanded: Bool? = nil,
        settingsExpanded: Bool? = nil,
        selectedMonitorTab: String? = nil,
        selectedEventsFilter: String? = nil,
        compactWindow: Bool? = nil,
        appearance: String? = nil,
        overlayAlwaysVisible: Bool? = nil
    ) {
        do {
            settings = try settings.merged(UntypeUISettingsPatch(
                windowWidth: windowWidth,
                windowHeight: windowHeight,
                monitorSidebarExpanded: monitorSidebarExpanded,
                settingsExpanded: settingsExpanded,
                selectedMonitorTab: selectedMonitorTab,
                selectedEventsFilter: selectedEventsFilter,
                compactWindow: compactWindow,
                appearance: appearance,
                overlayAlwaysVisible: overlayAlwaysVisible
            ))
            try UntypeUISettingsStore.save(settings)
            overlay?.refreshTheme()
            if overlayAlwaysVisible != nil {
                overlay?.applyAlwaysVisible()
            }
        } catch {
            appendEvent("diagnostic.warning: \(error.localizedDescription)")
        }
    }

    /// The pin on an overlay chip: pinned chips are the ones the idle
    /// overlay shows at rest.
    func togglePinnedOperator(_ letter: String) {
        var pinned = settings.pinnedOperators
        if let index = pinned.firstIndex(of: letter) {
            pinned.remove(at: index)
        } else {
            pinned.append(letter)
        }
        do {
            settings = try settings.merged(UntypeUISettingsPatch(pinnedOperators: pinned))
            try UntypeUISettingsStore.save(settings)
            overlay?.refreshOperators()
        } catch {
            appendEvent("diagnostic.warning: \(error.localizedDescription)")
        }
    }

    /// Settings → Speech → Only my voice. The warm push-to-talk session is
    /// restarted so the next turn uses the new values.
    func setVoiceFilterPreferences(_ voiceFilter: VoiceFilterPreferences) {
        do {
            settings = try settings.merged(UntypeUISettingsPatch(voiceFilter: voiceFilter))
            try UntypeUISettingsStore.save(settings)
            appendEvent("config.saved: only my voice \(voiceFilter.isOn ? "on" : "off")")
            alignVoiceFilter()
        } catch {
            appendEvent("diagnostic.warning: \(error.localizedDescription)")
        }
    }

    // MARK: Soniox balance

    /// How often the balance is read while the warning is on. A dictation
    /// costs fractions of a cent, so this is often enough to warn in time.
    static let balanceCheckInterval: TimeInterval = 15 * 60

    /// Settings → Speech → Soniox balance (nil or 0: off).
    func setBalanceAlertThreshold(_ thresholdUsd: Double?) {
        do {
            settings = try settings.merged(UntypeUISettingsPatch(balanceAlert: BalanceAlertPreferences(thresholdUsd: thresholdUsd)))
            try UntypeUISettingsStore.save(settings)
            appendEvent("config.saved: low balance warning \(settings.balanceAlert.isOn ? "below \(BalanceWarningPolicy.formatUsd(thresholdUsd ?? 0))" : "off")")
            balanceWarningPolicy = BalanceWarningPolicy()
            checkSonioxBalance(force: true)
        } catch {
            appendEvent("diagnostic.warning: \(error.localizedDescription)")
        }
    }

    func startBalanceWatch() {
        balanceTimer?.invalidate()
        balanceTimer = RecTimer.scheduledTimer(withTimeInterval: Self.balanceCheckInterval, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated {
                self?.checkSonioxBalance(force: true)
            }
        }
        checkSonioxBalance(force: true)
    }

    /// Reads the Soniox balance and, below the user's threshold, writes a
    /// warning row in History (and a macOS notification). Without
    /// `force` it is skipped when the last read is recent.
    func checkSonioxBalance(force: Bool = false) {
        guard settings.balanceAlert.isOn else {
            balanceStatus = ""
            transcriptFeed.setAccountWarning(nil)
            return
        }
        if !force, let last = lastBalanceCheck, RecClock.now().timeIntervalSince(last) < 5 * 60 {
            return
        }
        guard !balanceChecking else {
            return
        }
        let env = try? EnvChain(
            cwd: URL(fileURLWithPath: FileManager.default.currentDirectoryPath),
            home: FileManager.default.untypeHomeDirectory,
            shell: ProcessInfo.processInfo.environment
        )
        guard let key = env.flatMap(SonioxBalanceClient.apiKey(from:)) else {
            balanceStatus = "The balance needs a Soniox organization API key; the transcription key cannot read it. \(SonioxBalanceClient.howToGetKey)"
            return
        }
        lastBalanceCheck = RecClock.now()
        balanceChecking = true
        RecTask.detached { [weak self] in
            let result: Result<SonioxBalance, Error>
            do {
                result = .success(try await RecNet.fetch(apiKey: key))
            } catch {
                result = .failure(error)
            }
            dispatchToUI { [weak self] in
                self?.balanceChecked(result)
            }
        }
    }

    // MARK: Language models (plan-085)

    struct LanguageModelCheck: Equatable {
        /// The provider and model the check was for.
        let settingsKey: String
        /// nil while the request is out.
        var outcome: LLMConnectionCheck.Outcome?
    }

    static func languageModelSettingsKey(_ settings: UntypeUISettings, slot: LLMSlot) -> String {
        switch slot {
        case .primary: return "\(settings.llmProvider)|\(settings.llmModel)"
        case .alternative: return "\(settings.altLlmProvider)|\(settings.altLlmModel)"
        case .alternative2: return "\(settings.alt2LlmProvider)|\(settings.alt2LlmModel)"
        }
    }

    /// The slot's last Check, unless the provider or model changed since.
    func languageModelCheck(_ slot: LLMSlot) -> LanguageModelCheck? {
        guard let check = languageModelChecks[slot],
              check.settingsKey == Self.languageModelSettingsKey(settings, slot: slot)
        else {
            return nil
        }
        return check
    }

    /// Sends one short request to the slot's model and keeps the result
    /// for Settings. Only the outcome reaches the event log, never a key.
    func checkLanguageModel(_ slot: LLMSlot) {
        let key = Self.languageModelSettingsKey(settings, slot: slot)
        if let running = languageModelChecks[slot], running.settingsKey == key, running.outcome == nil {
            return
        }
        languageModelChecks[slot] = LanguageModelCheck(settingsKey: key, outcome: nil)
        let currentSettings = settings
        RecTask.detached { [weak self] in
            let outcome = await RecNet.check(settings: currentSettings, slot: slot) { arguments in
                try ConfigResolver(requireProtocolOutputForHybrid: false).resolve(argv: arguments)
            }
            dispatchToUI { [weak self] in
                guard let self, self.languageModelChecks[slot]?.settingsKey == key else {
                    return
                }
                self.languageModelChecks[slot] = LanguageModelCheck(settingsKey: key, outcome: outcome)
                self.appendEvent("diagnostic.info: [untype] language model check (\(slot.rawValue)): \(LLMConnectionCheck.summary(outcome))")
                if case let .failed(_, _, detail) = outcome {
                    self.appendEvent("diagnostic.info: [untype] language model check (\(slot.rawValue)) answer: \(detail)")
                }
            }
        }
    }

    /// Works out, without a request, whether the primary model calls a
    /// deployment other than the model in Settings.
    func refreshPrimaryDeploymentNote() {
        let currentSettings = settings
        RecTask.detached { [weak self] in
            var note: String?
            if currentSettings.llmProvider == LLMProvider.azureOpenAI.rawValue,
               case .success(let identity?) = LLMConnectionCheck.identity(settings: currentSettings, slot: .primary, resolve: { arguments in
                   try ConfigResolver(requireProtocolOutputForHybrid: false).resolve(argv: arguments)
               }),
               identity.model != currentSettings.llmModel {
                note = "\(identity.model) (from AZURE_OPENAI_DEPLOYMENT)"
            }
            let resolved = note
            dispatchToUI { [weak self] in
                self?.primaryDeploymentNote = resolved
            }
        }
    }

    func balanceChecked(_ result: Result<SonioxBalance, Error>) {
        balanceChecking = false
        let time = DateFormatter.localizedString(from: RecClock.now(), dateStyle: .none, timeStyle: .short)
        switch result {
        case .success(let balance):
            balanceStatus = "\(BalanceWarningPolicy.formatUsd(balance.availableUsd)) left · checked at \(time)"
            appendEvent("diagnostic.info: [untype] soniox balance \(BalanceWarningPolicy.formatUsd(balance.availableUsd))")
            transcriptFeed.setAccountWarning(BalanceWarningPolicy.lowBalanceNotice(for: balance, thresholdUsd: settings.balanceAlert.thresholdUsd))
            if let warning = balanceWarningPolicy.warning(for: balance, thresholdUsd: settings.balanceAlert.thresholdUsd, now: RecClock.now()) {
                timeline.commitError(warning)
                appendEvent("diagnostic.warning: \(warning)")
            }
            // The notification is kept for the moment nothing works any more;
            // it shares the billing alert's identifier, so the two never stack.
            if balanceWarningPolicy.shouldNotifyUsedUp(balance) {
                RecNotifier.shared.post(
                    title: "untype can't transcribe",
                    body: BalanceWarningPolicy.message(for: balance, thresholdUsd: settings.balanceAlert.thresholdUsd ?? 0),
                    identifier: "soniox_billing"
                )
                appendEvent("diagnostic.info: [untype] user alerted: soniox balance used up")
            }
        case .failure(let error):
            let message = (error as? UntypeError)?.message ?? error.localizedDescription
            balanceStatus = "Balance not read (\(time)): \(message)"
            appendEvent("diagnostic.warning: \(message)")
        }
    }

    // MARK: Dictionary

    /// Seconds untype listens to one dictionary word (Teach).
    static let dictionaryTeachSeconds = 4

    static func dictionaryFileProblem() -> String? {
        do {
            _ = try UserDictionaryStore.load()
            return nil
        } catch {
            return error.localizedDescription
        }
    }

    /// Stores a changed dictionary and has the next dictation use it.
    /// Words are never logged, only how many there are.
    func saveDictionary(_ changed: UserDictionary, status: String) {
        guard !dictionaryFileUnreadable else {
            dictionaryStatus = UntypeUIModel.dictionaryFileProblem() ?? "The dictionary file cannot be read."
            return
        }
        do {
            try UserDictionaryStore.save(changed)
            dictionary = changed
            dictionaryStatus = status
            appendEvent("config.saved: dictionary (\(changed.entries.count) words, \(changed.entries.reduce(0) { $0 + $1.heardAs.count }) heard forms)")
            alignDictionary()
        } catch {
            dictionaryStatus = "The dictionary could not be saved: \(error.localizedDescription)"
            appendEvent("diagnostic.warning: [untype] dictionary: \(error.localizedDescription)")
        }
    }

    func addDictionaryWord(_ raw: String) -> Bool {
        var changed = dictionary
        do {
            try changed.add(raw)
        } catch {
            dictionaryStatus = error.localizedDescription
            return false
        }
        saveDictionary(changed, status: "Added. Press Teach and say it, so untype also learns how it is heard.")
        return dictionary == changed
    }

    func removeDictionaryWord(_ term: String) {
        var changed = dictionary
        changed.remove(term)
        saveDictionary(changed, status: "")
    }

    func removeDictionaryHeardForm(_ heard: String, of term: String) {
        var changed = dictionary
        changed.removeHeard(heard, for: term)
        saveDictionary(changed, status: "")
    }

    /// Restarts the warm push-to-talk session when it was built with an
    /// older dictionary; never during a turn.
    func alignDictionary(attempt: Int = 0) {
        guard sessionOwner == .hotkey, runtime != nil, sessionDictionary != dictionary else {
            return
        }
        if !hotkeyPressed, !runtimeStopInFlight, captureState == "warm" {
            recycleWarmSession()
            return
        }
        guard attempt < 120 else {
            return
        }
        RecTask.main { [weak self] in
            try? await RecClock.sleep(nanoseconds: 500_000_000)
            self?.alignDictionary(attempt: attempt + 1)
        }
    }

    /// Listens now, for a few seconds, to the user saying one dictionary
    /// word: a push-to-talk turn untype starts and discards itself. What
    /// speech recognition writes for it, when it is not the word, is stored
    /// as a way the word is heard.
    func teachDictionaryWord(_ term: String) {
        guard dictionaryTeaching == nil, !voiceLearnPending else {
            return
        }
        guard settings.hotkeyEnabled, sessionOwner != .manual, !hotkeyPressed else {
            dictionaryStatus = settings.hotkeyEnabled
                ? "Finish the current dictation or session first, then press Teach."
                : "Enable push-to-talk first (Settings → Push-to-Talk)."
            return
        }
        dictionaryTeaching = term
        dictionaryStatus = "Preparing…"
        appendEvent("diagnostic.info: [untype] dictionary: listening to a word")
        alignDictionary()
        RecTask.main { [weak self] in
            // The warm session must know the current dictionary first.
            var ready = false
            for _ in 0..<40 {
                try? await RecClock.sleep(nanoseconds: 250_000_000)
                guard let self, self.dictionaryTeaching == term else {
                    return
                }
                if self.sessionDictionary == self.dictionary, self.captureState == "warm", self.runtime != nil, !self.hotkeyPressed {
                    ready = true
                    break
                }
            }
            guard let self else {
                return
            }
            guard ready else {
                self.finishDictionaryTeaching(status: "Could not start listening. Try again.")
                return
            }
            self.teachTranscript = LiveTranscriptText()
            self.startHotkeySession(source: "word-teach")
            for left in stride(from: Self.dictionaryTeachSeconds, to: 0, by: -1) {
                self.dictionaryStatus = "Listening: say “\(term)” now… \(left)"
                try? await RecClock.sleep(nanoseconds: 1_000_000_000)
            }
            // The last words may still be on their way.
            try? await RecClock.sleep(nanoseconds: 700_000_000)
            let heard = self.teachTranscript.text
            if self.hotkeyPressed {
                self.discardHotkeySession(source: "word-teach")
            }
            self.noteDictionaryHeard(heard, for: term)
        }
    }

    func finishDictionaryTeaching(status: String) {
        dictionaryTeaching = nil
        dictionaryStatus = status
    }

    func noteDictionaryHeard(_ heard: String, for term: String) {
        let cleaned = UserDictionary.cleanedHeard(heard)
        let words = cleaned.split(separator: " ").count
        guard !cleaned.isEmpty else {
            appendEvent("diagnostic.info: [untype] dictionary: nothing was heard")
            finishDictionaryTeaching(status: "Nothing was heard. Press Teach and say the word.")
            return
        }
        guard words <= max(4, term.split(separator: " ").count + 3) else {
            appendEvent("diagnostic.info: [untype] dictionary: more than a word was heard (\(words) words)")
            finishDictionaryTeaching(status: "More than the word was heard. Press Teach and say only “\(term)”.")
            return
        }
        var changed = dictionary
        let result = changed.noteHeard(cleaned, for: term)
        dictionaryTeaching = nil
        switch result {
        case .correct:
            appendEvent("diagnostic.info: [untype] dictionary: the word was heard correctly")
            dictionaryStatus = "“\(term)” was heard correctly."
        case .added(let form):
            saveDictionary(changed, status: "Heard as “\(form)”. From now on untype writes “\(term)” for it.")
        case .known(let form):
            dictionaryStatus = "Heard as “\(form)”, which untype already writes as “\(term)”."
        case .takenBy(let other):
            dictionaryStatus = "Heard as “\(cleaned)”, which already stands for “\(other)”."
        }
    }

    /// Seconds untype listens to learn the user's voice.
    static let voiceLearnSeconds = 8

    /// The voice sample on disk; a file that cannot be read counts as not
    /// learned (the session start says so in the event log).
    static func savedVoiceSample() -> VoiceSample? {
        (try? VoiceSampleStore.load()) ?? nil
    }

    /// Listens now, for a few seconds, to take a sample of the user's
    /// voice: a push-to-talk turn untype starts and ends itself, whose text is
    /// not delivered anywhere.
    func learnVoiceLevel() {
        guard !voiceLearnPending else {
            return
        }
        guard settings.hotkeyEnabled, sessionOwner != .manual, !hotkeyPressed else {
            voiceLearnStatus = settings.hotkeyEnabled
                ? "Finish the current dictation or session first, then press Learn."
                : "Enable push-to-talk first (Settings → Push-to-Talk)."
            return
        }
        voiceLearnPending = true
        voiceLearnStatus = "Preparing…"
        appendEvent("diagnostic.info: [untype] only my voice: learning your voice")
        alignVoiceFilter()
        RecTask.main { [weak self] in
            // The warm session restarts in learning mode first.
            var ready = false
            for _ in 0..<40 {
                try? await RecClock.sleep(nanoseconds: 250_000_000)
                guard let self, self.voiceLearnPending else {
                    return
                }
                if self.sessionVoiceFilter == .learn, self.captureState == "warm", self.runtime != nil, !self.hotkeyPressed {
                    ready = true
                    break
                }
            }
            guard let self else {
                return
            }
            guard ready else {
                self.finishVoiceLearning("Could not start listening. Try again.")
                return
            }
            self.startHotkeySession(source: "voice-learn")
            for left in stride(from: Self.voiceLearnSeconds, to: 0, by: -1) {
                self.voiceLearnStatus = "Listening: read a sentence aloud now… \(left)"
                try? await RecClock.sleep(nanoseconds: 1_000_000_000)
            }
            self.voiceLearnStatus = "Measuring…"
            if self.hotkeyPressed {
                self.discardHotkeySession(source: "voice-learn")
            }
            // The sample arrives when the stream has stopped.
            try? await RecClock.sleep(nanoseconds: 5_000_000_000)
            if self.voiceLearnPending {
                self.finishVoiceLearning("No speech was heard. Try again.")
            }
        }
    }

    func finishVoiceLearning(_ status: String) {
        voiceLearnPending = false
        voiceLearnStatus = status
        appendEvent("diagnostic.info: [untype] only my voice: \(status)")
        alignVoiceFilter()
    }

    /// How the next session treats other voices; nil: all are transcribed.
    func wantedVoiceFilter() -> SonioxVoiceFilterMode? {
        guard settings.provider == STTProvider.soniox.rawValue else {
            return nil
        }
        if voiceLearnPending {
            return .learn
        }
        guard settings.voiceFilter.isOn, let voiceSample else {
            return nil
        }
        return .filter(sample: voiceSample)
    }

    /// Restarts the warm push-to-talk session when it was built for another
    /// voice-filter mode; never during a turn.
    func alignVoiceFilter(attempt: Int = 0) {
        guard sessionOwner == .hotkey, runtime != nil, sessionVoiceFilter != wantedVoiceFilter() else {
            return
        }
        if !hotkeyPressed, !runtimeStopInFlight, captureState == "warm" {
            recycleWarmSession()
            return
        }
        guard attempt < 120 else {
            return
        }
        RecTask.main { [weak self] in
            try? await RecClock.sleep(nanoseconds: 500_000_000)
            self?.alignVoiceFilter(attempt: attempt + 1)
        }
    }

    func handleVoiceFilterEvent(_ event: VoiceFilterEvent) {
        switch event {
        case .summary(let text):
            appendEvent("diagnostic.info: [untype] \(text)")
        case .learned(let sample, let words):
            guard voiceLearnPending else {
                return
            }
            do {
                try VoiceSampleStore.save(sample)
            } catch {
                finishVoiceLearning("The voice sample could not be saved: \(error.localizedDescription)")
                return
            }
            voiceSample = sample
            let seconds = String(format: "%.1f", sample.seconds)
            appendEvent("diagnostic.info: [untype] only my voice: a \(seconds) s sample of your voice was saved (from \(words) pieces of words)")
            overlay?.showNotice("Voice learned", seconds: 2)
            finishVoiceLearning("Learned: a \(seconds) s sample of your voice is saved.")
        case .notLearned(let words):
            guard voiceLearnPending else {
                return
            }
            finishVoiceLearning(words > 0
                ? "Too little speech was heard (\(words) pieces). Read a full sentence and try again."
                : "No speech was heard. Check the microphone and try again.")
        }
    }

    /// Settings → Push-to-Talk → Hands-free. Nothing is reconfigured; the
    /// next hands-free turn uses the new values.
    func setHandsFreePreferences(_ handsFree: HandsFreePreferences) {
        do {
            settings = try settings.merged(UntypeUISettingsPatch(handsFree: handsFree))
            try UntypeUISettingsStore.save(settings)
            appendEvent("config.saved: hands-free settings")
        } catch {
            appendEvent("diagnostic.warning: \(error.localizedDescription)")
        }
    }

    /// Settings → Meetings. Nothing else is
    /// reconfigured; the next meeting uses the new values.
    func setMeetingPreferences(_ meeting: MeetingPreferences) {
        do {
            settings = try settings.merged(UntypeUISettingsPatch(meeting: meeting))
            try UntypeUISettingsStore.save(settings)
            overlay?.refreshOperators()
            updateMeetingMicrophoneMute()
            appendEvent("config.saved: meeting recording settings")
        } catch {
            appendEvent("diagnostic.warning: \(error.localizedDescription)")
        }
    }

    /// Saves where the user dragged the overlay (nil: back to the default
    /// place). Layout only: nothing is reconfigured.
    func setOverlayPosition(_ position: UntypeOverlayPosition?) {
        do {
            settings = try settings.merged(UntypeUISettingsPatch(
                overlayPosition: position,
                resetOverlayPosition: position == nil
            ))
            try UntypeUISettingsStore.save(settings)
            appendEvent("config.saved: overlay position \(position.map { "set to \(Int($0.x)),\(Int($0.y))" } ?? "reset")")
        } catch {
            appendEvent("diagnostic.warning: \(error.localizedDescription)")
        }
    }

    /// Settings → General → Reset: the overlay goes back to the bottom
    /// centre.
    func resetOverlayPosition() {
        overlay?.resetPosition()
    }

    /// Saves the Push-to-Act choices so the pop-up opens with them next
    /// time. They are Push-to-Act's own and never touch the push-to-talk
    /// operators, so nothing is reconfigured and the warm session stays.
    func rememberPushToActChoice(_ choice: PushToActChoice) {
        let preferences = choice.preferences
        guard settings.pushToAct != preferences else {
            return
        }
        do {
            settings = try settings.merged(UntypeUISettingsPatch(pushToAct: preferences))
            try UntypeUISettingsStore.save(settings)
            appendEvent("config.saved: push-to-act choices remembered")
        } catch {
            appendEvent("diagnostic.warning: \(error.localizedDescription)")
        }
    }

    func refreshCredentials() {
        settings = settings.refreshingCredentialStatus()
    }

    /// Current values of the editable credentials in ~/.tool-agents/untype/.env
    /// (user-level file only; cwd `.env` and shell values are not shown).
    func loadCredentialValues() -> [String: String] {
        let values = (try? DotenvEditor.read(DotenvEditor.userEnvURL())) ?? [:]
        return values.filter { DotenvEditor.editableKeys.contains($0.key) }
    }

    /// Writes the given credentials into ~/.tool-agents/untype/.env (empty
    /// values unset the key) and refreshes the credential status. Values are
    /// never logged; only the affected key names reach the event log.
    func saveCredentials(_ values: [String: String]) throws {
        let allowed = values.filter { DotenvEditor.editableKeys.contains($0.key) }
        try DotenvEditor.upsert(allowed, into: DotenvEditor.userEnvURL())
        refreshCredentials()
        // A Check result was for the old keys (plan-085).
        languageModelChecks = [:]
        // The warm session holds the keys it was made with: a new one, so
        // the next turn uses the new keys. Not while a turn is recorded or
        // delivered; a new session follows that turn anyway.
        if sessionOwner == .hotkey, captureState == "warm", !hotkeyPressed, !runtimeStopInFlight {
            reconcileHotkeyWarmSession(restartExistingHotkeySession: true)
        }
        let set = allowed.filter { !$0.value.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }.keys.sorted()
        let cleared = allowed.filter { $0.value.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }.keys.sorted()
        var parts: [String] = []
        if !set.isEmpty { parts.append("set \(set.joined(separator: ", "))") }
        if !cleared.isEmpty { parts.append("cleared \(cleared.joined(separator: ", "))") }
        appendEvent("credentials.saved: \(parts.joined(separator: "; ")) -> ~/.tool-agents/untype/.env")
    }

    func startManualSession() {
        stopHotkeyWarmSession(restartAfterStop: false)
        if runtime == nil, sessionOwner == nil {
            captureFocusedInputTarget(reason: "manual-session")
            startSession(owner: .manual)
        }
    }

    func stopManualSession() {
        stopPrimarySession()
    }

    func stopPrimarySession() {
        restartWarmSessionAfterStop = false
        if sessionOwner == .hotkey {
            stopHotkeyWarmSession(restartAfterStop: false)
        } else {
            stopSession(reason: "ui-manual-stop", submitPending: false)
        }
    }

    var primarySessionButtonTitle: String {
        guard isRunning else {
            return "Start Listening"
        }
        if captureState == "recording" {
            return "Stop Recording"
        }
        if captureState == "warm" {
            return "Stop Warm Session"
        }
        return "Stop Listening"
    }

    /// Hotkey pressed: recording starts at once. In a hands-free turn the
    /// press finishes it instead (the text is typed only).
    func handleHotkeyPress(source: String = "hotkey") {
        cancelPushToActPanel()
        if hotkeyHandsFree {
            finishHandsFreeTurn(.typeOnly, source: source)
            return
        }
        hotkeyPressedAt = RecClock.uptime
        startHotkeySession(source: source)
    }

    /// Hotkey released. After a hold the turn is submitted (push-to-talk);
    /// after a tap it keeps recording hands-free.
    func handleHotkeyRelease(source: String = "hotkey") {
        guard !hotkeyHandsFree else {
            return
        }
        let pressedAt = hotkeyPressedAt
        hotkeyPressedAt = nil
        if hotkeyPressed, let pressedAt,
           HotkeyTapOrHold.isTap(heldFor: RecClock.uptime - pressedAt) {
            beginHandsFreeTurn(source: source)
            return
        }
        stopHotkeySession(source: source)
    }

    /// A tap: the turn goes on recording; Enter, Esc and the hotkey end it.
    func beginHandsFreeTurn(source: String) {
        hotkeyHandsFree = true
        if liveTyper != nil {
            // The user's own keys tell what stands before the cursor where
            // the field does not (a full stop typed by hand), and whether
            // the cursor was moved during the turn. The hotkey that ends
            // the turn is not one of them.
            handsFreeKeys.ignoredShortcutKey = (try? UntypeHotkeyDescriptor(settings.hotkey))?.keyCode.map { Int64($0) }
            handsFreeKeys.onUserKeystroke = { [weak self] keystroke in
                dispatchToUI { [weak self] in
                    guard let self, self.hotkeyHandsFree else {
                        return
                    }
                    self.liveTyper?.userKeystroke(keystroke)
                }
            }
        }
        let keysCaught = handsFreeKeys.start()
        overlay?.setHandsFreeHint(keysCaught
            ? "Enter send · tap again type · Esc cancel"
            : "Tap again to finish")
        appendEvent("diagnostic.info: [untype] push-to-talk tapped: recording hands-free until Enter (type and send), \(settings.hotkey) (type only) or Esc (discard) (\(source))")
        if !keysCaught {
            appendEvent("diagnostic.warning: [untype] Enter and Esc cannot be caught (macOS did not allow the key tap); press \(settings.hotkey) to finish the turn")
        }
        if settings.handsFree.leavesPunctuationToUser, let liveTyper {
            let pause = settings.handsFree.addsPeriodAfterPause ? HandsFreePreferences.pausePeriodSeconds : nil
            liveTyper.onCaretContext = { [weak self] answer in
                self?.appendEvent("diagnostic.info: [untype] hands-free: \(answer)")
            }
            liveTyper.leavePunctuationToUser(pausePeriodSeconds: pause)
            appendEvent("diagnostic.info: [untype] hands-free: you end the sentences (no full stop at a pause\(pause == nil ? "" : " shorter than \(Int(HandsFreePreferences.pausePeriodSeconds)) s"), a capital only after one)")
        }
    }

    /// Ends a hands-free turn the way the user chose.
    func finishHandsFreeTurn(_ finish: HotkeyTurnFinish, source: String) {
        guard hotkeyHandsFree else {
            return
        }
        endHandsFree()
        appendEvent("diagnostic.info: [untype] hands-free turn finished: \(finish.rawValue) (\(source))")
        switch finish {
        case .typeOnly:
            stopHotkeySession(source: source)
        case .typeAndSend:
            sendAfterDelivery = settings.focusedInput
            stopHotkeySession(source: source)
        case .discard:
            discardHotkeySession(source: source)
        }
    }

    func endHandsFree() {
        guard hotkeyHandsFree else {
            return
        }
        hotkeyHandsFree = false
        handsFreeKeys.onUserKeystroke = nil
        handsFreeKeys.stop()
        overlay?.setHandsFreeHint(nil)
    }

    /// Esc in a hands-free turn: nothing is submitted, and the text typed
    /// live into the field is removed.
    func discardHotkeySession(source: String) {
        if hotkeyPressQueued {
            hotkeyPressQueued = false
            hotkeyPressed = false
            appendEvent("diagnostic.info: [untype] push-to-talk discarded before it started (\(source))")
            return
        }
        guard hotkeyPressed else {
            return
        }
        hotkeyPressed = false
        captureState = "finalizing"
        hotkeySessionControl?.close()
        if let typer = liveTyper {
            liveTyper = nil
            typer.hold()
            RecTask.main { @MainActor in
                _ = await typer.reconcile(with: "")
            }
        }
        appendEvent("diagnostic.info: [untype] push-to-talk discarded (\(source))")
        restartWarmSessionAfterStop = settings.hotkeyEnabled
        stopSession(reason: "ui-hotkey-discard", submitPending: false)
        overlay?.showNotice("Discarded", seconds: 1)
    }

    /// Push-to-Act (selection hotkey) pressed: the text selected in the app
    /// in front is read, the Push-to-Act pop-up lets the user pick the model,
    /// operators and translation direction for this run, and Enter processes
    /// the text and replaces the selection. No recording; push-to-talk state
    /// is never touched.
    func handleSelectionHotkey(source: String = "push-to-act") {
        guard settings.selectionHotkeyEnabled else {
            return
        }
        guard !selectionHotkeyInFlight else {
            appendEvent("diagnostic.info: [untype] push-to-act ignored: the previous one is still open or running")
            return
        }
        guard !hotkeyPressed, !runtimeStopInFlight, sessionOwner != .manual else {
            appendEvent("diagnostic.warning: [untype] push-to-act ignored while a dictation turn is in progress")
            return
        }
        let frontmost = RecWorkspace.shared.frontmostApplication
        guard let target = frontmost, isExternalFocusedInputApplication(target) else {
            appendEvent("diagnostic.warning: [untype] push-to-act: select text in another app first")
            overlay?.showNotice("Select text in another app first")
            return
        }
        selectionHotkeyInFlight = true
        appendEvent("diagnostic.info: [untype] push-to-act (\(source))")
        RecTask.main { @MainActor [weak self] in
            let selected: String?
            let method: String
            var anchor: RecSelectionAnchor?
            var wholeField: RecWholeField?
            var terminalPrompt: RecTerminalPrompt?
            switch RecReader.readAccessibility() {
            case .selected(let text):
                selected = text
                method = "accessibility"
                anchor = RecReader.captureAnchor(expectedText: text)
            case .nothingSelected:
                // Nothing selected: the whole text of the active field,
                // selected so it is replaced like a selection.
                wholeField = RecReader.selectWholeFocusedField()
                selected = wholeField?.text
                method = wholeField == nil ? "accessibility" : "accessibility, whole field"
                if let text = wholeField?.text {
                    anchor = RecReader.captureAnchor(expectedText: text)
                }
            case .unsupported:
                if let copied = await RecReader.readByCopying() {
                    selected = copied
                    method = "copy"
                } else {
                    // A terminal with nothing selected: the prompt box of a
                    // coding agent (Claude Code), read from the screen text.
                    terminalPrompt = RecReader.readTerminalPrompt()
                    selected = terminalPrompt?.text
                    method = terminalPrompt == nil ? "copy" : "terminal prompt"
                }
            }
            guard let self else {
                return
            }
            guard let selected else {
                self.appendEvent("diagnostic.warning: [untype] push-to-act: no selected text and no text in the active field (\(method))")
                self.selectionHotkeyInFlight = false
                self.overlay?.showNotice("No selected text or field text found")
                return
            }
            self.appendEvent("diagnostic.info: [untype] selected text captured (\(selected.count) characters, \(method), push-to-act, \(target.localizedName ?? "unknown app")\(anchor == nil ? "" : ", anchored"))")
            self.showPushToActPanel(selectedText: selected, anchor: anchor, wholeField: wholeField, terminalPrompt: terminalPrompt, target: target)
        }
    }

    /// Opens the Push-to-Act pop-up over the app holding the selection.
    func showPushToActPanel(
        selectedText: String,
        anchor: RecSelectionAnchor?,
        wholeField: RecWholeField?,
        terminalPrompt: RecTerminalPrompt?,
        target: RecApp
    ) {
        let alternativeModel = settings.altLlmProvider.isEmpty || settings.altLlmModel.isEmpty
            ? nil
            : settings.altLlmModel
        let alternative2Model = settings.alt2LlmProvider.isEmpty || settings.alt2LlmModel.isEmpty
            ? nil
            : settings.alt2LlmModel
        let choice = PushToActChoice(
            settings: settings,
            alternativeAvailable: alternativeModel != nil,
            alternative2Available: alternative2Model != nil
        )
        let panel = pushToActPanel ?? RecPanel()
        pushToActPanel = panel
        panel.show(
            choice: choice,
            selectedText: selectedText,
            wholeFieldName: wholeField != nil ? "whole field" : terminalPrompt != nil ? "terminal prompt" : nil,
            primaryModel: settings.llmModel,
            alternativeModel: alternativeModel,
            alternative2Model: alternative2Model,
            onRun: { [weak self] choice in
                self?.runPushToAct(choice: choice, selectedText: selectedText, anchor: anchor, terminalPrompt: terminalPrompt, target: target)
            },
            onCancel: { [weak self] in
                // Put back the caret the whole-field selection replaced.
                wholeField?.restore()
                self?.appendEvent("diagnostic.info: [untype] push-to-act cancelled")
                self?.selectionHotkeyInFlight = false
                if RecWorkspace.shared.frontmostApplication?.processIdentifier != target.processIdentifier {
                    target.activate(options: [.activateAllWindows])
                }
            }
        )
    }

    /// Closes an open Push-to-Act pop-up (a push-to-talk press takes over).
    func cancelPushToActPanel() {
        guard let pushToActPanel, pushToActPanel.isVisible else {
            return
        }
        pushToActPanel.cancel()
    }

    func runPushToAct(
        choice: PushToActChoice,
        selectedText selected: String,
        anchor: RecSelectionAnchor?,
        terminalPrompt: RecTerminalPrompt?,
        target: RecApp
    ) {
        guard let operators = choice.operators else {
            selectionHotkeyInFlight = false
            return
        }
        appendEvent("diagnostic.info: [untype] push-to-act run (\(Self.pushToActModelLabel(choice.model)) LLM, translation \(choice.translationPolicy.rawValue)\(choice.screenshot ? ", screenshot" : ""))")
        rememberPushToActChoice(choice)
        overlay?.show(phase: "finalizing")
        guard choice.screenshot else {
            startPushToActRun(choice: choice, operators: operators, selectedText: selected, screenshot: nil, anchor: anchor, terminalPrompt: terminalPrompt, target: target)
            return
        }
        // The pop-up is closed; only the target's window is captured.
        RecTask.main { @MainActor [weak self] in
            guard let self else {
                return
            }
            guard let screenshot = await self.captureScreenshot(of: target) else {
                self.selectionHotkeyInFlight = false
                self.overlay?.showNotice("Screenshot failed — see the event log")
                return
            }
            self.copyScreenshotToClipboard(screenshot)
            self.startPushToActRun(choice: choice, operators: operators, selectedText: selected, screenshot: screenshot, anchor: anchor, terminalPrompt: terminalPrompt, target: target)
        }
    }

    func startPushToActRun(
        choice: PushToActChoice,
        operators: OperatorState,
        selectedText selected: String,
        screenshot: WindowScreenshot?,
        anchor: RecSelectionAnchor?,
        terminalPrompt: RecTerminalPrompt?,
        target: RecApp
    ) {
        let currentSettings = settings
        let askConversationStore = askConversation
        let modelBox = WeakUntypeUIModelBox(self)
        let translationPolicy = choice.translationPolicy
        let secondAlternative = choice.model == .alternative2
        var selectionReplacer: (@Sendable (String) async -> FocusedInputDeliveryResult?)?
        if let anchor {
            selectionReplacer = { @Sendable (text: String) async -> FocusedInputDeliveryResult? in
                let result: FocusedInputDeliveryResult? = await MainActor.run { anchor.replace(with: text) }
                if result == nil {
                    dispatchToUI { [modelBox] in
                        modelBox.model?.appendEvent("diagnostic.info: [untype] push-to-act: the selection could not be replaced in place; using focused-input delivery")
                    }
                }
                return result
            }
        }
        if let terminalPrompt {
            selectionReplacer = Self.terminalPromptReplacer(terminalPrompt, target: target, modelBox: modelBox)
        }
        let replacer = selectionReplacer
        RecTask.detached { [modelBox] in
            do {
                let (config, llmProblems) = try LLMSetup.sessionConfig(settings: currentSettings) { arguments in
                    try ConfigResolver(requireProtocolOutputForHybrid: false).resolve(argv: arguments)
                }
                dispatchToUI { [modelBox] in
                    modelBox.model?.llmSetupChanged(llmProblems)
                }
                _ = try await RecFactory.runSelectionHotkey(
                    config: config,
                    operators: operators,
                    translationPolicy: translationPolicy,
                    secondAlternative: secondAlternative,
                    selectedText: selected,
                    screenshot: screenshot,
                    askConversation: askConversationStore,
                    protocolOutput: UIEventTextOutput { line in
                        dispatchToUI { [modelBox] in
                            modelBox.model?.appendEvent("protocol.event: \(line.trimmingCharacters(in: .whitespacesAndNewlines))")
                        }
                    },
                    diagnostics: { line, warning in
                        let text = line.trimmingCharacters(in: .whitespacesAndNewlines)
                        dispatchToUI { [modelBox] in
                            modelBox.model?.appendEvent("\(warning ? "diagnostic.warning" : "diagnostic.info"): \(text)")
                        }
                    },
                    llmFailure: { failure in
                        dispatchToUI { [modelBox] in
                            modelBox.model?.handleLLMFailure(failure)
                        }
                    },
                    selectionReplacer: replacer,
                    focusedInputPreparation: {
                        await MainActor.run {
                            if RecWorkspace.shared.frontmostApplication?.processIdentifier != target.processIdentifier {
                                target.activate(options: [.activateAllWindows])
                            }
                        }
                    }
                )
            } catch {
                dispatchToUI { [modelBox] in
                    modelBox.model?.appendEvent("session.error: \(uiDiagnosticLine(error))")
                }
            }
            dispatchToUI { [modelBox] in
                modelBox.model?.finishSelectionHotkey()
            }
        }
    }

    /// Push-to-Act in a terminal prompt: deletes the prompt with one
    /// Backspace per character (the cursor is expected at its end), then
    /// checks the screen. Empty: nil, so ordinary delivery types the result.
    /// Not empty (the cursor was elsewhere): a failure, nothing is typed and
    /// the result goes to the clipboard.
    static func terminalPromptReplacer(
        _ prompt: RecTerminalPrompt,
        target: RecApp,
        modelBox: WeakUntypeUIModelBox
    ) -> @Sendable (String) async -> FocusedInputDeliveryResult? {
        { @Sendable (text: String) async -> FocusedInputDeliveryResult? in
            await MainActor.run {
                if RecWorkspace.shared.frontmostApplication?.processIdentifier != target.processIdentifier {
                    target.activate(options: [.activateAllWindows])
                }
            }
            try? await RecClock.sleep(for: .milliseconds(80))
            await RecReader.pressBackspace(times: prompt.text.count)
            for _ in 0..<15 {
                try? await RecClock.sleep(for: .milliseconds(100))
                if await MainActor.run(body: { prompt.currentPrompt() }) == nil {
                    dispatchToUI { [modelBox] in
                        modelBox.model?.appendEvent("diagnostic.info: [untype] push-to-act: terminal prompt cleared (\(prompt.text.count) characters)")
                    }
                    return nil
                }
            }
            try? RecClipboard.writeToSystemPasteboard(text)
            return .failure(
                code: "terminal_prompt_not_cleared",
                message: "The terminal prompt was not empty after \(prompt.text.count) Backspaces (was the cursor at the end of the prompt?). The result was not typed; it is on the clipboard."
            )
        }
    }

    static func pushToActModelLabel(_ model: PushToActModel) -> String {
        switch model {
        case .primary: return "primary"
        case .alternative: return "alternative"
        case .alternative2: return "second alternative"
        }
    }

    func finishSelectionHotkey() {
        selectionHotkeyInFlight = false
        if !hotkeyPressed, !runtimeStopInFlight {
            finishTurnOverlay()
        }
    }

    func startHotkeySession(source: String = "hotkey") {
        guard settings.hotkeyEnabled else {
            appendEvent("diagnostic.warning: [untype] push-to-talk ignored because the hotkey is disabled")
            return
        }
        guard sessionOwner != .manual else {
            appendEvent("diagnostic.warning: [untype] push-to-talk ignored while a manual session is running")
            return
        }
        if runtimeStopInFlight, sessionOwner == .hotkey {
            // The previous turn is still being delivered (or the warm session
            // recycled). Its runtime and live typing must stay untouched, so
            // the new turn starts when that stop completes.
            hotkeyPressQueued = true
            hotkeyPressed = true
            clearWarmSessionRecycleTimer()
            appendEvent("diagnostic.info: [untype] push-to-talk queued until the previous turn is delivered (\(source))")
            return
        }
        hotkeyPressed = true
        sendAfterDelivery = false
        pendingTurnNotice = nil
        captureState = "recording"
        latestTranscript = ""
        timeline.clearPartial()
        captureFocusedInputTarget(reason: "hotkey-press")
        turnContext.begin(selectionRole: settings.selectionRoleValue)
        selectionCopyTask = nil
        sentenceAnchor = nil
        turnFieldAnchor = nil
        replacesEditedFieldText = false
        turnTextIsProcessed = false
        startLiveTyping()
        captureSelectedText()
        captureWindowScreenshot()
        captureWindowText()
        clearWarmSessionRecycleTimer()
        let control = hotkeySessionControl ?? HotkeySessionControl()
        control.waveform.configure(sampleRate: settings.sampleRate)
        control.open()
        hotkeySessionControl = control
        overlay?.show(phase: "recording")
        if runtime != nil, sessionOwner == .hotkey, sessionState == TranscriptionSessionState.stopped.rawValue {
            // The runtime ended on its own before its stop event was handled;
            // never record into it.
            appendEvent("diagnostic.warning: [untype] push-to-talk found a stopped session; starting a new one")
            runtime = nil
            sessionOwner = nil
        }
        if runtime == nil, sessionOwner == nil {
            clearWarmSessionRewarmTimer()
            startSession(owner: .hotkey, audioGate: control)
        }
        appendEvent("diagnostic.info: [untype] push-to-talk started (\(source))")
    }

    func stopHotkeySession(source: String = "hotkey") {
        if hotkeyPressQueued {
            hotkeyPressQueued = false
            hotkeyPressed = false
            appendEvent("diagnostic.warning: [untype] push-to-talk released before the previous turn was delivered; nothing was recorded (\(source))")
            return
        }
        guard hotkeyPressed else {
            return
        }
        let releaseMarker = ReleaseLatencyReleaseMarker()
        hotkeyPressed = false
        captureState = "finalizing"
        hotkeySessionControl?.close()
        appendEvent("diagnostic.info: [untype] push-to-talk stopped (\(source))")
        restartWarmSessionAfterStop = settings.hotkeyEnabled
        stopSession(reason: "ui-hotkey-release", submitPending: true, releaseMarker: releaseMarker)
        // The processing wave stays until the turn is delivered (the stop
        // completion hides it), however long the model takes.
        overlay?.show(phase: "finalizing")
    }

    func toggleOperator(_ key: OperatorKey) {
        guard settings.isAvailable(key) else {
            // An experimental operator while they are switched off.
            return
        }
        update(UntypeUISettings.operatorPatch(key, !settings.value(of: key)))
        // Switched on mid-turn: capture the window now.
        if key == .screenshot, settings.screenshot, hotkeyPressed, !turnContext.hasScreenshot {
            captureWindowScreenshot()
        }
        if key == .windowText, settings.windowText, hotkeyPressed, !turnContext.hasWindowText {
            captureWindowText()
        }
    }

    /// Settings → Operators: whether a change lasts one push-to-talk turn.
    func setOperatorPerTurn(_ key: OperatorKey, _ perTurn: Bool) {
        update(UntypeUISettingsPatch(perTurnOperators: settings.settingPerTurn(key, perTurn)))
    }

    /// After a delivered push-to-talk turn, operators set to "this turn only"
    /// switch off again (before the next session is warmed with them).
    func resetPerTurnOperators() {
        guard let patch = settings.perTurnResetPatch() else {
            return
        }
        let names = OperatorKey.allCases.filter { settings.isPerTurn($0) && settings.value(of: $0) }.map(\.rawValue)
        appendEvent("diagnostic.info: [untype] per-turn operators switched off: \(names.joined(separator: ", "))")
        update(patch)
    }

    /// Starts a new Ask conversation (the Follow-up history is dropped).
    func startNewAskConversation() {
        askConversation.clear()
        appendEvent("diagnostic.info: [untype] new Ask conversation")
    }

    var askConversationLength: Int {
        askConversation.exchanges.count
    }

    func clearTranscriptTimeline() {
        timeline.clear()
        latestTranscript = ""
        appendEvent("transcript.cleared")
        overlay?.hideAfterDelay()
    }

    var canExportTranscript: Bool {
        transcriptExportDocument != nil
    }

    var canExportEvents: Bool {
        eventsExportDocument != nil
    }

    func copyTranscriptExport() {
        copyExport(transcriptExportDocument)
    }

    func copyTranscriptSection(
        _ text: String,
        kind: UntypeUITranscriptSectionCopyKind
    ) {
        guard let payload = UntypeUITranscriptSectionCopyPayload(kind: kind, text: text) else {
            return
        }
        do {
            try RecClipboard.writeToSystemPasteboard(payload.text)
            appendEvent("transcript.\(payload.kind.eventName).copied")
        } catch {
            appendEvent("diagnostic.warning: \(error.localizedDescription)")
        }
    }

    func saveTranscriptExport() {
        saveExport(transcriptExportDocument)
    }

    func copyEventsExport() {
        copyExport(eventsExportDocument)
    }

    func saveEventsExport() {
        saveExport(eventsExportDocument)
    }

    func stopFromApplicationQuit() {
        clearWarmSessionRecycleTimer()
        clearWarmSessionRewarmTimer()
        appendEvent("session.state: quitting")
        eventLogFile.flush()
        if let runtime {
            RecTask.detached {
                await runtime.stop(reason: "ui-quit", submitPending: false)
            }
        }
    }

    var transcriptExportDocument: UntypeUIExportDocument? {
        UntypeUIExportDocument.transcript(from: timeline, generatedAt: RecClock.now())
    }

    var eventsExportDocument: UntypeUIExportDocument? {
        UntypeUIExportDocument.events(from: events, generatedAt: RecClock.now())
    }

    func copyExport(_ document: UntypeUIExportDocument?) {
        let router = UntypeUIExportActionRouter(
            copyText: RecClipboard.writeToSystemPasteboard,
            saveDocument: { _ in }
        )
        do {
            let copied = try router.copy(document)
            appendEvent("export.copied: \(copied.kind.displayName)")
        } catch UntypeUIExportActionError.emptyContent {
            return
        } catch {
            appendEvent("diagnostic.warning: \(error.localizedDescription)")
        }
    }

    func saveExport(_ document: UntypeUIExportDocument?) {
        guard let document, document.hasContent else {
            return
        }
        do {
            if try writeExportDocumentWithSavePanel(document) {
                appendEvent("export.saved: \(document.kind.displayName)")
            }
        } catch {
            appendEvent("diagnostic.warning: Could not save \(document.kind.displayName): \(error.localizedDescription)")
        }
    }

    func writeExportDocumentWithSavePanel(_ document: UntypeUIExportDocument) throws -> Bool {
        let panel = RecSavePanel()
        panel.title = "Save \(document.kind.displayName.capitalized)"
        panel.nameFieldStringValue = document.suggestedFileName
        panel.canCreateDirectories = true
        panel.allowedContentTypes = [.plainText]
        guard panel.runModal() == .OK, let url = panel.url else {
            return false
        }
        try document.text.write(to: url, atomically: true, encoding: .utf8)
        return true
    }

    func startSession(owner: UntypeUISessionOwner, audioGate: RuntimeAudioGate? = nil) {
        guard runtime == nil, sessionOwner == nil else {
            return
        }
        if owner != .hotkey {
            // A sentence captured for a push-to-talk turn never carries over.
            sentenceAnchor = nil
            turnContext.setSentence(nil)
        }
        sessionGeneration += 1
        let generation = sessionGeneration
        sessionState = "starting"
        isRunning = true
        audioStatus = "waiting"
        latestTranscript = ""
        timeline.clearPartial()
        sessionOwner = owner
        appendEvent("session.state: starting")
        let currentSettings = settings
        let turnContextStore = turnContext
        let askConversationStore = askConversation
        let modelBox = WeakUntypeUIModelBox(self)
        turnContextStore.setFieldTextReader { @MainActor in
            await modelBox.model?.editedTurnText()
        }
        let voiceFilter = wantedVoiceFilter()
        sessionVoiceFilter = voiceFilter
        let sessionWords = dictionary
        sessionDictionary = sessionWords
        if settings.voiceFilter.isOn, voiceFilter == nil {
            appendEvent(settings.provider == STTProvider.soniox.rawValue
                ? "diagnostic.warning: [untype] only my voice is on but your voice is not learned yet (Settings → Speech → Learn); all voices are transcribed"
                : "diagnostic.warning: [untype] only my voice works with Soniox only; all voices are transcribed")
        }
        sessionTask = RecTask.detached { [modelBox] in
            do {
                dispatchToUI { [modelBox] in
                    modelBox.model?.appendEvent("diagnostic.info: [untype] preparing UI session arguments")
                }
                dispatchToUI { [modelBox] in
                    modelBox.model?.appendEvent("diagnostic.info: [untype] resolving UI session configuration")
                }
                // A language model that is not set up correctly is left
                // out, so dictation still starts (plan-085).
                let (config, llmProblems) = try LLMSetup.sessionConfig(settings: currentSettings) { arguments in
                    try ConfigResolver(requireProtocolOutputForHybrid: false).resolve(argv: arguments)
                }
                try Task.checkCancellation()
                dispatchToUI { [modelBox] in
                    modelBox.model?.llmSetupChanged(llmProblems)
                }
                for warning in config.warnings {
                    dispatchToUI { [modelBox] in
                        modelBox.model?.appendEvent("diagnostic.warning: \(warning)")
                    }
                }
                try Task.checkCancellation()
                dispatchToUI { [modelBox] in
                    modelBox.model?.appendEvent("diagnostic.info: [untype] creating UI runtime")
                }
                let runtime = try RecFactory.makeForUI(
                    config: config,
                    audioGate: audioGate,
                    transcript: { event in
                        dispatchToUI { [modelBox] in
                            guard let model = modelBox.model, model.sessionGeneration == generation else {
                                return
                            }
                            model.handleTranscript(event)
                        }
                    },
                    protocolOutput: UIEventTextOutput { line in
                        dispatchToUI { [modelBox] in
                            modelBox.model?.appendEvent("protocol.event: \(line.trimmingCharacters(in: .whitespacesAndNewlines))")
                        }
                    },
                    diagnosticsOutput: UIEventTextOutput { _ in },
                    eventSink: { event in
                        dispatchToUI { [modelBox] in
                            guard let model = modelBox.model, model.sessionGeneration == generation else {
                                return
                            }
                            model.handleSessionEvent(event, owner: owner)
                        }
                    },
                    focusedInputPreparation: {
                        let activated = await MainActor.run {
                            modelBox.model?.prepareFocusedInputDelivery() ?? false
                        }
                        try? await RecClock.sleep(nanoseconds: 150_000_000)
                        guard activated else {
                            return
                        }
                        // The app the dictation started in was brought back:
                        // wait until it is in front (at most a second more).
                        var inFront = false
                        for _ in 0..<20 {
                            inFront = await MainActor.run(body: { modelBox.model?.focusedInputOriginIsFrontmost ?? true })
                            if inFront {
                                break
                            }
                            try? await RecClock.sleep(nanoseconds: 50_000_000)
                        }
                        if !inFront {
                            dispatchToUI { [modelBox] in
                                modelBox.model?.appendEvent("diagnostic.warning: [untype] the app the dictation started in did not come to the front; the text goes to the app in front")
                            }
                        }
                        try? await RecClock.sleep(nanoseconds: 100_000_000)
                    },
                    focusedInputCompletion: { delivered in
                        // Let the last keystrokes land before Return is
                        // pressed or the focus moves.
                        try? await RecClock.sleep(nanoseconds: 150_000_000)
                        await MainActor.run {
                            modelBox.model?.finishFocusedInputDelivery(delivered: delivered)
                        }
                    },
                    focusedInputReconciliation: { @MainActor text in
                        await modelBox.model?.reconcileLiveInput(text) ?? .notLive
                    },
                    focusedInputSentenceDelivery: { @MainActor text in
                        await modelBox.model?.prepareSentenceDelivery(text) ?? .notUsed
                    },
                    streamingProgress: { accumulated in
                        // DISPLAY ONLY: progressively update the already-existing
                        // `finalizing` overlay phase as streamed LLM tokens arrive.
                        // Hops to the main actor exactly like the transcript/eventSink
                        // sinks above. Does NOT touch focused-input delivery, which stays
                        // atomic on completion of the strictly-parsed final text.
                        _ = accumulated
                        dispatchToUI { [modelBox] in
                            modelBox.model?.overlay?.show(phase: "finalizing")
                        }
                    },
                    turnContext: turnContextStore,
                    askConversation: askConversationStore,
                    voiceFilter: voiceFilter,
                    voiceFilterEvents: { event in
                        dispatchToUI { [modelBox] in
                            modelBox.model?.handleVoiceFilterEvent(event)
                        }
                    },
                    dictionary: sessionWords
                )
                try Task.checkCancellation()
                dispatchToUI { [modelBox] in
                    guard let model = modelBox.model, model.sessionGeneration == generation else {
                        return
                    }
                    model.runtime = runtime
                    model.appendEvent("diagnostic.info: [untype] starting UI runtime")
                }
                try await runtime.start()
                if Task.isCancelled {
                    await runtime.stop(reason: "ui-start-cancelled", submitPending: false)
                    return
                }
            } catch {
                if Task.isCancelled || error is CancellationError {
                    dispatchToUI { [modelBox] in
                        guard let model = modelBox.model, model.sessionGeneration == generation else {
                            return
                        }
                        model.resetStoppedSessionState(reason: "ui-start-cancelled")
                    }
                    return
                }
                dispatchToUI { [modelBox] in
                    guard let model = modelBox.model, model.sessionGeneration == generation else {
                        return
                    }
                    model.appendEvent("session.error: \(uiDiagnosticLine(error))")
                    model.timeline.commitError(uiDiagnosticLine(error))
                    model.resetStoppedSessionState(reason: "ui-startup-error")
                    if owner == .hotkey {
                        model.hotkeySessionStartFailed(error)
                    }
                }
            }
        }
    }

    func stopSession(
        reason: String,
        submitPending: Bool,
        releaseMarker: ReleaseLatencyReleaseMarker? = nil
    ) {
        sessionTask?.cancel()
        guard let runtime else {
            // The start that was cancelled here has nothing left to change.
            sessionGeneration += 1
            resetStoppedSessionState(reason: reason)
            if restartWarmSessionAfterStop {
                restartWarmSessionAfterStop = false
                startHotkeyWarmSession()
            }
            return
        }
        clearWarmSessionRecycleTimer()
        sessionState = "stopping"
        runtimeStopInFlight = true
        RecTask.detached { [weak self] in
            if let releaseMarker, let runtime = runtime as? TranscriptionSessionRuntime {
                await runtime.stop(reason: reason, submitPending: submitPending, releaseMarker: releaseMarker)
            } else {
                await runtime.stop(reason: reason, submitPending: submitPending)
            }
            let failure = runtime.recordedFailure()
            dispatchToUI { [weak self] in
                guard let self else {
                    return
                }
                if let failure {
                    self.appendEvent("session.error: \(uiDiagnosticLine(failure))")
                    self.timeline.commitError(uiDiagnosticLine(failure))
                    if self.restartWarmSessionAfterStop {
                        self.appendEvent("diagnostic.warning: [untype] warm push-to-talk restart skipped after runtime failure")
                    }
                    self.restartWarmSessionAfterStop = false
                }
                self.runtime = nil
                self.sessionOwner = nil
                self.hotkeySessionControl = nil
                self.sessionFocusedInputApplication = nil
                self.sessionState = "idle"
                self.captureState = "idle"
                self.isRunning = false
                self.hotkeyPressed = false
                self.runtimeStopInFlight = false
                self.sendAfterDelivery = false
                if self.sessionOwner == nil, !self.hotkeyPressQueued {
                    self.endHandsFree()
                }
                if reason == "ui-hotkey-release" || reason == "ui-hotkey-discard" {
                    self.resetPerTurnOperators()
                }
                if self.hotkeyPressQueued {
                    // A press arrived while this turn was being delivered:
                    // start its turn now (cold start, like a press with no
                    // warm session) instead of re-warming an idle one.
                    self.hotkeyPressQueued = false
                    self.restartWarmSessionAfterStop = false
                    self.startHotkeySession(source: "queued-press")
                    return
                }
                self.finishTurnOverlay()
                if self.restartWarmSessionAfterStop {
                    self.restartWarmSessionAfterStop = false
                    self.startHotkeyWarmSession()
                }
            }
        }
    }

    func resetStoppedSessionState(reason: String) {
        runtime = nil
        sessionOwner = nil
        hotkeySessionControl = nil
        sessionFocusedInputApplication = nil
        hotkeyPressed = false
        endHandsFree()
        sessionState = "idle"
        captureState = "idle"
        audioStatus = "idle"
        isRunning = false
        clearWarmSessionRecycleTimer()
        overlay?.hideNow()
        appendEvent("session.state: idle (\(reason))")
    }

    func reconcileHotkeyWarmSession(restartExistingHotkeySession: Bool = false) {
        guard settings.hotkeyEnabled else {
            clearWarmSessionRewarmTimer()
            stopHotkeyWarmSession(restartAfterStop: false)
            return
        }
        if runtime != nil || sessionOwner != nil {
            if sessionOwner == .hotkey, restartExistingHotkeySession {
                stopHotkeyWarmSession(restartAfterStop: true)
            }
            return
        }
        startHotkeyWarmSession()
    }

    func startHotkeyWarmSession() {
        guard settings.hotkeyEnabled, runtime == nil, sessionOwner == nil else {
            return
        }
        let control = HotkeySessionControl()
        control.close()
        hotkeySessionControl = control
        captureState = "warm"
        appendEvent("diagnostic.info: [untype] push-to-talk warmed")
        startSession(owner: .hotkey, audioGate: control)
    }

    func stopHotkeyWarmSession(restartAfterStop: Bool) {
        hotkeyPressQueued = false
        hotkeyPressed = false
        hotkeySessionControl?.close()
        clearWarmSessionRecycleTimer()
        restartWarmSessionAfterStop = restartAfterStop
        guard sessionOwner == .hotkey else {
            if !restartAfterStop {
                hotkeySessionControl = nil
            }
            return
        }
        stopSession(reason: restartAfterStop ? "ui-hotkey-warm-restart" : "ui-hotkey-warm-stop", submitPending: false)
    }

    func scheduleWarmSessionRecycle() {
        clearWarmSessionRecycleTimer()
        guard settings.hotkeyEnabled,
              sessionOwner == .hotkey,
              runtime != nil,
              !hotkeyPressed,
              hotkeySessionControl != nil
        else {
            return
        }
        let delay = warmSessionRecycleNanoseconds
        warmSessionRecycleTask = RecTask.detached { [weak self] in
            // A cancelled timer must not recycle: `try?` swallows the
            // cancellation, which used to recycle at once and stop the same
            // session a second time.
            guard (try? await RecClock.sleep(nanoseconds: delay)) != nil, !Task.isCancelled else {
                return
            }
            dispatchToUI { [weak self] in
                self?.recycleWarmSession()
            }
        }
    }

    func clearWarmSessionRecycleTimer() {
        warmSessionRecycleTask?.cancel()
        warmSessionRecycleTask = nil
    }

    func recycleWarmSession() {
        guard !warmSessionRecycleInFlight,
              settings.hotkeyEnabled,
              sessionOwner == .hotkey,
              runtime != nil,
              !hotkeyPressed,
              captureState == "warm"
        else {
            return
        }
        warmSessionRecycleInFlight = true
        warmSessionRewarmAttempts = 0
        appendEvent("diagnostic.info: [untype] recycling warm push-to-talk session")
        stopHotkeyWarmSession(restartAfterStop: true)
        warmSessionRecycleInFlight = false
    }

    /// The hotkey runtime ended on its own (e.g. Soniox closed the idle warm
    /// socket). Drop it, so the next press never records into a dead session,
    /// and warm a new one.
    func hotkeySessionEndedUnexpectedly(reason: String) {
        guard sessionOwner == .hotkey, runtime != nil else {
            return
        }
        let failure = runtime?.recordedFailure()
        let wasRecording = hotkeyPressed
        appendEvent("diagnostic.warning: [untype] push-to-talk session ended unexpectedly (\(failure.map(uiDiagnosticLine) ?? reason))")
        let lived = warmSessionListeningSince.map { RecClock.now().timeIntervalSince($0) } ?? 0
        warmSessionRewarmAttempts = WarmSessionRecovery.attemptsAfterUnexpectedStop(
            previous: warmSessionRewarmAttempts,
            lived: lived
        )
        restartWarmSessionAfterStop = false
        resetStoppedSessionState(reason: "runtime-ended")
        if let failure, !WarmSessionRecovery.shouldRewarm(afterFailure: failure) {
            // Billing, auth and configuration failures repeat on every
            // re-warm; stop here and tell the user what to fix.
            appendEvent("diagnostic.warning: [untype] push-to-talk not re-warmed: fix the provider account or configuration, then press the hotkey again")
            if let alert = ProviderAccountAlert.make(for: failure) {
                alertUser(alert)
            }
            return
        }
        if wasRecording {
            timeline.commitError("The speech provider closed the session during this turn; nothing was submitted. Press again.")
        }
        scheduleWarmSessionRewarm()
    }

    /// A hotkey session failed to start. Retry with backoff, except for
    /// configuration and authentication errors, which need the user.
    func hotkeySessionStartFailed(_ error: Error) {
        guard WarmSessionRecovery.shouldRetryStartup(after: error) else {
            appendEvent("diagnostic.warning: [untype] push-to-talk not re-warmed: fix the configuration, then toggle the hotkey")
            if let alert = ProviderAccountAlert.make(for: error) {
                alertUser(alert)
            }
            return
        }
        warmSessionRewarmAttempts += 1
        scheduleWarmSessionRewarm()
    }

    /// Tells the user about a provider problem they must fix, also with the
    /// untype window closed: a History row and a notice on the overlay
    /// every time (the answer to the press), and a macOS notification at most
    /// once per `AlertThrottle.interval` for the same problem.
    func alertUser(_ alert: ProviderAccountAlert) {
        timeline.commitError(alert.body)
        overlay?.showNotice(alert.short, detail: alert.detail, seconds: 6)
        notifyUser(alert)
    }

    /// The macOS notification of an alert, at most once per
    /// `AlertThrottle.interval` for the same problem.
    func notifyUser(_ alert: ProviderAccountAlert) {
        guard alert.notifies, providerAlertThrottle.shouldShow(alert.key, now: RecClock.now()) else {
            return
        }
        RecNotifier.shared.post(title: alert.title, body: alert.body, identifier: alert.key)
        appendEvent("diagnostic.info: [untype] user alerted: \(alert.key)")
    }

    /// A language model step of the turn did not run (plan-085): a History
    /// row now, a notification when the user has to fix something, and the
    /// overlay notice when the turn ends (shown now, the end of the turn
    /// would hide it at once).
    func handleLLMFailure(_ failure: LLMOperatorFailure) {
        let setupProblem = failure.cause == .notConfigured
            ? llmSetupProblems.first { $0.slot == (failure.llm?.slot ?? .primary) }
            : nil
        let alert = ProviderAccountAlert.make(for: failure, setupProblem: setupProblem)
        appendEvent("diagnostic.info: [untype] language model step not run: \(failure.cause.tag) (\(failure.llm.map { "\($0.provider.rawValue)/\($0.model)" } ?? "no model"))")
        timeline.commitError(alert.body)
        pendingTurnNotice = alert
        notifyUser(alert)
    }

    /// The end of a turn: the notice of a language model step that did not
    /// run, or the usual fade.
    func finishTurnOverlay() {
        guard let alert = pendingTurnNotice else {
            overlay?.hideAfterDelay()
            return
        }
        pendingTurnNotice = nil
        overlay?.showNotice(alert.short, detail: alert.detail, seconds: 6)
    }

    /// The language models left out of the session because they are not
    /// set up correctly. Told when that changes (a new problem), not at
    /// every warm restart; each turn that needs one tells it again.
    func llmSetupChanged(_ problems: [LLMSetupProblem]) {
        let known = llmSetupProblems
        llmSetupProblems = problems
        for problem in problems where !known.contains(problem) {
            appendEvent("diagnostic.warning: [untype] \(problem.provider) is not set up correctly; the \(problem.slot.label) is left out of the session: \(problem.reason)")
            alertUser(ProviderAccountAlert.make(forSetupProblem: problem))
        }
    }

    func scheduleWarmSessionRewarm() {
        clearWarmSessionRewarmTimer()
        guard settings.hotkeyEnabled else {
            return
        }
        let seconds = WarmSessionRecovery.delaySeconds(attempts: warmSessionRewarmAttempts)
        appendEvent("diagnostic.info: [untype] re-warming push-to-talk in \(seconds) s")
        warmSessionRewarmTask = RecTask.detached { [weak self] in
            guard (try? await RecClock.sleep(nanoseconds: UInt64(seconds) * 1_000_000_000)) != nil, !Task.isCancelled else {
                return
            }
            dispatchToUI { [weak self] in
                guard let self, self.settings.hotkeyEnabled, self.runtime == nil, self.sessionOwner == nil else {
                    return
                }
                self.warmSessionRewarmTask = nil
                self.startHotkeyWarmSession()
            }
        }
    }

    func clearWarmSessionRewarmTimer() {
        warmSessionRewarmTask?.cancel()
        warmSessionRewarmTask = nil
    }

    func applyRuntimeOperatorChanges(previous: UntypeUISettings, next: UntypeUISettings) {
        guard runtime != nil else {
            return
        }
        let changes: [(OperatorKey, Bool, Bool)] = OperatorKey.allCases.map {
            ($0, previous.value(of: $0), next.value(of: $0))
        }
        for (key, old, new) in changes where old != new {
            let currentRuntime = runtime
            RecTask.detached { [weak self, currentRuntime] in
                do {
                    try await currentRuntime?.toggleOperator(key)
                } catch {
                    dispatchToUI { [weak self] in
                        self?.appendEvent("diagnostic.warning: \(error.localizedDescription)")
                    }
                }
            }
        }
    }

    func handleTranscript(_ event: UITranscriptEvent) {
        switch event {
        case .partial(let text):
            latestTranscript = text
            timeline.updatePartial(text)
            appendEvent("transcript.partial: \(text)")
            liveTyper?.partial(text)
            if dictionaryTeaching != nil {
                teachTranscript.updatePartial(text)
            }
        case .final(let text):
            latestTranscript = text
            timeline.commitFinal(text)
            appendEvent("transcript.final: \(text)")
            liveTyper?.final(text)
            if dictionaryTeaching != nil {
                teachTranscript.commitFinal(text)
            }
        case .turnBoundary:
            timeline.sealCurrentTurn()
            appendEvent("transcript.turn_boundary")
        case .processed(let text):
            latestTranscript = text
            timeline.commitProcessed(text, status: processedTranscriptStatus())
            appendEvent("transcript.processed: \(text)")
        }
    }

    func processedTranscriptStatus() -> String {
        if settings.ask {
            return settings.translate ? "answered + translated" : "answered"
        }
        switch (settings.refine, settings.translate) {
        case (true, true):
            return "refined + translated"
        case (true, false):
            return "refined"
        case (false, true):
            return "translated"
        case (false, false):
            return "processed"
        }
    }

    func handleSessionEvent(_ event: TranscriptionSessionEvent, owner: UntypeUISessionOwner) {
        switch event {
        case .stateChanged(let state, let reason):
            sessionState = state.rawValue
            if state == .listening {
                captureState = owner == .hotkey ? (hotkeyPressed ? "recording" : "warm") : "listening"
                if owner == .hotkey {
                    warmSessionListeningSince = RecClock.now()
                }
                if owner == .hotkey, !hotkeyPressed {
                    scheduleWarmSessionRecycle()
                }
            }
            if state == .stopped {
                captureState = "idle"
            }
            appendEvent("session.state: \(state.rawValue)\(reason.map { " (\($0))" } ?? "")")
            if state == .stopped, owner == .hotkey, WarmSessionRecovery.isRuntimeInitiatedStop(reason) {
                hotkeySessionEndedUnexpectedly(reason: reason ?? "unknown")
            }
        case .ready(let message):
            appendEvent("ready: \(message)")
        case .diagnostic(let message, let warning):
            appendEvent("\(warning ? "diagnostic.warning" : "diagnostic.info"): \(message)")
            if warning, shouldSurfaceDiagnosticInTimeline(message) {
                timeline.commitError(message)
            }
        case .llmFailure(let failure):
            handleLLMFailure(failure)
        case .audioActivity(let snapshot):
            let label = audioStatusLabel(snapshot)
            audioStatus = label
            appendAudioActivityEvent(snapshot, label: label)
        }
    }

    /// The overlay's and the dropdown's record button: starts a meeting
    /// recording, or stops the one in progress and saves its transcript.
    func toggleMeetingRecording() {
        if meetingRecorder.isRecording {
            meetingBusy = true
            overlay?.showNotice("Saving the meeting transcript…")
            RecTask.main { await meetingRecorder.stop(reason: .user) }
            return
        }
        guard !meetingBusy else {
            return
        }
        let options: MeetingRecordingOptions
        do {
            options = try meetingOptions()
        } catch {
            meetingStartFailed(error)
            return
        }
        meetingBusy = true
        recordingStartedAt = RecClock.now()
        if let me = calendarMe, let meeting = recordingCalendarMeeting
            ?? MeetingCalendar.meeting(forRecordingFrom: RecClock.now(), to: RecClock.now(), in: calendarMeetings, me: me) {
            reminderQueue.handle(meeting)
        }
        if overlay?.reminderMeetingID != nil {
            overlay?.hideNow()
        }
        // The red trace shows at once; the audio fills it as soon as the
        // capture runs.
        overlay?.setMeeting(start: RecClock.now())
        meetingRecorder.onEvent = { [weak self] line in
            self?.appendEvent(line)
        }
        meetingRecorder.onFinished = { [weak self] reason, folder in
            self?.transcriptFeed.end()
            self?.meetingFinished(reason: reason, folder: folder)
        }
        // The live transcription lost its connection: the recording goes on (the audio is saved).
        meetingRecorder.onTranscriptionLost = { [weak self] side, lost in
            let which = side == .you ? "of the microphone" : "of the call"
            self?.overlay?.showNotice(lost
                ? "Live transcript \(which): connection lost. Still recording; connecting again…"
                : "Live transcript \(which): connected again", seconds: lost ? 6 : 3)
        }
        meetingRecorder.onSegment = { [weak self] segment in
            self?.transcriptFeed.add(segment)
        }
        meetingRecorder.onInProgress = { [weak self] side, text in
            self?.transcriptFeed.setInProgress(text, side: side)
        }
        // Pause / Resume in the transcription window (plan-074).
        transcriptFeed.onPauseRequest = { [weak self] side, paused in
            guard let self else {
                return
            }
            let isPaused = self.meetingRecorder.setPaused(paused, side: side)
            self.transcriptFeed.setPaused(isPaused, side: side)
            if isPaused {
                // The words in progress on that side will not be finished.
                self.transcriptFeed.setInProgress("", side: side)
            }
        }
        transcriptFeed.onAttachRequest = { [weak self] in
            self?.attachClipboardToMeeting()
        }
        transcriptFeed.onDeleteRequest = { [weak self] row in
            self?.deleteFromMeeting(row)
        }
        transcriptFeed.onCutRequest = { [weak self] in
            guard let self else {
                return
            }
            let lines = self.meetingRecorder.cutAtLastSentenceEnd()
            self.transcriptFeed.noteAttach(added: [], note: lines == 0
                ? "No sentence has ended yet: nothing to put in the transcript"
                : "Ended at the last full stop: \(lines) line\(lines == 1 ? "" : "s") added")
            self.appendEvent("diagnostic.info: [untype] meeting lines ended at the last full stop on request: \(lines)")
        }
        assistant.beforeAsk = { [weak self] in
            // What was said up to the last full stop is in the transcript
            // before the assistant reads it.
            guard let self, self.meetingRecorder.isRecording else {
                return
            }
            let lines = self.meetingRecorder.cutAtLastSentenceEnd()
            if lines > 0 {
                self.appendEvent("diagnostic.info: [untype] meeting lines ended at the last full stop for the assistant: \(lines)")
            }
        }
        transcriptFeed.onAttachFilesRequest = { [weak self] files in
            self?.attachToMeeting(MeetingClipboardContent(files: files), source: "files")
        }
        RecTask.main { [weak self] in
            guard let self else {
                return
            }
            do {
                // Before the start: the first words can come while it connects.
                transcriptFeed.begin(meetingName: "")
                try await meetingRecorder.start(options: options)
                transcriptFeed.setMeetingFolder(meetingRecorder.folder)
                assistant.setMeeting(folder: meetingRecorder.folder, recording: true)
                meetingBusy = false
                meetingRecording = true
                overlay?.setMeeting(start: meetingRecorder.startDate)
            } catch {
                meetingBusy = false
                transcriptFeed.end()
                overlay?.setMeeting(start: nil)
                meetingStartFailed(error)
            }
        }
    }

    /// Attaches what the clipboard holds (text, a picture, copied files) to
    /// this moment of the meeting being recorded (plan-077). From the
    /// transcription window, the overlay's tray and the dropdown.
    func attachClipboardToMeeting() {
        guard meetingRecorder.isRecording else {
            overlay?.showNotice("No meeting is being recorded")
            return
        }
        let content = RecClipboard.readContent()
        guard !content.isEmpty else {
            let note = "Nothing to attach: the clipboard has no text, picture or file"
            transcriptFeed.noteAttach(added: [], note: note)
            overlay?.showNotice(note)
            return
        }
        attachToMeeting(content, source: "clipboard")
    }

    /// Delete on a row of the transcription window: the line or the
    /// attachment leaves the meeting being recorded and its files.
    func deleteFromMeeting(_ row: TranscriptionRow) {
        switch row {
        case .line(let line):
            if meetingRecorder.remove(line.segment) {
                transcriptFeed.removed(row)
                appendEvent("diagnostic.info: [untype] meeting line deleted from the transcript on request (\(line.segment.text.count) characters, at \(MeetingTranscriptFormat.timestamp(line.segment.startMs)))")
            } else {
                transcriptFeed.noteAttach(added: [], note: "The line could not be deleted: the recording has ended")
            }
        case .attachment(let shown):
            RecTask.main { [weak self] in
                guard let self else {
                    return
                }
                do {
                    if try await self.meetingRecorder.removeAttachment(id: shown.id) {
                        self.transcriptFeed.removed(row)
                        self.appendEvent("diagnostic.info: [untype] meeting attachment #\(shown.id) deleted on request")
                    } else {
                        self.transcriptFeed.noteAttach(added: [], note: "The attachment could not be deleted: the recording has ended")
                    }
                } catch {
                    self.transcriptFeed.noteAttach(added: [], note: "The attachment could not be deleted — see Events")
                    self.appendEvent("diagnostic.warning: [untype] meeting attachment could not be deleted: \(error.localizedDescription)")
                }
            }
        }
    }

    /// Saves `content` (the clipboard's, or files dropped on or chosen in
    /// the transcription window) at this moment of the meeting.
    func attachToMeeting(_ content: MeetingClipboardContent, source: String) {
        guard meetingRecorder.isRecording else {
            overlay?.showNotice("No meeting is being recorded")
            return
        }
        RecTask.main { [weak self] in
            guard let self, let result = await self.meetingRecorder.attach(content) else {
                return
            }
            let time = result.added.first?.time ?? ""
            if !result.added.isEmpty {
                let bytes = result.added.compactMap(\.bytes).reduce(0, +)
                self.appendEvent("diagnostic.info: [untype] meeting attachment saved at \(time) (\(source)): \(result.summary); \(bytes) bytes")
            }
            for failure in result.failures {
                self.appendEvent("diagnostic.warning: [untype] meeting attachment could not be saved: \(failure)")
            }
            let note: String
            if result.added.isEmpty {
                note = "Could not attach — see Events"
            } else if result.failures.isEmpty {
                note = "Attached at \(time): \(result.summary)"
            } else {
                note = "Attached at \(time): \(result.summary) · \(result.failures.count) failed — see Events"
            }
            self.transcriptFeed.noteAttach(added: result.added, note: note)
            self.overlay?.showNotice(note)
        }
    }

    /// While the user dictates into the assistant window, loud sound from
    /// the Mac (the call) is lowered so that speech recognition hears the
    /// user; it goes back when the dictation ends (plan-078).
    func updateOutputVolumeDuck() {
        if hotkeyPressed {
            guard assistantWindowIsKey?() ?? false else {
                return
            }
            let current = RecVolume.get()
            guard let quiet = outputVolumeDuck.begin(current: current) else {
                return
            }
            if RecVolume.set(quiet) {
                appendEvent("diagnostic.info: [untype] sound lowered while dictating to the assistant (\(Int(((current ?? 0) * 100).rounded()))% → \(Int((quiet * 100).rounded()))%)")
            } else {
                _ = outputVolumeDuck.end(current: nil)
                appendEvent("diagnostic.warning: [untype] the sound could not be lowered while dictating to the assistant: this output has no volume untype can set")
            }
        } else {
            restoreOutputVolume()
        }
    }

    /// Puts the sound back where it was (the dictation ended, or untype quits).
    func restoreOutputVolume() {
        guard outputVolumeDuck.previous != nil else {
            return
        }
        if let volume = outputVolumeDuck.end(current: RecVolume.get()) {
            RecVolume.set(volume)
            appendEvent("diagnostic.info: [untype] sound back to \(Int((volume * 100).rounded()))%")
        } else {
            appendEvent("diagnostic.info: [untype] sound left as it is: it was changed during the dictation")
        }
    }

    /// A dictation turn (hotkey held, or hands-free) is kept out of the
    /// meeting being recorded when Settings → Meetings says so.
    func updateMeetingMicrophoneMute() {
        meetingRecorder.setMicrophoneMuted(hotkeyPressed && settings.meeting.mutesMicrophoneWhileDictating)
    }

    /// The model of Refine, for the video digest (on even when Refine is off
    /// for dictation).
    func videoDigestLLMConfig() throws -> LLMConfig {
        try ConfigResolver(requireProtocolOutputForHybrid: false).resolve(argv: try settings.sessionArguments() + ["--refine"]).llm
    }

    func meetingOptions() throws -> MeetingRecordingOptions {
        let config = try ConfigResolver(requireProtocolOutputForHybrid: false).resolve(argv: try settings.sessionArguments())
        if settings.meeting.keepsOnlyMyVoice, voiceSample == nil {
            appendEvent("diagnostic.warning: [untype] meeting: only my voice is on but your voice is not learned yet (Settings → Speech → Learn); everything the microphone hears is transcribed")
            overlay?.showNotice("Voice not learned: the microphone's transcript is not filtered")
        }
        // The microphone's speakers are always told apart; Only my voice
        // drops the others instead of naming them.
        let roomSpeakers = !settings.meeting.keepsOnlyMyVoice
        // Naming the user is optional: a sample that cannot be used (other
        // sample rate) is left out rather than stopping the recording, as it
        // does for Only my voice, which depends on it.
        let sample = roomSpeakers && voiceSample?.sampleRate != MeetingRecorder.sampleRate ? nil : voiceSample
        if roomSpeakers, sample == nil {
            appendEvent("diagnostic.info: [untype] meeting: no usable voice sample (Settings → Speech → Learn), so the people at the microphone are numbered and nobody is marked as you")
        }
        return try MeetingRecordingOptions(
            config: config,
            folderRoot: settings.meeting.folderURL,
            silenceMinutes: settings.meeting.silenceMinutes,
            language: try settings.meeting.transcriptLanguage,
            audio: try settings.meeting.audioSettings,
            echoCancellation: settings.meeting.removesSpeakerSound,
            voiceSample: sample,
            roomSpeakers: roomSpeakers
        )
    }

    /// ✎ on the saved notice: listen to a description of the meeting, turn
    /// it into a short title and rename the folder and its transcript.
    func nameMeeting(_ folder: URL) {
        guard !meetingNamer.isListening else {
            return
        }
        let options: MeetingRecordingOptions
        do {
            options = try meetingOptions()
        } catch {
            appendEvent("diagnostic.warning: [untype] meeting naming could not start: \(error.localizedDescription)")
            overlay?.showNotice("Naming could not start — see Events")
            return
        }
        namingFolder = folder
        namingLLM = options.llm
        meetingNamer.onDone = { [weak self] spoken in
            self?.namingHeard(spoken)
        }
        meetingNamer.onHeard = { [weak self] text in
            self?.overlay?.setNamingHeard(text)
        }
        overlay?.showNaming()
        RecTask.main { [weak self] in
            do {
                try await self?.meetingNamer.start(options: options)
            } catch {
                self?.appendEvent("diagnostic.warning: [untype] meeting naming could not start: \(error.localizedDescription)")
                self?.overlay?.showNotice("Naming could not start — see Events")
            }
        }
    }

    func finishMeetingNaming() {
        RecTask.main { await meetingNamer.finish() }
    }

    func cancelMeetingNaming() {
        RecTask.main { await meetingNamer.cancel() }
    }

    func namingHeard(_ spoken: String?) {
        guard let folder = namingFolder else {
            return
        }
        guard let spoken, let llm = namingLLM else {
            showSavedNotice(folder, headline: "Not renamed")
            return
        }
        overlay?.showNamingWorking(heard: spoken)
        RecTask.main { [weak self] in
            let title = await RecMeetingNamer.title(from: spoken, llm: llm)
            guard let self else {
                return
            }
            do {
                let renamed = try MeetingNaming.rename(folder: folder, title: title)
                lastMeetingFolder = renamed
                transcriptFeed.folderRenamed(from: folder, to: renamed)
                assistant.folderRenamed(from: folder, to: renamed)
                namingFolder = nil
                appendEvent("diagnostic.info: [untype] meeting named: \(renamed.lastPathComponent)")
                showSavedNotice(renamed, headline: "Renamed")
            } catch {
                appendEvent("diagnostic.warning: [untype] meeting could not be renamed: \(error.localizedDescription)")
                overlay?.showNotice("Could not rename the meeting — see Events")
            }
        }
    }

    /// The saved card: what happened, the meeting's name in full (its date
    /// until it has one), Open (the meeting folder in Finder) and Name / Rename.
    func showSavedNotice(_ folder: URL, headline: String) {
        let transcript = MeetingNaming.mainTranscript(in: folder)
        let name = folder.lastPathComponent
        // The title reads with spaces on the card (the folder has `-`).
        let title = (MeetingNaming.title(of: name) ?? "").replacingOccurrences(of: "-", with: " ")
        let shown = title.isEmpty ? (MeetingNaming.friendlyDate(of: name, now: RecClock.now()) ?? name) : title
        overlay?.showNotice(headline, detail: shown, seconds: 12, action: {
            // The meeting folder in Finder, with the transcript selected.
            if FileManager.default.fileExists(atPath: transcript.path) {
                RecWorkspace.shared.activateFileViewerSelecting([transcript])
            } else {
                RecWorkspace.shared.open(folder)
            }
        }, renameAction: { [weak self] in
            self?.nameMeeting(folder)
        }, renameLabel: title.isEmpty ? "Name" : "Rename")
    }

    /// The finished transcript as a note in Apple Notes, when the user has
    /// switched that on (plan-076). The files are saved either way.
    func saveToAppleNotes(_ folder: URL) {
        guard settings.meeting.savesToAppleNotes else {
            return
        }
        let file = MeetingNaming.mainTranscript(in: folder)
        guard let transcript = try? String(contentsOf: file, encoding: .utf8),
              !transcript.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
            appendEvent("diagnostic.warning: [untype] meeting transcript not saved to Apple Notes: the transcript file is empty or cannot be read")
            return
        }
        let name = folder.lastPathComponent
        let title = (MeetingNaming.title(of: name) ?? "").replacingOccurrences(of: "-", with: " ")
        let date = MeetingNaming.friendlyDate(of: name, now: RecClock.now()) ?? name
        let html = AppleNotesHTML.body(title: title.isEmpty ? "Meeting · \(date)" : "\(title) · \(date)", transcript: transcript)
        let characters = transcript.count
        RecTask.main { [weak self] in
            do {
                try await RecNet.createNote(html: html)
                self?.appendEvent("diagnostic.info: [untype] meeting transcript saved to Apple Notes (folder “\(AppleNotesWriter.folderName)”, \(characters) characters)")
            } catch {
                self?.appendEvent("diagnostic.warning: [untype] meeting transcript not saved to Apple Notes: \(error.localizedDescription)")
                self?.overlay?.showNotice("Not saved to Apple Notes — see Events")
            }
        }
    }

    func openMeetingsFolder() {
        let folder = lastMeetingFolder ?? settings.meeting.folderURL
        try? FileManager.default.createDirectory(at: settings.meeting.folderURL, withIntermediateDirectories: true)
        RecWorkspace.shared.open(folder)
    }

    /// The assistant window opens on the meeting being recorded; without
    /// one, on the last meeting of this session.
    func prepareAssistantMeeting() {
        if meetingRecorder.isRecording, let folder = meetingRecorder.folder {
            assistant.setMeeting(folder: folder, recording: true)
        } else if !assistant.hasMeeting, let folder = lastMeetingFolder,
                  FileManager.default.fileExists(atPath: folder.path) {
            assistant.setMeeting(folder: folder, recording: false)
        }
    }

    func meetingStartFailed(_ error: Error) {
        recordingCalendarMeeting = nil
        recordingStartedAt = nil
        let message = error.localizedDescription
        appendEvent("diagnostic.warning: [untype] meeting recording could not start: \(message)")
        if case MeetingError.screenRecordingPermission = error {
            overlay?.showNotice("Allow Screen & System Audio Recording for untype, then try again")
        } else {
            overlay?.showNotice("Meeting recording could not start — see Events")
        }
    }

    func meetingFinished(reason: MeetingStopReason, folder: URL?) {
        meetingBusy = false
        meetingRecording = false
        lastMeetingFolder = folder ?? lastMeetingFolder
        if let folder {
            // The recording ended: the assistant goes on answering about it.
            assistant.setMeeting(folder: folder, recording: false)
        }
        overlay?.setMeeting(start: nil)
        let headline: String
        switch reason {
        case .user:
            headline = "Meeting saved"
            checkSonioxBalance()
        case .silence(let minutes):
            headline = "Ended · \(minutes) min silence"
        case .failure(let message):
            headline = "Stopped by an error"
            checkSonioxBalance(force: true)
            if let alert = ProviderAccountAlert.make(forMeetingFailure: message),
               providerAlertThrottle.shouldShow(alert.key, now: RecClock.now()) {
                RecNotifier.shared.post(title: alert.title, body: alert.body, identifier: alert.key)
                appendEvent("diagnostic.info: [untype] user alerted: \(alert.key)")
            }
        }
        let calendarMeeting = recordingCalendarMeeting
        let startedAt = recordingStartedAt
        recordingCalendarMeeting = nil
        recordingStartedAt = nil
        guard let folder, FileManager.default.fileExists(atPath: MeetingNaming.mainTranscript(in: folder).path) else {
            overlay?.showNotice(headline)
            return
        }
        guard settings.meeting.calendarCommandLine != nil, let startedAt,
              MeetingNaming.title(of: folder.lastPathComponent) == nil else {
            showSavedNotice(folder, headline: headline)
            saveToAppleNotes(folder)
            return
        }
        overlay?.showNotice("Naming it from your calendar…", seconds: 30)
        RecTask.main { [weak self] in
            await self?.nameFromCalendar(folder, startedAt: startedAt, endedAt: RecClock.now(), chosen: calendarMeeting, headline: headline)
        }
    }

    /// A recording made during a meeting of the calendar takes that
    /// meeting's name (the model refines the subject and the required
    /// participants) and starts with a header saying what it was. The user
    /// can still rename it from the saved card.
    func nameFromCalendar(_ folder: URL, startedAt: Date, endedAt: Date, chosen: CalendarMeeting?, headline: String) async {
        if chosen == nil {
            await refreshCalendar()
        }
        guard let me = calendarMe,
              let meeting = chosen ?? MeetingCalendar.meeting(forRecordingFrom: startedAt, to: endedAt, in: calendarMeetings, me: me) else {
            showSavedNotice(folder, headline: headline)
            saveToAppleNotes(folder)
            return
        }
        let title = await calendarTitle(meeting, me: me)
        do {
            let header = MeetingCalendar.transcriptHeader(meeting, me: me)
            for file in [MeetingNaming.mainTranscript(in: folder), MeetingNaming.originalTranscript(in: folder)].compactMap({ $0 }) {
                if let text = try? String(contentsOf: file, encoding: .utf8) {
                    try (header + text).write(to: file, atomically: true, encoding: .utf8)
                }
            }
            let encoder = JSONEncoder()
            encoder.outputFormatting = [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes]
            encoder.dateEncodingStrategy = .iso8601
            try encoder.encode(meeting).write(to: folder.appendingPathComponent("meeting.json"))
            let renamed = try MeetingNaming.rename(folder: folder, title: title)
            lastMeetingFolder = renamed
            transcriptFeed.folderRenamed(from: folder, to: renamed)
                assistant.folderRenamed(from: folder, to: renamed)
            appendEvent("diagnostic.info: [untype] meeting named from the calendar: \(renamed.lastPathComponent)")
            showSavedNotice(renamed, headline: headline)
            saveToAppleNotes(renamed)
        } catch {
            appendEvent("diagnostic.warning: [untype] meeting could not be named from the calendar: \(error.localizedDescription)")
            showSavedNotice(folder, headline: headline)
            saveToAppleNotes(folder)
        }
    }

    func calendarTitle(_ meeting: CalendarMeeting, me: String) async -> String {
        let plain = MeetingCalendar.plainTitle(meeting, me: me)
        guard let llm = try? meetingOptions().llm,
              let model = try? RecNet.makeTranslator(config: llm, systemPrompt: MeetingCalendar.titlePrompt) else {
            return plain
        }
        defer { model.dispose() }
        guard let answer = try? await model.refine(MeetingCalendar.titleRequest(meeting, me: me)) else {
            appendEvent("diagnostic.warning: [untype] the calendar title model did not answer; using the calendar subject")
            return plain
        }
        let title = MeetingNaming.sanitize(answer.split(separator: "\n").first.map(String.init) ?? answer)
        return title.isEmpty ? plain : title
    }

    // MARK: Calendar (reminders and names)

    /// Starts (or stops, when the calendar is off) reading the calendar and
    /// checking for meetings that start.
    func startCalendarWatch() {
        calendarTimer?.invalidate()
        calendarTimer = nil
        calendarMeetings = []
        calendarMe = nil
        calendarRefreshedAt = nil
        guard settings.meeting.calendarCommandLine != nil else {
            calendarStatus = ""
            if overlay?.reminderMeetingID != nil {
                overlay?.hideNow()
            }
            return
        }
        calendarStatus = "Reading the calendar…"
        let timer = RecTimer(timeInterval: 15, repeats: true) { _ in
            dispatchToUI { [weak self] in
                self?.calendarTick()
            }
        }
        timer.start()
        calendarTimer = timer
        calendarTick()
    }

    func calendarTick() {
        let now = RecClock.now()
        let stale = calendarRefreshedAt.map {
            now.timeIntervalSince($0) >= Self.calendarRefreshInterval || !Calendar.current.isDate($0, inSameDayAs: now)
        } ?? true
        if stale, !calendarRefreshing {
            RecTask.main { [weak self] in
                await self?.refreshCalendar()
                self?.checkReminder()
            }
        }
        checkReminder()
    }

    func refreshCalendar() async {
        guard let line = settings.meeting.calendarCommandLine, !calendarRefreshing else {
            return
        }
        calendarRefreshing = true
        defer {
            calendarRefreshing = false
            calendarRefreshedAt = RecClock.now()
        }
        do {
            let day = try await RecNet.meetings(CalendarCommand(template: line), on: RecClock.now())
            guard settings.meeting.calendarCommandLine == line else {
                return
            }
            calendarMe = day.me
            let meetings = day.meetings
            calendarMeetings = meetings
            calendarStatus = calendarSummary(meetings)
        } catch {
            let message = error.localizedDescription
            if calendarStatus != message {
                appendEvent("diagnostic.warning: [untype] calendar: \(message)")
            }
            calendarStatus = message
        }
    }

    func calendarSummary(_ meetings: [CalendarMeeting]) -> String {
        guard let me = calendarMe else {
            return ""
        }
        let attended = meetings.filter { MeetingCalendar.isAttended($0, me: me) }
        let format = DateFormatter()
        format.dateFormat = "HH:mm"
        let next = attended.filter { $0.end > RecClock.now() }.min { $0.start < $1.start }
        let count = attended.count == 1 ? "1 meeting today" : "\(attended.count) meetings today"
        guard let next else {
            return count
        }
        return "\(count) · next: \(MeetingCalendar.cleanSubject(next.subject)) at \(format.string(from: next.start))"
    }

    /// Shows the "starting now" card when a meeting starts (waiting while
    /// a dictation or another card is on screen), and takes it away when
    /// it is no longer due.
    func checkReminder() {
        guard let overlay, let me = calendarMe else {
            return
        }
        let due = reminderQueue.current(
            now: RecClock.now(),
            meetings: calendarMeetings,
            me: me,
            recording: meetingRecorder.isRecording || meetingBusy
        )
        if let due {
            let caption = MeetingCalendar.reminderCaption(due, now: RecClock.now())
            if overlay.reminderMeetingID == due.id {
                overlay.updateReminderCaption(caption)
            } else if overlay.overlayPhase == "idle", !hotkeyPressed {
                overlay.showReminder(
                    id: due.id,
                    caption: caption,
                    title: MeetingCalendar.cleanSubject(due.subject),
                    detail: MeetingCalendar.reminderDetail(due, me: me)
                )
                appendEvent("diagnostic.info: [untype] meeting reminder: \(due.subject)")
            }
        } else if overlay.reminderMeetingID != nil {
            overlay.hideNow()
        }
    }

    /// Record on the reminder: the recording is that meeting.
    func recordRemindedMeeting() {
        guard let id = overlay?.reminderMeetingID, let meeting = calendarMeetings.first(where: { $0.id == id }) else {
            overlay?.hideNow()
            return
        }
        reminderQueue.handle(meeting)
        appendEvent("diagnostic.info: [untype] meeting reminder: Record (\(meeting.subject))")
        overlay?.hideNow()
        guard !meetingRecorder.isRecording, !meetingBusy else {
            return
        }
        recordingCalendarMeeting = meeting
        toggleMeetingRecording()
    }

    func dismissReminder() {
        if let id = overlay?.reminderMeetingID, let meeting = calendarMeetings.first(where: { $0.id == id }) {
            reminderQueue.handle(meeting)
            appendEvent("diagnostic.info: [untype] meeting reminder: dismissed (\(meeting.subject))")
        }
        overlay?.hideNow()
    }

    /// Settings → Meetings → Calendar → Calendar command (FR-87): saved
    /// trimmed (empty: the calendar is off), then read again.
    func setCalendarCommand(_ line: String) {
        let trimmed = line.trimmingCharacters(in: .whitespacesAndNewlines)
        var meeting = settings.meeting
        guard meeting.calendarCommandLine != (trimmed.isEmpty ? nil : trimmed) else {
            return
        }
        if !trimmed.isEmpty {
            do {
                _ = try CalendarCommand(template: trimmed)
            } catch {
                calendarStatus = error.localizedDescription
                appendEvent("diagnostic.warning: [untype] calendar: \(calendarStatus)")
                return
            }
        }
        meeting.calendarCommand = trimmed.isEmpty ? nil : trimmed
        setMeetingPreferences(meeting)
        startCalendarWatch()
    }

    func appendEvent(_ line: String) {
        guard events.last != line else {
            return
        }
        eventLogFile.append(line)
        events.append(line)
        if events.count > 300 {
            events.removeFirst(events.count - 300)
        }
    }

    /// Warnings that get a History row as they are. A language model step
    /// that did not run (refine, translate, Ask) gets its row from
    /// `handleLLMFailure`, in plain words, instead of the raw warning.
    func shouldSurfaceDiagnosticInTimeline(_ message: String) -> Bool {
        let normalized = message.lowercased()
        return normalized.contains("push-to-talk release")
            || normalized.contains("failed to submit pending utterance")
            || normalized.contains("clipboard operator failed")
            || normalized.contains("input operator failed")
    }

    func isProtocolSwitchOnlyChange(previous: UntypeUISettings, next: UntypeUISettings) -> Bool {
        previous.provider == next.provider &&
            previous.model == next.model &&
            previous.languages == next.languages &&
            previous.sampleRate == next.sampleRate &&
            previous.endpointDetection == next.endpointDetection &&
            previous.quickClose == next.quickClose &&
            previous.protocolMode == next.protocolMode &&
            previous.translationPolicy == next.translationPolicy &&
            previous.llmEnabled == next.llmEnabled &&
            previous.llmProvider == next.llmProvider &&
            previous.llmModel == next.llmModel &&
            previous.voiceCommands == next.voiceCommands &&
            previous.altLlmProvider == next.altLlmProvider &&
            previous.altLlmModel == next.altLlmModel &&
            previous.alt2LlmProvider == next.alt2LlmProvider &&
            previous.alt2LlmModel == next.alt2LlmModel &&
            previous.hotkeyEnabled == next.hotkeyEnabled &&
            previous.hotkey == next.hotkey
    }

    func audioStatusLabel(_ snapshot: AudioActivitySnapshot) -> String {
        UntypeUIAudioStatusFormatter.label(for: snapshot)
    }

    func appendAudioActivityEvent(_ snapshot: AudioActivitySnapshot, label: String) {
        let category = audioActivityCategory(snapshot)
        let now = RecClock.now()
        guard category != lastAudioEventCategory || now.timeIntervalSince(lastAudioEventLoggedAt) >= audioEventInterval else {
            return
        }
        lastAudioEventCategory = category
        lastAudioEventLoggedAt = now
        let route = snapshot.mutedByGate ? "provider receives silence" : "provider receives microphone audio"
        appendEvent("audio.input: \(label); mic bytes \(snapshot.byteCount); \(route)")
    }

    func audioActivityCategory(_ snapshot: AudioActivitySnapshot) -> String {
        if snapshot.mutedByGate {
            return "muted"
        }
        if snapshot.peak <= 0.01 {
            return "silent"
        }
        return "active"
    }
}

final class UIEventTextOutput: TextOutput {
    let writeLine: @Sendable (_ text: String) -> Void

    init(writeLine: @escaping @Sendable (_ text: String) -> Void) {
        self.writeLine = writeLine
    }

    func write(_ text: String) {
        writeLine(text)
    }
}

final class WeakUntypeUIModelBox: @unchecked Sendable {
    weak var model: UntypeUIModel?

    init(_ model: UntypeUIModel?) {
        self.model = model
    }
}

extension OperatorKey {
    static func hotkeyKey(_ key: String) -> OperatorKey? {
        switch key.uppercased() {
        case "R":
            return .refine
        case "T":
            return .translate
        case "C":
            return .clipboard
        case "I":
            return .input
        case "A":
            return .ask
        case "F":
            return .followup
        case "S":
            return .selection
        case "L":
            return .alternative
        case "W":
            return .screenshot
        case "X":
            return .windowText
        default:
            return nil
        }
    }
}

struct UntypeHotkeyDescriptor: Sendable {
    let key: String
    let keyCode: CGKeyCode?
    let commandOrControl: Bool
    let control: Bool
    let command: Bool
    let option: Bool
    let shift: Bool

    init(_ raw: String) throws {
        let separator: Character = raw.contains("+") ? "+" : "-"
        let parts = raw
            .split(separator: separator)
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty }
        guard !parts.isEmpty else {
            throw UntypeError.invalidConfiguration("hotkey must not be empty.")
        }
        var commandOrControl = false
        var control = false
        var command = false
        var option = false
        var shift = false
        var key: String?
        for part in parts {
            switch UntypeHotkeyDescriptor.normalizedModifier(part) {
            case .commandOrControl:
                guard !commandOrControl else {
                    throw UntypeError.invalidConfiguration("Duplicate hotkey modifier: \(part).")
                }
                commandOrControl = true
            case .control:
                guard !control else {
                    throw UntypeError.invalidConfiguration("Duplicate hotkey modifier: \(part).")
                }
                control = true
            case .command:
                guard !command else {
                    throw UntypeError.invalidConfiguration("Duplicate hotkey modifier: \(part).")
                }
                command = true
            case .option:
                guard !option else {
                    throw UntypeError.invalidConfiguration("Duplicate hotkey modifier: \(part).")
                }
                option = true
            case .shift:
                guard !shift else {
                    throw UntypeError.invalidConfiguration("Duplicate hotkey modifier: \(part).")
                }
                shift = true
            case .none:
                guard key == nil else {
                    throw UntypeError.invalidConfiguration("hotkey must contain exactly one non-modifier key: \(raw).")
                }
                key = try UntypeHotkeyDescriptor.normalizedKey(part)
            }
        }
        guard let key else {
            throw UntypeError.invalidConfiguration("hotkey must include a non-modifier key: \(raw).")
        }
        if commandOrControl && (control || command) {
            throw UntypeError.invalidConfiguration("CommandOrControl cannot be combined with explicit Command or Control modifiers.")
        }
        self.key = key
        self.keyCode = UntypeHotkeyDescriptor.keyCodes[key]
        self.commandOrControl = commandOrControl
        self.control = control
        self.command = command
        self.option = option
        self.shift = shift
    }

    func matches(_ event: NSEvent) -> Bool {
        eventKey(event) == key && modifiersMatch(event.modifierFlags)
    }

    func releases(_ event: NSEvent) -> Bool {
        if event.type == .flagsChanged {
            return requiredModifierWasReleased(event.modifierFlags)
        }
        return eventKey(event) == key || requiredModifierWasReleased(event.modifierFlags)
    }

    func eventKey(_ event: NSEvent) -> String? {
        if let codeKey = UntypeHotkeyDescriptor.keyCodesByCode[CGKeyCode(event.keyCode)] {
            return codeKey
        }
        return try? UntypeHotkeyDescriptor.normalizedKey(event.charactersIgnoringModifiers ?? event.characters ?? "")
    }

    func matches(_ event: CGEvent) -> Bool {
        guard eventKey(event) == key else {
            return false
        }
        return modifiersMatch(event.flags)
    }

    func releases(_ event: CGEvent) -> Bool {
        eventKey(event) == key || requiredModifierWasReleased(event.flags)
    }

    func eventKey(_ event: CGEvent) -> String? {
        let code = CGKeyCode(event.getIntegerValueField(.keyboardEventKeycode))
        return UntypeHotkeyDescriptor.keyCodesByCode[code]
    }

    var carbonKeyCode: CGKeyCode? {
        keyCode
    }

    var carbonModifierCombinations: [UInt32] {
        let base = carbonModifierMask(
            control: control,
            command: command,
            option: option,
            shift: shift
        )
        if commandOrControl {
            return [
                carbonModifierMask(control: true, command: false, option: option, shift: shift),
                carbonModifierMask(control: false, command: true, option: option, shift: shift)
            ]
        }
        return [base]
    }

    func modifiersMatch(_ flags: NSEvent.ModifierFlags) -> Bool {
        let normalized = flags.intersection(.deviceIndependentFlagsMask)
        return modifiersMatch(
            control: normalized.contains(.control),
            command: normalized.contains(.command),
            option: normalized.contains(.option),
            shift: normalized.contains(.shift)
        )
    }

    func modifiersMatch(_ flags: CGEventFlags) -> Bool {
        modifiersMatch(
            control: flags.contains(.maskControl),
            command: flags.contains(.maskCommand),
            option: flags.contains(.maskAlternate),
            shift: flags.contains(.maskShift)
        )
    }

    func modifiersMatch(control hasControl: Bool, command hasCommand: Bool, option hasOption: Bool, shift hasShift: Bool) -> Bool {
        guard hasOption == option, hasShift == shift else {
            return false
        }
        if commandOrControl {
            return hasControl != hasCommand
        }
        return hasControl == control && hasCommand == command
    }

    func requiredModifierWasReleased(_ flags: NSEvent.ModifierFlags) -> Bool {
        let normalized = flags.intersection(.deviceIndependentFlagsMask)
        return requiredModifierWasReleased(
            control: normalized.contains(.control),
            command: normalized.contains(.command),
            option: normalized.contains(.option),
            shift: normalized.contains(.shift)
        )
    }

    func requiredModifierWasReleased(_ flags: CGEventFlags) -> Bool {
        requiredModifierWasReleased(
            control: flags.contains(.maskControl),
            command: flags.contains(.maskCommand),
            option: flags.contains(.maskAlternate),
            shift: flags.contains(.maskShift)
        )
    }

    func requiredModifierWasReleased(control hasControl: Bool, command hasCommand: Bool, option hasOption: Bool, shift hasShift: Bool) -> Bool {
        if commandOrControl {
            return !hasControl && !hasCommand
        }
        if control && !hasControl {
            return true
        }
        if command && !hasCommand {
            return true
        }
        if option && !hasOption {
            return true
        }
        if shift && !hasShift {
            return true
        }
        return false
    }

    func carbonModifierMask(
        control hasControl: Bool,
        command hasCommand: Bool,
        option hasOption: Bool,
        shift hasShift: Bool
    ) -> UInt32 {
        var modifiers: UInt32 = 0
        if hasControl {
            modifiers |= UInt32(controlKey)
        }
        if hasCommand {
            modifiers |= UInt32(cmdKey)
        }
        if hasOption {
            modifiers |= UInt32(optionKey)
        }
        if hasShift {
            modifiers |= UInt32(shiftKey)
        }
        return modifiers
    }

    enum Modifier {
        case commandOrControl
        case control
        case command
        case option
        case shift
    }

    static func normalizedModifier(_ value: String) -> Modifier? {
        switch value.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() {
        case "commandorcontrol", "cmdorctrl", "commandorctrl":
            return .commandOrControl
        case "control", "ctrl":
            return .control
        case "command", "cmd", "meta", "super":
            return .command
        case "option", "alt":
            return .option
        case "shift":
            return .shift
        default:
            return nil
        }
    }

    static func normalizedKey(_ value: String) throws -> String {
        let trimmed = value.trimmingCharacters(in: .whitespacesAndNewlines)
        let lower = trimmed.lowercased()
        switch lower {
        case " ", "space", "spacebar":
            return "Space"
        case "`", "grave", "backquote":
            return "`"
        case "'", "apostrophe", "quote", "singlequote":
            return "'"
        case "esc", "escape":
            return "Escape"
        case "\r", "return", "enter":
            return "Enter"
        case "\t", "tab":
            return "Tab"
        case "del", "delete":
            return "Delete"
        case "backspace":
            return "Backspace"
        case "up", "arrowup":
            return "ArrowUp"
        case "down", "arrowdown":
            return "ArrowDown"
        case "left", "arrowleft":
            return "ArrowLeft"
        case "right", "arrowright":
            return "ArrowRight"
        case "pageup":
            return "PageUp"
        case "pagedown":
            return "PageDown"
        default:
            break
        }
        if trimmed.count == 1,
           let scalar = trimmed.unicodeScalars.first,
           !CharacterSet.whitespacesAndNewlines.contains(scalar)
        {
            return String(trimmed).uppercased()
        }
        let upper = trimmed.uppercased()
        if upper.range(of: #"^F(?:[1-9]|1[0-9]|2[0-4])$"#, options: .regularExpression) != nil {
            return upper
        }
        if trimmed.capitalized == "Home" || trimmed.capitalized == "End" {
            return trimmed.capitalized
        }
        throw UntypeError.invalidConfiguration("Unsupported hotkey key: \(value).")
    }

    static let keyCodes: [String: CGKeyCode] = [
        "A": 0, "S": 1, "D": 2, "F": 3, "H": 4, "G": 5, "Z": 6, "X": 7,
        "C": 8, "V": 9, "B": 11, "Q": 12, "W": 13, "E": 14, "R": 15,
        "Y": 16, "T": 17, "1": 18, "2": 19, "3": 20, "4": 21, "6": 22,
        "5": 23, "=": 24, "9": 25, "7": 26, "-": 27, "8": 28, "0": 29,
        "]": 30, "O": 31, "U": 32, "[": 33, "I": 34, "P": 35, "Enter": 36,
        "L": 37, "J": 38, "'": 39, "K": 40, ";": 41, "\\": 42, ",": 43,
        "/": 44, "N": 45, "M": 46, ".": 47, "Tab": 48, "Space": 49,
        "`": 50, "Backspace": 51, "Escape": 53, "F5": 96, "F6": 97,
        "F7": 98, "F3": 99, "F8": 100, "F9": 101, "F11": 103, "F13": 105,
        "F16": 106, "F14": 107, "F10": 109, "F12": 111, "F15": 113,
        "Home": 115, "PageUp": 116, "Delete": 117, "F4": 118, "End": 119,
        "F2": 120, "PageDown": 121, "F1": 122, "ArrowLeft": 123,
        "ArrowRight": 124, "ArrowDown": 125, "ArrowUp": 126
    ]

    static let keyCodesByCode: [CGKeyCode: String] = {
        var result: [CGKeyCode: String] = [:]
        for (key, code) in keyCodes {
            result[code] = key
        }
        return result
    }()
}

func uiDiagnosticLine(_ error: Error) -> String {
    if let error = error as? UntypeError {
        return error.diagnosticLine
    }
    return "unknown: \(error.localizedDescription)"
}

