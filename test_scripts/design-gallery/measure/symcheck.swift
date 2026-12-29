import AppKit
let names = try! String(contentsOfFile: "candidates.txt", encoding: .utf8).split(separator: "\n").map(String.init)
for n in names where NSImage(systemSymbolName: n, accessibilityDescription: nil) != nil { print(n) }
