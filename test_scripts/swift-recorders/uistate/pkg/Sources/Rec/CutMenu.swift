import AppKit
import Combine
import Foundation
import SwiftUI
@testable import UntypeCore
@testable import UntypeMac

extension MB {
@MainActor
final class UntypeMenuBarController: NSObject, NSPopoverDelegate {
    /// Key kept from the earlier "popped out" window so the state carries over.
    static let windowOpenDefaultsKey = "untype.windowDetached"
    static let windowFrameAutosaveName = "untype.detachedWindow"

    let window: NSWindow
    let statusItem: NSStatusItem
    let popover = NSPopover()
    let openTab: (String) -> Void
    let openSettings: () -> Void

    /// - Parameters:
    ///   - openTab: shows the main window at a monitor tab.
    ///   - openSettings: shows the Settings window.
    init(
        window: NSWindow,
        model: UntypeUIModel,
        openTab: @escaping (String) -> Void,
        openSettings: @escaping () -> Void
    ) {
        self.window = window
        self.openTab = openTab
        self.openSettings = openSettings
        statusItem = NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)
        super.init()
        if let button = statusItem.button {
            button.target = self
            button.action = #selector(statusItemClicked(_:))
            button.sendAction(on: [.leftMouseUp, .rightMouseUp])
            button.toolTip = "untype"
        }
        setRecording(false)

        if !window.setFrameUsingName(Self.windowFrameAutosaveName) {
            window.center()
        }
        window.setFrameAutosaveName(Self.windowFrameAutosaveName)

        popover.behavior = .transient
        popover.animates = true
        popover.delegate = self
        let panel = UntypeMenuBarPanel(
            model: model,
            openHistory: { [weak self] in self?.choose { $0.openTab("history") } },
            openSettings: { [weak self] in self?.choose { $0.openSettings() } },
            quit: { NSApp.terminate(nil) }
        )
        let host = NSHostingController(rootView: panel)
        host.sizingOptions = .preferredContentSize
        popover.contentViewController = host
    }

    /// Launch presentation: reopen the window when it was open at quit or
    /// setup is needed, else stay in the menu bar.
    func presentAtLaunch(needsSetup: Bool) {
        if UserDefaults.standard.bool(forKey: Self.windowOpenDefaultsKey) || needsSetup {
            showWindow()
        }
    }

    func setRecording(_ recording: Bool) {
        let name = recording ? "waveform.badge.mic" : "waveform"
        let image = NSImage(systemSymbolName: name, accessibilityDescription: recording ? "untype, recording" : "untype")
            ?? NSImage(systemSymbolName: "waveform", accessibilityDescription: "untype")
        image?.isTemplate = true
        statusItem.button?.image = image
    }

    func showWindow() {
        UserDefaults.standard.set(true, forKey: Self.windowOpenDefaultsKey)
        window.showOnActiveDesktop()
    }

    /// The window's close button / Cmd+W: hide it; the app lives in the menu bar.
    func handleCloseRequest() {
        UserDefaults.standard.set(false, forKey: Self.windowOpenDefaultsKey)
        window.orderOut(nil)
    }

    @objc func statusItemClicked(_ sender: NSStatusBarButton) {
        let event = NSApp.currentEvent
        if event?.type == .rightMouseUp || event?.modifierFlags.contains(.control) == true {
            showMenu()
            return
        }
        if popover.isShown {
            popover.performClose(nil)
        } else {
            NSApp.activate(ignoringOtherApps: true)
            popover.show(relativeTo: sender.bounds, of: sender, preferredEdge: .minY)
            popover.contentViewController?.view.window?.makeKey()
        }
    }

    /// Opens the destination first, then closes the dropdown, so the close
    /// handler sees a visible window and keeps untype active.
    func choose(_ open: (UntypeMenuBarController) -> Void) {
        open(self)
        popover.performClose(nil)
    }

    /// Closed with Escape or by clicking the icon again: untype was activated
    /// to show the dropdown, so hand the focus back to the previous app unless
    /// an untype window is open.
    func popoverDidClose(_ notification: Notification) {
        let hasOpenWindow = NSApp.windows.contains { $0.isVisible && $0.styleMask.contains(.titled) }
        if NSApp.isActive, !hasOpenWindow {
            NSApp.hide(nil)
        }
    }

    func showMenu() {
        let menu = NSMenu()
        menu.addItem(menuItem("History", #selector(openHistoryFromMenu), key: "2"))
        menu.addItem(menuItem("Settings…", #selector(openSettingsFromMenu), key: ","))
        menu.addItem(.separator())
        menu.addItem(NSMenuItem(title: "Quit untype", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q"))
        statusItem.menu = menu
        statusItem.button?.performClick(nil)
        statusItem.menu = nil
    }

    func menuItem(_ title: String, _ action: Selector, key: String) -> NSMenuItem {
        let item = NSMenuItem(title: title, action: action, keyEquivalent: key)
        item.target = self
        return item
    }

    @objc func openHistoryFromMenu() {
        openTab("history")
    }

    @objc func openSettingsFromMenu() {
        openSettings()
    }
}
@MainActor struct Panel {
 var model: UntypeUIModel
 var selectedTab: Tab = .controls
    enum Tab: Hashable {
        case controls
        case operators
    }
    /// The operators tab exists only while the overlay is not kept on screen.
    var showsOperatorsTab: Bool { !model.settings.overlayAlwaysVisible }
    var tab: Tab { showsOperatorsTab ? selectedTab : .controls }
    var stateLabel: String {
        switch model.captureState {
        case "recording": return "RECORDING"
        case "finalizing": return "FINALIZING"
        case "warm": return "READY"
        case "listening": return "LISTENING"
        default: return model.isRunning ? "STARTING" : "IDLE"
        }
    }

    var stateTone: UntypeStatusTone {
        switch model.captureState {
        case "recording", "listening": return .recording
        case "finalizing": return .warn
        case "warm": return .ok
        default: return .off
        }
    }
    var hotkeyHint: String {
        guard model.settings.hotkeyEnabled else {
            return "The hotkey is off — switch it on to dictate."
        }
        return "Hold the hotkey and release to submit, or tap it and finish with Enter (send) or the hotkey (type only)."
    }
    struct OperatorEntry {
        let key: OperatorKey
        let letter: String
        let title: String
        let detail: String
        let isOn: Bool
    }

    var operatorEntries: [OperatorEntry] {
        let s = model.settings
        return allOperatorEntries.filter { s.isAvailable($0.key) }
    }

    var allOperatorEntries: [OperatorEntry] {
        let s = model.settings
        return [
            OperatorEntry(key: .refine, letter: "R", title: "Refine", detail: "Clean up what was said", isOn: s.refine),
            OperatorEntry(key: .translate, letter: "T", title: "Translate", detail: "Translate the text", isOn: s.translate),
            OperatorEntry(key: .ask, letter: "A", title: "Ask", detail: "Send what was said to the model as a question", isOn: s.ask),
            OperatorEntry(key: .followup, letter: "F", title: "Follow-up", detail: "Continue the Ask conversation", isOn: s.followup),
            OperatorEntry(key: .selection, letter: "S", title: "Selection", detail: "Include the selected text", isOn: s.selection),
            OperatorEntry(key: .alternative, letter: "L", title: "Alternative LLM", detail: "Use the alternative language model", isOn: s.alternative),
            OperatorEntry(key: .screenshot, letter: "W", title: "Screenshot", detail: "Send a screenshot of the app's window", isOn: s.screenshot),
            OperatorEntry(key: .windowText, letter: "X", title: "Window text", detail: "Send the text of the app's window", isOn: s.windowText),
            OperatorEntry(key: .clipboard, letter: "C", title: "Clipboard", detail: "Copy the result to the clipboard", isOn: s.clipboard),
            OperatorEntry(key: .input, letter: "I", title: "Input", detail: "Type the result into the focused input", isOn: s.focusedInput)
        ]
    }

    var operatorsTabTitle: String {
        let count = operatorEntries.filter(\.isOn).count
        return count == 0 ? "Operators" : "Operators · \(count)"
    }
    var preferredColorScheme: ColorScheme? {
        switch model.settings.appearance {
        case "light": return .light
        case "dark": return .dark
        default: return nil
        }
    }
 var providerLine: String { "\(model.settings.provider) · \(model.settings.llmEnabled ? model.settings.llmProvider : "no LLM")" }
 var overlayNote: String { showsOperatorsTab
                ? "The overlay appears only while you dictate."
                : "Switch operators on the screen overlay." }
 var summary: String { let active = operatorEntries.filter(\.isOn); return active.isEmpty ? "No operators" : active.map(\.title).joined(separator: ", ") }
}
}
extension NSWindow {
    /// Shows the window on the desktop (Space) the user is on now. A window
    /// left on another desktop is brought here, instead of macOS switching
    /// to that desktop or leaving the window where it was.
    @MainActor
    func showOnActiveDesktop() {
        // Before the app is activated: activating an app whose window is on
        // another desktop switches to that desktop.
        collectionBehavior.insert(.moveToActiveSpace)
        NSApp.activate(ignoringOtherApps: true)
        makeKeyAndOrderFront(nil)
    }
}
