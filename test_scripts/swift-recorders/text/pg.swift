import Foundation
let p = Process(); p.executableURL = URL(fileURLWithPath: "/bin/sh"); p.arguments = ["-c","ps -o pid,pgid,stat -p $$ -p \(getpid()); trap; kill -TERM $$"]
try p.run(); p.waitUntilExit(); print(p.terminationStatus, p.terminationReason.rawValue)
