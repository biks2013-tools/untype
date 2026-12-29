import Foundation
for v in ["é", "aéb", "aκb", "a\u{1}b", "a\tb", "a\u{7f}b", "a\u{0}b", " lead ", "Bearer κ"] {
var q = URLRequest(url: URL(string: "http://127.0.0.1:18473/empty")!)
q.setValue(v, forHTTPHeaderField:"x-api-key")
do { _ = try await URLSession.shared.data(for: q) } catch { print(v, error.localizedDescription) } }
