import AppKit
import ApplicationServices
import Carbon.HIToolbox
import Foundation
/// with this marker, so a synthetic key-up (whose flags lack the held hotkey
/// modifier) is never mistaken for the push-to-talk release.
public let untypeSyntheticKeyboardEventMarker: Int64 = 0x554E_5459 // "UNTY"

public func isUntypeSyntheticKeyboardEvent(_ event: CGEvent) -> Bool {
    event.getIntegerValueField(.eventSourceUserData) == untypeSyntheticKeyboardEventMarker
}
public enum UserKeystroke: Equatable, Sendable {
    /// Characters were typed.
    case text(String)
    /// Backspace.
    case erase
    /// The word before the caret was erased (Option+Backspace, Control+W):
    /// the spaces right before the caret go, then the word; the space in
    /// front of that word stays.
    case eraseWord
    /// The caret may be elsewhere now: an arrow key, a click, a shortcut.
    case move
}
@MainActor
final class UntypeHotkeyMonitor {
    weak var model: UntypeUIModel?
    var localMonitor: Any?
    var globalMonitor: Any?
    var descriptor: UntypeHotkeyDescriptor?
    /// The selection hotkey (no press/release state: one action per press).
    var selectionDescriptor: UntypeHotkeyDescriptor?
    var eventTap: UntypeQuartzHotkeyEventTap?
    var carbonMonitor: UntypeCarbonHotkeyMonitor?
    let state = UntypeHotkeySharedState()
    var activationObserver: NSObjectProtocol?
    /// The hotkey is left to a virtual machine or remote desktop in front.
    var yieldingToForwardingApp = false

    init(model: UntypeUIModel) {
        self.model = model
    }

    func configure(settings: UntypeUISettings) {
        stop()
        guard settings.hotkeyEnabled else {
            model?.hotkeyMonitorStatus = "disabled"
            return
        }
        do {
            let descriptor = try UntypeHotkeyDescriptor(settings.hotkey)
            self.descriptor = descriptor
            let selectionDescriptor = settings.selectionHotkeyEnabled
                ? try UntypeHotkeyDescriptor(settings.selectionHotkey)
                : nil
            self.selectionDescriptor = selectionDescriptor
            state.reset()
            if !AXIsProcessTrusted() {
                model?.events.append("diagnostic.warning: Accessibility/Input Monitoring may be required for global hotkey release detection.")
            }
            let carbonMonitor = UntypeCarbonHotkeyMonitor(
                descriptor: descriptor,
                state: state,
                emit: { [weak self] event in
                    dispatchToUI { [weak self] in
                        self?.dispatch(event)
                    }
                }
            )
            let carbonStarted = carbonMonitor.start()
            if carbonStarted {
                self.carbonMonitor = carbonMonitor
            } else {
                model?.events.append("diagnostic.warning: Carbon global hotkey registration could not start. Background push-to-talk depends on the Quartz event tap or AppKit fallback monitors.")
            }
            let tap = UntypeQuartzHotkeyEventTap(
                descriptor: descriptor,
                selectionDescriptor: selectionDescriptor,
                state: state,
                emit: { [weak self] event in
                    dispatchToUI { [weak self] in
                        self?.dispatch(event)
                    }
                }
            )
            if tap.start() {
                eventTap = tap
                state.setReleaseHookAvailable(true)
                model?.hotkeyMonitorStatus = carbonStarted ? "global event tap + carbon hotkey ready" : "global event tap ready"
            } else {
                state.setReleaseHookAvailable(carbonStarted)
                model?.hotkeyMonitorStatus = carbonStarted ? "carbon global hotkey ready; event tap unavailable" : "fallback monitor active; press again if release is blocked"
                model?.events.append("diagnostic.warning: Quartz hotkey event tap could not start. \(carbonStarted ? "Using Carbon global hotkey press/release fallback." : "Falling back to NSEvent monitoring and press-to-toggle behavior if release is not detected.")")
                globalMonitor = NSEvent.addGlobalMonitorForEvents(matching: [.keyDown, .keyUp, .flagsChanged]) { [weak self] event in
                    _ = self?.handle(event: event, source: "global-monitor", suppress: false)
                }
            }
            localMonitor = NSEvent.addLocalMonitorForEvents(matching: [.keyDown, .keyUp, .flagsChanged]) { [weak self] event in
                guard let self else {
                    return event
                }
                return self.handle(event: event, source: "local-monitor", suppress: true) ? nil : event
            }
            model?.appendEvent("diagnostic.info: [untype] hotkey monitor: \(model?.hotkeyMonitorStatus ?? "unknown") (\(settings.hotkey))")
            activationObserver = NSWorkspace.shared.notificationCenter.addObserver(
                forName: NSWorkspace.didActivateApplicationNotification,
                object: nil,
                queue: .main
            ) { [weak self] _ in
                MainActor.assumeIsolated {
                    _ = self
                }
            }
            followAppInFront()
        } catch {
            model?.hotkeyMonitorStatus = "invalid hotkey"
            model?.events.append("diagnostic.warning: \(error.localizedDescription)")
        }
    }

    /// A virtual machine or remote desktop in front gets the hotkey, for an
    /// untype running inside it (FR-107); any other app, untype keeps it.
    /// While a press of untype's own is held, nothing changes until its
    /// release.
    func followAppInFront() {
        let frontmost = NSWorkspace.shared.frontmostApplication
        let yielding = KeystrokeForwardingApps.contains(bundleIdentifier: frontmost?.bundleIdentifier)
        state.setYielding(yielding)
        guard !state.isPressed() else {
            return
        }
        if yielding {
            carbonMonitor?.suspend()
        } else {
            carbonMonitor?.resume()
        }
        if yielding != yieldingToForwardingApp {
            yieldingToForwardingApp = yielding
            model?.appendEvent(yielding
                ? "diagnostic.info: [untype] a virtual machine or remote desktop is in front: the push-to-talk hotkey is left to it"
                : "diagnostic.info: [untype] the push-to-talk hotkey is untype's again")
        }
    }

    func stop() {
        if let activationObserver {
            NSWorkspace.shared.notificationCenter.removeObserver(activationObserver)
        }
        activationObserver = nil
        yieldingToForwardingApp = false
        eventTap?.stop()
        carbonMonitor?.stop()
        if let localMonitor {
            NSEvent.removeMonitor(localMonitor)
        }
        if let globalMonitor {
            NSEvent.removeMonitor(globalMonitor)
        }
        eventTap = nil
        carbonMonitor = nil
        localMonitor = nil
        globalMonitor = nil
        selectionDescriptor = nil
        state.reset()
    }

    func handle(event: NSEvent, source: String, suppress: Bool) -> Bool {
        guard let descriptor else {
            return false
        }
        // untype's own live-typing keystrokes: never a hotkey press, release
        // or operator toggle.
        if let cgEvent = event.cgEvent, isUntypeSyntheticKeyboardEvent(cgEvent) {
            return false
        }
        if state.passesThrough() {
            return false
        }
        if event.type == .keyDown, !event.isARepeat, descriptor.matches(event) {
            dispatch(.trace("\(source) down"))
        } else if event.type == .keyUp || event.type == .flagsChanged, descriptor.releases(event) {
            dispatch(.trace("\(source) \(event.type == .keyUp ? "up" : "flags")"))
        }
        if event.type == .keyDown {
            if event.isARepeat, descriptor.matches(event) {
                return true
            }
            if state.isPressed(), let key = descriptor.eventKey(event), let operatorKey = OperatorKey.hotkeyKey(key) {
                dispatch(.toggleOperator(operatorKey, source: source))
                return true
            }
            if descriptor.matches(event) {
                if state.releaseHookAvailable() {
                    if state.markPressed() {
                        dispatch(.press(source: source))
                    }
                } else if state.togglePressed() {
                    dispatch(.press(source: source))
                } else {
                    dispatch(.release(source: source))
                }
                return true
            }
            if !state.isPressed(), let selectionDescriptor, selectionDescriptor.matches(event) {
                if !event.isARepeat {
                    dispatch(.selectionHotkey(source: source))
                }
                return true
            }
            return false
        }
        if event.type == .keyUp || event.type == .flagsChanged {
            if state.isPressed(), descriptor.releases(event), state.markReleased() {
                dispatch(.release(source: source))
                return event.type == .keyUp
            }
            return false
        }
        return false
    }

    func dispatch(_ event: UntypeHotkeyEvent) {
        dispatchToUI { [weak model, weak self] in
            guard let model else {
                return
            }
            switch event {
            case .press(let source):
                model.handleHotkeyPress(source: source)
            case .release(let source):
                model.handleHotkeyRelease(source: source)
                // A press held while a virtual machine came to the front:
                // the hotkey is handed over now that it is released.
                _ = self
            case .toggleOperator(let key, let source):
                model.appendEvent("diagnostic.info: [untype] protocol operator hotkey \(key.rawValue) (\(source))")
                model.toggleOperator(key)
            case .selectionHotkey(let source):
                model.handleSelectionHotkey(source: source)
            case .warning(let message):
                model.hotkeyMonitorStatus = "event tap warning"
                model.events.append("diagnostic.warning: \(message)")
            case .trace(let message):
                model.appendEvent("diagnostic.info: [untype] hotkey raw: \(message)")
            }
        }
    }
}

final class UntypeCarbonHotkeyMonitor {
    let descriptor: UntypeHotkeyDescriptor
    let state: UntypeHotkeySharedState
    let emit: @Sendable (UntypeHotkeyEvent) -> Void
    var hotkeyRefs: [EventHotKeyRef] = []
    var handlerRef: EventHandlerRef?
    let signature = OSType(0x554E5450) // UNTP

    init(
        descriptor: UntypeHotkeyDescriptor,
        state: UntypeHotkeySharedState,
        emit: @escaping @Sendable (UntypeHotkeyEvent) -> Void
    ) {
        self.descriptor = descriptor
        self.state = state
        self.emit = emit
    }

    /// Registers the hotkey again after `suspend()`.
    func resume() {
        guard hotkeyRefs.isEmpty, handlerRef != nil else {
            return
        }
        registerHotkeys()
    }

    /// Gives the key combination back to the system, so the app in front
    /// gets it; the handler stays installed.
    func suspend() {
        for hotkeyRef in hotkeyRefs {
            UnregisterEventHotKey(hotkeyRef)
        }
        hotkeyRefs.removeAll()
    }

    var isSuspended: Bool {
        hotkeyRefs.isEmpty
    }

    func start() -> Bool {
        guard descriptor.carbonKeyCode != nil else {
            return false
        }
        var eventTypes = [
            EventTypeSpec(eventClass: OSType(kEventClassKeyboard), eventKind: UInt32(kEventHotKeyPressed)),
            EventTypeSpec(eventClass: OSType(kEventClassKeyboard), eventKind: UInt32(kEventHotKeyReleased))
        ]
        let handlerStatus = InstallEventHandler(
            GetApplicationEventTarget(),
            untypeCarbonHotkeyEventHandler,
            eventTypes.count,
            &eventTypes,
            Unmanaged.passUnretained(self).toOpaque(),
            &handlerRef
        )
        guard handlerStatus == noErr else {
            return false
        }
        registerHotkeys()
        if hotkeyRefs.isEmpty {
            stop()
            return false
        }
        return true
    }

    func registerHotkeys() {
        guard let keyCode = descriptor.carbonKeyCode else {
            return
        }
        for (index, modifiers) in descriptor.carbonModifierCombinations.enumerated() {
            var hotkeyRef: EventHotKeyRef?
            let hotkeyID = EventHotKeyID(
                signature: signature,
                id: UInt32(index + 1)
            )
            let status = RegisterEventHotKey(
                UInt32(keyCode),
                modifiers,
                hotkeyID,
                GetApplicationEventTarget(),
                0,
                &hotkeyRef
            )
            if status == noErr, let hotkeyRef {
                hotkeyRefs.append(hotkeyRef)
            }
        }
    }

    func stop() {
        for hotkeyRef in hotkeyRefs {
            UnregisterEventHotKey(hotkeyRef)
        }
        hotkeyRefs.removeAll()
        if let handlerRef {
            RemoveEventHandler(handlerRef)
        }
        handlerRef = nil
    }

    func handle(event: EventRef?) -> OSStatus {
        guard let event else {
            return OSStatus(eventNotHandledErr)
        }
        switch GetEventKind(event) {
        case UInt32(kEventHotKeyPressed):
            emit(.trace("carbon-hotkey down"))
            if state.markPressed() {
                emit(.press(source: "carbon-hotkey"))
            }
            return noErr
        case UInt32(kEventHotKeyReleased):
            emit(.trace("carbon-hotkey up"))
            if state.markReleased() {
                emit(.release(source: "carbon-hotkey"))
            }
            return noErr
        default:
            return OSStatus(eventNotHandledErr)
        }
    }
}

let untypeCarbonHotkeyEventHandler: EventHandlerUPP = { _, event, userInfo in
    guard let userInfo else {
        return OSStatus(eventNotHandledErr)
    }
    let monitor = Unmanaged<UntypeCarbonHotkeyMonitor>.fromOpaque(userInfo).takeUnretainedValue()
    return monitor.handle(event: event)
}

enum UntypeHotkeyEvent: Sendable {
    case press(source: String)
    case release(source: String)
    case toggleOperator(OperatorKey, source: String)
    case selectionHotkey(source: String)
    case warning(String)
    /// Every raw down/up of the hotkey a listener sees, before deduplication,
    /// so a release that never arrives can be traced to the listener.
    case trace(String)
}

final class UntypeHotkeySharedState: @unchecked Sendable {
    let lock = NSLock()
    var pressed = false
    var hasReleaseHook = false
    /// A virtual machine or remote desktop is in front: the hotkey is left
    /// to it (an untype running inside it), so a new press is not caught
    /// here. A press already caught still gets its release (FR-107).
    var yielding = false

    func reset() {
        lock.lock()
        pressed = false
        hasReleaseHook = false
        yielding = false
        lock.unlock()
    }

    func setYielding(_ value: Bool) {
        lock.lock()
        yielding = value
        lock.unlock()
    }

    /// True when the hotkey must pass through untouched: yielding, and no
    /// press of untype's own waiting for its release.
    func passesThrough() -> Bool {
        lock.lock()
        defer { lock.unlock() }
        return yielding && !pressed
    }

    func setReleaseHookAvailable(_ available: Bool) {
        lock.lock()
        hasReleaseHook = available
        lock.unlock()
    }

    func releaseHookAvailable() -> Bool {
        lock.lock()
        defer { lock.unlock() }
        return hasReleaseHook
    }

    func isPressed() -> Bool {
        lock.lock()
        defer { lock.unlock() }
        return pressed
    }

    func markPressed() -> Bool {
        lock.lock()
        defer { lock.unlock() }
        guard !pressed else {
            return false
        }
        pressed = true
        return true
    }

    func markReleased() -> Bool {
        lock.lock()
        defer { lock.unlock() }
        guard pressed else {
            return false
        }
        pressed = false
        return true
    }

    func togglePressed() -> Bool {
        lock.lock()
        defer { lock.unlock() }
        pressed.toggle()
        return pressed
    }
}

final class UntypeQuartzHotkeyEventTap {
    let descriptor: UntypeHotkeyDescriptor
    let selectionDescriptor: UntypeHotkeyDescriptor?
    let state: UntypeHotkeySharedState
    let emit: @Sendable (UntypeHotkeyEvent) -> Void
    var eventTap: CFMachPort?
    var runLoopSource: CFRunLoopSource?

    init(
        descriptor: UntypeHotkeyDescriptor,
        selectionDescriptor: UntypeHotkeyDescriptor?,
        state: UntypeHotkeySharedState,
        emit: @escaping @Sendable (UntypeHotkeyEvent) -> Void
    ) {
        self.descriptor = descriptor
        self.selectionDescriptor = selectionDescriptor
        self.state = state
        self.emit = emit
    }

    func start() -> Bool {
        let mask =
            CGEventMask(1 << CGEventType.keyDown.rawValue) |
            CGEventMask(1 << CGEventType.keyUp.rawValue) |
            CGEventMask(1 << CGEventType.flagsChanged.rawValue)
        guard let tap = CGEvent.tapCreate(
            tap: .cgSessionEventTap,
            place: .headInsertEventTap,
            options: .defaultTap,
            eventsOfInterest: mask,
            callback: untypeHotkeyEventTapCallback,
            userInfo: Unmanaged.passUnretained(self).toOpaque()
        ) else {
            return false
        }
        guard let source = CFMachPortCreateRunLoopSource(kCFAllocatorDefault, tap, 0) else {
            CFMachPortInvalidate(tap)
            return false
        }
        eventTap = tap
        runLoopSource = source
        CFRunLoopAddSource(CFRunLoopGetMain(), source, .commonModes)
        CGEvent.tapEnable(tap: tap, enable: true)
        return true
    }

    func stop() {
        if let source = runLoopSource {
            CFRunLoopRemoveSource(CFRunLoopGetMain(), source, .commonModes)
        }
        if let eventTap {
            CFMachPortInvalidate(eventTap)
        }
        runLoopSource = nil
        eventTap = nil
    }

    func handle(type: CGEventType, event: CGEvent) -> Bool {
        if type == .tapDisabledByTimeout || type == .tapDisabledByUserInput {
            if let eventTap {
                CGEvent.tapEnable(tap: eventTap, enable: true)
            }
            emit(.warning("Quartz hotkey event tap was disabled by macOS and was re-enabled. If this repeats, grant Input Monitoring permission to the launching app."))
            return false
        }
        if isUntypeSyntheticKeyboardEvent(event) || state.passesThrough() {
            return false
        }
        if type == .keyDown, descriptor.matches(event), event.getIntegerValueField(.keyboardEventAutorepeat) == 0 {
            emit(.trace("quartz-event-tap down"))
        } else if type == .keyUp || type == .flagsChanged, descriptor.releases(event) {
            emit(.trace("quartz-event-tap \(type == .keyUp ? "up" : "flags")"))
        }
        if type == .keyDown {
            if descriptor.matches(event), event.getIntegerValueField(.keyboardEventAutorepeat) != 0 {
                return true
            }
            if state.isPressed(),
               let key = descriptor.eventKey(event),
               let operatorKey = OperatorKey.hotkeyKey(key)
            {
                emit(.toggleOperator(operatorKey, source: "quartz-event-tap"))
                return true
            }
            if descriptor.matches(event) {
                if state.markPressed() {
                    emit(.press(source: "quartz-event-tap"))
                }
                return true
            }
            if !state.isPressed(), let selectionDescriptor, selectionDescriptor.matches(event) {
                if event.getIntegerValueField(.keyboardEventAutorepeat) == 0 {
                    emit(.selectionHotkey(source: "quartz-event-tap"))
                }
                return true
            }
            return false
        }
        if type == .keyUp || type == .flagsChanged {
            if state.isPressed(), descriptor.releases(event), state.markReleased() {
                emit(.release(source: "quartz-event-tap"))
                return type == .keyUp
            }
            return false
        }
        return false
    }
}

/// Return and Esc caught before the app in front sees them (the overlay
/// never takes the keyboard focus), only while they have a meaning for
/// untype: naming a meeting, or finishing a hands-free dictation turn.
/// Independent of the push-to-talk hotkey monitors; every other key, and
/// any key with a modifier, passes through untouched.
final class UntypeReturnEscapeKeyTap {
    /// `true`: Return or Enter (confirm); `false`: Esc (cancel).
    let onKey: @Sendable (Bool) -> Void
    var eventTap: CFMachPort?
    var runLoopSource: CFRunLoopSource?
    /// Keys whose press was caught, so their release is caught too.
    var caught: Set<Int64> = []
    static let returnKeys: Set<Int64> = [36, 76]
    static let escapeKey: Int64 = 53
    /// Every other key the user presses, and their clicks, as far as they
    /// change what stands before the caret (never swallowed). Set before
    /// `start()`; nil: not watched.
    var onUserKeystroke: (@Sendable (UserKeystroke) -> Void)?
    /// A key that, pressed with a modifier, is untype's own hotkey and not
    /// a key of the user in the field.
    var ignoredShortcutKey: Int64?
    static let backspaceKey: Int64 = 51
    /// Arrows, Home, End, Page Up, Page Down, forward Delete, Tab.
    static let caretKeys: Set<Int64> = [123, 124, 125, 126, 115, 119, 116, 121, 117, 48]

    /// What a key press does to the text before the caret.
    static func keystroke(key: Int64, flags: CGEventFlags, characters: String) -> UserKeystroke? {
        // Control+J is a line feed: the new line of terminal prompts.
        if key == 38, flags.contains(.maskControl), flags.intersection([.maskCommand, .maskAlternate]).isEmpty {
            return .text("\n")
        }
        // Control+W erases the word before the caret in terminal prompts.
        if key == 13, flags.contains(.maskControl), flags.intersection([.maskCommand, .maskAlternate]).isEmpty {
            return .eraseWord
        }
        if !flags.intersection([.maskCommand, .maskControl]).isEmpty || caretKeys.contains(key) {
            return .move
        }
        if key == backspaceKey {
            // Option+Backspace erases the word before the caret.
            return flags.contains(.maskAlternate) ? .eraseWord : .erase
        }
        if returnKeys.contains(key) {
            return .text("\n")
        }
        let printable = characters.filter { !$0.unicodeScalars.contains { $0.properties.generalCategory == .control || (0xF700...0xF8FF).contains($0.value) } }
        return printable.isEmpty ? nil : .text(printable)
    }

    init(onKey: @escaping @Sendable (Bool) -> Void) {
        self.onKey = onKey
    }

    /// False when macOS does not allow the tap: the buttons still work.
    func start() -> Bool {
        if eventTap != nil {
            return true
        }
        var mask = CGEventMask(1 << CGEventType.keyDown.rawValue) | CGEventMask(1 << CGEventType.keyUp.rawValue)
        if onUserKeystroke != nil {
            mask |= CGEventMask(1 << CGEventType.leftMouseDown.rawValue)
        }
        guard let tap = CGEvent.tapCreate(
            tap: .cgSessionEventTap,
            place: .headInsertEventTap,
            options: .defaultTap,
            eventsOfInterest: mask,
            callback: untypeNamingKeyTapCallback,
            userInfo: Unmanaged.passUnretained(self).toOpaque()
        ) else {
            return false
        }
        guard let source = CFMachPortCreateRunLoopSource(kCFAllocatorDefault, tap, 0) else {
            CFMachPortInvalidate(tap)
            return false
        }
        eventTap = tap
        runLoopSource = source
        caught = []
        CFRunLoopAddSource(CFRunLoopGetMain(), source, .commonModes)
        CGEvent.tapEnable(tap: tap, enable: true)
        return true
    }

    func stop() {
        if let source = runLoopSource {
            CFRunLoopRemoveSource(CFRunLoopGetMain(), source, .commonModes)
        }
        if let eventTap {
            CFMachPortInvalidate(eventTap)
        }
        runLoopSource = nil
        eventTap = nil
        caught = []
    }

    /// True when the event is swallowed.
    func handle(type: CGEventType, event: CGEvent) -> Bool {
        if type == .tapDisabledByTimeout || type == .tapDisabledByUserInput {
            if let eventTap {
                CGEvent.tapEnable(tap: eventTap, enable: true)
            }
            return false
        }
        if isUntypeSyntheticKeyboardEvent(event) {
            return false
        }
        if type == .leftMouseDown {
            onUserKeystroke?(.move)
            return false
        }
        let key = event.getIntegerValueField(.keyboardEventKeycode)
        if type == .keyUp {
            return caught.remove(key) != nil
        }
        guard type == .keyDown else {
            return false
        }
        let answers = (Self.returnKeys.contains(key) || key == Self.escapeKey)
            // With a modifier it is some app's shortcut, not an answer.
            && event.flags.intersection([.maskCommand, .maskControl, .maskAlternate, .maskShift]).isEmpty
        guard answers else {
            let isHotkey = key == ignoredShortcutKey
                && !event.flags.intersection([.maskCommand, .maskControl, .maskAlternate]).isEmpty
            if let onUserKeystroke, key != Self.escapeKey, !isHotkey {
                var length = 0
                var units = [UniChar](repeating: 0, count: 8)
                event.keyboardGetUnicodeString(maxStringLength: 8, actualStringLength: &length, unicodeString: &units)
                let characters = String(utf16CodeUnits: units, count: length)
                if let keystroke = Self.keystroke(key: key, flags: event.flags, characters: characters) {
                    onUserKeystroke(keystroke)
                }
            }
            return false
        }
        caught.insert(key)
        if event.getIntegerValueField(.keyboardEventAutorepeat) == 0 {
            onKey(key != Self.escapeKey)
        }
        return true
    }
}

let untypeNamingKeyTapCallback: CGEventTapCallBack = { _, type, event, userInfo in
    guard let userInfo else {
        return Unmanaged.passUnretained(event)
    }
    let tap = Unmanaged<UntypeReturnEscapeKeyTap>.fromOpaque(userInfo).takeUnretainedValue()
    if tap.handle(type: type, event: event) {
        return nil
    }
    return Unmanaged.passUnretained(event)
}

let untypeHotkeyEventTapCallback: CGEventTapCallBack = { _, type, event, userInfo in
    guard let userInfo else {
        return Unmanaged.passUnretained(event)
    }
    let tap = Unmanaged<UntypeQuartzHotkeyEventTap>.fromOpaque(userInfo).takeUnretainedValue()
    if tap.handle(type: type, event: event) {
        return nil
    }
    return Unmanaged.passUnretained(event)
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
