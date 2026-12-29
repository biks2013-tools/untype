p="mt.rs.in"
t=open(p,encoding="utf8").read()
for a,b in [("time_zone.to_ambiguous_timestamp(wall).compatible().ok()","time_zone.to_ambiguous_timestamp(wall).later().ok()"),
 ("/// moves a time the clocks skip forward, takes the first of two equal\n    /// times, and","/// moves a time the clocks skip forward, takes the second of two equal\n    /// times, and")]:
    assert a in t; t=t.replace(a,b)
open(p,"w",encoding="utf8").write(t)
p="gen/main.swift"
t=open(p,encoding="utf8").read()
a="out[\"dates\"] = dates"
assert a in t
t=t.replace(a,'''for (z, day) in [("Europe/Athens", "2026-10-25"), ("Europe/Athens", "2026-03-29"), ("America/New_York", "2026-11-01"), ("America/New_York", "2026-03-08"), ("America/Havana", "2026-11-01"), ("America/Havana", "2026-10-31"), ("America/Havana", "2026-03-08"), ("Asia/Beirut", "2026-03-29"), ("Asia/Beirut", "2026-10-24"), ("Africa/Cairo", "2026-04-24"), ("Africa/Cairo", "2026-10-29"), ("America/Santiago", "2026-09-06"), ("America/Santiago", "2026-04-04"), ("Australia/Lord_Howe", "2026-04-05"), ("Australia/Lord_Howe", "2026-10-04"), ("Pacific/Apia", "2011-12-29"), ("Pacific/Chatham", "2026-04-05"), ("America/Sao_Paulo", "2018-11-04"), ("America/Sao_Paulo", "2018-02-17")] {
  let c = cal(z)
  for h in ["00", "01", "02", "03", "23", "24"] { for m in ["00", "20", "45"] { for shift in [-90_000, 0, 50_000, 86_400, 120_000, 172_800, 259_200] {
    let name = "recording-\\(day)-\\(h)-\\(m)"; let d = MeetingNaming.date(of: name, calendar: c); let now = d!.addingTimeInterval(Double(shift))
    dates.append([z, name, bits(now), o(d.map(bits)), o(MeetingNaming.friendlyDate(of: name, now: now, calendar: c)), MeetingNaming.folderName(current: name, title: "New title", calendar: c)])
  } } }
}
'''+a)
open(p,"w",encoding="utf8").write(t)
