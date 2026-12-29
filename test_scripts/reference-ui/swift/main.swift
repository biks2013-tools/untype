// ReferenceUI: shows one real view of the untype Mac app, in its real window configuration and
// with a scripted model state, so that it can be captured as the reference for the GPUI rebuild.
// Usage: ReferenceUI <scene> --appearance light|dark --seconds n [--size WxH]
//        ReferenceUI --list
// --dump-views <file> writes the NSView tree of every shown window at capture time.
// It is built from a patched COPY of the Swift sources (see ../README.md); it never starts the
// app: no hotkey monitor, no event tap, no microphone, no screen capture, no network.
import AppKit
import SwiftUI
import UntypeCore
@testable import UntypeMac

var arguments = Array(CommandLine.arguments.dropFirst())
if arguments.first == "--list" {
    for scene in Scenes.all { print("\(scene.name)\t\(scene.summary)") }
    exit(0)
}
guard let sceneName = arguments.first, let scene = Scenes.all.first(where: { $0.name == sceneName }) else {
    FileHandle.standardError.write("usage: ReferenceUI <scene> --appearance light|dark --seconds n [--size WxH] [--dump-views file] | --list\n".data(using: .utf8)!)
    exit(2)
}
arguments.removeFirst()
var appearanceName = "light"
var seconds = 4.0
var size: NSSize?
var dumpViews: String?
var index = 0
while index < arguments.count {
    let flag = arguments[index]
    let value = index + 1 < arguments.count ? arguments[index + 1] : ""
    switch flag {
    case "--appearance": appearanceName = value
    case "--seconds": seconds = Double(value) ?? seconds
    case "--dump-views": dumpViews = value
    case "--size":
        let parts = value.split(separator: "x").compactMap { Double($0) }
        if parts.count == 2 { size = NSSize(width: parts[0], height: parts[1]) }
    default:
        FileHandle.standardError.write("unknown option \(flag)\n".data(using: .utf8)!)
        exit(2)
    }
    index += 2
}
guard appearanceName == "light" || appearanceName == "dark" else {
    FileHandle.standardError.write("--appearance is light or dark\n".data(using: .utf8)!)
    exit(2)
}
// Never the real files of untype: the scripts start this with a temporary home.
let home = FileManager.default.homeDirectoryForCurrentUser.path
guard ProcessInfo.processInfo.environment["CFFIXED_USER_HOME"] == home, Bundle.main.bundleIdentifier == nil else {
    FileHandle.standardError.write("ReferenceUI runs only with CFFIXED_USER_HOME set to a temporary home and without a bundle (use run_scene.sh)\n".data(using: .utf8)!)
    exit(2)
}

MainActor.assumeIsolated {
    let app = NSApplication.shared
    // The preferences of this bundle-less process (domain "ReferenceUI") start empty and are
    // removed again at the end: nothing a scene stores survives it.
    UserDefaults.standard.removePersistentDomain(forName: ProcessInfo.processInfo.processName)
    app.setActivationPolicy(.accessory)   // as the app (NativeUntypeUILauncher.swift:39)
    app.appearance = NSAppearance(named: appearanceName == "dark" ? .darkAqua : .aqua)
    let harness = Harness(scene: scene, appearance: appearanceName, seconds: seconds, size: size)
    harness.dumpViewsPath = dumpViews
    Harness.shared = harness
    DispatchQueue.main.async {
        MainActor.assumeIsolated { harness.start() }
    }
    app.run()
}
