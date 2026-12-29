import Foundation
func j(_ s: String) -> String { String(data: try! JSONSerialization.data(withJSONObject:[s], options:[.withoutEscapingSlashes]), encoding:.utf8)! }
for n in ["a.pdf","a.","a",".pdf","..pdf","a.b.PDF","a.p df","a.π","a.pdf/","a..","a.tar.gz","a.x\u{301}","a.pd\nf","a.p-d","a.é","a .pdf","a.\u{200b}x","a.b:c","dir.x/a","..","."] {
  let u = URL(fileURLWithPath: "/nowhere/"+n)
  print(j(n), j(u.pathExtension), j((n as NSString).pathExtension), j(NSURL(fileURLWithPath: "/nowhere/"+n).pathExtension ?? "nil"), j(u.lastPathComponent))
}
print(j(URL(fileURLWithPath:"/").lastPathComponent))
let t = FileManager.default.temporaryDirectory.appendingPathComponent("pr\(getpid())"); try! FileManager.default.createDirectory(at:t, withIntermediateDirectories:true)
let plain = t.appendingPathComponent("plain"); try! Data("hello".utf8).write(to: plain)
let bad = t.appendingPathComponent("badx"); try! Data("hello".utf8).write(to: bad); try! FileManager.default.setAttributes([.posixPermissions:0o755], ofItemAtPath: bad.path)
let good = t.appendingPathComponent("good"); try! Data("#!/bin/sh\necho hi\n".utf8).write(to: good); try! FileManager.default.setAttributes([.posixPermissions:0o755], ofItemAtPath: good.path)
let badint = t.appendingPathComponent("badint"); try! Data("#!/nope/sh\necho hi\n".utf8).write(to: badint); try! FileManager.default.setAttributes([.posixPermissions:0o755], ofItemAtPath: badint.path)
func launch(_ u: URL, cwd: URL? = nil) { let p = Process(); p.executableURL = u; if let cwd { p.currentDirectoryURL = cwd }; p.standardOutput = FileHandle.nullDevice; p.standardError = FileHandle.nullDevice
 do { try p.run(); p.waitUntilExit(); print(u.lastPathComponent, "ran", p.terminationStatus) } catch { print(u.lastPathComponent, j(error.localizedDescription), (error as NSError).domain, (error as NSError).code) } }
launch(t.appendingPathComponent("none")); launch(plain); launch(bad); launch(badint); launch(t); launch(good, cwd: t.appendingPathComponent("nodir")); launch(good, cwd: plain)
let p = Process(); p.executableURL = URL(fileURLWithPath:"/bin/sh"); p.arguments = ["-c","ps -o pgid= -p $$; echo pid $$"]; print("mypgid", getpgrp()); try! p.run(); p.waitUntilExit()
let k = Process(); k.executableURL = URL(fileURLWithPath:"/bin/sh"); k.arguments = ["-c","kill -9 $$"]; try! k.run(); k.waitUntilExit(); print("killed", k.terminationStatus)
let g = "1a\u{301} (12)\n"; print(g.range(of:#" \(\d+\)$"#, options:.regularExpression).map{j(String(g[$0]))} ?? "nil")
print(Int("+5") as Any, Int("٣") as Any)
