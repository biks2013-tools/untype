import Foundation
struct D: Decodable { let x: Double }
for t in ["1e-400","1e-310","4.9e-324","2e-324","0e5","0.0e-400","-0.0","-0","1e308","1e309","1.7976931348623157e308","0.1e1","123456789012345678901234567890","373.11115210708124","1E5","1e+5","01","1.","-1e-400"] {
  print(t, (try? JSONDecoder().decode(D.self, from: Data("{\"x\":\(t)}".utf8)).x).map{"\($0)"} ?? "nil")
}
struct E: Decodable { let y: Int }
for t in ["{\"y\":1,\"x\":1e999}","{\"y\":1,\"x\":1e-400}"] { print(t, (try? JSONDecoder().decode(E.self, from: Data(t.utf8)).y) as Any) }
