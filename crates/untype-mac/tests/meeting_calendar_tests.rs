//! Port of Tests/UntypeMacTests/MeetingCalendarTests.swift
#![cfg(feature = "data")]

use std::time::Instant;

use jiff::Timestamp;
use jiff::civil::date;
use jiff::tz::TimeZone;
use untype_mac::meeting_calendar::{
    CalendarAttendee, CalendarCommand, CalendarMeeting, MeetingCalendar, MeetingReminderQueue,
};

const ME: &str = "alex.doe@example.com";

fn athens() -> TimeZone {
    TimeZone::get("Europe/Athens").unwrap()
}

fn at(hour: i8, minute: i8) -> Timestamp {
    athens().to_timestamp(date(2026, 11, 11).at(hour, minute, 0, 0)).unwrap()
}

fn colleague() -> CalendarAttendee {
    CalendarAttendee::new("ΠΑΠΑΔΟΠΟΥΛΟΣ ΓΙΑΝΝΗΣ", "g@example.com", true, "accepted")
}

/// The arguments of the Swift helper `meeting(…)` with their defaults.
struct Given<'a> {
    subject: &'a str,
    online: bool,
    organizer: &'a str,
    my_response: Option<&'a str>,
    others: Vec<CalendarAttendee>,
}

impl Default for Given<'_> {
    fn default() -> Self {
        Self {
            subject: "Weekly",
            online: true,
            organizer: "boss@example.com",
            my_response: Some("accepted"),
            others: vec![colleague()],
        }
    }
}

fn meeting(id: &str, start: Timestamp, end: Timestamp, given: Given<'_>) -> CalendarMeeting {
    let mut attendees = given.others;
    if let Some(my_response) = given.my_response {
        attendees.push(CalendarAttendee::new("ALEX DOE", ME, true, my_response));
    }
    CalendarMeeting {
        id: id.to_string(),
        subject: given.subject.to_string(),
        start,
        end,
        online: given.online,
        organizer_name: "BOSS".to_string(),
        organizer_address: given.organizer.to_string(),
        attendees,
        my_response: None,
    }
}

#[test]
fn parses_the_calendar_commands_document() {
    let json = r#"
    {"owner":{"name":"Alex Doe","address":"alex.doe@example.com"},"timeZone":"Europe/Athens",
     "events":[
      {"id":"A1","subject":"📊 QUARTERLY PLANNING | internal call","allDay":false,
       "start":"2026-11-11T10:00:00+02:00","end":"2026-11-11T11:00:00+02:00",
       "myResponse":"organizer","onlineMeeting":{"joinUrl":"https://teams.example.com/j/1"},"teamsMeeting":true,
       "organizer":{"name":"ALEX DOE","address":"alex.doe@example.com"},
       "attendees":[{"type":"optional","response":"none","name":"Jane Smith","address":"j@partner.example"},
                    {"type":"required","response":"accepted","name":"ΠΑΠΑΔΟΠΟΥΛΟΣ ΓΙΑΝΝΗΣ","address":"g@example.com"}]},
      {"id":"H1","subject":"Holiday","allDay":true,"start":"2026-11-11","end":"2026-11-12"},
      {"subject":"In the room","start":"2026-11-11T12:00:00.000+02:00","end":"2026-11-11T12:30:00.000+02:00",
       "myResponse":"tentativelyAccepted","teamsMeeting":false,"attendees":[]}]}
    "#;
    let (me, meetings) = MeetingCalendar::parse_document(json.as_bytes()).unwrap();
    assert_eq!(me, ME);
    let subjects: Vec<&str> = meetings.iter().map(|meeting| meeting.subject.as_str()).collect();
    assert_eq!(subjects, ["📊 QUARTERLY PLANNING | internal call", "In the room"]);
    let event = &meetings[0];
    assert_eq!(event.id, "A1");
    assert!(event.online);
    assert_eq!(event.start, at(10, 0));
    assert_eq!(event.end, at(11, 0));
    assert_eq!(event.attendees.iter().map(|attendee| attendee.required).collect::<Vec<_>>(), [false, true]);
    assert_eq!(MeetingCalendar::my_response(event, ME), "organizer");
    assert_eq!(MeetingCalendar::participants(event, ME), ["Παπαδοπουλος Γιαννης"]);
    let room = &meetings[1];
    assert!(!room.online);
    assert_eq!(room.start, at(12, 0));
    assert_eq!(room.id, format!("In the room@{}", at(12, 0).as_second()));
    assert_eq!(MeetingCalendar::my_response(room, ME), "tentativelyAccepted");
}

#[test]
fn a_calendar_document_without_its_owner_or_dates_is_an_error() {
    for document in [
        r#"{"events":[]}"#,
        r#"[{"subject":"x"}]"#,
        r#"{"owner":{"address":"a@b.c"},"events":[{"subject":"x","start":"tomorrow","end":"later"}]}"#,
        "not json",
    ] {
        assert!(MeetingCalendar::parse_document(document.as_bytes()).is_err(), "{document}");
    }
}

#[test]
fn the_calendar_command_needs_both_days_and_is_asked_for_the_local_day() {
    assert!(CalendarCommand::new("  ").is_err());
    assert!(CalendarCommand::new("cal --from {from}").is_err());
    let command = CalendarCommand::new(" /bin/cal export --from {from} --to {to} ").unwrap();
    // 00:10 in Athens is still the previous day in UTC: the local day is asked.
    assert_eq!(
        command.command_line_with(at(0, 10), at(0, 10), &athens()),
        "/bin/cal export --from 2026-11-11 --to 2026-11-11"
    );
}

#[tokio::test]
async fn the_calendar_command_runs_through_the_shell() {
    let json = r#"{"owner":{"address":"alex.doe@example.com"},"events":[{"subject":"S","start":"2026-11-11T10:00:00+02:00","end":"2026-11-11T11:00:00+02:00"}]}"#;
    let command = CalendarCommand::new(&format!("printf '%s' '{json}' # {{from}} {{to}}")).unwrap();
    let (me, meetings) = command.meetings(at(10, 0)).await.unwrap();
    assert_eq!(me, ME);
    assert_eq!(meetings.iter().map(|meeting| meeting.subject.as_str()).collect::<Vec<_>>(), ["S"]);

    assert!(CalendarCommand::run("echo oops >&2; exit 3", 10.0).await.is_err());
    let started = Instant::now();
    assert!(CalendarCommand::run("sleep 5 | cat", 0.5).await.is_err());
    assert!(started.elapsed().as_secs_f64() < 3.0);
}

#[test]
fn only_accepted_or_own_meetings_with_other_people_count() {
    let attended = |start: Timestamp, end: Timestamp, given: Given<'_>| {
        MeetingCalendar::is_attended(&meeting("m", start, end, given), ME)
    };
    let (ten, eleven) = (at(10, 0), at(11, 0));
    assert!(attended(ten, eleven, Given::default()));
    assert!(attended(ten, eleven, Given { my_response: Some("tentativelyAccepted"), ..Default::default() }));
    assert!(attended(ten, eleven, Given { organizer: ME, my_response: None, ..Default::default() }));
    assert!(!attended(ten, eleven, Given { my_response: Some("declined"), ..Default::default() }));
    assert!(!attended(ten, eleven, Given { my_response: Some("none"), ..Default::default() }));
    assert!(!attended(ten, eleven, Given { subject: "Canceled: Weekly", ..Default::default() }));
    let focus = Given { subject: "Focus time", online: false, organizer: ME, my_response: None, others: vec![] };
    assert!(!attended(at(8, 0), at(10, 0), focus));
    // A Teams meeting the user set up counts even before anyone is invited.
    let solo = Given { subject: "test", organizer: ME, my_response: None, others: vec![], ..Default::default() };
    assert!(attended(at(23, 30), at(23, 59), solo));
}

#[test]
fn a_recording_belongs_to_the_meeting_it_starts_in() {
    let first = meeting("first", at(10, 0), at(11, 0), Given::default());
    let second = meeting("second", at(11, 0), at(12, 0), Given::default());
    let declined =
        meeting("declined", at(10, 0), at(11, 0), Given { my_response: Some("declined"), ..Default::default() });
    let all = [declined, first, second];
    let found = |start: Timestamp, end: Timestamp| {
        MeetingCalendar::meeting_for_recording(start, end, &all, ME).map(|meeting| meeting.id.as_str())
    };
    // Started a little early, ran past the end.
    assert_eq!(found(at(9, 55), at(11, 20)), Some("first"));
    // Started in the next meeting's early window but overlapping the first more.
    assert_eq!(found(at(10, 52), at(11, 5)), Some("first"));
    assert_eq!(found(at(10, 55), at(11, 50)), Some("second"));
    // Too early, or after every meeting.
    assert_eq!(found(at(9, 40), at(9, 45)), None);
    assert_eq!(found(at(12, 5), at(12, 30)), None);
}

#[test]
fn the_reminder_stays_for_the_whole_online_meeting_until_answered() {
    fn shown<'a>(
        queue: &MeetingReminderQueue,
        now: Timestamp,
        meetings: &'a [CalendarMeeting],
        recording: bool,
    ) -> Option<&'a str> {
        queue.current(now, meetings, ME, recording).map(|meeting| meeting.id.as_str())
    }
    let queue = MeetingReminderQueue::new();
    let teams = meeting("teams", at(14, 0), at(15, 0), Given::default());
    let in_person = meeting("room", at(14, 0), at(15, 0), Given { online: false, ..Default::default() });
    let unanswered = meeting("none", at(14, 0), at(15, 0), Given { my_response: Some("none"), ..Default::default() });
    let all = [teams.clone(), in_person, unanswered];
    assert_eq!(shown(&queue, at(13, 59), &all, false), None);
    assert_eq!(shown(&queue, at(14, 0), &all, false), Some("teams"));
    assert_eq!(shown(&queue, at(14, 1), &all, true), None);
    assert_eq!(shown(&queue, at(14, 2), &all, false), Some("teams"));
    // Unanswered, it stays until the meeting ends.
    assert_eq!(shown(&queue, at(14, 59), &all, false), Some("teams"));
    assert_eq!(shown(&queue, at(15, 0), &all, false), None);
    assert_eq!(MeetingCalendar::reminder_caption(&teams, at(14, 1)), "Starting now");
    assert_eq!(MeetingCalendar::reminder_caption(&teams, at(14, 12)), "Started 12 min ago");

    let mut dismissed = MeetingReminderQueue::new();
    assert_eq!(shown(&dismissed, at(14, 3), &all, false), Some("teams"));
    dismissed.handle(&teams);
    assert_eq!(shown(&dismissed, at(14, 4), &all, false), None);
    // Moved to a later time, the same meeting reminds again.
    let moved = [meeting("teams", at(16, 0), at(16, 30), Given::default())];
    assert_eq!(shown(&dismissed, at(16, 1), &moved, false), Some("teams"));
    // untype started late: still shown while the meeting is on.
    let late = MeetingReminderQueue::new();
    assert_eq!(shown(&late, at(14, 40), &all, false), Some("teams"));
}

#[test]
fn subjects_and_titles_read_cleanly() {
    assert_eq!(
        MeetingCalendar::clean_subject("📊 QUARTERLY PLANNING | internal call"),
        "Quarterly planning | internal call"
    );
    assert_eq!(MeetingCalendar::clean_subject("FW: Design Team Weekly"), "Design Team Weekly");
    assert_eq!(MeetingCalendar::clean_subject("HR check"), "HR check");
    assert_eq!(MeetingCalendar::display_name("ALEX DOE"), "Alex Doe");
    assert_eq!(MeetingCalendar::display_name("Jane Smith"), "Jane Smith");

    let others = vec![
        CalendarAttendee::new("MARIA LOPEZ", "m@example.com", true, "accepted"),
        CalendarAttendee::new("Room 4", "room@example.com", false, "accepted"),
    ];
    let small = meeting("s", at(16, 0), at(17, 0), Given { subject: "HR check", others, ..Default::default() });
    assert_eq!(MeetingCalendar::plain_title(&small, ME), "HR check · Boss, Maria Lopez");
    let crowd = (1..=6)
        .map(|n| CalendarAttendee::new(format!("P{n}"), format!("p{n}@example.com"), true, "accepted"))
        .collect();
    let crowded =
        meeting("c", at(14, 0), at(15, 0), Given { subject: "Team weekly", others: crowd, ..Default::default() });
    assert_eq!(MeetingCalendar::plain_title(&crowded, ME), "Team weekly · 7 people");

    let header = MeetingCalendar::transcript_header_with(&small, ME, &athens());
    assert!(header.starts_with(
        "Meeting: HR check\nCalendar: Wed 11 Nov 2026 16:00–17:00 · online\nOrganizer: Boss\nParticipants: Maria Lopez, Alex Doe\nOptional: Room 4\n\n"
    ));
    assert_eq!(MeetingCalendar::reminder_detail(&small, ME), "Teams · 3 people");
}

/// Runs the calendar command given in `UNTYPE_LIVE_CALENDAR_COMMAND` for
/// today (opt-in, `-- --ignored --nocapture`; prints counts only, no meeting
/// text).
#[tokio::test]
#[ignore = "needs UNTYPE_LIVE_CALENDAR_COMMAND"]
async fn live_calendar_reads_todays_meetings() {
    let line = std::env::var("UNTYPE_LIVE_CALENDAR_COMMAND").expect("UNTYPE_LIVE_CALENDAR_COMMAND is set");
    let (me, meetings) = CalendarCommand::new(&line).unwrap().meetings(Timestamp::now()).await.unwrap();
    let attended: Vec<_> = meetings.iter().filter(|meeting| MeetingCalendar::is_attended(meeting, &me)).collect();
    let online = attended.iter().filter(|meeting| meeting.online).count();
    println!("[live] {} events today, {} attended, {online} online", meetings.len(), attended.len());
    assert!(!me.is_empty());
}
