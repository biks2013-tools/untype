import Foundation
setenv("TZ", "UTC", 1); NSTimeZone.resetSystemTimeZone()
let fm = FileManager.default
// [folders and files made, folder renamed, title]
let S: [([String], String, String)] = [
 (["recording-2026-11-11-14-30/recording-2026-11-11-14-30.transcript.txt", "Budget-recording-2026-11-11-14-30/x"], "recording-2026-11-11-14-30", "Budget"),
 (["2026-11-11 14.30/transcript.txt", "Budget-recording-2026-11-11-14-30/x", "Budget-recording-2026-11-11-14-30 (2)/x"], "2026-11-11 14.30", "Budget"),
 (["Budget-recording-2026-11-11-14-30/Budget-recording-2026-11-11-14-30.txt"], "Budget-recording-2026-11-11-14-30", "Budget"),
 (["Budget-recording-2026-11-11-14-30/transcript.txt"], "Budget-recording-2026-11-11-14-30", "Budget"),
 (["Notes/a.md"], "Notes", "Σύνοψη · Μαρία"),
 (["Notes/transcript.txt", "Notes/Notes.txt"], "Notes", "New"),
 (["Notes/transcript.txt"], "Notes", " // "),
 (["2026-11-11 14.30 – Old/2026-11-11 14.30 – Old.txt", "2026-11-11 14.30 – Old/transcript.original.txt"], "2026-11-11 14.30 – Old", "New: one"),
 (["a-recording-2026-11-11-14-30/recording-b.transcript.txt", "a-recording-2026-11-11-14-30/recording-a.transcript.txt", "a-recording-2026-11-11-14-30/recording-a.transcript.original.txt", "a-recording-2026-11-11-14-30/recording-Z.transcript.txt"], "a-recording-2026-11-11-14-30", "Q1"),
 (["other/x"], "missing-recording-2026-11-11-14-30", "Q1"),
]
var out: [Any] = []
for (made, folder, title) in S {
  let root = fm.temporaryDirectory.appendingPathComponent("untype-ren-\(UUID().uuidString)")
  for m in made { let u = root.appendingPathComponent(m); try! fm.createDirectory(at: u.deletingLastPathComponent(), withIntermediateDirectories: true); try! m.write(to: u, atomically: true, encoding: .utf8) }
  let u = root.appendingPathComponent(folder)
  let main = MeetingNaming.mainTranscript(in: u).lastPathComponent; let orig = MeetingNaming.originalTranscript(in: u)?.lastPathComponent
  var res = "", err = ""
  do { res = try MeetingNaming.rename(folder: u, title: title).lastPathComponent } catch { err = error.localizedDescription.replacingOccurrences(of: root.lastPathComponent, with: "ROOT") }
  let after = (try! fm.subpathsOfDirectory(atPath: root.path)).filter { $0.contains("/") }.sorted()
  out.append(["made": made, "folder": folder, "title": title, "main": main, "original": orig ?? NSNull(), "result": res, "error": err, "after": after.map { [$0, try! String(contentsOf: root.appendingPathComponent($0), encoding: .utf8)] }] as [String: Any])
  try? fm.removeItem(at: root)
}
try! JSONSerialization.data(withJSONObject: out, options: [.sortedKeys, .withoutEscapingSlashes, .prettyPrinted]).write(to: URL(fileURLWithPath: CommandLine.arguments[1]))
