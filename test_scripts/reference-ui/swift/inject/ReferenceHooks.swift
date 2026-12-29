import AppKit
import AVFoundation
import CoreGraphics
import Foundation

/// Added to the COPY of UntypeMac by test_scripts/reference-ui/build.sh; not part of the app.
/// The patched sources read these fixed values instead of asking the machine, and take the
/// initial value of some `@State` properties from here so that a scene can open a sheet or
/// select a tab without any keyboard or mouse event.
public enum ReferenceHooks {
    nonisolated(unsafe) public static var flags: Set<String> = []
    nonisolated(unsafe) public static var values: [String: String] = [:]
    /// What `CGPreflightScreenCaptureAccess()` answers in the copy.
    nonisolated(unsafe) public static var screenRecordingGranted = true
    /// What `AXIsProcessTrusted()` answers in the copy.
    nonisolated(unsafe) public static var accessibilityTrusted = true
    /// What `AVCaptureDevice.authorizationStatus(for: .audio)` answers in the copy.
    nonisolated(unsafe) public static var microphone: AVAuthorizationStatus = .authorized
    /// The clock of the animated views (nil: the real clock).
    nonisolated(unsafe) public static var frozenUptime: TimeInterval?
    nonisolated(unsafe) public static var frozenDate: Date?

    public static func uptime() -> TimeInterval { frozenUptime ?? ProcessInfo.processInfo.systemUptime }
    public static func date(_ real: Date) -> Date { frozenDate ?? real }

    public static func flag(_ name: String) -> Bool { flags.contains(name) }
    public static func value(_ name: String, _ fallback: String) -> String { values[name] ?? fallback }

    /// Stands in for `CGEvent.tapCreate`: the reference process never taps events.
    public static func tapCreate(
        tap: CGEventTapLocation, place: CGEventTapPlacement, options: CGEventTapOptions,
        eventsOfInterest: CGEventMask, callback: CGEventTapCallBack, userInfo: UnsafeMutableRawPointer?
    ) -> CFMachPort? {
        FileHandle.standardError.write("REFERENCE-UI: an event tap was asked for and refused\n".data(using: .utf8)!)
        return nil
    }

    /// Stands in for `Process()`: the reference process never starts another program.
    public static func forbiddenProcess() -> Process {
        fatalError("REFERENCE-UI: the scene tried to start a process")
    }
}
