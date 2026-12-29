import AppKit
import Combine
import Foundation
import SwiftUI
@testable import UntypeCore
@testable import UntypeMac

extension PA {
@MainActor
public final class UntypePaneScrollStore {
    init() {}

    var offsets: [String: CGFloat] = [:]

    func offset(for pane: UntypeSettingsPane) -> CGFloat? {
        offsets[pane.rawValue]
    }

    func set(_ offset: CGFloat, for pane: UntypeSettingsPane) {
        offsets[pane.rawValue] = offset
    }

    /// Forgets every remembered position, so the window opens at the top of
    /// each pane next time rather than where it was left in an earlier visit.
    func reset() {
        offsets.removeAll()
    }
}
struct UntypePaneScrollMemory {
    @MainActor
    final class Coordinator {
        let memory: UntypePaneScrollStore
        weak var scrollView: NSScrollView?
        var shownPane: UntypeSettingsPane?

        init(memory: UntypePaneScrollStore) {
            self.memory = memory
        }

        func paneChanged(to pane: UntypeSettingsPane, from view: NSView) {
            if scrollView == nil {
                scrollView = Self.locateScrollView(from: view)
            }
            guard shownPane != pane else { return }
            if let leaving = shownPane, let offset = scrollView?.contentView.bounds.origin.y {
                memory.set(offset, for: leaving)
            }
            shownPane = pane
            // The incoming pane's rows are laid out after this update, so the
            // restore has to wait for them; otherwise it clamps to the height
            // of the content being replaced.
            DispatchQueue.main.async { [weak self] in
                self?.restore(pane)
            }
        }

        func restore(_ pane: UntypeSettingsPane) {
            guard let scrollView, shownPane == pane else { return }
            let wanted = memory.offset(for: pane) ?? 0
            let documentHeight = scrollView.documentView?.bounds.height ?? 0
            let highest = max(0, documentHeight - scrollView.contentView.bounds.height)
            scrollView.contentView.scroll(to: CGPoint(x: 0, y: min(max(0, wanted), highest)))
            scrollView.reflectScrolledClipView(scrollView.contentView)
        }

        /// Puts the shared scroll view back to the top. Resetting the stored
        /// offsets is not enough on its own: a pane that is still the selected
        /// one when the window reopens never changes, so nothing would restore
        /// it and the scroll view would keep the position it was closed at.
        static func scrollToTop(in root: NSView?) {
            guard let root, let scrollView = locateScrollView(from: root) ?? frontmostScrollView(in: root) else {
                return
            }
            scrollView.contentView.scroll(to: .zero)
            scrollView.reflectScrolledClipView(scrollView.contentView)
        }

        /// The Form's own scroll view. `enclosingScrollView` finds it when this
        /// view sits inside the scrolled content; from a background it does
        /// not, so the nearest ancestor is searched front to back — the Form is
        /// in front of the prompts pane, which has a scroll view of its own.
        static func locateScrollView(from view: NSView) -> NSScrollView? {
            if let enclosing = view.enclosingScrollView {
                return enclosing
            }
            var node: NSView? = view.superview
            while let current = node {
                if let found = frontmostScrollView(in: current) {
                    return found
                }
                node = current.superview
            }
            return nil
        }

        static func frontmostScrollView(in view: NSView) -> NSScrollView? {
            for subview in view.subviews.reversed() {
                if let scrollView = subview as? NSScrollView {
                    return scrollView
                }
                if let found = frontmostScrollView(in: subview) {
                    return found
                }
            }
            return nil
        }
    }
}
@MainActor
final class UntypeSettingsWindowController: NSObject {
    static let frameAutosaveName = "untype.settingsWindow.v2"
    let model: UntypeUIModel
    var window: NSWindow?
    /// Owned here, not by the view, so it can be cleared when the window
    /// closes: the view survives a close (`isReleasedWhenClosed` is false).
    let scrollMemory = UntypePaneScrollStore()

    init(model: UntypeUIModel) {
        self.model = model
    }

    func show(tab: String?) {
        if let tab {
            model.settingsTab = tab
        }
        let window = self.window ?? makeWindow()
        self.window = window
        window.showOnActiveDesktop()
    }

    func makeWindow() -> NSWindow {
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 860, height: 640),
            styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
            backing: .buffered,
            defer: false
        )
        // The sidebar runs to the top of the window, under the traffic
        // lights; the pane title takes the place of the window title.
        window.title = "untype Settings"
        window.titleVisibility = .hidden
        window.titlebarAppearsTransparent = true
        window.contentMinSize = NSSize(width: 760, height: 520)
        window.isReleasedWhenClosed = false
        window.delegate = self
        let hostingView = UntypeOpaqueHostingView(rootView: UntypeSettingsView(model: model, scrollMemory: scrollMemory))
        // The window carries its own minimum size and the hosting view fills
        // it, so SwiftUI never needs to publish an intrinsic size. With the
        // default sizing options NSHostingView re-measured the whole view tree
        // on every layout pass (invalidateSizeConstraintsIfNecessary ->
        // _sizeThatFits); while a pane was being scrolled that was a quarter of
        // all the main-thread work, and it grows with the amount of text in the
        // pane.
        hostingView.sizingOptions = []
        window.contentView = hostingView
        if !window.setFrameUsingName(Self.frameAutosaveName) {
            window.center()
        }
        window.setFrameAutosaveName(Self.frameAutosaveName)
        return window
    }
}
}
extension PA.UntypeSettingsWindowController: NSWindowDelegate {
    func windowWillClose(_ notification: Notification) {
        scrollMemory.reset()
        PA.UntypePaneScrollMemory.Coordinator.scrollToTop(in: window?.contentView)
        model.settingsTab = UntypeSettingsPane.general.rawValue
    }
}
