import AppKit
import Combine
import Foundation
import SwiftUI
@testable import UntypeCore
@testable import UntypeMac

extension OV {
@MainActor
final class UntypeOverlayController: ObservableObject {
    weak var model: UntypeUIModel?
    var panel: NSPanel?
    var hideTask: Task<Void, Never>?
    let layout = UntypeOverlayLayout()
    @Published var phase = "idle" {
        didSet {
            // Return and Esc belong to the app in front again as soon as
            // the overlay stops listening to a meeting's name.
            if phase != "naming" {
                namingKeys.stop()
                namingKeysActive = false
            }
        }
    }
    /// The processing line next to the text caret (shown while finalizing,
    /// where the focused control reports its caret).
    let caretIndicator = CaretIndicatorController()
    /// The processing line is at the caret, so the overlay does not draw it.
    @Published var processingShownAtCaret = false
    /// A short message shown in place of the waveform (selection hotkey
    /// refusals); nil during push-to-talk.
    @Published var notice: String?
    @Published var operatorVersion = 0
    var displayedGain: Float = 1
    var lastTraceUpdate: TimeInterval?
    /// The chip under the mouse (its letter), for its tooltip; nil when the
    /// mouse is elsewhere.
    @Published var hoveredChip: String?
    /// Frames of the chips in the overlay (top-left origin), reported by
    /// the view.
    var chipFrames: [String: CGRect] = [:]
    /// The mouse is over the overlay (anywhere in its frame): the idle
    /// overlay brightens its chips and shows the drag handle.
    @Published var pointerInside = false
    /// Start of the meeting being recorded (nil: none): the idle overlay
    /// then draws the meeting audio in red and stays on screen.
    @Published var meetingStart: Date?
    /// The hover tray is open: it opens when the mouse is on an operator
    /// chip of the idle overlay and closes when the mouse leaves the overlay
    /// (or ⏺ starts a meeting, so the red trace shows at once). The empty
    /// area above the chips never opens it, so it stays click-through.
    @Published var trayOpen = false
    /// What a click on the notice does (nil: the notice is not clickable).
    @Published var noticeAction: (() -> Void)?
    /// The second line of a link notice (the meeting's name).
    @Published var noticeDetail: String?
    /// Name / Rename on the saved card (nil: no such button).
    @Published var noticeRenameAction: (() -> Void)?
    /// That button's word: "Name" until the meeting has a name, then "Rename".
    @Published var noticeRenameLabel = "Name"
    /// The words heard so far while naming a meeting.
    @Published var namingHeard = ""
    /// The calendar meeting the "starting now" card is about (nil: no card).
    @Published var reminderMeetingID: String?
    @Published var reminderCaption = "Starting now"
    @Published var reminderTitle = ""
    @Published var reminderDetail = ""
    /// Listening has ended; the name is being made from the words.
    @Published var namingWorking = false
    /// Cancel was chosen; the listening is being closed.
    @Published var namingCancelling = false
    /// Return confirms and Esc cancels while naming (the keys are caught).
    @Published var namingKeysActive = false
    /// A hands-free dictation turn: how to finish it, over the trace.
    @Published var handsFreeHint: String?
    lazy var namingKeys = UntypeReturnEscapeKeyTap { [weak self] confirm in
        dispatchToUI { [weak self] in
            if confirm {
                self?.finishNaming()
            } else {
                self?.cancelNaming()
            }
        }
    }
    var displayedNamingGain: Float = 1
    var lastNamingTraceUpdate: TimeInterval?
    var displayedMeetingGain: Float = 1
    var lastMeetingTraceUpdate: TimeInterval?
    /// Follows the mouse while the panel is on screen.
    var mouseTimer: Timer?
    /// A drag of the handle in progress: where the mouse and the panel
    /// started.
    var dragStart: (mouse: CGPoint, origin: CGPoint)?
    /// The key of the hover tray (the idle overlay's draggable background)
    /// in `hoveredChip`: the whole idle panel outside its chips and controls.
    static let handleKey = "tray"
    /// Keys of the tray's controls in `chipFrames`/`hoveredChip`.
    static let settingsKey = "settings"
    static let transcriptionKey = "transcription"
    static let attachKey = "attach"
    static let meetingKey = "meeting"
    static let noticeKey = "notice"
    static let renameKey = "rename"
    static let namingDoneKey = "naming.done"
    static let namingCancelKey = "naming.cancel"
    static let reminderRecordKey = "reminder.record"
    static let reminderDismissKey = "reminder.dismiss"
    static let translationKeyPrefix = "translate:"
    /// The pin shown on a hovered chip: `pin:R`.
    static let pinKeyPrefix = "pin:"

    init(model: UntypeUIModel) {
        self.model = model
        caretIndicator.onVisibilityChange = { [weak self] visible in
            self?.processingShownAtCaret = visible
            self?.applyPanelVisibility()
        }
    }

    /// While the processing line is at the caret, the overlay steps back:
    /// invisible, or (kept on screen) its idle look.
    func applyPanelVisibility() {
        let hidden = phase == "finalizing" && processingShownAtCaret && model?.settings.overlayAlwaysVisible != true
        let alpha: CGFloat = hidden ? 0 : 1
        if panel?.alphaValue != alpha {
            panel?.alphaValue = alpha
        }
    }

    func updateCaretIndicator() {
        if phase == "finalizing" {
            caretIndicator.start()
        } else {
            caretIndicator.stop()
        }
        applyPanelVisibility()
    }

    /// Shows the push-to-talk pill. The text itself goes to the focused
    /// control; the pill only shows the phase and the microphone waveform.
    func show(phase: String) {
        hideTask?.cancel()
        self.phase = phase
        notice = nil
        noticeAction = nil
        noticeRenameAction = nil
        noticeDetail = nil
        reminderMeetingID = nil
        // The handle exists only while idle: a drag cut short by a turn
        // ends where the panel is.
        if phase != "idle", dragStart != nil {
            endDrag()
        }
        defer { updateCaretIndicator() }
        guard panel?.isVisible != true else {
            // Kept on screen while idle: follow the screen under the mouse,
            // unless the user placed it.
            if savedFrame() == nil, let panel, let screen = overlayScreen(), panel.screen != screen {
                panel.setFrame(layout.panelFrame(in: screen.visibleFrame), display: true)
            }
            return
        }
        // A fresh panel on every appearance: a long-lived hidden panel can
        // be left pinned to a single Space by the window server (seen with
        // the HyprMac window manager), and `orderFrontRegardless` then
        // shows it only on that Space despite `.canJoinAllSpaces`. A newly
        // created panel always joins every Space.
        panel?.close()
        panel = nil
        displayedGain = 1
        lastTraceUpdate = nil
        createPanel()
        if let panel, let frame = savedFrame() ?? overlayScreen().map({ layout.panelFrame(in: $0.visibleFrame) }) {
            panel.setFrame(frame, display: true)
        }
        panel?.orderFrontRegardless()
        startFollowingMouse()
    }

    /// Settings → General → "Keep overlay visible": shows the idle
    /// overlay, or hides it when it is idle.
    func applyAlwaysVisible() {
        guard phase == "idle" else {
            return
        }
        if model?.settings.overlayAlwaysVisible == true || meetingStart != nil {
            show(phase: "idle")
        } else {
            hideNow()
        }
    }

    func refreshOperators() {
        operatorVersion += 1
    }

    /// Shown over the recording trace while a tapped turn records
    /// hands-free; nil removes it.
    func setHandsFreeHint(_ hint: String?) {
        if handsFreeHint != hint {
            handsFreeHint = hint
        }
    }

    /// A meeting recording started (its start) or ended (nil).
    func setMeeting(start: Date?) {
        meetingStart = start
        if start != nil {
            trayOpen = false
        }
        displayedMeetingGain = 1
        lastMeetingTraceUpdate = nil
        if start != nil {
            if panel?.isVisible != true {
                show(phase: "idle")
            }
        } else if phase == "idle", model?.settings.overlayAlwaysVisible != true {
            hideNow()
        }
    }

    func refreshTheme() {
        operatorVersion += 1
    }

    /// Shows the pill with `text` (and the operator chips) for a moment;
    /// with an `action`, the pill is a link that runs it.
    func showNotice(
        _ text: String,
        detail: String? = nil,
        seconds: Double = 2.5,
        action: (() -> Void)? = nil,
        renameAction: (() -> Void)? = nil,
        renameLabel: String = "Name"
    ) {
        show(phase: "notice")
        notice = text
        noticeDetail = detail
        noticeAction = action
        noticeRenameAction = renameAction
        noticeRenameLabel = renameLabel
        hideAfterDelay(nanoseconds: UInt64(seconds * 1_000_000_000))
    }

    func performRenameAction() {
        noticeRenameAction?()
    }

    /// A meeting of the calendar starts: its name, Record and Dismiss. The
    /// model takes the card away (recorded, dismissed, or no longer due).
    func showReminder(id: String, caption: String, title: String, detail: String) {
        trayOpen = false
        show(phase: "reminder")
        reminderCaption = caption
        reminderTitle = title
        reminderDetail = detail
        reminderMeetingID = id
    }

    func updateReminderCaption(_ caption: String) {
        if reminderCaption != caption {
            reminderCaption = caption
        }
    }

    func recordReminder() {
        model?.recordRemindedMeeting()
    }

    func dismissReminder() {
        model?.dismissReminder()
    }

    /// Listening to the spoken name of a meeting: stays until it ends.
    /// Return confirms and Esc cancels, like the card's two buttons.
    func showNaming() {
        show(phase: "naming")
        namingHeard = ""
        namingWorking = false
        namingCancelling = false
        displayedNamingGain = 1
        lastNamingTraceUpdate = nil
        namingKeysActive = namingKeys.start()
    }

    /// The words recognized so far, shown on the naming card as they come.
    func setNamingHeard(_ text: String) {
        guard phase == "naming", !namingWorking, namingHeard != text else {
            return
        }
        namingHeard = text
    }

    /// Listening is over: the card keeps the words and says the name is
    /// being made (until the saved card replaces it).
    func showNamingWorking(heard: String) {
        if phase != "naming" {
            show(phase: "naming")
        }
        namingHeard = heard
        namingCancelling = false
        beginNamingWork()
        hideAfterDelay(nanoseconds: 30_000_000_000)
    }

    func beginNamingWork() {
        namingWorking = true
        namingKeys.stop()
        namingKeysActive = false
    }

    /// Done (or Return): the card answers at once, before the last words
    /// come back from the recognizer.
    func finishNaming() {
        guard phase == "naming", !namingWorking else {
            return
        }
        beginNamingWork()
        model?.finishMeetingNaming()
    }

    func cancelNaming() {
        guard phase == "naming", !namingWorking else {
            return
        }
        namingCancelling = true
        beginNamingWork()
        model?.cancelMeetingNaming()
    }

    func namingTrace(count: Int, at time: TimeInterval) -> [Float] {
        let elapsed = lastNamingTraceUpdate.map { time - $0 } ?? 0
        lastNamingTraceUpdate = time
        guard let samples = model?.meetingNamer.waveform.window(count: count, at: time) else {
            return []
        }
        let peak = samples.reduce(Float(0)) { max($0, abs($1)) }
        displayedNamingGain = UntypeWaveform.smoothed(
            previous: displayedNamingGain,
            target: UntypeWaveform.gain(forPeak: peak),
            elapsed: elapsed
        )
        return samples.map { min(1, max(-1, $0 * displayedNamingGain)) }
    }

    /// The translation targets offered in the tray: the dictation languages
    /// chosen in Settings.
    var translationLanguages: [String] {
        model?.settings.languages ?? []
    }

    func performNoticeAction() {
        let action = noticeAction
        hideNow()
        action?()
    }

    func hideAfterDelay(nanoseconds: UInt64 = 1_200_000_000) {
        hideTask?.cancel()
        hideTask = Task.detached { [weak self] in
            try? await Task.sleep(nanoseconds: nanoseconds)
            // A replaced timer (a newer notice) must not hide the overlay.
            guard !Task.isCancelled else {
                return
            }
            dispatchToUI { [weak self] in
                guard let self else {
                    return
                }
                // A card with buttons stays while the mouse is on it.
                if noticeAction != nil, pointerInside {
                    hideAfterDelay(nanoseconds: 2_000_000_000)
                    return
                }
                hideNow()
            }
        }
    }

    func hideNow() {
        hideTask?.cancel()
        phase = "idle"
        notice = nil
        noticeAction = nil
        noticeRenameAction = nil
        noticeDetail = nil
        reminderMeetingID = nil
        updateCaretIndicator()
        if model?.settings.overlayAlwaysVisible == true || meetingStart != nil {
            if panel?.isVisible != true {
                show(phase: "idle")
            }
            return
        }
        stopFollowingMouse()
        panel?.orderOut(nil)
    }

    func destroy() {
        hideTask?.cancel()
        namingKeys.stop()
        caretIndicator.stop()
        stopFollowingMouse()
        panel?.close()
        panel = nil
    }

    /// The panel ignores the mouse except over a chip, so the rest of it
    /// (transparent around the trace) never blocks clicks to the window
    /// behind. The window server does not let clicks through transparent
    /// pixels, and a panel that ignores the mouse gets no mouse events, so
    /// the position is polled.
    func startFollowingMouse() {
        stopFollowingMouse()
        let timer = Timer(timeInterval: 1.0 / 30.0, repeats: true) { [weak self] _ in
            dispatchToUI { [weak self] in
                self?.followMouse()
            }
        }
        RunLoop.main.add(timer, forMode: .common)
        mouseTimer = timer
        followMouse()
    }

    func stopFollowingMouse() {
        mouseTimer?.invalidate()
        mouseTimer = nil
        setHoveredChip(nil)
        setPointerInside(false)
    }

    func followMouse() {
        guard let panel, panel.isVisible, panel.alphaValue > 0 else {
            setHoveredChip(nil)
            setPointerInside(false)
            return
        }
        let mouse = NSEvent.mouseLocation
        let frame = panel.frame
        setPointerInside(frame.contains(mouse))
        guard frame.contains(mouse) else {
            setHoveredChip(nil)
            return
        }
        let location = CGPoint(x: mouse.x - frame.minX, y: frame.maxY - mouse.y)
        // A chip or tray control wins; elsewhere on the idle overlay the
        // mouse is on the tray (drawn there while the pointer is inside).
        // With the tray closed only the chips and the (invisible) Record spot
        // react; the tray's other controls wait until it is open.
        let touched = chipFrames.filter { key, frame in
            let hidden = !trayOpen && (key.hasPrefix(Self.translationKeyPrefix) || key == Self.settingsKey || key == Self.transcriptionKey || key == Self.attachKey || key.hasPrefix(Self.pinKeyPrefix))
            return !hidden && frame.insetBy(dx: -3, dy: -3).contains(location)
        }.map(\.key)
        // A pin sits on its chip's corner and wins over it.
        let control = touched.first { $0.hasPrefix(Self.pinKeyPrefix) } ?? touched.sorted().first
        if phase == "idle", !trayOpen, let control,
           control.count == 1 || (control == Self.meetingKey && meetingStart == nil) {
            trayOpen = true
        }
        setHoveredChip(control ?? (phase == "idle" && trayOpen ? Self.handleKey : nil))
    }

    /// The place the user dragged the overlay to, while it is still on a
    /// screen (a disconnected display falls back to the default place).
    func savedFrame() -> CGRect? {
        guard let position = model?.settings.overlayPosition else {
            return nil
        }
        let frame = CGRect(x: position.x, y: position.y, width: layout.width, height: layout.height)
        let center = CGPoint(x: frame.midX, y: frame.midY)
        guard NSScreen.screens.contains(where: { $0.frame.contains(center) }) else {
            return nil
        }
        return frame
    }

    func beginDrag() {
        guard let panel else {
            return
        }
        dragStart = (NSEvent.mouseLocation, panel.frame.origin)
    }

    func continueDrag() {
        guard let panel, let dragStart else {
            return
        }
        let mouse = NSEvent.mouseLocation
        panel.setFrameOrigin(CGPoint(
            x: dragStart.origin.x + mouse.x - dragStart.mouse.x,
            y: dragStart.origin.y + mouse.y - dragStart.mouse.y
        ))
    }

    func endDrag() {
        guard let panel, let start = dragStart else {
            return
        }
        dragStart = nil
        let origin = panel.frame.origin
        if origin != start.origin {
            model?.setOverlayPosition(UntypeOverlayPosition(x: Double(origin.x), y: Double(origin.y)))
        }
        followMouse()
    }

    /// Double-click on the handle: back to the bottom centre.
    func resetPosition() {
        dragStart = nil
        model?.setOverlayPosition(nil)
        if let panel, let screen = overlayScreen() {
            panel.setFrame(layout.panelFrame(in: screen.visibleFrame), display: true)
        }
    }

    func setPointerInside(_ inside: Bool) {
        // A drag keeps the handle on screen even when it outruns the panel.
        guard dragStart == nil, pointerInside != inside else {
            return
        }
        pointerInside = inside
        if !inside {
            trayOpen = false
        }
    }

    func setHoveredChip(_ chip: String?) {
        // A drag keeps the mouse even when it outruns the handle.
        guard dragStart == nil else {
            return
        }
        if hoveredChip != chip {
            hoveredChip = chip
        }
        let ignores = chip == nil
        if panel?.ignoresMouseEvents != ignores {
            panel?.ignoresMouseEvents = ignores
        }
    }

    func createPanel() {
        let panel = NSPanel(
            contentRect: NSRect(x: 0, y: 0, width: layout.width, height: layout.height),
            styleMask: [.borderless, .nonactivatingPanel],
            backing: .buffered,
            defer: false
        )
        panel.level = .statusBar
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary, .ignoresCycle]
        panel.isOpaque = false
        panel.backgroundColor = .clear
        // Only the operator chips take clicks (see `followMouse`). The panel
        // never becomes key, so a click leaves the focus in the app being
        // dictated into.
        panel.ignoresMouseEvents = true
        panel.becomesKeyOnlyIfNeeded = true
        panel.hidesOnDeactivate = false
        panel.isReleasedWhenClosed = false
        panel.hasShadow = false
        panel.animationBehavior = .utilityWindow
        let hostingView = UntypeOverlayHostingView(rootView: UntypeOverlayView(controller: self))
        hostingView.controller = self
        hostingView.frame = NSRect(x: 0, y: 0, width: layout.width, height: layout.height)
        hostingView.autoresizingMask = [.width, .height]
        hostingView.wantsLayer = true
        hostingView.layer?.masksToBounds = true
        panel.contentView = hostingView
        self.panel = panel
    }

    func overlayScreen() -> NSScreen? {
        let mouseLocation = NSEvent.mouseLocation
        return NSScreen.screens.first { $0.frame.contains(mouseLocation) } ?? NSScreen.main
    }

    var overlayPhase: String {
        phase
    }

    var overlaySize: CGSize {
        CGSize(width: layout.width, height: layout.height)
    }

    /// One frame of the trace, `count` points in -1...1. Recording draws the
    /// real microphone signal with automatic gain, so quiet speech still swings
    /// to full height; processing (the models refining, translating or
    /// answering) draws a clearly visible travelling, breathing wave that
    /// stays until the turn is delivered.
    func oscilloscopeTrace(count: Int, at time: TimeInterval) -> [Float] {
        let elapsed = lastTraceUpdate.map { time - $0 } ?? 0
        lastTraceUpdate = time
        guard phase == "recording", let buffer = model?.microphoneWaveform else {
            let amplitude = 0.28 + 0.10 * sin(Float(time) * 2.4)
            return (0..<count).map { index in
                let x = Float(index) / Float(max(1, count - 1))
                let envelope = sin(x * .pi)
                return amplitude * envelope * sin(x * 2 * .pi * 4 - Float(time) * 6)
            }
        }
        let samples = buffer.window(count: count, at: time)
        let peak = samples.reduce(Float(0)) { max($0, abs($1)) }
        displayedGain = UntypeWaveform.smoothed(
            previous: displayedGain,
            target: UntypeWaveform.gain(forPeak: peak),
            elapsed: elapsed
        )
        return samples.map { min(1, max(-1, $0 * displayedGain)) }
    }

    /// One frame of the meeting trace: the microphone and the call's sound
    /// together, with the same automatic gain as the dictation trace.
    func meetingTrace(count: Int, at time: TimeInterval) -> [Float] {
        let elapsed = lastMeetingTraceUpdate.map { time - $0 } ?? 0
        lastMeetingTraceUpdate = time
        guard let recorder = model?.meetingRecorder else {
            return []
        }
        let mic = recorder.micWaveform.window(count: count, at: time)
        let call = recorder.callWaveform.window(count: count, at: time)
        let samples = (0..<max(mic.count, call.count)).map { index in
            (index < mic.count ? mic[index] : 0) + (index < call.count ? call[index] : 0)
        }
        let peak = samples.reduce(Float(0)) { max($0, abs($1)) }
        displayedMeetingGain = UntypeWaveform.smoothed(
            previous: displayedMeetingGain,
            target: UntypeWaveform.gain(forPeak: peak),
            elapsed: elapsed
        )
        return samples.map { min(1, max(-1, $0 * displayedMeetingGain)) }
    }

    var meetingSilenceMinutes: Int {
        model?.settings.meeting.silenceMinutes ?? MeetingPreferences.defaultSilenceMinutes
    }

    func toggleMeeting() {
        model?.toggleMeetingRecording()
    }

    /// The operators the user can toggle while holding push-to-talk (R/T/A/F/S/L/W/X/C/I
    /// keys, or a click on the chip), shown under the trace.
    var operatorSnapshot: [(label: String, name: String, enabled: Bool)] {
        guard let settings = model?.settings else {
            return []
        }
        let all: [(label: String, name: String, enabled: Bool)] = [
            ("R", "Refine", settings.refine),
            ("T", "Translate", settings.translate),
            ("A", "Ask", settings.ask),
            ("F", "Follow-up", settings.followup),
            ("S", "Selection", settings.selection),
            ("L", "Alt LLM", settings.alternative),
            ("W", "Screenshot", settings.screenshot),
            ("X", "Window text", settings.windowText),
            ("C", "Clipboard", settings.clipboard),
            ("I", "Focused input", settings.focusedInput)
        ]
        // The experimental operators only while they are switched on.
        return all.filter { item in
            OperatorKey.hotkeyKey(item.label).map(settings.isAvailable) ?? true
        }
    }

    /// What a dictation does with the operators as they are now.
    var summary: UntypeOverlaySummary? {
        guard let settings = model?.settings else {
            return nil
        }
        return UntypeOverlaySummary(
            refine: settings.refine,
            translate: settings.translate,
            ask: settings.ask,
            followup: settings.followup,
            selection: settings.selection,
            alternative: settings.alternative,
            screenshot: settings.screenshot,
            clipboard: settings.clipboard,
            focusedInput: settings.focusedInput,
            translationPolicy: settings.translationPolicy
        )
    }

    /// The chips the idle overlay shows at rest (empty: all).
    var pinnedOperators: [String] {
        model?.settings.pinnedOperators ?? []
    }

    func togglePin(letter: String) {
        model?.togglePinnedOperator(letter)
    }

    /// A click on an operator chip: the same as its key while holding
    /// push-to-talk.
    func toggleOperator(letter: String) {
        guard let key = OperatorKey.hotkeyKey(letter) else {
            return
        }
        model?.toggleOperator(key)
    }

    /// The language Translate turns the text into (`TranslationPolicy` raw value).
    var translationPolicy: String {
        model?.settings.translationPolicy ?? TranslationPolicy.opposite.rawValue
    }

    /// The tray's translation-direction buttons: the same setting as the
    /// menu-bar dropdown's "Translate to".
    func setTranslationPolicy(_ policy: TranslationPolicy) {
        guard let model, model.canReshapeSession, model.settings.translationPolicy != policy.rawValue else {
            return
        }
        model.update(UntypeUISettingsPatch(translationPolicy: policy.rawValue))
    }

    func openSettings() {
        model?.showSettingsWindow?(nil)
    }

    func openTranscriptionWindow() {
        model?.showTranscriptionWindow?()
    }

    func attachClipboard() {
        model?.attachClipboardToMeeting()
    }
}
/// Clicks act at once although the overlay panel is never the key window.
/// A press on the hover tray outside its controls moves the panel; a
/// double-click there puts it back in its default place.
final class UntypeOverlayHostingView<Content: View>: NSHostingView<Content> {
    weak var controller: UntypeOverlayController?
    var dragging = false

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool {
        true
    }

    override func mouseDown(with event: NSEvent) {
        guard let controller, controller.hoveredChip == UntypeOverlayController.handleKey else {
            super.mouseDown(with: event)
            return
        }
        if event.clickCount == 2 {
            controller.resetPosition()
        } else {
            dragging = true
            controller.beginDrag()
        }
    }

    override func mouseDragged(with event: NSEvent) {
        guard dragging else {
            super.mouseDragged(with: event)
            return
        }
        controller?.continueDrag()
    }

    override func mouseUp(with event: NSEvent) {
        guard dragging else {
            super.mouseUp(with: event)
            return
        }
        dragging = false
        controller?.endDrag()
    }
}

/// Frames of the overlay's operator chips, by letter, in the overlay's
/// coordinate space.
struct UntypeOverlayChipFrames: PreferenceKey {
    static let defaultValue: [String: CGRect] = [:]

    static func reduce(value: inout [String: CGRect], nextValue: () -> [String: CGRect]) {
        value.merge(nextValue()) { $1 }
    }
}
@MainActor struct Rules {
 var controller: UntypeOverlayController
    static let visibleSeconds = 0.35
    static let restingChipOpacity = 0.9
    var isRecording: Bool {
        controller.overlayPhase.lowercased() == "recording"
    }

    /// Not dictating; on screen only with "Keep overlay visible".
    var isIdle: Bool {
        let phase = controller.overlayPhase.lowercased()
        return phase == "idle" || (phase == "finalizing" && controller.processingShownAtCaret)
    }

    /// The chip under the mouse, for its tooltip.
    var hoveredChip: (label: String, name: String, enabled: Bool)? {
        guard let letter = controller.hoveredChip else {
            return nil
        }
        return controller.operatorSnapshot.first { $0.label == letter }
    }

    /// What each operator does, one short line under its name.
    static let operatorHints: [String: String] = [
        "R": "Cleans up grammar, punctuation, wording",
        "T": "Translates into the target language",
        "A": "Inserts the answer to your question",
        "F": "Ask continues the last conversation",
        "S": "Uses the text selected in the app",
        "L": "Uses your alternative model",
        "W": "Adds a screenshot of the front window",
        "X": "Adds the whole text of the front window",
        "C": "Also copies the result to the clipboard",
        "I": "Types the result where your cursor is"
    ]

    /// The tray's translation-direction buttons: short label, tooltip.
    static let translationChoices: [(policy: TranslationPolicy, language: String, label: String, title: String, detail: String)] = [
        (.opposite, "", "⇄", "Opposite language", "Greek becomes English, English becomes Greek"),
        (.toEnglish, "en", "EN", "To English", "Translate turns the text into English"),
        (.toGreek, "el", "EL", "To Greek", "Translate turns the text into Greek")
    ]

    /// The targets for the languages chosen in Settings (both with "auto").
    var offeredTranslationChoices: [(policy: TranslationPolicy, language: String, label: String, title: String, detail: String)] {
        let languages = controller.translationLanguages
        let auto = languages.contains("auto")
        return Self.translationChoices.filter { choice in
            // Opposite needs both languages; a fixed target needs its own.
            choice.policy == .opposite
                ? auto || (languages.contains("el") && languages.contains("en"))
                : auto || languages.contains(choice.language)
        }
    }
    var isMeeting: Bool {
        controller.meetingStart != nil
    }

    /// The tooltip: the operator's name and what it does (or the
    /// tray control under the mouse).
    var tooltip: (title: String, detail: String?)? {
        if controller.hoveredChip == UntypeOverlayController.settingsKey {
            return ("Settings", nil)
        }
        if controller.hoveredChip == UntypeOverlayController.transcriptionKey {
            return ("Transcription window", "The meeting's transcript, live")
        }
        if controller.hoveredChip == UntypeOverlayController.attachKey {
            return ("Attach clipboard", "Text, a screenshot or copied files, at this moment of the meeting")
        }
        // The cards' buttons are labelled (and show their key): a tooltip
        // would only cover the card.
        if controller.hoveredChip == UntypeOverlayController.meetingKey {
            return isMeeting
                ? ("Stop meeting recording", "Saves the transcript")
                : ("Record meeting", "Both sides of the call · stops after \(controller.meetingSilenceMinutes) min of silence")
        }
        if let key = controller.hoveredChip, key.hasPrefix(UntypeOverlayController.translationKeyPrefix),
           let choice = Self.translationChoices.first(where: { UntypeOverlayController.translationKeyPrefix + $0.policy.rawValue == key }) {
            return (choice.title, choice.detail)
        }
        if let key = controller.hoveredChip, key.hasPrefix(UntypeOverlayController.pinKeyPrefix) {
            let letter = String(key.dropFirst(UntypeOverlayController.pinKeyPrefix.count))
            let name = controller.operatorSnapshot.first { $0.label == letter }?.name ?? letter
            return controller.pinnedOperators.contains(letter)
                ? ("Unpin \(name)", "Shown only when the mouse is on the overlay")
                : ("Pin \(name)", "Always shown, also at rest")
        }
        guard let item = hoveredChip else {
            return nil
        }
        return (item.name, Self.operatorHints[item.label])
    }

    /// The hover tray appears only on an idle overlay under the mouse:
    /// while dictating or processing, the overlay is not moved or set up.
    var showsTray: Bool {
        controller.overlayPhase.lowercased() == "idle" && controller.trayOpen
    }

    /// A card (saved, naming) or a notice has the attention.
    var showsCard: Bool {
        controller.overlayPhase == "naming" || controller.overlayPhase == "reminder" || controller.notice != nil
    }

    /// The chips rest (a touch dimmer, still readable on any window behind)
    /// on the idle overlay until the mouse opens the tray, and under a card.
    var chipsRest: Bool {
        (isIdle && !controller.trayOpen) || showsCard
    }

    var chipOpacity: Double {
        chipsRest ? Self.restingChipOpacity : 1
    }

    /// At rest (idle or under a card, the mouse away from the overlay) only
    /// the pinned chips show, and any chip that is on; while dictating, or
    /// as soon as the mouse enters the overlay, all of them.
    var chipsCollapsed: Bool {
        (isIdle || showsCard) && !controller.trayOpen && !controller.pointerInside
    }

    var shownOperators: [(label: String, name: String, enabled: Bool)] {
        let all = controller.operatorSnapshot
        let pinned = controller.pinnedOperators
        guard chipsCollapsed, !pinned.isEmpty else {
            return all
        }
        return all.filter { pinned.contains($0.label) || $0.enabled }
    }
    /// The tray's two lines: the control under the mouse (what it is, what
    /// it does), otherwise what a dictation does now.
    var trayStatus: (title: String, detail: String?)? {
        if let item = hoveredChip {
            let pinned = controller.pinnedOperators.contains(item.label) ? " · pinned" : ""
            return (item.name + pinned, Self.operatorHints[item.label])
        }
        if let tooltip {
            return tooltip
        }
        return controller.summary.map { ($0.action, $0.detail) }
    }

    /// The tooltip's top-left corner: centred over the hovered chip (under
    /// it when there is no room above, as for the tray's top row), kept
    /// inside the overlay.
    func tooltipX(width: CGFloat, over anchor: CGRect) -> CGFloat {
        min(max(2, anchor.midX - width / 2), controller.overlaySize.width - 2 - width)
    }

    func tooltipY(height: CGFloat, over anchor: CGRect) -> CGFloat {
        let above = anchor.minY - 3 - height
        return above >= 0 ? above : anchor.maxY + 3
    }
    static func elapsed(_ seconds: Int) -> String {
        seconds >= 3600
            ? String(format: "%d:%02d:%02d", seconds / 3600, seconds / 60 % 60, seconds % 60)
            : String(format: "%d:%02d", seconds / 60, seconds % 60)
    }
var content: String {
if controller.overlayPhase == "naming" { return "naming" }
if controller.overlayPhase == "reminder" { return "reminder" }
if let notice = controller.notice, controller.noticeAction != nil { return "saved" }
if let notice = controller.notice { return "notice" }
if showsTray { return "tray" }
if isIdle && isMeeting { return "meeting" }
if isIdle { return "invisible" }
return "trace"
}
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
