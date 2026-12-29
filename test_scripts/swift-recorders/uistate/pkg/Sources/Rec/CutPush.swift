import AppKit
import Combine
import Foundation
import SwiftUI
@testable import UntypeCore
@testable import UntypeMac

extension PU {
@MainActor
final class PushToActPanelController {
    var panel: PushToActKeyPanel?
    var state: PushToActPanelState?
    var onRun: ((PushToActChoice) -> Void)?
    var onCancel: (() -> Void)?
    var resignObserver: NSObjectProtocol?

    var isVisible: Bool {
        panel?.isVisible == true
    }

    func show(
        choice: PushToActChoice,
        selectedText: String,
        wholeFieldName: String? = nil,
        primaryModel: String,
        alternativeModel: String?,
        alternative2Model: String?,
        onRun: @escaping (PushToActChoice) -> Void,
        onCancel: @escaping () -> Void
    ) {
        close()
        let state = PushToActPanelState(
            choice: choice,
            selectedText: selectedText,
            wholeFieldName: wholeFieldName,
            primaryModel: primaryModel,
            alternativeModel: alternativeModel,
            alternative2Model: alternative2Model
        )
        self.state = state
        self.onRun = onRun
        self.onCancel = onCancel
        state.run = { [weak self] in self?.run() }
        state.cancel = { [weak self] in self?.cancel() }

        let panel = PushToActKeyPanel(
            contentRect: NSRect(x: 0, y: 0, width: PushToActView.width, height: 300),
            styleMask: [.borderless, .nonactivatingPanel],
            backing: .buffered,
            defer: false
        )
        panel.level = .modalPanel
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .transient, .ignoresCycle]
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = true
        panel.hidesOnDeactivate = false
        panel.isReleasedWhenClosed = false
        panel.becomesKeyOnlyIfNeeded = false
        panel.onKeyDown = { [weak state] event in
            state?.handleKey(event) ?? false
        }
        let hosting = NSHostingView(rootView: PushToActView(state: state))
        panel.contentView = hosting
        let size = hosting.fittingSize
        if let screen = Self.screenUnderMouse() {
            let frame = screen.visibleFrame
            panel.setFrame(
                NSRect(
                    x: frame.midX - size.width / 2,
                    y: frame.midY - size.height / 2 + frame.height * 0.12,
                    width: size.width,
                    height: size.height
                ),
                display: true
            )
        }
        resignObserver = NotificationCenter.default.addObserver(
            forName: NSWindow.didResignKeyNotification,
            object: panel,
            queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated {
                self?.cancel()
            }
        }
        self.panel = panel
        panel.makeKeyAndOrderFront(nil)
    }

    /// Closes the pop-up without running (Esc, a click elsewhere, or a
    /// push-to-talk press).
    func cancel() {
        guard panel != nil else {
            return
        }
        let onCancel = self.onCancel
        close()
        onCancel?()
    }

    func run() {
        guard let state, state.choice.canRun else {
            NSSound.beep()
            return
        }
        let choice = state.choice
        let onRun = self.onRun
        close()
        onRun?(choice)
    }

    func close() {
        if let resignObserver {
            NotificationCenter.default.removeObserver(resignObserver)
        }
        resignObserver = nil
        panel?.onKeyDown = nil
        panel?.orderOut(nil)
        panel?.close()
        panel = nil
        state = nil
        onRun = nil
        onCancel = nil
    }

    static func screenUnderMouse() -> NSScreen? {
        let mouse = NSEvent.mouseLocation
        return NSScreen.screens.first { $0.frame.contains(mouse) } ?? NSScreen.main
    }
}

/// A borderless panel that can take the keyboard and routes every key press
/// to the pop-up's handler first.
final class PushToActKeyPanel: NSPanel {
    var onKeyDown: ((NSEvent) -> Bool)?

    override var canBecomeKey: Bool { true }
    override var canBecomeMain: Bool { false }

    override func sendEvent(_ event: NSEvent) {
        if event.type == .keyDown, onKeyDown?(event) == true {
            return
        }
        super.sendEvent(event)
    }
}

@MainActor
final class PushToActPanelState: ObservableObject {
    @Published var choice: PushToActChoice
    let selectedText: String
    /// Nothing was selected: what the text is instead ("whole field",
    /// "terminal prompt").
    let wholeFieldName: String?
    let primaryModel: String
    let alternativeModel: String?
    let alternative2Model: String?
    var run: () -> Void = {}
    var cancel: () -> Void = {}

    init(
        choice: PushToActChoice,
        selectedText: String,
        wholeFieldName: String?,
        primaryModel: String,
        alternativeModel: String?,
        alternative2Model: String?
    ) {
        self.choice = choice
        self.selectedText = selectedText
        self.wholeFieldName = wholeFieldName
        self.primaryModel = primaryModel
        self.alternativeModel = alternativeModel
        self.alternative2Model = alternative2Model
    }

    /// Enter / keypad Enter run, Esc cancels, r t a f c toggle, l switches
    /// the model, 1 2 3 pick (and turn on Translate) the translation direction. true: the key was handled.
    func handleKey(_ event: NSEvent) -> Bool {
        switch event.keyCode {
        case 36, 76:
            run()
            return true
        case 53:
            cancel()
            return true
        default:
            break
        }
        let modifiers = event.modifierFlags.intersection([.command, .control, .option])
        guard modifiers.isEmpty, let key = event.charactersIgnoringModifiers?.lowercased().first else {
            return false
        }
        if let digit = key.wholeNumberValue, (1...TranslationPolicy.allCases.count).contains(digit) {
            choice.selectTranslation(TranslationPolicy.allCases[digit - 1])
            return true
        }
        if !choice.toggle(key: key) {
            NSSound.beep()
        }
        return true
    }
}
/// Lays its children out left to right, wrapping to a new line when the
/// width runs out.
struct FlowRow: Layout {
    var spacing: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let width = proposal.width ?? .infinity
        var x: CGFloat = 0
        var y: CGFloat = 0
        var rowHeight: CGFloat = 0
        var maxX: CGFloat = 0
        for subview in subviews {
            let size = subview.sizeThatFits(.unspecified)
            if x > 0, x + size.width > width {
                x = 0
                y += rowHeight + spacing
                rowHeight = 0
            }
            x += size.width + spacing
            maxX = max(maxX, x - spacing)
            rowHeight = max(rowHeight, size.height)
        }
        return CGSize(width: proposal.width ?? maxX, height: y + rowHeight)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var x = bounds.minX
        var y = bounds.minY
        var rowHeight: CGFloat = 0
        for subview in subviews {
            let size = subview.sizeThatFits(.unspecified)
            if x > bounds.minX, x + size.width > bounds.maxX {
                x = bounds.minX
                y += rowHeight + spacing
                rowHeight = 0
            }
            subview.place(at: CGPoint(x: x, y: y), proposal: ProposedViewSize(size))
            x += size.width + spacing
            rowHeight = max(rowHeight, size.height)
        }
    }
}
struct Labels {
 static let width: CGFloat = 440
    static func label(_ policy: TranslationPolicy) -> String {
        switch policy {
        case .opposite: return "Greek ↔ English"
        case .toEnglish: return "→ English"
        case .toGreek: return "→ Greek"
        }
    }
@MainActor static func characterLine(_ state: PushToActPanelState) -> String {
 Text2(state.wholeFieldName.map { "Nothing selected · \($0), \(state.selectedText.count) characters" }
                    ?? "\(state.selectedText.count) characters selected").text
}
@MainActor static func footer(_ state: PushToActPanelState) -> String { state.choice.canRun ? "L model · letters toggle · 1–3 translate to · Esc cancel" : "Turn on Refine, Translate or Ask" }
}
}
