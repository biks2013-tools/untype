//! Port of Sources/UntypeMac/MeetingCalendar.swift

use std::collections::HashSet;
use std::os::unix::process::ExitStatusExt as _;
use std::process::{ExitStatus, Stdio};
use std::sync::LazyLock;
use std::time::Duration;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use objc2_foundation::{NSISO8601DateFormatOptions, NSISO8601DateFormatter, NSString};
use regex::Regex;
use serde::Serialize;
use serde_json::{Map, Value};
use tokio::io::{AsyncRead, AsyncReadExt as _};
use tokio::sync::oneshot;
use unicode_segmentation::UnicodeSegmentation as _;
use untype_core::meeting_transcript::MeetingNaming;
use untype_core::swift_compat::{self, JSONDecodable, decode_optional, decode_required};
use untype_core::swift_json;
use untype_core::untype_error::UntypeError;

/// One person invited to a calendar meeting.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CalendarAttendee {
    pub name: String,
    pub address: String,
    /// A required ("mandatory") attendee; false for optional ones and rooms.
    pub required: bool,
    /// Graph's response: `accepted`, `tentativelyAccepted`, `declined`,
    /// `none`, `notResponded`, `organizer`.
    pub response: String,
}

untype_core::swift_decodable!(CalendarAttendee {
    name: decode_required = "name",
    address: decode_required = "address",
    required: decode_required = "required",
    response: decode_required = "response",
});

impl CalendarAttendee {
    pub fn new(
        name: impl Into<String>,
        address: impl Into<String>,
        required: bool,
        response: impl Into<String>,
    ) -> Self {
        Self { name: name.into(), address: address.into(), required, response: response.into() }
    }
}

/// One event of the user's calendar.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarMeeting {
    pub id: String,
    pub subject: String,
    #[serde(with = "swift_json::deferred_to_date")]
    pub start: Timestamp,
    #[serde(with = "swift_json::deferred_to_date")]
    pub end: Timestamp,
    pub online: bool,
    pub organizer_name: String,
    pub organizer_address: String,
    pub attendees: Vec<CalendarAttendee>,
    /// The user's own answer as the calendar gives it (`organizer`,
    /// `accepted`, `tentativelyAccepted`, `declined`, `notResponded`, …);
    /// nil: worked out from the organizer and the attendees.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub my_response: Option<String>,
}

untype_core::swift_decodable!(CalendarMeeting {
    id: decode_required = "id",
    subject: decode_required = "subject",
    start: decode_deferred_date = "start",
    end: decode_deferred_date = "end",
    online: decode_required = "online",
    organizer_name: decode_required = "organizerName",
    organizer_address: decode_required = "organizerAddress",
    attendees: decode_required = "attendees",
    my_response: decode_optional = "myResponse",
});

/// `decode(Date.self, forKey: key)` with the default strategy: seconds since
/// 2001.
fn decode_deferred_date(container: &Map<String, Value>, key: &str) -> Result<Timestamp, swift_compat::DecodingError> {
    let seconds = f64::decode_json(swift_compat::decode_member(container, key)?)?;
    timestamp_from_unix_seconds(seconds + 978_307_200.0)
        .ok_or_else(|| swift_compat::DecodingError::DataCorrupted("The given data was not valid JSON.".to_string()))
}

/// To the microsecond, which is what a `Double` of seconds holds today.
fn timestamp_from_unix_seconds(seconds: f64) -> Option<Timestamp> {
    Timestamp::from_microsecond((seconds * 1e6).round() as i64).ok()
}

/// `later.timeIntervalSince(earlier)`.
fn seconds_between(earlier: Timestamp, later: Timestamp) -> f64 {
    (later.as_nanosecond() - earlier.as_nanosecond()) as f64 / 1e9
}

/// `Int(date.timeIntervalSince1970)`.
fn whole_unix_seconds(date: Timestamp) -> i64 {
    (date.as_nanosecond() / 1_000_000_000) as i64
}

/// The rules that link meetings in the calendar to recordings and reminders.
pub enum MeetingCalendar {}

impl MeetingCalendar {
    /// A recording that starts up to this long before a meeting belongs to it.
    pub const EARLY_START: f64 = 10.0 * 60.0;

    // MARK: Reading the calendar command's JSON

    /// The calendar document the calendar command prints — the format of
    /// `m365mail calendar export`:
    ///
    /// ```json
    /// { "owner": { "name": …, "address": "me@example.com" },
    ///   "events": [ { "id", "subject", "start", "end", "allDay",
    ///                 "myResponse", "onlineMeeting": { "joinUrl" },
    ///                 "teamsMeeting", "organizer": { "name", "address" },
    ///                 "attendees": [ { "name", "address",
    ///                                  "type", "response" } ] } ] }
    /// ```
    ///
    /// `owner.address` (the user) and each event's `start` and `end` (ISO
    /// 8601 with an offset) are required; all-day events are left out
    /// (never a meeting to record); unknown fields are ignored.
    ///
    /// Gives the user's address and the meetings.
    pub fn parse_document(data: &[u8]) -> Result<(String, Vec<CalendarMeeting>), UntypeError> {
        let Some(root) = swift_compat::json_object(data) else {
            let head = String::from_utf8_lossy(&data[..data.len().min(120)]);
            return Err(UntypeError::invalid_configuration(format!(
                "The calendar command did not print JSON: {}",
                if head.is_empty() { "empty output" } else { &head }
            )));
        };
        let Some(events) = root.get("events").and_then(Value::as_array) else {
            return Err(UntypeError::invalid_configuration(
                "The calendar command's JSON has no \"events\" list ({\"owner\": …, \"events\": [...]}).",
            ));
        };
        let Some(me) = root
            .get("owner")
            .and_then(Value::as_object)
            .and_then(|owner| owner.get("address"))
            .and_then(Value::as_str)
            .filter(|address| !address.is_empty())
        else {
            return Err(UntypeError::invalid_configuration(
                "The calendar command's JSON does not say whose calendar it is (\"owner\": {\"address\": …}).",
            ));
        };
        let mut meetings = Vec::new();
        for (index, item) in events.iter().enumerate() {
            let Some(event) = item.as_object() else {
                return Err(UntypeError::invalid_configuration(format!(
                    "Calendar event {} is not an object.",
                    index + 1
                )));
            };
            if swift_compat::json_as_bool(event.get("allDay")) == Some(true) {
                continue;
            }
            meetings.push(Self::parse_event(event, index)?);
        }
        Ok((me.to_string(), meetings))
    }

    #[doc(hidden)]
    pub fn parse_event(event: &Map<String, Value>, index: usize) -> Result<CalendarMeeting, UntypeError> {
        fn text(value: Option<&Value>) -> Option<&str> {
            value.and_then(Value::as_str).filter(|value| !value.is_empty())
        }
        let subject = text(event.get("subject")).unwrap_or("");
        let start = text(event.get("start")).and_then(Self::date);
        let (Some(start), Some(end)) = (start, text(event.get("end")).and_then(Self::date)) else {
            return Err(UntypeError::invalid_configuration(format!(
                "Calendar event {} ({subject}) has no readable start or end (ISO 8601 with an offset).",
                index + 1
            )));
        };
        let organizer = event.get("organizer").and_then(Value::as_object);
        // Swift casts the whole list: one entry that is not an object and
        // there are no attendees.
        let attendees: Vec<CalendarAttendee> = event
            .get("attendees")
            .and_then(Value::as_array)
            .and_then(|attendees| attendees.iter().map(Value::as_object).collect::<Option<Vec<_>>>())
            .unwrap_or_default()
            .into_iter()
            .filter_map(|attendee| {
                let address = text(attendee.get("address"))?;
                Some(CalendarAttendee::new(
                    text(attendee.get("name")).unwrap_or(address),
                    address,
                    attendee.get("type").and_then(Value::as_str) == Some("required"),
                    text(attendee.get("response")).unwrap_or("none"),
                ))
            })
            .collect();
        let join_url =
            text(event.get("onlineMeeting").and_then(Value::as_object).and_then(|online| online.get("joinUrl")));
        Ok(CalendarMeeting {
            id: text(event.get("id"))
                .or_else(|| text(event.get("iCalUId")))
                .map_or_else(|| format!("{subject}@{}", whole_unix_seconds(start)), str::to_string),
            subject: subject.to_string(),
            start,
            end,
            online: join_url.is_some() || swift_compat::json_as_bool(event.get("teamsMeeting")) == Some(true),
            organizer_name: text(organizer.and_then(|organizer| organizer.get("name"))).unwrap_or("").to_string(),
            organizer_address: text(organizer.and_then(|organizer| organizer.get("address")))
                .unwrap_or("")
                .to_string(),
            attendees,
            my_response: text(event.get("myResponse")).map(str::to_string),
        })
    }

    /// `2026-11-11T10:00:00+02:00`, with or without fractional seconds.
    ///
    /// Read by Foundation's own formatter, which takes more than its format
    /// says (30 February, text after the offset, `GMT+2`).
    #[doc(hidden)]
    pub fn date(text: &str) -> Option<Timestamp> {
        let text = NSString::from_str(text);
        let read = |options: NSISO8601DateFormatOptions| {
            let formatter = NSISO8601DateFormatter::new();
            formatter.setFormatOptions(options);
            timestamp_from_unix_seconds(formatter.dateFromString(&text)?.timeIntervalSince1970())
        };
        let plain = NSISO8601DateFormatOptions::WithInternetDateTime;
        read(plain).or_else(|| read(plain | NSISO8601DateFormatOptions::WithFractionalSeconds))
    }

    // MARK: Which meetings count

    /// Outlook's prefix on a meeting the organizer cancelled.
    pub fn is_cancelled(meeting: &CalendarMeeting) -> bool {
        let subject = swift_compat::lowercased(&meeting.subject);
        ["canceled:", "cancelled:", "ακυρώθηκε:", "ακυρωμένη:"]
            .iter()
            .any(|prefix| swift_compat::has_prefix(&subject, prefix))
    }

    /// The user organizes the meeting.
    pub fn is_organizer(meeting: &CalendarMeeting, me: &str) -> bool {
        swift_compat::equal_case_insensitive(&meeting.organizer_address, me)
    }

    /// The user's answer to the invitation: the calendar's own when it
    /// gives one; else `organizer` for their own meetings, else their entry
    /// among the attendees (`none` when missing).
    pub fn my_response(meeting: &CalendarMeeting, me: &str) -> String {
        if let Some(answer) = &meeting.my_response {
            return answer.clone();
        }
        if Self::is_organizer(meeting, me) {
            return "organizer".to_string();
        }
        meeting
            .attendees
            .iter()
            .find(|attendee| swift_compat::equal_case_insensitive(&attendee.address, me))
            .map_or_else(|| "none".to_string(), |attendee| attendee.response.clone())
    }

    /// Everyone invited except the user (and the organizer when it is not
    /// the user).
    pub fn others(meeting: &CalendarMeeting, me: &str) -> Vec<CalendarAttendee> {
        let mut people: Vec<CalendarAttendee> = meeting
            .attendees
            .iter()
            .filter(|attendee| !swift_compat::equal_case_insensitive(&attendee.address, me))
            .cloned()
            .collect();
        if !Self::is_organizer(meeting, me)
            && !meeting.organizer_address.is_empty()
            && !people
                .iter()
                .any(|person| swift_compat::equal_case_insensitive(&person.address, &meeting.organizer_address))
        {
            people.insert(
                0,
                CalendarAttendee::new(&*meeting.organizer_name, &*meeting.organizer_address, true, "organizer"),
            );
        }
        people
    }

    /// A meeting the user attends: it is online (a Teams link) or someone
    /// else is invited, it is not cancelled, and the user organizes it or
    /// accepted it (tentatively too). Declined and unanswered invitations do
    /// not count; personal blocks such as Focus time have neither.
    pub fn is_attended(meeting: &CalendarMeeting, me: &str) -> bool {
        if Self::is_cancelled(meeting) || !(meeting.online || !Self::others(meeting, me).is_empty()) {
            return false;
        }
        ["organizer", "accepted", "tentativelyAccepted"].contains(&Self::my_response(meeting, me).as_str())
    }

    /// The meeting a recording belongs to: an attended meeting the recording
    /// starts in (or up to `EARLY_START` before); when several qualify, the
    /// one it overlaps most. The recording may run past the meeting's end.
    ///
    /// Swift `meeting(forRecordingFrom:to:in:me:)`.
    pub fn meeting_for_recording<'a>(
        start: Timestamp,
        end: Timestamp,
        meetings: &'a [CalendarMeeting],
        me: &str,
    ) -> Option<&'a CalendarMeeting> {
        let overlap =
            |meeting: &CalendarMeeting| seconds_between(start.max(meeting.start), end.min(meeting.end)).max(0.0);
        let mut best: Option<&CalendarMeeting> = None;
        for meeting in meetings.iter().filter(|meeting| {
            Self::is_attended(meeting, me)
                && seconds_between(start, meeting.start) <= Self::EARLY_START
                && start < meeting.end
        }) {
            // `max(by:)` keeps the first of equal elements.
            let is_better = best.is_none_or(|best| {
                let (left, right) = (overlap(best), overlap(meeting));
                if left == right { best.start > meeting.start } else { left < right }
            });
            if is_better {
                best = Some(meeting);
            }
        }
        best
    }

    // MARK: Names and participants

    /// A calendar name as people write it: "ΠΑΠΑΔΟΠΟΥΛΟΣ ΓΙΑΝΝΗΣ" becomes
    /// "Παπαδοπουλος Γιαννης"; names already in mixed case stay as they are.
    pub fn display_name(name: &str) -> String {
        let trimmed = single_spaced(name);
        let lowered = swift_compat::lowercased(&trimmed);
        if !swift_compat::strings_equal(&trimmed, &trimmed.to_uppercase())
            || swift_compat::strings_equal(&trimmed, &lowered)
        {
            return trimmed;
        }
        swift_compat::split_character(&lowered, " ")
            .into_iter()
            .map(|word| {
                // Greek: a word ends with the final sigma.
                let word = if swift_compat::has_suffix(word, "σ") {
                    format!("{}ς", swift_compat::drop_last(word, 1))
                } else {
                    word.to_string()
                };
                first_uppercased(&word)
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// The required participants (the organizer first), without the user.
    pub fn participants(meeting: &CalendarMeeting, me: &str) -> Vec<String> {
        Self::others(meeting, me)
            .iter()
            .filter(|person| person.required)
            .map(|person| Self::display_name(&person.name))
            .collect()
    }

    /// The subject without emoji, decorations and Outlook prefixes, in
    /// sentence case when it was written in capitals:
    /// "📊 QUARTERLY PLANNING | internal call" →
    /// "Quarterly planning | internal call".
    pub fn clean_subject(subject: &str) -> String {
        let mut text: String = subject.chars().filter(|scalar| !is_emoji_decoration(*scalar)).collect();
        for prefix in ["fw:", "fwd:", "re:"] {
            if swift_compat::has_prefix(&swift_compat::lowercased(&text), prefix) {
                text = swift_compat::drop_first(&text, prefix.len()).to_string();
            }
        }
        let text = single_spaced(&text);
        let text = text.trim_matches([' ', '-', '–', '—', '|', '·', ':']);
        // Words in capitals (longer than an acronym) are lowered; the first
        // letter of the subject stays a capital.
        let words: Vec<String> = split_at_spaces(text)
            .into_iter()
            .map(|word| {
                let letters: String = word
                    .graphemes(true)
                    .filter(|character| character.chars().next().is_some_and(char::is_alphabetic))
                    .collect();
                if swift_compat::count(&letters) > 4
                    && swift_compat::strings_equal(&letters, &letters.to_uppercase())
                    && !swift_compat::strings_equal(&letters, &swift_compat::lowercased(&letters))
                {
                    swift_compat::lowercased(word)
                } else {
                    word.to_string()
                }
            })
            .collect();
        first_uppercased(&words.join(" "))
    }

    /// The meeting's title when the model cannot make one: the clean
    /// subject, then up to three participants or how many people were there.
    pub fn plain_title(meeting: &CalendarMeeting, me: &str) -> String {
        let topic = Self::clean_subject(&meeting.subject);
        let people = Self::participants(meeting, me);
        let who = match people.len() {
            0 => String::new(),
            1..=3 => people.join(", "),
            count => format!("{count} people"),
        };
        let title = if who.is_empty() { topic } else { format!("{topic} · {who}") };
        MeetingNaming::sanitize(&title)
    }

    /// What the title model is given.
    pub fn title_request(meeting: &CalendarMeeting, me: &str) -> String {
        let people = Self::participants(meeting, me);
        format!(
            "Calendar subject: {}\nRequired participants ({}): {}",
            meeting.subject,
            people.len(),
            if people.is_empty() { "none".to_string() } else { people.join(", ") }
        )
    }

    pub const TITLE_PROMPT: &'static str = r#"You turn a calendar meeting into the title of its recording, written in English.
Format: "<topic> · <people>", for example "Quarterly planning · Jane Doe, John Smith" or "Design team weekly · 17 people".
Topic: the calendar subject in 2 to 8 words, sentence case (keep acronyms and product names), without emoji, decorations, "FW:"/"RE:" prefixes or labels like "internal call"; translate Greek into English.
People: when there are 1 to 3 required participants, their names in Latin letters with normal capitalization, given name first when you can tell, separated by commas; when there are more, write "<count> people"; when there are none, write only the topic.
No date, no quotes, no trailing period, no slashes or colons. Output only the title."#;

    /// Swift `transcriptHeader(_:me:)`, in the current calendar.
    pub fn transcript_header(meeting: &CalendarMeeting, me: &str) -> String {
        Self::transcript_header_with(meeting, me, &TimeZone::system())
    }

    /// A short header that says what the meeting was, placed above the
    /// transcript lines.
    ///
    /// PORT-NOTE: Swift takes a `Calendar`, of which the time zone is used
    /// here; the calendar itself is taken to be the Gregorian one.
    pub fn transcript_header_with(meeting: &CalendarMeeting, _me: &str, time_zone: &TimeZone) -> String {
        let start = time_zone.to_datetime(meeting.start);
        let end = time_zone.to_datetime(meeting.end);
        let mut lines = vec![
            format!("Meeting: {}", meeting.subject),
            format!(
                "Calendar: {}–{}{}",
                start.strftime("%a %-d %b %Y %H:%M"),
                end.strftime("%H:%M"),
                if meeting.online { " · online" } else { "" }
            ),
            format!("Organizer: {}", Self::display_name(&meeting.organizer_name)),
        ];
        let names = |required: bool| -> Vec<String> {
            meeting
                .attendees
                .iter()
                .filter(|attendee| attendee.required == required)
                .map(|attendee| Self::display_name(&attendee.name))
                .collect()
        };
        let (required, optional) = (names(true), names(false));
        lines.push(format!(
            "Participants: {}",
            if required.is_empty() { "none".to_string() } else { required.join(", ") }
        ));
        if !optional.is_empty() {
            lines.push(format!("Optional: {}", optional.join(", ")));
        }
        format!("{}\n\n", lines.join("\n"))
    }

    /// The reminder card's caption: "Starting now" in the first two
    /// minutes, then "Started 12 min ago".
    pub fn reminder_caption(meeting: &CalendarMeeting, now: Timestamp) -> String {
        let minutes = (seconds_between(meeting.start, now) / 60.0) as i64;
        if minutes < 2 { "Starting now".to_string() } else { format!("Started {minutes} min ago") }
    }

    /// The reminder card's second line: "Teams · 6 people".
    pub fn reminder_detail(meeting: &CalendarMeeting, me: &str) -> String {
        let count = Self::others(meeting, me).len();
        let place = if meeting.online { "Teams" } else { "In person" };
        if count == 1 { format!("{place} · 1 person") } else { format!("{place} · {count} people") }
    }
}

/// `text.split(whereSeparator: \.isWhitespace).joined(separator: " ")`.
fn single_spaced(text: &str) -> String {
    let mut words: Vec<String> = vec![String::new()];
    for character in text.graphemes(true) {
        if swift_compat::is_whitespace_character(character) {
            words.push(String::new());
        } else if let Some(word) = words.last_mut() {
            word.push_str(character);
        }
    }
    words.retain(|word| !word.is_empty());
    words.join(" ")
}

/// `text.split(separator: " ", omittingEmptySubsequences: false)`.
fn split_at_spaces(text: &str) -> Vec<&str> {
    let mut pieces = Vec::new();
    let mut start = 0;
    for (offset, character) in text.grapheme_indices(true) {
        if character == " " {
            pieces.push(&text[start..offset]);
            start = offset + 1;
        }
    }
    pieces.push(&text[start..]);
    pieces
}

/// `text.prefix(1).uppercased() + text.dropFirst()`.
fn first_uppercased(text: &str) -> String {
    format!("{}{}", swift_compat::prefix(text, 1).to_uppercase(), swift_compat::drop_first(text, 1))
}

/// The scalars `clean_subject` drops: emoji (not the old symbols below
/// U+238C, nor digits, `#` and `*`), variation selector 16 and the
/// zero-width joiner.
#[doc(hidden)]
pub fn is_emoji_decoration(scalar: char) -> bool {
    static EMOJI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\p{Emoji}$").expect("valid pattern"));
    static EMOJI_PRESENTATION: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^\p{Emoji_Presentation}$").expect("valid pattern"));
    if scalar.is_ascii() {
        return false;
    }
    let mut buffer = [0u8; 4];
    let text: &str = scalar.encode_utf8(&mut buffer);
    EMOJI_PRESENTATION.is_match(text)
        || (scalar as u32 > 0x238C && EMOJI.is_match(text))
        || matches!(scalar, '\u{FE0F}' | '\u{200D}')
        // Emoji of Unicode 17, which macOS 27 knows and the `regex` crate not yet.
        || matches!(
            scalar,
            '\u{1F6D8}' | '\u{1FA8A}' | '\u{1FA8E}' | '\u{1FAC8}' | '\u{1FACD}' | '\u{1FAEA}' | '\u{1FAEF}'
        )
}

/// Which meeting the reminder card shows: an attended online meeting, for
/// its whole duration, until the user records it or dismisses the card.
#[derive(Clone, Debug, Default)]
pub struct MeetingReminderQueue {
    handled: HashSet<String>,
}

impl MeetingReminderQueue {
    pub fn new() -> Self {
        Self::default()
    }

    /// The meeting to show now (nil: none). Nothing is shown while a
    /// meeting is being recorded.
    pub fn current<'a>(
        &self,
        now: Timestamp,
        meetings: &'a [CalendarMeeting],
        me: &str,
        recording: bool,
    ) -> Option<&'a CalendarMeeting> {
        if recording {
            return None;
        }
        // Swift sorts (latest start first, then by subject) and takes the
        // first; `min_by` gives the first of equal elements as well.
        meetings
            .iter()
            .filter(|meeting| {
                meeting.online
                    && MeetingCalendar::is_attended(meeting, me)
                    && !self.handled.contains(&Self::key(meeting))
                    && now >= meeting.start
                    && now < meeting.end
            })
            .min_by(|left, right| {
                right
                    .start
                    .cmp(&left.start)
                    .then_with(|| swift_compat::compare_strings(&left.subject, &right.subject))
            })
    }

    /// Recorded or dismissed: not shown again — unless the meeting is
    /// moved to another time, which makes it a new reminder.
    pub fn handle(&mut self, meeting: &CalendarMeeting) {
        self.handled.insert(Self::key(meeting));
    }

    fn key(meeting: &CalendarMeeting) -> String {
        format!("{}@{}", meeting.id, whole_unix_seconds(meeting.start))
    }
}

/// The calendar command (Settings → Meetings → Calendar, FR-87): a shell
/// command line in which `{from}` and `{to}` are replaced by the first and
/// last day (YYYY-MM-DD, local time, both included) and which prints the
/// calendar as JSON (`MeetingCalendar::parse_document`), e.g.
///
/// ```text
/// /full/path/m365mail calendar export --from {from} --to {to} --no-description
/// ```
///
/// It runs through `/bin/sh -c`; untype never sees a sign-in or a token.
/// Apps started from the Dock have a short PATH, so the program is given
/// with its full path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalendarCommand {
    template: String,
}

impl CalendarCommand {
    /// Longest one run may take.
    pub const TIMEOUT_SECONDS: f64 = 45.0;

    pub fn new(template: &str) -> Result<Self, UntypeError> {
        let line = swift_compat::trim_whitespaces_and_newlines(template);
        if line.is_empty() {
            return Err(UntypeError::invalid_configuration(
                "No calendar command is set (Settings → Meetings → Calendar).",
            ));
        }
        if !swift_compat::contains(line, "{from}") || !swift_compat::contains(line, "{to}") {
            return Err(UntypeError::invalid_configuration(
                "The calendar command must contain {from} and {to}; they are replaced by the first and last day (YYYY-MM-DD).",
            ));
        }
        Ok(Self { template: line.to_string() })
    }

    pub fn template(&self) -> &str {
        &self.template
    }

    /// The command line for the days `from`…`to`, in the current calendar.
    pub fn command_line(&self, from: Timestamp, to: Timestamp) -> String {
        self.command_line_with(from, to, &TimeZone::system())
    }

    /// Swift `commandLine(from:to:calendar:)`.
    pub fn command_line_with(&self, from: Timestamp, to: Timestamp, time_zone: &TimeZone) -> String {
        let line = swift_compat::replacing_occurrences(&self.template, "{from}", &Self::day(from, time_zone));
        swift_compat::replacing_occurrences(&line, "{to}", &Self::day(to, time_zone))
    }

    fn day(date: Timestamp, time_zone: &TimeZone) -> String {
        let parts = time_zone.to_datetime(date);
        format!("{:04}-{:02}-{:02}", parts.year(), parts.month(), parts.day())
    }

    /// The user's address and the meetings of the day `day` (local).
    pub async fn meetings(&self, day: Timestamp) -> Result<(String, Vec<CalendarMeeting>), UntypeError> {
        self.meetings_with(day, &TimeZone::system()).await
    }

    /// Swift `meetings(on:calendar:)`.
    pub async fn meetings_with(
        &self,
        day: Timestamp,
        time_zone: &TimeZone,
    ) -> Result<(String, Vec<CalendarMeeting>), UntypeError> {
        let data = Self::run(&self.command_line_with(day, day, time_zone), Self::TIMEOUT_SECONDS).await?;
        MeetingCalendar::parse_document(&data)
    }

    /// Runs `line` with `/bin/sh -c` and returns what it printed. Both
    /// pipes are read while it runs (a large calendar cannot stall it). On
    /// the timeout the shell is stopped and the run fails at once, without
    /// waiting for the pipes, which a child of the shell may still hold.
    ///
    /// The run belongs to its own task: as in Swift, dropping the caller
    /// does not stop it.
    #[doc(hidden)]
    pub async fn run(line: &str, timeout: f64) -> Result<Vec<u8>, UntypeError> {
        let mut command = tokio::process::Command::new("/bin/sh");
        command
            .arg("-c")
            .arg(line)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // Foundation's `Process` makes the child the leader of a group.
            .process_group(0);
        let child = command.spawn().map_err(|error| {
            UntypeError::invalid_configuration(format!("The calendar command could not be started: {error}"))
        })?;
        let (sender, receiver) = oneshot::channel();
        tokio::spawn(calendar_command_run(child, timeout, sender));
        receiver.await.unwrap_or_else(|_| {
            Err(UntypeError::invalid_configuration("The calendar command could not be started: it was stopped."))
        })
    }
}

/// One run of the calendar command: its output, and the answer given once —
/// when the process has ended and its output is complete, or on a failure.
/// After the timeout it goes on reading, so that what is left of the
/// command is not stopped by a closed pipe.
async fn calendar_command_run(
    mut child: tokio::process::Child,
    timeout: f64,
    answer: oneshot::Sender<Result<Vec<u8>, UntypeError>>,
) {
    let mut answer = Some(answer);
    let mut stdout = child.stdout.take();
    let mut stderr = child.stderr.take();
    let (mut output, mut errors) = (Vec::new(), Vec::new());
    let mut status: Option<ExitStatus> = None;
    let deadline = tokio::time::sleep(Duration::from_secs_f64(timeout.max(0.0)));
    tokio::pin!(deadline);
    loop {
        if let Some(ended) = status
            && stdout.is_none()
            && let Some(answer) = answer.take()
        {
            // What the command wrote before it ended is in the pipe already.
            // PORT-NOTE: Swift takes the errors its handler has read by then,
            // which may be fewer.
            while let Some(pipe) = stderr.as_mut() {
                match tokio::time::timeout(Duration::from_millis(20), pipe.read_buf(&mut errors)).await {
                    Ok(Ok(count)) if count > 0 => {}
                    Ok(_) => stderr = None,
                    Err(_) => break,
                }
            }
            let _ = answer.send(finished(ended, output, &errors));
            output = Vec::new();
        }
        if status.is_some() && stdout.is_none() && stderr.is_none() {
            return;
        }
        tokio::select! {
            biased;
            open = read_more(&mut stderr, &mut errors) => if !open { stderr = None },
            open = read_more(&mut stdout, &mut output) => if !open { stdout = None },
            ended = child.wait(), if status.is_none() => {
                status = Some(ended.unwrap_or_else(|_| ExitStatus::from_raw(0)));
            }
            () = &mut deadline, if answer.is_some() => {
                if status.is_none() && let Some(id) = child.id() {
                    // SAFETY: a signal to our own child, not yet waited for.
                    unsafe { libc::kill(id as libc::pid_t, libc::SIGTERM) };
                }
                if let Some(answer) = answer.take() {
                    let _ = answer.send(Err(UntypeError::invalid_configuration(format!(
                        "The calendar command did not finish within {} s.",
                        timeout as i64
                    ))));
                }
            }
        }
    }
}

/// Appends what the pipe has; false at its end. Never ends for a pipe that
/// is closed already.
async fn read_more<R: AsyncRead + Unpin>(pipe: &mut Option<R>, into: &mut Vec<u8>) -> bool {
    match pipe {
        Some(pipe) => pipe.read_buf(into).await.is_ok_and(|count| count > 0),
        None => std::future::pending().await,
    }
}

fn finished(status: ExitStatus, output: Vec<u8>, errors: &[u8]) -> Result<Vec<u8>, UntypeError> {
    // `Process.terminationStatus`: the exit code, or the signal's number.
    let code = status.code().or_else(|| status.signal()).unwrap_or(0);
    if code == 0 {
        return Ok(output);
    }
    let errors = String::from_utf8_lossy(errors);
    let detail = swift_compat::trim_whitespaces_and_newlines(&errors);
    Err(UntypeError::invalid_configuration(if detail.is_empty() {
        format!("The calendar command failed (exit {code}).")
    } else {
        format!("The calendar command failed (exit {code}): {}", swift_compat::prefix(detail, 300))
    }))
}
