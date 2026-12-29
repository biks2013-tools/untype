p="mt.rs.in"
t=open(p,encoding="utf8").read()
i=t.index("/// `date.addingTimeInterval(Double(ms) / 1000)`"); j=t.index("impl MeetingSidecarLine {")
t=t[:i]+'''/// `ISO8601DateFormatter` with fractional seconds on
/// `date.addingTimeInterval(Double(ms) / 1000)`.
///
/// Computed in `Double`s as Foundation does: a `Date` is the seconds since
/// 2001, the formatter rounds the milliseconds since 1970. That decides the
/// last digit of a time that lies next to a half millisecond.
fn timestamp_after(date: Timestamp, ms: i64) -> String {
    const REFERENCE_DATE: i64 = 978_307_200;
    let start = (date.as_second() - REFERENCE_DATE) as f64 + f64::from(date.subsec_nanosecond()) / 1e9;
    let moved = start + ms as f64 / 1000.0;
    let millisecond = ((moved + REFERENCE_DATE as f64) * 1000.0 + 0.5).floor();
    let rounded = Timestamp::from_millisecond(millisecond as i64)
        .unwrap_or(if ms < 0 { Timestamp::MIN } else { Timestamp::MAX });
    swift_compat::iso8601_internet_date_time_fractional(rounded)
}

'''+t[j:]
a='''            timestamp: swift_compat::iso8601_internet_date_time_fractional(adding_milliseconds(
                meeting_start,
                segment.start_ms,
            )),
'''
assert a in t
t=t.replace(a,"            timestamp: timestamp_after(meeting_start, segment.start_ms),\n")
a="//! before 15 October 1582 in the Julian calendar.\n"
assert a in t
t=t.replace(a,"//! before 15 October 1582 in the Julian calendar. `jiff` ends on 30 December\n//! 9999; a folder name with a later date has no date here.\n")
open(p,"w",encoding="utf8").write(t)
