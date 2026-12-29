p="/private/tmp/claude-501/s/411994933016/scratchpad/meeting/mt.rs.in"
t=open(p,encoding="utf8").read()
a='''    let start = from.to_zoned(time_zone.clone()).ok()?.start_of_day().ok()?;
    let target = to.to_zoned(time_zone.clone()).ok()?.start_of_day().ok()?;
'''
b='''    let start_of_day =
        |day: jiff::civil::Date| time_zone.clone().into_ambiguous_zoned(day.at(0, 0, 0, 0)).compatible().ok();
    let start = start_of_day(from)?;
    let target = start_of_day(to)?;
'''
assert a in t
open(p,"w",encoding="utf8").write(t.replace(a,b))
