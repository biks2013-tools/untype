import AppKit
import Combine
import Foundation
import SwiftUI
@testable import UntypeCore
@testable import UntypeMac

extension CA {
@MainActor
final class CaretIndicatorController {
    var panel: NSPanel?
    var timer: DispatchSourceTimer?
    let queue = DispatchQueue(label: "untype.caret-indicator", qos: .userInitiated)
    /// Told when the indicator appears or disappears.
    var onVisibilityChange: ((Bool) -> Void)?
    var isVisible = false
    var generation = 0

    var isRunning: Bool { timer != nil }

    /// Starts following the caret of the focused control.
    func start() {
        guard timer == nil else {
            return
        }
        generation += 1
        let generation = generation
        let ownPID = ProcessInfo.processInfo.processIdentifier
        let timer = DispatchSource.makeTimerSource(queue: queue)
        timer.schedule(deadline: .now(), repeating: .milliseconds(200))
        // @Sendable: the handler runs on `queue`, not the main actor. Without it
        // Swift 6.3 infers main-actor isolation from `start()` and traps on the
        // first tick (EXC_BREAKPOINT in dispatch_assert_queue).
        timer.setEventHandler { @Sendable [weak self] in
            let rect = CaretLocator.caretRect(excludingPID: ownPID)
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    self?.place(at: rect, generation: generation)
                }
            }
        }
        self.timer = timer
        timer.resume()
    }

    func stop() {
        generation += 1
        timer?.cancel()
        timer = nil
        panel?.orderOut(nil)
        setVisible(false)
    }

    func place(at caret: CGRect?, generation: Int) {
        guard generation == self.generation, timer != nil else {
            return
        }
        guard let caret,
              let primary = NSScreen.screens.first,
              let frame = CaretIndicatorLayout.frame(
                  caret: caret,
                  primaryHeight: primary.frame.height,
                  screens: NSScreen.screens.map(\.visibleFrame)
              )
        else {
            panel?.orderOut(nil)
            setVisible(false)
            return
        }
        let panel = self.panel ?? makePanel()
        self.panel = panel
        if panel.frame != frame {
            panel.setFrame(frame, display: true)
        }
        if !panel.isVisible {
            panel.orderFrontRegardless()
        }
        setVisible(true)
    }

    func setVisible(_ visible: Bool) {
        guard isVisible != visible else {
            return
        }
        isVisible = visible
        onVisibilityChange?(visible)
    }

    func makePanel() -> NSPanel {
        let size = CaretIndicatorLayout.size
        let panel = NSPanel(
            contentRect: NSRect(origin: .zero, size: size),
            styleMask: [.borderless, .nonactivatingPanel],
            backing: .buffered,
            defer: false
        )
        panel.level = .statusBar
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary, .ignoresCycle]
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.ignoresMouseEvents = true
        panel.hidesOnDeactivate = false
        panel.isReleasedWhenClosed = false
        panel.hasShadow = false
        let host = NSHostingView(rootView: CaretIndicatorView())
        host.frame = NSRect(origin: .zero, size: size)
        host.autoresizingMask = [.width, .height]
        panel.contentView = host
        return panel
    }
}
}

