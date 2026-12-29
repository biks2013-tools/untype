import AppKit
func drawn(_ c: NSColor, _ name: NSAppearance.Name) -> String {
    let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: 4, pixelsHigh: 4, bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    NSAppearance(named: name)!.performAsCurrentDrawingAppearance {
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
        c.setFill(); NSRect(x: 0, y: 0, width: 4, height: 4).fill(using: .copy)
        NSGraphicsContext.restoreGraphicsState()
    }
    let p = rep.bitmapData!
    return "\(p[0]) \(p[1]) \(p[2]) \(p[3])"
}
for (n, c) in [("windowBackgroundColor", NSColor.windowBackgroundColor), ("controlBackgroundColor", .controlBackgroundColor), ("textBackgroundColor", .textBackgroundColor), ("underPageBackgroundColor", .underPageBackgroundColor), ("controlColor", .controlColor), ("labelColor", .labelColor), ("controlAccentColor", .controlAccentColor), ("selectedContentBackgroundColor", .selectedContentBackgroundColor), ("unemphasizedSelectedContentBackgroundColor", .unemphasizedSelectedContentBackgroundColor)] {
    print(n, "light:", drawn(c, .aqua), "dark:", drawn(c, .darkAqua), "type", c.type.rawValue, c.type == .catalog ? "\(c.catalogNameComponent)/\(c.colorNameComponent)" : "")
}
let w = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 100, height: 100), styleMask: [.titled], backing: .buffered, defer: true)
print("NSWindow.backgroundColor:", w.backgroundColor as Any, "isOpaque", w.isOpaque)
