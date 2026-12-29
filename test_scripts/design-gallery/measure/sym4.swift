import AppKit
for (n, s, w, exp) in [("trash", 12.0, NSFont.Weight.regular, "13.5x15.5"), ("gearshape", 12, .regular, "15x15"), ("key.fill", 12, .regular, "10.5x16.5"), ("gearshape", 15, .semibold, "19.5x19.5"), ("trash", 10, .semibold, "11x13.5"), ("mic.fill", 12, .regular, "12.5x14.5"), ("xmark", 12, .regular, "12.5x11.5"), ("lock.fill", 12, .regular, "11x13.5")] as [(String, CGFloat, NSFont.Weight, String)] {
    let img = NSImage(systemSymbolName: n, accessibilityDescription: nil)!.withSymbolConfiguration(NSImage.SymbolConfiguration(pointSize: s, weight: w, scale: .medium))!
    let c = img.layerContents(forContentsScale: 2)
    var desc = "\(type(of: c))"
    if CFGetTypeID(c as CFTypeRef) == CGImage.typeID { let cg = c as! CGImage; desc = "cg \(Double(cg.width)/2) x \(Double(cg.height)/2)" }
    let rep = img.representations.first!
    let ms = class_copyMethodList(type(of: rep), nil)
    print(n, s, "swiftui", exp, "|", desc)
    if n == "trash" && s == 12 {
        var count: UInt32 = 0
        var cls: AnyClass? = type(of: rep)
        while let k = cls, NSStringFromClass(k) != "NSObject" {
            if let list = class_copyMethodList(k, &count) {
                var names: [String] = []
                for i in 0..<Int(count) { names.append(NSStringFromSelector(method_getName(list[i]))) }
                print(NSStringFromClass(k), names.filter { !$0.contains(":") }.sorted().joined(separator: " "))
            }
            cls = class_getSuperclass(k)
        }
    }
    _ = ms
}
