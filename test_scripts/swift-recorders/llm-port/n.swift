import Foundation
for p in ["nolength-cut","cutsse"] { var seen: [String: Int] = [:]
for _ in 0..<40 { var got = ""
  do { let (b, _) = try await URLSession.shared.bytes(from: URL(string: "http://127.0.0.1:18473/\(p)")!); for try await l in b.lines { got += l + "|" } } catch { got += "E" }
  seen[got, default: 0] += 1 }
print(p, seen) }
