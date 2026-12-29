import Foundation
var ranges: [[Int]] = []; var st = -1
for v in 0...0x110000 { var on = false; if v < 0x110000, let u = Unicode.Scalar(UInt32(v)) { on = u.properties.generalCategory != .unassigned }; if on, st < 0 { st = v } else if !on, st >= 0 { ranges.append([st, v - 1]); st = -1 } }
let p = CommandLine.arguments[1]
var o = try JSONSerialization.jsonObject(with: Data(contentsOf: URL(fileURLWithPath: p))) as! [String: Any]
o["assignedRanges"] = ranges
try JSONSerialization.data(withJSONObject: o, options: [.sortedKeys, .withoutEscapingSlashes]).write(to: URL(fileURLWithPath: p))
print(ranges.count)
