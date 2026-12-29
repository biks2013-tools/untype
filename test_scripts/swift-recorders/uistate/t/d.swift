import Foundation
let d = Date(timeIntervalSince1970: 1798000123)
var f = DateFormatter(); f.setLocalizedDateFormatFromTemplate("yMMMdjmm")
print(Locale.current.identifier, "|", d.formatted(date: .abbreviated, time: .shortened), "|", f.string(from: d), "|", f.dateFormat!, "|", Locale.current.hourCycle)
for l in ["en_US@hours=h23", "en_GB@hours=h12", "en_GB@hours=h23", "de_DE@hours=h23","el_GR@hours=h23"] { var s = Date.FormatStyle(date: .abbreviated, time: .shortened); s.locale = Locale(identifier: l); let g = DateFormatter(); g.locale = Locale(identifier: l); g.setLocalizedDateFormatFromTemplate("yMMMdjmm"); print(l, "|", d.formatted(s), "|", g.dateFormat!) }
