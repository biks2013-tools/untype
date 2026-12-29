import Foundation
for u in ["https:/chat/completions", "https://:80/p", "/chat/completions", "https:///p", "http://127.0.0.1:99999/", "://e.com/p", "", "HTTP://127.0.0.1:1/", "mailto:x"] {
  guard let url = URL(string: u) else { print(u, "nil"); continue }
  do { _ = try await URLSession.shared.data(for: URLRequest(url: url, timeoutInterval: 3)); print(u, "ok") } catch { print(u, (error as! URLError).code.rawValue, error.localizedDescription) }
}
