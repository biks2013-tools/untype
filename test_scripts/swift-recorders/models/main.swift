import Foundation
var r = URLRequest(url: URL(string:"http://127.0.0.1:18977/r")!); r.setValue("untype-updater", forHTTPHeaderField:"User-Agent"); r.cachePolicy = .reloadIgnoringLocalCacheData; r.timeoutInterval = 60
let (_, x) = try await URLSession.shared.data(for: r); print((x as! HTTPURLResponse).statusCode)
