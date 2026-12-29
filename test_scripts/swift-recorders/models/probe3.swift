import Foundation
final class P: @unchecked Sendable { let process = Process(); let input = Pipe(); let output = Pipe()
 init(_ log: String) throws { process.executableURL = URL(fileURLWithPath:"/bin/sh"); process.arguments = ["-c", "trap '' PIPE; cat >/dev/null; for i in 1 2 3 4; do sleep 0.3; if echo hi$i 2>/dev/null; then echo ok >> \(log); else echo epipe >> \(log); fi; done"]
  process.standardInput = input; process.standardOutput = output
  output.fileHandleForReading.readabilityHandler = { [weak self] h in let d = h.availableData; guard self != nil, !d.isEmpty else { print("nil/empty", d.count); return }; print("got") }
  process.terminationHandler = { [weak self] _ in print("exit", self == nil) }
  try process.run() }
 func stop() { try? input.fileHandleForWriting.close() }
 deinit { print("deinit") } }
var p: P? = try P(CommandLine.arguments[1]); sleep(1); p?.stop(); p = nil; sleep(3)
