import Foundation
struct D: Decodable { let x: Double }
for t in ["0e0","0E1","-0e1","0e-1","0.0e5","10e1","0.0E+1","-0.0e2"] { print(t, (try? JSONDecoder().decode(D.self, from: Data("{\"x\":\(t)}".utf8)).x) as Any) }
