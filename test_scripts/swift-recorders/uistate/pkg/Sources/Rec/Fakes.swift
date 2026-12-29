import AppKit
import Combine
import Foundation
import SwiftUI
@testable import UntypeCore
@testable import UntypeMac

// Stand-ins for AppKit, seen by the cut code because a module's own types
// come before the imported ones.

nonisolated(unsafe) var calls: [String] = []
func log(_ s: String) { calls.append(s) }
func num(_ v: CGFloat) -> String { "\(Double(v))" }
func str(_ r: CGRect) -> String { "\(num(r.origin.x)),\(num(r.origin.y)),\(num(r.width)),\(num(r.height))" }
func str(_ p: CGPoint) -> String { "\(num(p.x)),\(num(p.y))" }

nonisolated(unsafe) var uiQueue: [@MainActor () -> Void] = []
func dispatchToUI(_ work: @escaping @MainActor @Sendable () -> Void) { uiQueue.append(work) }
@MainActor func drain() { while !uiQueue.isEmpty { uiQueue.removeFirst()() } }

class NSScreen: Equatable {
    nonisolated(unsafe) static var screens: [NSScreen] = []
    nonisolated(unsafe) static var main: NSScreen?
    let id: Int
    let frame: CGRect
    let visibleFrame: CGRect
    init(_ id: Int, _ f: CGRect, _ v: CGRect) { self.id = id; frame = f; visibleFrame = v }
    static func == (a: NSScreen, b: NSScreen) -> Bool { a.id == b.id }
}

class NSEvent {
    typealias ModifierFlags = AppKit.NSEvent.ModifierFlags
    typealias EventType = AppKit.NSEvent.EventType
    nonisolated(unsafe) static var mouseLocation = CGPoint.zero
    var type: EventType = .keyDown
    var keyCode: UInt16 = 0
    var modifierFlags: ModifierFlags = []
    var charactersIgnoringModifiers: String?
    var clickCount = 1
}

enum NSSound { static func beep() { log("beep") } }

@MainActor class NSResponder: NSObject {}
class NSView: NSResponder {
    typealias AutoresizingMask = AppKit.NSView.AutoresizingMask
    struct Layer { var masksToBounds = false }
    var frame: CGRect
    var autoresizingMask: AutoresizingMask = []
    var wantsLayer = false
    var layer: Layer? = Layer()
    var subviews: [NSView] = []
    weak var superview: NSView?
    var bounds: CGRect
    init(frame: CGRect) { self.frame = frame; bounds = frame; super.init() }
    var enclosingScrollView: NSScrollView? { superview.flatMap { ($0 as? NSScrollView) ?? $0.enclosingScrollView } }
    func acceptsFirstMouse(for event: NSEvent?) -> Bool { false }
    func mouseDown(with event: NSEvent) { log("super.down") }
    func mouseDragged(with event: NSEvent) { log("super.dragged") }
    func mouseUp(with event: NSEvent) { log("super.up") }
}
class ClipView: NSView {
    func scroll(to p: CGPoint) { log("scroll \(num(p.y))"); bounds.origin = p }
}
class NSScrollView: NSView {
    let contentView = ClipView(frame: .zero)
    var documentView: NSView?
    func reflectScrolledClipView(_ v: ClipView) {}
}
class NSHostingView<Content>: NSView {
    let rootView: Content
    var fittingSize: CGSize { fakeFitting }
    init(rootView: Content) { self.rootView = rootView; super.init(frame: .zero) }
}
nonisolated(unsafe) var fakeFitting = CGSize(width: 440, height: 312)
nonisolated(unsafe) var savedFrames: Set<String> = []
nonisolated(unsafe) var windowNumber = 0

@MainActor class NSWindow: NSObject {
    static let didResignKeyNotification = Notification.Name("fake.didResignKey")
    typealias StyleMask = AppKit.NSWindow.StyleMask
    typealias CollectionBehavior = AppKit.NSWindow.CollectionBehavior
    typealias Level = AppKit.NSWindow.Level
    typealias BackingStoreType = AppKit.NSWindow.BackingStoreType
    typealias AnimationBehavior = AppKit.NSWindow.AnimationBehavior
    typealias TitleVisibility = AppKit.NSWindow.TitleVisibility
    let n: Int
    var styleMask: StyleMask
    var title = "" { didSet { log("w\(n).title \(title)") } }
    var level: Level = .normal
    var collectionBehavior: CollectionBehavior = [] { didSet { if collectionBehavior.contains(.moveToActiveSpace) { log("w\(n).moveToActiveSpace") } } }
    var isOpaque = true, hasShadow = true, hidesOnDeactivate = false, isReleasedWhenClosed = true, titlebarAppearsTransparent = false
    var titleVisibility: TitleVisibility = .visible
    var contentMinSize = CGSize.zero
    var animationBehavior: AnimationBehavior = .default
    var backgroundColor: NSColor = .white
    weak var delegate: AnyObject?
    var contentView: NSView?
    var isVisible = false
    var isKeyWindow = false
    var frame: CGRect
    var alphaValue: CGFloat = 1 { didSet { log("w\(n).alpha \(num(alphaValue))") } }
    var ignoresMouseEvents = false { didSet { log("w\(n).ignores \(ignoresMouseEvents)") } }
    init(contentRect: CGRect, styleMask: StyleMask, backing: BackingStoreType, defer: Bool) {
        windowNumber += 1; n = windowNumber; self.styleMask = styleMask; frame = contentRect
        super.init(); NSWindowLast.lastPanel = self
        log("w\(n).make \(num(contentRect.width))x\(num(contentRect.height))")
    }
    var screen: NSScreen? { NSScreen.screens.first { $0.frame.contains(CGPoint(x: frame.midX, y: frame.midY)) } }
    func setFrame(_ f: CGRect, display: Bool) { log("w\(n).setFrame \(str(f))"); frame = f }
    func setFrameOrigin(_ p: CGPoint) { log("w\(n).setOrigin \(str(p))"); frame.origin = p }
    func orderFrontRegardless() { log("w\(n).orderFront"); isVisible = true }
    func makeKeyAndOrderFront(_ s: Any?) { log("w\(n).makeKeyAndOrderFront"); isVisible = true; isKeyWindow = true }
    func makeKey() { log("popover.makeKey") }
    func orderOut(_ s: Any?) { log("w\(n).orderOut"); isVisible = false; resign() }
    func close() { log("w\(n).close"); isVisible = false; resign() }
    func resign() { if isKeyWindow { isKeyWindow = false; NotificationCenter.default.post(name: Self.didResignKeyNotification, object: self) } }
    func center() { log("w\(n).center") }
    func setFrameUsingName(_ s: String) -> Bool { log("w\(n).setFrameUsingName \(s)"); return savedFrames.contains(s) }
    @discardableResult func setFrameAutosaveName(_ s: String) -> Bool { log("w\(n).autosave \(s)"); return true }
}
class NSPanel: NSWindow {
    var becomesKeyOnlyIfNeeded = false
    var canBecomeKey: Bool { false }
    var canBecomeMain: Bool { false }
    func sendEvent(_ e: NSEvent) { log("super.sendEvent") }
}
protocol NSWindowDelegate {}
protocol NSPopoverDelegate {}
class NSStatusBarButton: NSView {
    weak var target: AnyObject?; var action: Selector?; var toolTip: String?
    var image: NSImage? { didSet { log("icon \(image?.name ?? "nil") | \(image?.text ?? "nil")") } }
    func sendAction(on m: AppKit.NSEvent.EventTypeMask) {}
    func performClick(_ s: Any?) { log("menu \(NSStatusBar.system.item.menu!.items.map { $0.title + "|" + $0.keyEquivalent }.joined(separator: ";"))") }
}
@MainActor class NSStatusItem { static let squareLength: CGFloat = -2; let button: NSStatusBarButton? = NSStatusBarButton(frame: .zero); var menu: NSMenu? }
@MainActor class NSStatusBar { static let system = NSStatusBar(); let item = NSStatusItem(); func statusItem(withLength: CGFloat) -> NSStatusItem { item } }
class NSImage { let name: String; let text: String?; var isTemplate = false
    init?(systemSymbolName: String, accessibilityDescription: String?) { name = systemSymbolName; text = accessibilityDescription } }
class NSMenuItem { let title: String; let keyEquivalent: String; weak var target: AnyObject?
    init(title: String, action: Selector?, keyEquivalent: String) { self.title = title; self.keyEquivalent = keyEquivalent }
    static func separator() -> NSMenuItem { NSMenuItem(title: "-", action: nil, keyEquivalent: "") } }
class NSMenu { var items: [NSMenuItem] = []; func addItem(_ i: NSMenuItem) { items.append(i) } }
@MainActor class NSPopover {
    enum Behavior { case transient }
    var behavior: Behavior = .transient, animates = false
    weak var delegate: AnyObject?
    var contentViewController: Host?
    var isShown = false
    func performClose(_ s: Any?) { log("popover.close"); isShown = false }
    func show(relativeTo: CGRect, of: NSView, preferredEdge: NSRectEdge) { log("popover.show"); isShown = true }
}
@MainActor class Host { struct V { let window: NSWindow? }; let view = V(window: NSWindow(contentRect: .zero, styleMask: [], backing: .buffered, defer: false)) }
final class NSHostingController<C>: Host { enum O { case preferredContentSize }; var sizingOptions: O = .preferredContentSize; let root: C; init(rootView: C) { root = rootView } }
class FakeApp {
    var currentEvent: NSEvent?
    var isActive = false
    var windows: [NSWindow] = []
    func activate(ignoringOtherApps: Bool) { log("app.activate"); isActive = true }
    func hide(_ s: Any?) { log("app.hide"); isActive = false }
    func terminate(_ s: Any?) { log("app.terminate") }
}
nonisolated(unsafe) let NSApp = FakeApp()
class NSApplication: NSObject { @objc func terminate(_ s: Any?) {} }
class NSWorkspace { nonisolated(unsafe) static let shared = NSWorkspace(); func open(_ u: URL) { log("open \(u.lastPathComponent)") } }
class UserDefaults { nonisolated(unsafe) static var standard = UserDefaults(); var d: [String: Any] = [:]
    func bool(forKey k: String) -> Bool { d[k] as? Bool ?? false }
    func set(_ v: Bool, forKey k: String) { d[k] = v; log("defaults \(k)=\(v)") } }

final class Timer {
    nonisolated(unsafe) static var live: [Timer] = []
    let interval: TimeInterval; let block: (Timer) -> Void
    init(timeInterval: TimeInterval, repeats: Bool, block: @escaping (Timer) -> Void) { interval = timeInterval; self.block = block }
    func invalidate() { Timer.live.removeAll { $0 === self } }
}
struct RunLoop { typealias Mode = Foundation.RunLoop.Mode; nonisolated(unsafe) static let main = RunLoop(); func add(_ t: Timer, forMode: Mode) { Timer.live.append(t) } }

@propertyWrapper struct ViewState<T> { final class B { var v: T; init(_ v: T) { self.v = v } }; let b: B
    init(wrappedValue: T) { b = B(wrappedValue) }
    var wrappedValue: T { get { b.v } nonmutating set { b.v = newValue } }
}
struct Text2 { let text: String; init(_ t: String) { text = t } }

protocol Layout {}
struct ProposedViewSize { var width: CGFloat?; var height: CGFloat?
    init(_ s: CGSize) { width = s.width; height = s.height }
    init(width: CGFloat?) { self.width = width }
    static let unspecified = ProposedViewSize(width: nil) }
final class Sub { let s: CGSize; var at = CGPoint.zero; init(_ s: CGSize) { self.s = s }
    func sizeThatFits(_ p: ProposedViewSize) -> CGSize { s }
    func place(at p: CGPoint, proposal: ProposedViewSize) { at = p } }
typealias Subviews = [Sub]

// The model as the views and controllers see it.
struct FakeAudio { let waveform = UntypeWaveformBuffer(); let micWaveform = UntypeWaveformBuffer(); let callWaveform = UntypeWaveformBuffer() }
@MainActor final class UntypeUIModel: ObservableObject {
    var settings: UntypeUISettings
    var captureState = "idle"
    var isRunning = false
    var hotkeyMonitorStatus = "disabled"
    var canReshapeSession = true
    var settingsTab = "general" { didSet { log("settingsTab \(settingsTab)") } }
    var microphoneWaveform: UntypeWaveformBuffer?
    let meetingNamer = FakeAudio(), meetingRecorder = FakeAudio()
    var promptStore = PromptFileStore(directory: URL(fileURLWithPath: "/"))
    var promptRevision = 0
    var showSettingsWindow: ((String?) -> Void)? = { log("showSettings \($0 ?? "nil")") }
    var showTranscriptionWindow: (() -> Void)? = { log("showTranscription") }
    var saveError: Error?
    nonisolated static let dictionaryTeachSeconds = 4, voiceLearnSeconds = 8
    init(settings: UntypeUISettings) { self.settings = settings }
    func update(_ p: UntypeUISettingsPatch) { log("update"); settings = try! settings.merged(p) }
    func toggleOperator(_ k: OperatorKey) { log("toggle \(k.rawValue)") }
    func togglePinnedOperator(_ l: String) { log("pin \(l)") }
    func setOverlayPosition(_ p: UntypeOverlayPosition?) { log("position \(p.map { "\($0.x),\($0.y)" } ?? "nil")"); settings.overlayPosition = p }
    func finishMeetingNaming() { log("finishNaming") }
    func cancelMeetingNaming() { log("cancelNaming") }
    func recordRemindedMeeting() { log("record") }
    func dismissReminder() { log("dismiss") }
    func toggleMeetingRecording() { log("toggleMeeting") }
    func attachClipboardToMeeting() { log("attach") }
    func loadCredentialValues() -> [String: String] { credentials }
    var credentials: [String: String] = [:]
    func saveCredentials(_ c: [String: String]) throws { log("save \(c.keys.sorted().map { $0 + "=" + c[$0]! }.joined(separator: ";"))"); if let saveError { throw saveError } }
}
enum UntypeOnboardingView { nonisolated(unsafe) static var skipped = false; static func recentlySkipped() -> Bool { skipped } }

enum OV {
    struct UntypeOverlayView: View { let controller: AnyObject; var body: some View { EmptyView() } }
    @MainActor final class CaretIndicatorController { var onVisibilityChange: ((Bool) -> Void)?; var visible = false
        nonisolated init() {}
        func start() { log("caret.start") }
        func stop() { log("caret.stop"); if visible { visible = false; onVisibilityChange?(false) } }
        func show(_ v: Bool) { if v != visible { visible = v; onVisibilityChange?(v) } } }
    @MainActor final class UntypeReturnEscapeKeyTap { static var allowed = true; static var last: UntypeReturnEscapeKeyTap?
        let on: (Bool) -> Void
        init(_ on: @escaping (Bool) -> Void) { self.on = on; Self.last = self }
        func start() -> Bool { log("keys.start"); return Self.allowed }
        func stop() { log("keys.stop") } }
    final class Pending: @unchecked Sendable { var ns: UInt64?; var cont: CheckedContinuation<Void, Never>?; var cancelled = false; var done = false; var real: _Concurrency.Task<Void, Never>?
        nonisolated(unsafe) static var current: Pending?
        nonisolated(unsafe) static var last: Pending? }
    struct Task<S: Sendable, F: Error>: Sendable { let p: Pending; func cancel() { p.cancelled = true } }
}
extension OV.Task where S == Void, F == Never {
    static func detached(_ op: @escaping @Sendable () async -> Void) -> OV.Task<Void, Never> {
        let p = OV.Pending(); OV.Pending.last = p
        p.real = _Concurrency.Task { @MainActor in OV.Pending.current = p; await op(); p.done = true }
        return OV.Task(p: p)
    }
}
extension OV.Task where S == Never, F == Never {
    static func sleep(nanoseconds: UInt64) async throws { let p = OV.Pending.current!; await withCheckedContinuation { p.ns = nanoseconds; p.cont = $0 } }
    static var isCancelled: Bool { OV.Pending.current!.cancelled }
}
enum PU { struct PushToActView { static let width: CGFloat = 440; let state: AnyObject } }
enum MB { struct UntypeMenuBarPanel { let model: UntypeUIModel; let openHistory: () -> Void; let openSettings: () -> Void; let quit: () -> Void }
    nonisolated(unsafe) static var panel: UntypeMenuBarPanel? }
enum PA { struct UntypeSettingsView: View { var body: some View { EmptyView() }; let model: UntypeUIModel; let scrollMemory: AnyObject }
    final class UntypeOpaqueHostingView<C>: NSHostingView<C> { enum O { case x }; var sizingOptions: [O] = [] }
    enum DispatchQueue { struct Q { func async(_ f: @escaping @MainActor () -> Void) { MainActor.assumeIsolated { uiQueue.append(f) } } }; static let main = Q() } }
enum SE {}
enum PE {}
enum CA {
    struct CaretIndicatorView {}
    enum CaretLocator { nonisolated(unsafe) static var rect: CGRect?; static func caretRect(excludingPID: pid_t?) -> CGRect? { rect } }
    protocol DispatchSourceTimer: AnyObject { func schedule(deadline: DispatchTime, repeating: DispatchTimeInterval); func setEventHandler(_ h: @escaping @Sendable () -> Void); func resume(); func cancel() }
    final class T: DispatchSourceTimer { var h: (@Sendable () -> Void)?; nonisolated(unsafe) static var last: T?; var on = false
        func schedule(deadline: DispatchTime, repeating: DispatchTimeInterval) {}
        func setEventHandler(_ h: @escaping @Sendable () -> Void) { self.h = h }
        func resume() { on = true; T.last = self; log("timer.start") }
        func cancel() { on = false; log("timer.cancel") } }
    enum DispatchSource { static func makeTimerSource(queue: DispatchQueue) -> DispatchSourceTimer { T() } }
    struct DispatchQueue { init(label: String = "", qos: DispatchQoS = .default) {}; static let main = DispatchQueue()
        func async(_ f: @escaping @Sendable () -> Void) { MainActor.assumeIsolated { uiQueue.append { f() } } } }
}
@MainActor final class TalkStub { var onEvent: (String) -> Void = { _ in }; var dictating = false; var llm: (() throws -> LLMConfig)?; var wantsDocx: () -> Bool = { false }
    var transcribe: VideoAgentTools.Transcribe?; var changed: (@Sendable () -> Void)?; var entry: VideoDigestEntry?; var library: URL?
    func end() { log("talk.end") } }
enum DI {
    @MainActor final class VideoConversationWindowController { let model = TalkStub()
        func show(_ e: VideoDigestEntry) { model.entry = e; model.library = nil; log("talk.show \(e.folder.lastPathComponent)") }
        func showAgent(library: URL) { model.entry = nil; model.library = library; log("talk.agent \(library.lastPathComponent)") } }
    final class Work: @unchecked Sendable { var c: CheckedContinuation<VideoDigestFolder, Error>!; var progress: (@Sendable (String) -> Void)?; var event: ((String) -> Void)!
        nonisolated(unsafe) static var open: [Work] = [] }
    struct VideoDigestPipeline {
        let soniox: Bool; let onEvent: (String) -> Void
        init(media: YtDlpMediaSource, analyzer: VideoDigestAnalyzer, transcriber: SonioxFileTranscriber?, device: String, onEvent: @escaping @Sendable (String) -> Void) { soniox = transcriber != nil; self.onEvent = onEvent }
        static func job(_ f: VideoDigestFolder) throws -> VideoDigestJob { try UntypeCore.VideoDigestPipeline.job(f) }
        @MainActor func work(_ s: String, _ p: (@Sendable (String) -> Void)?) async throws -> VideoDigestFolder {
            log("make \(s) soniox=\(soniox)")
            return try await withCheckedThrowingContinuation { let w = Work(); w.c = $0; w.progress = p; w.event = onEvent; Work.open.append(w) }
        }
        func d(_ r: VideoDigestRequest) -> String { "\(r.url)|\(r.language ?? "nil")|\(r.docx)|\(r.output.rawValue)" }
        @MainActor func run(_ r: VideoDigestRequest, library: URL, progress: @escaping @Sendable (String) -> Void) async throws -> VideoDigestFolder { try await work("run \(d(r))", progress) }
        @MainActor func transcribe(_ r: VideoDigestRequest, library: URL, progress: @escaping @Sendable (String) -> Void) async throws -> VideoDigestFolder { try await work("transcribe \(d(r))", nil) }
        @MainActor func resume(_ f: VideoDigestFolder, progress: @escaping @Sendable (String) -> Void) async throws -> VideoDigestFolder { try await work("resume \(f.url.lastPathComponent)", progress) }
        @MainActor func add(_ o: VideoDigestOutput, to f: VideoDigestFolder, docx: Bool, progress: @escaping @Sendable (String) -> Void) async throws -> VideoDigestFolder { try await work("add \(o.rawValue) \(f.url.lastPathComponent) \(docx)", progress) }
    }
}
struct Convo { var state: VideoConversation.State; var muted: Bool; var onDemand: Bool; var speaking: Bool }
enum TA {
    final class LiveVoiceMacAudio: LiveVoiceAudio, @unchecked Sendable {
        nonisolated(unsafe) static var last: LiveVoiceMacAudio?
        var onLevel: ((Float) -> Void)?
        var removesEcho = false
        var isMuted = false { didSet { log("audio.muted \(isMuted)") } }
        init() { log("audio.make"); Self.last = self }
        func start(microphone: @escaping @Sendable (Data) -> Void) async throws { log("audio.start") }
        func play(_ pcm: Data, item: String?) {}
        func interrupt() -> (item: String?, playedMilliseconds: Int) { (nil, 0) }
        func stop() async { log("audio.stop") }
    }
}
enum RO {}
enum OT {}
struct AssistantStub { var hasMeeting: Bool; var isRecording: Bool; var meetingName: String }
struct PickerStub { var choice: MeetingAssistantSettings.Choice?; var catalog: MeetingAssistantCatalog? }
struct UpdateStub { var canUpdate: Bool; var phase: UntypeUpdateModel.Phase; var release: UntypeRelease? }
