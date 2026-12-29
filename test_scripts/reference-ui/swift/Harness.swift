import AppKit
import SwiftUI
@testable import UntypeCore
@testable import UntypeMac

struct Scene {
    let name: String
    let summary: String
    /// Seconds from start to the `WINDOW` lines (sheets and popovers need their animation to end).
    var settle: Double = 1.0
    /// Whether the real surface activates the app and takes the keyboard (false: overlay, caret
    /// indicator, update window). run_scene.sh repeats a run whose window did not become key.
    var activates: Bool = true
    /// The scene blocks the main thread in a modal tracking loop (an open NSMenu): its windows
    /// are then found through the window server and announced from a background thread.
    var modal: Bool = false
    let build: @MainActor (Harness) -> Void
}

@MainActor
final class Harness {
    static var shared: Harness!
    let scene: Scene
    let appearance: String
    let seconds: Double
    let size: NSSize?
    /// Windows in the order they are announced; the first is the scene's main surface.
    private var tracked: [(window: NSWindow, role: String)] = []
    /// Objects a scene must keep alive (controllers, models).
    var keep: [Any] = []
    var dumpViewsPath: String?
    /// The window that takes the keyboard in the scene (default: the first one shown, or its sheet).
    var keyWindow: NSWindow?

    init(scene: Scene, appearance: String, seconds: Double, size: NSSize?) {
        self.scene = scene
        self.appearance = appearance
        self.seconds = seconds
        self.size = size
    }

    /// A model as the app makes it at launch (`UntypeUIModel()` reads the settings of the
    /// temporary home, which has none: the defaults), with fixed statuses instead of this Mac's.
    func makeModel() -> UntypeUIModel {
        let model = UntypeUIModel()
        model.settings.appearance = appearance   // the Theme setting, for the surfaces that follow it
        model.settings.microphoneStatus = "authorized"
        model.settings.accessibilityStatus = "trusted"
        model.settings.apiKeyStatus = "configured"
        model.settings.storageStatus = "~/.tool-agents/untype/.env"
        model.settings.expiryStatus = "not set"
        keep.append(model)
        return model
    }

    func track(_ window: NSWindow, role: String = "window") {
        if !tracked.contains(where: { $0.window === window }) {
            tracked.append((window, role))
        }
    }

    /// `NSWindow.showOnActiveDesktop()` of the app, plus `--size`.
    func show(_ window: NSWindow, role: String = "window") {
        if let size {
            window.setContentSize(size)
            window.center()
        }
        track(window, role: role)
        window.showOnActiveDesktop()
    }

    func after(_ delay: Double, _ work: @escaping @MainActor () -> Void) {
        DispatchQueue.main.asyncAfter(deadline: .now() + delay) {
            MainActor.assumeIsolated { work() }
        }
    }

    func start() {
        if scene.modal {
            startModalWatch()
        }
        scene.build(self)
        waitUntilActive(deadline: scene.settle + 2.0, elapsed: 0)
        after(seconds) {
            UserDefaults.standard.removePersistentDomain(forName: ProcessInfo.processInfo.processName)
            UserDefaults.standard.synchronize()
            exit(0)
        }
    }

    /// For a scene whose main thread sits in a menu's tracking loop: a background thread lists
    /// this process' on-screen windows (the menu's window is not in `NSApp.windows`), announces
    /// them and ends the process, which also closes the menu.
    private func startModalWatch() {
        let name = scene.name
        let settle = scene.settle
        let seconds = self.seconds
        let pid = ProcessInfo.processInfo.processIdentifier
        DispatchQueue.global().asyncAfter(deadline: .now() + settle) {
            let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
            for window in list where (window[kCGWindowOwnerPID as String] as? Int32) == pid {
                let bounds = window[kCGWindowBounds as String] as? [String: Any] ?? [:]
                let width = (bounds["Width"] as? Double) ?? 0, height = (bounds["Height"] as? Double) ?? 0
                let layer = (window[kCGWindowLayer as String] as? Int) ?? 0
                // The status item itself is a small window in the menu-bar layer: skip it.
                if height <= 40 { continue }
                print("WINDOW \(window[kCGWindowNumber as String] ?? 0) \(name) \(Int(width))x\(Int(height)) key=false main=false role=menu class=menu level=\(layer) at=0,0")
            }
            print("ACTIVE true expected=false")
            print("READY")
            fflush(stdout)
        }
        DispatchQueue.global().asyncAfter(deadline: .now() + seconds) {
            exit(0)
        }
    }

    /// The window that should be key: the innermost sheet of the scene's window.
    private func wantedKeyWindow() -> NSWindow? {
        // An open SwiftUI popover takes the keyboard from the window it belongs to.
        if keyWindow == nil, let popover = NSApp.windows.first(where: { $0.isVisible && String(describing: type(of: $0)).contains("Popover") }) {
            return popover
        }
        guard var window = keyWindow ?? tracked.first?.window else { return nil }
        while let sheet = window.attachedSheet { window = sheet }
        return window
    }

    /// The show rule of the app activates it and makes the window key. Another app can take the
    /// front while the window opens (the machine is shared), so the same two calls are repeated
    /// until they hold; the windows are announced `settle` seconds after start at the earliest.
    private func waitUntilActive(deadline: Double, elapsed: Double) {
        var settled = !scene.activates
        // A surface that the app shows without coming to the front is captured that way.
        if !scene.activates, !scene.modal, NSApp.isActive, !(tracked.first?.window is NSPanel) { NSApp.deactivate(); settled = false }
        if scene.activates {
            let window = wantedKeyWindow()
            if NSApp.isActive, window?.isKeyWindow != false {
                settled = true
            } else {
                NSApp.activate(ignoringOtherApps: true)
                NSRunningApplication.current.activate(options: [.activateAllWindows, .activateIgnoringOtherApps])
                if let window, window.canBecomeKey, !window.isKeyWindow { window.makeKeyAndOrderFront(nil) }
            }
        }
        if (settled && elapsed >= scene.settle) || elapsed >= deadline {
            // Half a second without change before the capture: focus rings and key colours settle.
            after(0.1) { self.announce() }
            after(0.6) { self.ready() }
        } else {
            after(0.1) { self.waitUntilActive(deadline: deadline, elapsed: elapsed + 0.1) }
        }
    }

    /// Sheets and popovers are windows of their own: they are found here and announced after
    /// the window they belong to.
    private func collect() {
        for (window, _) in tracked {
            var parent = window
            while let sheet = parent.attachedSheet {
                track(sheet, role: tracked.contains(where: { $0.role == "sheet" && $0.window !== sheet }) ? "sheet2" : "sheet")
                parent = sheet
            }
        }
        for window in NSApp.windows where window.isVisible && !tracked.contains(where: { $0.window === window }) {
            let name = String(describing: type(of: window))
            if name.contains("Popover") {
                track(window, role: "popover")
            } else if name.contains("StatusBar") || name.contains("Menu") {
                continue
            } else {
                track(window, role: "other")
            }
        }
    }

    private func announce() {
        collect()
        for (window, role) in tracked where window.isVisible {
            let frame = window.frame
            // Where the window's top-left corner is from the first window's, in points (x right, y down).
            let first = tracked[0].window.frame
            let at = "\(Int(frame.minX - first.minX)),\(Int(first.maxY - frame.maxY))"
            print("WINDOW \(window.windowNumber) \(scene.name) \(Int(frame.width))x\(Int(frame.height)) key=\(window.isKeyWindow) main=\(window.isMainWindow) role=\(role) class=\(type(of: window)) level=\(window.level.rawValue) at=\(at)")
        }
        fflush(stdout)
    }

    private func ready() {
        for (window, _) in tracked where window.isVisible {
            print("KEY \(window.windowNumber) \(window.isKeyWindow) main=\(window.isMainWindow)")
        }
        if let dumpViewsPath {
            var lines: [String] = []
            for (window, role) in tracked where window.isVisible {
                lines += ViewDump.describe(window, role: role, appearance: NSApp.appearance)
            }
            try? (lines.joined(separator: "\n") + "\n").write(toFile: dumpViewsPath, atomically: true, encoding: .utf8)
        }
        let wanted = wantedKeyWindow()
        // What held at the capture moment, first in the .state file.
        writeState(captureLines: [
            "capture.active=\(NSApp.isActive)", "capture.key=\(wanted?.isKeyWindow ?? false)",
            "capture.main=\(tracked.first?.window.isMainWindow ?? false)", "capture.expectsActive=\(scene.activates)",
            "capture.firstResponder=\(wanted?.firstResponder.map { String(describing: type(of: $0)) } ?? "-")",
        ])
        print("KEYWINDOW \(wanted?.windowNumber ?? 0) key=\(wanted?.isKeyWindow ?? false) main=\(tracked.first?.window.isMainWindow ?? false)")
        print("ACTIVE \(NSApp.isActive) expected=\(scene.activates)")
        print("FRONT \(NSWorkspace.shared.frontmostApplication?.localizedName ?? "-") pid=\(NSWorkspace.shared.frontmostApplication?.processIdentifier ?? 0) own=\(ProcessInfo.processInfo.processIdentifier)")
        print("READY")
        fflush(stdout)
    }

    /// Writes the scene's state next to the captures when REFERENCE_UI_STATE names a file.
    func dumpState(_ lines: [String]) {
        stateLines = lines
        writeState(captureLines: [])
    }

    private var stateLines: [String] = []

    private func writeState(captureLines: [String]) {
        guard let path = ProcessInfo.processInfo.environment["REFERENCE_UI_STATE"] else { return }
        try? ((captureLines + stateLines).joined(separator: "\n") + "\n").write(toFile: path, atomically: true, encoding: .utf8)
    }

    func dumpSettings(_ model: UntypeUIModel, extra: [String] = []) {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
        let json = (try? encoder.encode(model.settings)).flatMap { String(data: $0, encoding: .utf8) } ?? "{}"
        dumpState([
            "scene=\(scene.name)", "appearance=\(appearance)",
            "sessionState=\(model.sessionState)", "captureState=\(model.captureState)",
            "isRunning=\(model.isRunning)", "hotkeyPressed=\(model.hotkeyPressed)",
            "hotkeyMonitorStatus=\(model.hotkeyMonitorStatus)", "audioStatus=\(model.audioStatus)",
            "settingsTab=\(model.settingsTab)",
        ] + extra + ["settings=" + json])
    }
}
