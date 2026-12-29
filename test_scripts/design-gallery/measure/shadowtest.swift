import SwiftUI
import AppKit
let amber = Color(.sRGB, red: 0.961, green: 0.639, blue: 0.259, opacity: 1)
struct Probe: View {
    var body: some View {
        HStack(spacing: 40) {
            Capsule().fill(amber.opacity(0.5)).frame(width: 100, height: 30)                                                           // A: translucent, no shadow
            Capsule().fill(amber.opacity(0.5)).frame(width: 100, height: 30).shadow(color: amber.opacity(0.45), radius: 10, x: 0, y: 5) // B: translucent fill with shadow
            Capsule().fill(amber).frame(width: 100, height: 30).shadow(color: amber.opacity(0.45), radius: 10, x: 0, y: 5).opacity(0.5) // C: opacity outside the shadow
            Capsule().fill(amber).frame(width: 100, height: 30).opacity(0.5).shadow(color: amber.opacity(0.45), radius: 10, x: 0, y: 5) // D: opacity inside
            Button(action: {}) { Capsule().fill(amber).frame(width: 100, height: 30).shadow(color: amber.opacity(0.45), radius: 10, x: 0, y: 5) }.buttonStyle(.plain).disabled(true) // E
            Circle().fill(amber).frame(width: 30, height: 30).overlay(Circle().stroke(amber.opacity(0.25), lineWidth: 14)).shadow(color: amber.opacity(0.55), radius: 20) // F: dot enlarged
            Circle().fill(amber).frame(width: 30, height: 30).overlay(Circle().stroke(amber.opacity(0.25), lineWidth: 14)) // G
        }.padding(40).background(Color(.sRGB, red: 236/255, green: 236/255, blue: 236/255, opacity: 1))
    }
}
let app = NSApplication.shared
app.setActivationPolicy(.accessory)
let h = NSHostingView(rootView: Probe())
let size = h.fittingSize
let w = NSWindow(contentRect: NSRect(x: 100, y: 100, width: size.width, height: size.height), styleMask: [.titled], backing: .buffered, defer: false)
w.contentView = h
w.orderFrontRegardless()
print("WINDOW", w.windowNumber, size)
fflush(stdout)
DispatchQueue.main.asyncAfter(deadline: .now() + 4) { exit(0) }
app.run()
