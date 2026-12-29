import Foundation
func cal(_ z: String) -> Calendar { var c = Calendar(identifier: .gregorian); c.timeZone = TimeZone(identifier: z)!; return c }
let c = cal("Europe/Athens")
let u = cal("UTC")
for n in ["2026-01-31-10-10","2026-01-32-10-10","2026-04-31-10-10","2026-01-11-25-10","2026-01-11-24-59","2026-01-11-30-10","2026-12-31-24-00","2026-03-29-03-30\u{301}","2026-11-11-10-1٣","２０２６-११-11-10-10","2026-11-11-10-1\u{1D7D1}","2026-11-11-10-1\u{200d}","2026-11-11-10-10\u{fe0f}","2026-1٣-11-10-10","1582-10-15-00-00","1582-10-04-00-00","2026-02-29-00-00","2026-02-31-00-00"] {
 let d = MeetingNaming.date(of: "recording-" + n, calendar: c); let e = MeetingNaming.date(of: n.prefix(10) + " " + n.dropFirst(11).replacingOccurrences(of: "-", with: "."), calendar: c)
 print(n, d.map { MeetingFileNames(start: $0, calendar: c).stem } ?? "nil", e.map { MeetingFileNames(start: $0, calendar: c).stem } ?? "nil")
}
// every decimal digit: does the formatter read it, and as what?
var bad: [String] = []; var good = 0
for v in UInt32(0x80)...0x1FFFF { guard let s = Unicode.Scalar(v), s.properties.generalCategory == .decimalNumber else { continue }
 let n = "recording-2026-11-11-10-1\(s)"
 let want = Int(s.properties.numericValue!)
 let st = MeetingNaming.stem(of: n)
 let d = MeetingNaming.date(of: n, calendar: u).map { u.component(.minute, from: $0) }
 if d == 10 + want { good += 1 } else { bad.append("\(String(v, radix: 16)):\(st != nil):\(d ?? -1)") } }
print("digits good", good, "bad", bad.count, bad.prefix(400).joined(separator: " "))
for (z, a, b) in [("Pacific/Apia","2011-12-29-10-10","2011-12-31-10-10"),("Pacific/Apia","2011-12-28-10-10","2011-12-31-10-10"),("Asia/Beirut","2026-03-29-10-00","2026-03-31-10-00"),("Asia/Beirut","2026-03-29-10-00","2026-04-01-10-00")] { let c = cal(z)
 print(z, a, b, MeetingNaming.friendlyDate(of: "recording-"+a, now: MeetingNaming.date(of: "recording-"+b, calendar: c)!, calendar: c)!) }
