// Swift counterpart of crates/untype/examples/design_gallery.rs (stage U1a).
// Builds the gallery described by design_gallery.spec from the REAL UntypeDesignSystem.swift.
// Env: GALLERY_SPEC=<path> GALLERY_APPEARANCE=light|dark GALLERY_SECONDS=n GALLERY_PRESS=<cell index>
import AppKit
import SwiftUI

struct Cell { var index: Int; var x: CGFloat; var y: CGFloat; var w: CGFloat; var h: CGFloat; var kind: String; var args: [String] }

func loadSpec() -> ([Cell], CGSize) {
    let path = ProcessInfo.processInfo.environment["GALLERY_SPEC"]!
    let text = try! String(contentsOfFile: path, encoding: .utf8)
    var cells: [Cell] = []
    var y: CGFloat = 0, x: CGFloat = 0, rowH: CGFloat = 0, maxW: CGFloat = 0
    for line in text.split(separator: "\n") {
        if line.hasPrefix("#") { continue }
        if line.hasPrefix("row ") {
            y += rowH; x = 0
            rowH = CGFloat(Double(line.dropFirst(4))!)
        } else if line.hasPrefix("cell ") {
            let rest = line.dropFirst(5)
            let sp = rest.firstIndex(of: " ")!
            let w = CGFloat(Double(rest[..<sp])!)
            let parts = rest[rest.index(after: sp)...].split(separator: "|", omittingEmptySubsequences: false).map(String.init)
            cells.append(Cell(index: cells.count, x: x, y: y, w: w, h: rowH, kind: parts[0], args: Array(parts.dropFirst())))
            x += w; maxW = max(maxW, x)
        }
    }
    return (cells, CGSize(width: 1280, height: y + rowH))
}

func namedColor(_ name: String) -> Color {
    switch name {
    case "amber": return UntypeDesignTokens.accentAmber
    case "amberStrong": return UntypeDesignTokens.accentAmberStrong
    case "recordingRed": return UntypeDesignTokens.recordingRed
    case "recordingRedDeep": return UntypeDesignTokens.recordingRedDeep
    case "successGreen": return UntypeDesignTokens.successGreen
    case "warnGold": return UntypeDesignTokens.warnGold
    case "toneOff": return Color.secondary.opacity(0.55)
    case "primary": return Color.primary
    case "secondary": return Color.secondary
    case "accent": return Color.accentColor
    case "red": return Color.red
    case "orange": return Color.orange
    case "windowBackground": return Color(nsColor: .windowBackgroundColor)
    case "textBackground": return Color(nsColor: .textBackgroundColor)
    case "white": return Color.white
    case "black": return Color.black
    case "primary04": return Color.primary.opacity(0.04)
    case "primary06": return Color.primary.opacity(0.06)
    case "primary10": return Color.primary.opacity(0.10)
    case "white20": return Color.white.opacity(0.20)
    case "separator": return Color(nsColor: .separatorColor)
    default: fatalError("colour \(name)")
    }
}

func tone(_ name: String) -> UntypeStatusTone {
    switch name {
    case "ok": return .ok
    case "warn": return .warn
    case "recording": return .recording
    case "accent": return .accent
    default: return .off
    }
}

func weight(_ name: String) -> Font.Weight {
    switch name {
    case "regular": return .regular
    case "medium": return .medium
    case "semibold": return .semibold
    case "bold": return .bold
    case "heavy": return .heavy
    default: fatalError("weight \(name)")
    }
}

func design(_ name: String) -> Font.Design {
    switch name {
    case "rounded": return .rounded
    case "monospaced": return .monospaced
    default: return .default
    }
}

func textStyle(_ name: String) -> Font {
    switch name {
    case "body": return .body
    case "callout": return .callout
    case "caption": return .caption
    case "caption2": return .caption2
    case "headline": return .headline
    case "caption2.semibold": return .caption2.weight(.semibold)
    case "caption.medium": return .caption.weight(.medium)
    case "callout.semibold": return .callout.weight(.semibold)
    default: fatalError("style \(name)")
    }
}

struct FrameKey: PreferenceKey {
    static let defaultValue: [Int: CGRect] = [:]
    static func reduce(value: inout [Int: CGRect], nextValue: () -> [Int: CGRect]) { value.merge(nextValue()) { $1 } }
}

struct CellView: View {
    var cell: Cell

    @ViewBuilder var content: some View {
        let a = cell.args
        switch cell.kind {
        case "color":
            if a[0] == "tertiary" { Rectangle().fill(.tertiary).frame(width: 32, height: 20) }
            else if a[0] == "quaternary" { Rectangle().fill(.quaternary).frame(width: 32, height: 20) }
            else { Rectangle().fill(namedColor(a[0])).frame(width: 32, height: 20) }
        case "shape":
            RoundedRectangle(cornerRadius: CGFloat(Double(a[0])!), style: a[1] == "continuous" ? .continuous : .circular)
                .fill(Color.primary.opacity(0.10))
                .frame(width: 64, height: 40)
                .overlay(RoundedRectangle(cornerRadius: CGFloat(Double(a[0])!), style: a[1] == "continuous" ? .continuous : .circular).strokeBorder(Color.primary.opacity(0.45)))
        case "brand":
            UntypeBrandMark(size: CGFloat(Double(a[0])!))
        case "dot":
            UntypeStatusDot(tone: tone(a[0]), size: CGFloat(Double(a[1])!))
        case "pill":
            UntypeStatusPill(symbol: a[0], label: a[1], value: a[2], tone: tone(a[3]))
        case "chip":
            UntypeOperatorChip(letter: a[0], label: a[1], isOn: a[2] == "1", isRecording: a[3] == "1", isCompact: a[4] == "1", showsLabel: a[5] == "1", action: {})
                .disabled(a[6] == "disabled")
        case "record":
            UntypeRecordButton(isRecording: a[0] == "1", action: {})
                .disabled(a[1] == "disabled")
        case "wave":
            UntypeWaveformView(isActive: a[0] == "1", barCount: Int(a[1])!, height: CGFloat(Double(a[2])!), seed: Int(a[3])!)
        case "kbd":
            UntypeKbd(a[0])
        case "header":
            UntypeSectionHeader(a[0])
        case "style":
            Text(a[1]).font(textStyle(a[0]))
        case "text":
            Text(a[3]).font(.system(size: CGFloat(Double(a[2])!), weight: weight(a[1]), design: design(a[0])))
        case "symbol":
            Image(systemName: a[0]).font(.system(size: CGFloat(Double(a[1])!), weight: weight(a[2]))).foregroundStyle(namedColor(a[3]))
        case "symbolstyle":
            Image(systemName: a[0]).font(textStyle(a[1])).foregroundStyle(namedColor(a[2]))
        case "label":
            Label(a[0], systemImage: a[1]).font(textStyle(a[2]))
        case "mattext":
            Text("Material text").font(.system(size: 12))
                .foregroundStyle(a[1] == "primary" ? AnyShapeStyle(.primary) : a[1] == "secondary" ? AnyShapeStyle(.secondary) : a[1] == "tertiary" ? AnyShapeStyle(.tertiary) : AnyShapeStyle(.quaternary))
                .padding(.horizontal, 10).padding(.vertical, 5)
                .background(a[0] == "thin" ? Material.thinMaterial : Material.regularMaterial, in: Capsule(style: .continuous))
        case "material":
            ZStack {
                switch a[2] {
                case "amber": UntypeDesignTokens.accentAmber
                case "stripes":
                    HStack(spacing: 0) { ForEach(0..<8, id: \.self) { i in (i % 2 == 0 ? UntypeDesignTokens.recordingRed : UntypeDesignTokens.successGreen) } }
                default: Color.clear
                }
                Group {
                    if a[1] == "capsule" {
                        Text("Material").font(.system(size: 12)).padding(.horizontal, 10).padding(.vertical, 5)
                            .background(a[0] == "thin" ? Material.thinMaterial : Material.regularMaterial, in: Capsule(style: .continuous))
                    } else {
                        Text("Material").font(.system(size: 12)).padding(.horizontal, 10).padding(.vertical, 5)
                            .background(a[0] == "thin" ? Material.thinMaterial : Material.regularMaterial, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                    }
                }
            }
            .frame(width: 96, height: 40)
        default:
            Text("?\(cell.kind)")
        }
    }

    var body: some View {
        content
            .background(GeometryReader { g in Color.clear.preference(key: FrameKey.self, value: [cell.index: g.frame(in: .named("gallery"))]) })
            .padding(.leading, 16).padding(.top, 16)
            .frame(width: cell.w, height: cell.h, alignment: .topLeading)
    }
}

let tableSizes: [CGFloat] = [6.5, 7, 7.5, 9, 9.5, 10, 11, 11.5, 12, 13, 14, 15, 16, 18, 20, 22]
let tableWeights: [(String, Font.Weight)] = [("regular", .regular), ("medium", .medium), ("semibold", .semibold), ("bold", .bold), ("heavy", .heavy)]

struct SizeKey: PreferenceKey {
    static let defaultValue: [Int: CGSize] = [:]
    static func reduce(value: inout [Int: CGSize], nextValue: () -> [Int: CGSize]) { value.merge(nextValue()) { $1 } }
}

/// Lays out (hidden) every symbol at every size and weight and writes the frames SwiftUI gives them
/// as a Rust table (half-points), for crates/untype/src/design/sf_symbol_table.rs.
struct SymbolTableView: View {
    var names: [String]
    var out: String
    var body: some View {
        let per = tableSizes.count * tableWeights.count
        ZStack(alignment: .topLeading) {
            ForEach(0..<names.count, id: \.self) { n in
                ForEach(0..<per, id: \.self) { k in
                    Image(systemName: names[n])
                        .font(.system(size: tableSizes[k / tableWeights.count], weight: tableWeights[k % tableWeights.count].1))
                        .background(GeometryReader { g in Color.clear.preference(key: SizeKey.self, value: [n * per + k: g.size]) })
                }
            }
        }
        .hidden()
        .onPreferenceChange(SizeKey.self) { sizes in
            guard sizes.count == names.count * per else { return }
            var text = "//! Generated by the Swift design gallery (`GALLERY_SYMBOL_TABLE=<this file>`), do not edit.\n"
            text += "//! The frame SwiftUI gives `Image(systemName:).font(.system(size:weight:))` on macOS \(ProcessInfo.processInfo.operatingSystemVersionString), display scale 2,\n"
            text += "//! in half-points `[width * 2, height * 2]`; index = size index * \(tableWeights.count) + weight index.\n\n"
            text += "pub(crate) const SIZES: [f32; \(tableSizes.count)] = [" + tableSizes.map { "\(Double($0))" }.joined(separator: ", ") + "];\n"
            text += "pub(crate) const WEIGHTS: [&str; \(tableWeights.count)] = [" + tableWeights.map { "\"\($0.0)\"" }.joined(separator: ", ") + "];\n\n"
            text += "#[rustfmt::skip]\npub(crate) static TABLE: &[(&str, [[u8; 2]; \(per)])] = &[\n"
            for n in 0..<names.count {
                text += "    (\"\(names[n])\", [" + (0..<per).map { k in let z = sizes[n * per + k]!; return "[\(Int((z.width * 2).rounded())),\(Int((z.height * 2).rounded()))]" }.joined(separator: ",") + "]),\n"
            }
            text += "];\n"
            try! text.write(toFile: out, atomically: true, encoding: .utf8)
            print("SYMBOL_TABLE written \(names.count) symbols"); fflush(stdout)
        }
    }
}

struct GalleryView: View {
    var cells: [Cell]
    var size: CGSize
    var body: some View {
        ZStack(alignment: .topLeading) {
            Color(nsColor: .windowBackgroundColor)
            ForEach(cells, id: \.index) { cell in
                CellView(cell: cell).offset(x: cell.x, y: cell.y)
            }
            if let out = ProcessInfo.processInfo.environment["GALLERY_SYMBOL_TABLE"], let list = ProcessInfo.processInfo.environment["GALLERY_SYMBOL_NAMES"] {
                SymbolTableView(names: try! String(contentsOfFile: list, encoding: .utf8).split(separator: "\n").map(String.init), out: out)
            }
        }
        .frame(width: size.width, height: size.height, alignment: .topLeading)
        .coordinateSpace(name: "gallery")
        .onPreferenceChange(FrameKey.self) { frames in
            for (i, r) in frames.sorted(by: { $0.key < $1.key }) {
                print(String(format: "FRAME %d %@ %.2f %.2f %.2f %.2f", i, cells[i].kind, r.minX - cells[i].x, r.minY - cells[i].y, r.width, r.height))
            }
            fflush(stdout)
        }
    }
}

final class Delegate: NSObject, NSApplicationDelegate {
    var window: NSWindow!
    func applicationDidFinishLaunching(_ notification: Notification) {
        let env = ProcessInfo.processInfo.environment
        if let a = env["GALLERY_APPEARANCE"] {
            NSApp.appearance = NSAppearance(named: a == "dark" ? .darkAqua : .aqua)
        }
        let (cells, size) = loadSpec()
        window = NSWindow(contentRect: NSRect(origin: .zero, size: size), styleMask: [.titled, .closable], backing: .buffered, defer: false)
        window.title = "untype design gallery (Swift)"
        window.contentView = NSHostingView(rootView: GalleryView(cells: cells, size: size))
        window.setFrameTopLeftPoint(NSPoint(x: 40, y: (NSScreen.main?.visibleFrame.maxY ?? 1400) - 10))
        window.orderFrontRegardless()
        print("WINDOW \(window.windowNumber) content \(Int(size.width))x\(Int(size.height)) scale \(window.backingScaleFactor)")
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) { [self] in
            let ap = window.contentView!.effectiveAppearance
            print("APPEARANCE \(ap.name.rawValue) best \(String(describing: ap.bestMatch(from: [.aqua, .darkAqua]))) key \(window.isKeyWindow) main \(window.isMainWindow)")
            let all: [(String, NSColor)] = [("labelColor", .labelColor), ("secondaryLabelColor", .secondaryLabelColor), ("tertiaryLabelColor", .tertiaryLabelColor), ("quaternaryLabelColor", .quaternaryLabelColor), ("windowBackgroundColor", .windowBackgroundColor), ("textBackgroundColor", .textBackgroundColor), ("controlBackgroundColor", .controlBackgroundColor), ("separatorColor", .separatorColor), ("controlAccentColor", .controlAccentColor), ("selectedContentBackgroundColor", .selectedContentBackgroundColor), ("unemphasizedSelectedContentBackgroundColor", .unemphasizedSelectedContentBackgroundColor), ("selectedTextBackgroundColor", .selectedTextBackgroundColor), ("placeholderTextColor", .placeholderTextColor), ("disabledControlTextColor", .disabledControlTextColor), ("keyboardFocusIndicatorColor", .keyboardFocusIndicatorColor), ("linkColor", .linkColor), ("systemRedColor", .systemRed), ("systemOrangeColor", .systemOrange), ("systemYellowColor", .systemYellow), ("systemGreenColor", .systemGreen), ("systemBlueColor", .systemBlue), ("systemGrayColor", .systemGray)]
            for (label, appearance) in [("view", ap), ("app", NSApp.effectiveAppearance), ("named-aqua", NSAppearance(named: .aqua)!), ("named-dark", NSAppearance(named: .darkAqua)!)] {
                appearance.performAsCurrentDrawingAppearance {
                    for (n, c) in all {
                        let s = c.usingColorSpace(.sRGB)!
                        print(String(format: "RESOLVED %@ %@ %.4f %.4f %.4f %.4f", label, n, s.redComponent, s.greenComponent, s.blueComponent, s.alphaComponent))
                    }
                }
            }
            fflush(stdout)
        }
        fflush(stdout)
        if let press = env["GALLERY_PRESS"].flatMap({ Int($0) }) {
            let cell = cells[press]
            DispatchQueue.main.asyncAfter(deadline: .now() + 1.0) { [self] in
                // An in-process mouse-down delivered straight to this window (nothing is posted to the system).
                let p = NSPoint(x: cell.x + 16 + 14, y: size.height - (cell.y + 16 + 10))
                if let e = NSEvent.mouseEvent(with: .leftMouseDown, location: p, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 1) {
                    window.sendEvent(e)
                    print("PRESSED \(press)"); fflush(stdout)
                }
            }
        }
        if let s = env["GALLERY_SECONDS"].flatMap({ Double($0) }) {
            DispatchQueue.main.asyncAfter(deadline: .now() + s) { NSApp.terminate(nil) }
        }
    }
}

let app = NSApplication.shared
let delegate = Delegate()
app.delegate = delegate
app.setActivationPolicy(.accessory)
app.run()
