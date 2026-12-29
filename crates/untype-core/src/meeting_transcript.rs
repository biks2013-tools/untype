//! Port of Sources/UntypeCore/MeetingTranscript.swift
//!
//! PORT-NOTE: where Swift takes a `Calendar` these functions take a
//! `jiff::tz::TimeZone` and count in the Gregorian calendar. Swift's
//! `Calendar.current` follows the user's calendar setting (a Mac set to the
//! Buddhist calendar names its folders with that year) and counts dates
//! before 15 October 1582 in the Julian calendar. `jiff` ends on 30 December
//! 9999; a folder name with a later date has no date here.
//!
//! PORT-NOTE: `==` on texts compares their bytes; Swift's `String ==` also
//! takes canonically equivalent spellings as equal.

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use unicode_segmentation::UnicodeSegmentation;

use crate::swift_compat;
use crate::swift_json;

// Shared by the Mac and the iPhone / iPad app: the iOS meeting recorder
// writes its files with these formats, so untype studio opens them like
// the Mac's.

/// `text.split(whereSeparator: \.isWhitespace).joined(separator: " ")`.
fn single_spaced(text: &str) -> String {
    split_characters(text, swift_compat::is_whitespace_character).join(" ")
}

/// `text.split(whereSeparator:)`: the non-empty pieces.
fn split_characters(text: &str, is_separator: impl Fn(&str) -> bool) -> Vec<&str> {
    let mut pieces = Vec::new();
    let mut start = 0;
    for (offset, character) in text.grapheme_indices(true) {
        if is_separator(character) {
            if offset > start {
                pieces.push(&text[start..offset]);
            }
            start = offset + character.len();
        }
    }
    if start < text.len() {
        pieces.push(&text[start..]);
    }
    pieces
}

/// `counts.max { $0.value == $1.value ? $0.key > $1.key : $0.value < $1.value }?.key`:
/// the highest count, and of equal counts the key that sorts first.
fn most(counts: &HashMap<String, i64>) -> Option<String> {
    counts
        .iter()
        .max_by(|left, right| left.1.cmp(right.1).then_with(|| swift_compat::compare_strings(right.0, left.0)))
        .map(|(key, _)| key.clone())
}

/// A Swift `Int` as `JSONDecoder` reads it (`1.0` is one too).
fn decode_swift_int<'de, D: Deserializer<'de>>(deserializer: D) -> Result<i64, D::Error> {
    let value = Value::deserialize(deserializer)?;
    swift_compat::decode_int(&value).map_err(serde::de::Error::custom)
}

/// Which side of a call a meeting segment comes from: the user's own
/// microphone, or the call's sound (system audio, every other app).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MeetingSide {
    #[serde(rename = "you")]
    You,
    #[serde(rename = "call")]
    Call,
}

impl MeetingSide {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::You => "you",
            Self::Call => "call",
        }
    }

    pub fn from_raw(raw: &str) -> Option<Self> {
        match raw {
            "you" => Some(Self::You),
            "call" => Some(Self::Call),
            _ => None,
        }
    }
}

/// One utterance of a meeting transcript.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeetingSegment {
    /// Milliseconds since the meeting started.
    #[serde(rename = "startMs", deserialize_with = "decode_swift_int")]
    pub start_ms: i64,
    #[serde(rename = "endMs", deserialize_with = "decode_swift_int")]
    pub end_ms: i64,
    pub side: MeetingSide,
    /// Soniox diarization label of the call side ("1", "2", …). For the
    /// microphone: nil is the user; with room speakers on (people around one
    /// microphone), the number of another person in the room.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker: Option<String>,
    /// ISO 639-1 language Soniox identified ("el", "en", …); nil when unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// The text as spoken.
    pub text: String,
    /// The English text (filled after the meeting when the transcript
    /// language is English).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub english: Option<String>,
}

impl MeetingSegment {
    /// The Swift initializer with `english` at its default, nil.
    pub fn new(
        start_ms: i64,
        end_ms: i64,
        side: MeetingSide,
        speaker: Option<String>,
        language: Option<String>,
        text: impl Into<String>,
    ) -> Self {
        Self { start_ms, end_ms, side, speaker, language, text: text.into(), english: None }
    }

    pub fn with_english(mut self, english: Option<String>) -> Self {
        self.english = english;
        self
    }
}

/// One Soniox token as the meeting streams use it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MeetingToken {
    pub text: String,
    pub is_final: bool,
    pub speaker: Option<String>,
    pub language: Option<String>,
    pub start_ms: Option<i64>,
    pub end_ms: Option<i64>,
}

impl MeetingToken {
    /// The Swift initializer with its defaulted parameters left out (all
    /// nil). All fields are public; set the others with struct update syntax.
    pub fn new(text: impl Into<String>, is_final: bool) -> Self {
        Self { text: text.into(), is_final, speaker: None, language: None, start_ms: None, end_ms: None }
    }

    /// Soniox's end-of-utterance (`<end>`) and finalize (`<fin>`) markers.
    pub fn is_marker(&self) -> bool {
        self.text == "<end>" || self.text == "<fin>"
    }

    /// Parses the `tokens` array of a Soniox result frame. Swift takes
    /// `[[String: Any]]`: the caller's cast fails, and there are no tokens at
    /// all, when one element is not an object. The same happens here.
    pub fn parse(tokens: &[Value]) -> Vec<MeetingToken> {
        if !tokens.iter().all(Value::is_object) {
            return Vec::new();
        }
        tokens
            .iter()
            .filter_map(|token| {
                let string = |key: &str| token.get(key).and_then(Value::as_str).map(str::to_string);
                Some(MeetingToken {
                    text: string("text")?,
                    is_final: swift_compat::json_as_bool(token.get("is_final")).unwrap_or(false),
                    speaker: string("speaker")
                        .or_else(|| swift_compat::json_as_int(token.get("speaker")).map(|label| label.to_string())),
                    language: string("language"),
                    start_ms: number_int_value(token.get("start_ms")),
                    end_ms: number_int_value(token.get("end_ms")),
                })
            })
            .collect()
    }
}

/// `(value as? NSNumber)?.intValue`: a fraction is cut off, `true` is 1, a
/// value out of range is held at the limit (an unsigned one wraps).
///
/// PORT-NOTE: whole numbers above `UInt64.max` and numbers of more than 17
/// digits are `NSDecimalNumber`s in Foundation, with an `intValue` of their
/// own; here they are read as a `Double`.
fn number_int_value(value: Option<&Value>) -> Option<i64> {
    match value? {
        Value::Bool(flag) => Some(i64::from(*flag)),
        Value::Number(number) => number
            .as_i64()
            .or_else(|| number.as_u64().map(|unsigned| unsigned as i64))
            .or_else(|| number.as_f64().map(|double| double as i64)),
        _ => None,
    }
}

/// The words heard so far on one Soniox stream, for showing them while the
/// user speaks: final tokens accumulate, the non-final ones are replaced by
/// every result frame.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MeetingLiveText {
    final_text: String,
    text: String,
}

impl MeetingLiveText {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Adds the tokens of one result frame; returns the text heard so far.
    pub fn add(&mut self, tokens: &[MeetingToken]) -> String {
        let mut pending = String::new();
        for token in tokens.iter().filter(|token| !token.is_marker()) {
            if token.is_final {
                self.final_text.push_str(&token.text);
            } else {
                pending.push_str(&token.text);
            }
        }
        self.text = single_spaced(&format!("{}{pending}", self.final_text));
        self.text.clone()
    }
}

/// Builds segments from the final tokens of one Soniox stream: a segment
/// ends at an end-of-utterance marker or when the speaker changes. Non-final
/// tokens are ignored (only what Soniox has settled is written).
#[derive(Clone, Debug)]
pub struct MeetingTokenAggregator {
    side: MeetingSide,
    offset_ms: i64,
    room_speakers: bool,
    pending: Vec<MeetingToken>,
}

impl MeetingTokenAggregator {
    /// The marks that end a sentence, Greek question mark included.
    const SENTENCE_ENDS: [&'static str; 5] = [".", "!", "?", ";", "…"];

    /// The Swift initializer with `offsetMs: 0` and `roomSpeakers: false`.
    pub fn new(side: MeetingSide) -> Self {
        Self { side, offset_ms: 0, room_speakers: false, pending: Vec::new() }
    }

    pub fn with_offset_ms(mut self, offset_ms: i64) -> Self {
        self.offset_ms = offset_ms;
        self
    }

    pub fn with_room_speakers(mut self, room_speakers: bool) -> Self {
        self.room_speakers = room_speakers;
        self
    }

    pub fn side(&self) -> MeetingSide {
        self.side
    }

    /// Milliseconds between the meeting start and this stream's start, added
    /// to Soniox's stream-relative token times.
    pub fn offset_ms(&self) -> i64 {
        self.offset_ms
    }

    /// The microphone hears several people (a meeting in a room): its
    /// segments end when the speaker changes and keep the speaker.
    pub fn room_speakers(&self) -> bool {
        self.room_speakers
    }

    fn keeps_speakers(&self) -> bool {
        self.side == MeetingSide::Call || self.room_speakers
    }

    /// Adds the tokens of one result frame; returns the segments completed.
    pub fn add(&mut self, tokens: &[MeetingToken]) -> Vec<MeetingSegment> {
        let mut done = Vec::new();
        for token in tokens.iter().filter(|token| token.is_final) {
            if token.is_marker() {
                done.extend(self.flush());
                continue;
            }
            if self.pending.last().is_some_and(|last| self.speaker_changed(last, token)) {
                done.extend(self.flush());
            }
            self.pending.push(token.clone());
        }
        done
    }

    /// On the call a token without a label continues the speaker before it.
    /// In the room nil is a speaker too (the user), so nil against a number
    /// is a change.
    fn speaker_changed(&self, last: &MeetingToken, token: &MeetingToken) -> bool {
        if self.side == MeetingSide::You {
            return self.room_speakers && token.speaker != last.speaker;
        }
        match (&token.speaker, &last.speaker) {
            (Some(speaker), Some(last_speaker)) => speaker != last_speaker,
            _ => false,
        }
    }

    /// The words of the segment still being spoken: the settled ones held
    /// so far plus `tokens`' unsettled ones (one result frame), for showing
    /// live. They are not written anywhere.
    pub fn in_progress_text(&self, tokens: &[MeetingToken]) -> String {
        let text: String = self
            .pending
            .iter()
            .chain(tokens.iter().filter(|token| !token.is_final && !token.is_marker()))
            .map(|token| token.text.as_str())
            .collect();
        single_spaced(&text)
    }

    /// Ends the current segment (stream closed).
    pub fn flush(&mut self) -> Option<MeetingSegment> {
        let pending = std::mem::take(&mut self.pending);
        self.segment(&pending)
    }

    /// Ends the current segment at its last full stop (plan-078): the
    /// sentences finished so far become a segment, the words after them
    /// stay in progress. Nil when no sentence has ended yet. A mark inside
    /// a number or a word ("3.5", "e.g") does not count.
    pub fn flush_through_last_sentence_end(&mut self) -> Option<MeetingSegment> {
        let is_space = swift_compat::is_whitespace_character;
        let mut cut = None;
        for (index, token) in self.pending.iter().enumerate() {
            let last = token.text.graphemes(true).rev().find(|character| !is_space(character));
            // Characters are compared by canonical equivalence: the Greek
            // question mark U+037E is a ";" too.
            if !last.is_some_and(|last| Self::SENTENCE_ENDS.iter().any(|end| swift_compat::strings_equal(last, end))) {
                continue;
            }
            let ends_with_space = swift_compat::last(&token.text).is_some_and(is_space);
            let next_starts_word = match self.pending.get(index + 1) {
                Some(next) => swift_compat::first(&next.text).is_none_or(is_space),
                None => true,
            };
            if ends_with_space || next_starts_word {
                cut = Some(index);
            }
        }
        let done: Vec<MeetingToken> = self.pending.drain(..=cut?).collect();
        self.segment(&done)
    }

    fn segment(&self, pending: &[MeetingToken]) -> Option<MeetingSegment> {
        let text: String = pending.iter().map(|token| token.text.as_str()).collect();
        let text = swift_compat::trim_whitespaces_and_newlines(&text);
        if text.is_empty() {
            return None;
        }
        let start = pending.iter().filter_map(|token| token.start_ms).min().unwrap_or(0);
        let end = pending.iter().filter_map(|token| token.end_ms).max().unwrap_or(start);
        Some(MeetingSegment {
            start_ms: start + self.offset_ms,
            end_ms: end + self.offset_ms,
            side: self.side,
            speaker: if self.keeps_speakers() {
                Self::majority(pending.iter().filter_map(|token| token.speaker.as_ref()))
            } else {
                None
            },
            language: Self::majority(pending.iter().filter_map(|token| token.language.as_ref())),
            text: text.to_string(),
            english: None,
        })
    }

    fn majority<'a>(values: impl Iterator<Item = &'a String>) -> Option<String> {
        let mut counts: HashMap<String, i64> = HashMap::new();
        for value in values {
            *counts.entry(value.clone()).or_default() += 1;
        }
        most(&counts)
    }
}

/// Keeps a meeting's microphone transcript to the user's own words: the
/// stream starts with the user's voice sample (see `VoiceSample`), the
/// speaker label Soniox gives it is the user's, and the tokens of every
/// other speaker (the call heard from the loudspeakers, people in the room)
/// are dropped. The microphone itself is not touched.
///
/// With `keeps_others` (room speakers) nobody is dropped: the sample only
/// tells which speaker is the user. The user's tokens lose their label (nil
/// is "You") and the others are numbered from 2 in the order they first
/// speak, whatever labels Soniox gave them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MeetingUserVoiceFilter {
    lead_ms: i64,
    keeps_others: bool,
    room_numbers: HashMap<String, String>,
    sample_speakers: HashMap<String, i64>,
    past_sample: bool,
    kept_words: i64,
    dropped_words: i64,
}

impl MeetingUserVoiceFilter {
    /// The Swift initializer with `keepsOthers: false`.
    pub fn new(lead_ms: i64) -> Self {
        Self {
            lead_ms,
            keeps_others: false,
            room_numbers: HashMap::new(),
            sample_speakers: HashMap::new(),
            past_sample: false,
            kept_words: 0,
            dropped_words: 0,
        }
    }

    pub fn with_keeps_others(mut self, keeps_others: bool) -> Self {
        self.keeps_others = keeps_others;
        self
    }

    /// Stream time at which the microphone's audio starts.
    pub fn lead_ms(&self) -> i64 {
        self.lead_ms
    }

    pub fn keeps_others(&self) -> bool {
        self.keeps_others
    }

    /// Words kept so far (for the event log).
    pub fn kept_words(&self) -> i64 {
        self.kept_words
    }

    /// Words dropped so far (for the event log).
    pub fn dropped_words(&self) -> i64 {
        self.dropped_words
    }

    /// How many other people have been heard in the room so far.
    pub fn room_speaker_count(&self) -> i64 {
        self.room_numbers.len() as i64
    }

    /// The user's speaker label; nil while the sample is not recognised.
    pub fn user_speaker(&self) -> Option<String> {
        most(&self.sample_speakers)
    }

    /// The tokens of one result frame without the sample and without other
    /// speakers, with their times counted from the microphone's start.
    /// While the user's label is not known, or a token has none, it is kept.
    pub fn filter(&mut self, tokens: &[MeetingToken]) -> Vec<MeetingToken> {
        let lead_ms = self.lead_ms;
        let mut previous_from_sample: Option<bool> = None;
        let mut result = Vec::new();
        // The sample's pieces of this frame name the user before they are final.
        let mut pending_sample: HashMap<String, i64> = HashMap::new();
        for token in tokens {
            if token.is_marker() || token.is_final || !token.start_ms.is_some_and(|start| start < lead_ms) {
                continue;
            }
            if let Some(speaker) = &token.speaker {
                *pending_sample.entry(speaker.clone()).or_default() += 1;
            }
        }
        for token in tokens {
            let mut token = token.clone();
            if token.is_marker() {
                result.push(token);
                continue;
            }
            let from_sample = match token.start_ms {
                Some(start) => start < lead_ms,
                None => previous_from_sample.unwrap_or(!self.past_sample),
            };
            previous_from_sample = Some(from_sample);
            let spoken = swift_compat::contains_letter_or_number(&token.text);
            if from_sample {
                if token.is_final && spoken && let Some(speaker) = token.speaker {
                    *self.sample_speakers.entry(speaker).or_default() += 1;
                }
                continue;
            }
            self.past_sample = true;
            token.start_ms = token.start_ms.map(|start| start - lead_ms);
            token.end_ms = token.end_ms.map(|end| end - lead_ms);
            let user = self.user_speaker().or_else(|| most(&pending_sample));
            let is_word = token.is_final
                && spoken
                && swift_compat::first(&token.text).is_some_and(swift_compat::is_whitespace_character);
            if self.keeps_others {
                if let (Some(user), Some(speaker)) = (&user, &token.speaker) {
                    if speaker == user {
                        token.speaker = None;
                    } else {
                        let next = self.room_numbers.len() + 2;
                        let number = self.room_numbers.entry(speaker.clone()).or_insert_with(|| next.to_string());
                        token.speaker = Some(number.clone());
                    }
                }
                self.kept_words += i64::from(is_word);
                result.push(token);
                continue;
            }
            if let (Some(user), Some(speaker)) = (&user, &token.speaker)
                && speaker != user
            {
                self.dropped_words += i64::from(is_word);
                continue;
            }
            self.kept_words += i64::from(is_word);
            result.push(token);
        }
        result
    }
}

/// The transcript language of a finished meeting.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MeetingTranscriptLanguage {
    /// Translated to English; lines already in English stay as spoken.
    #[serde(rename = "en")]
    English,
    /// As spoken (Greek and English mixed).
    #[serde(rename = "original")]
    Original,
}

impl MeetingTranscriptLanguage {
    pub const ALL_CASES: [Self; 2] = [Self::English, Self::Original];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::Original => "original",
        }
    }

    pub fn from_raw(raw: &str) -> Option<Self> {
        Self::ALL_CASES.into_iter().find(|language| language.as_str() == raw)
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::Original => "As spoken",
        }
    }
}

/// Text formats of a meeting transcript.
pub enum MeetingTranscriptFormat {}

impl MeetingTranscriptFormat {
    /// "You" for the microphone (or "Person N" for someone else in the room,
    /// with room speakers on), "Speaker N" for the people on the call.
    pub fn speaker_label(segment: &MeetingSegment) -> String {
        let speaker = segment.speaker.as_deref().filter(|speaker| !speaker.is_empty());
        match (segment.side, speaker) {
            (MeetingSide::You, None) => "You".to_string(),
            (MeetingSide::You, Some(speaker)) => format!("Person {speaker}"),
            (MeetingSide::Call, None) => "Call".to_string(),
            (MeetingSide::Call, Some(speaker)) => {
                format!("Speaker {}", swift_compat::strip_prefix(speaker, "spk:").unwrap_or(speaker))
            }
        }
    }

    /// `HH:MM:SS` from the meeting start.
    pub fn timestamp(ms: i64) -> String {
        let seconds = (ms / 1000).max(0);
        // PORT-NOTE: `%02d` prints the low 32 bits of Swift's 64-bit Int.
        format!("{:02}:{:02}:{:02}", (seconds / 3600) as i32, seconds / 60 % 60, seconds % 60)
    }

    /// `[00:12:15] Speaker 3 [el]: text` (the language tag only when known).
    pub fn original_line(segment: &MeetingSegment) -> String {
        let language = segment.language.as_ref().map(|language| format!(" [{language}]")).unwrap_or_default();
        format!("[{}] {}{language}: {}", Self::timestamp(segment.start_ms), Self::speaker_label(segment), segment.text)
    }

    /// `[00:12:15] Speaker 3: text`, with the English text when there is one.
    pub fn english_line(segment: &MeetingSegment) -> String {
        format!(
            "[{}] {}: {}",
            Self::timestamp(segment.start_ms),
            Self::speaker_label(segment),
            segment.english.as_ref().unwrap_or(&segment.text)
        )
    }

    /// Segments of both streams in time order.
    pub fn ordered(segments: &[MeetingSegment]) -> Vec<MeetingSegment> {
        let mut ordered = segments.to_vec();
        ordered.sort_by_key(|segment| segment.start_ms);
        ordered
    }

    /// The meeting folder name before it has a title: the recording's stem,
    /// `recording-2026-11-11-14-30` (the ntakker convention).
    ///
    /// Swift `folderName(for:)` with the current calendar.
    pub fn folder_name(date: Timestamp) -> String {
        Self::folder_name_with(date, &TimeZone::system())
    }

    /// Swift `folderName(for:calendar:)`.
    pub fn folder_name_with(date: Timestamp, time_zone: &TimeZone) -> String {
        MeetingFileNames::from_start_with(date, time_zone).stem
    }
}

/// The names of the files of one meeting. They follow the convention of the
/// ntakker recorder and ntakker-studio, so a meeting folder opens there as a
/// recording: every file starts with the stem `recording-yyyy-MM-dd-HH-mm`
/// (the start of the meeting), the audio is `<stem>.mic.m4a` /
/// `<stem>.system.m4a` (or `<stem>.m4a` when mixed) and the per-side
/// transcripts are `<stem>.microphone.transcript.jsonl` /
/// `<stem>.system.transcript.jsonl`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MeetingFileNames {
    pub stem: String,
}

impl MeetingFileNames {
    pub const STEM_PREFIX: &'static str = "recording-";
    pub const MAIN_TRANSCRIPT_SUFFIX: &'static str = ".transcript.txt";
    pub const ORIGINAL_TRANSCRIPT_SUFFIX: &'static str = ".transcript.original.txt";

    /// Swift `init(stem:)`.
    pub fn new(stem: impl Into<String>) -> Self {
        Self { stem: stem.into() }
    }

    /// Swift `init(start:)` with the current calendar.
    pub fn from_start(start: Timestamp) -> Self {
        Self::from_start_with(start, &TimeZone::system())
    }

    /// Swift `init(start:calendar:)`.
    pub fn from_start_with(start: Timestamp, time_zone: &TimeZone) -> Self {
        let parts = time_zone.to_datetime(start);
        Self {
            stem: format!(
                "{}{:04}-{:02}-{:02}-{:02}-{:02}",
                Self::STEM_PREFIX,
                parts.year(),
                parts.month(),
                parts.day(),
                parts.hour(),
                parts.minute()
            ),
        }
    }

    fn with_suffix(&self, suffix: &str) -> String {
        format!("{}{suffix}", self.stem)
    }

    pub fn microphone_audio(&self) -> String {
        self.with_suffix(".mic.m4a")
    }

    pub fn system_audio(&self) -> String {
        self.with_suffix(".system.m4a")
    }

    pub fn mixed_audio(&self) -> String {
        self.with_suffix(".m4a")
    }

    /// The transcript in the chosen language, for reading.
    pub fn main_transcript(&self) -> String {
        self.with_suffix(Self::MAIN_TRANSCRIPT_SUFFIX)
    }

    /// The transcript as spoken, written live.
    pub fn original_transcript(&self) -> String {
        self.with_suffix(Self::ORIGINAL_TRANSCRIPT_SUFFIX)
    }

    /// One side's transcript in ntakker's JSONL format.
    pub fn microphone_transcript(&self) -> String {
        self.with_suffix(".microphone.transcript.jsonl")
    }

    pub fn system_transcript(&self) -> String {
        self.with_suffix(".system.transcript.jsonl")
    }

    /// Both sides in time order with untype's own fields (offsets, English).
    pub fn segments(&self) -> String {
        self.with_suffix(".segments.jsonl")
    }

    /// What was attached during the meeting, and when (plan-077).
    pub fn attachments(&self) -> String {
        self.with_suffix(".attachments.json")
    }

    /// The studio's own file: when the audio started, so the transcript
    /// lines stay on their place in the audio after the files are copied
    /// (a copy can change the audio file's creation date, which the studio
    /// uses otherwise).
    pub fn studio_metadata(&self) -> String {
        self.with_suffix(".studio.json")
    }
}

/// One line of a per-side transcript in the format ntakker writes and
/// ntakker-studio reads (`<stem>.<side>.transcript.jsonl`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MeetingSidecarLine {
    pub id: String,
    /// When the segment started (ISO 8601 with milliseconds, UTC).
    pub timestamp: String,
    /// `microphone` or `system`.
    pub source: String,
    pub text: String,
    pub model: String,
    #[serde(rename = "durationSec")]
    pub duration_sec: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker: Option<String>,
}

/// `ISO8601DateFormatter` with fractional seconds on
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

impl MeetingSidecarLine {
    /// The Swift initializer with a new UUID as the `id`.
    pub fn new(segment: &MeetingSegment, meeting_start: Timestamp) -> Self {
        Self::new_with_id(segment, meeting_start, uuid::Uuid::new_v4().to_string().to_uppercase())
    }

    /// Swift `init(segment:meetingStart:id:)`.
    pub fn new_with_id(segment: &MeetingSegment, meeting_start: Timestamp, id: impl Into<String>) -> Self {
        let is_you = segment.side == MeetingSide::You;
        Self {
            id: id.into(),
            timestamp: timestamp_after(meeting_start, segment.start_ms),
            source: if is_you { "microphone" } else { "system" }.to_string(),
            text: segment.text.clone(),
            model: "soniox".to_string(),
            duration_sec: (segment.end_ms - segment.start_ms).max(0) as f64 / 1000.0,
            language: segment.language.clone(),
            // The user is speaker 1 of the microphone, as in ntakker's own
            // files; other people in the room keep their numbers (2, 3, …).
            speaker: segment.speaker.clone().or_else(|| is_you.then(|| "1".to_string())),
        }
    }

    /// The lines of one side, in time order, as the file's text.
    pub fn file(segments: &[MeetingSegment], side: MeetingSide, meeting_start: Timestamp) -> String {
        segments
            .iter()
            .filter(|segment| segment.side == side)
            .map(|segment| MeetingSidecarLine::new(segment, meeting_start))
            .filter_map(|line| {
                swift_json::encode(&line, swift_json::Options::SORTED_KEYS_WITHOUT_ESCAPING_SLASHES).ok()
            })
            .map(|line| line + "\n")
            .collect()
    }
}

/// Stops a meeting after a stretch without speech on either side.
#[derive(Clone, Debug)]
pub struct MeetingSilenceMonitor {
    limit: f64,
    last_speech: f64,
}

impl MeetingSilenceMonitor {
    /// `limit` seconds (0: never stops); `start` is the meeting start time.
    pub fn new(limit: f64, start: f64) -> Self {
        Self { limit, last_speech: start }
    }

    pub fn limit(&self) -> f64 {
        self.limit
    }

    pub fn last_speech(&self) -> f64 {
        self.last_speech
    }

    /// Swift `speechHeard(at:)`.
    pub fn speech_heard(&mut self, time: f64) {
        self.last_speech = self.last_speech.max(time);
    }

    /// Swift `shouldStop(at:)`.
    pub fn should_stop(&self, time: f64) -> bool {
        self.limit > 0.0 && time - self.last_speech >= self.limit
    }
}

/// Splits transcript lines into chunks for the English pass, so each LLM
/// call stays well under the output-token cap.
pub enum MeetingTranslationChunks {}

impl MeetingTranslationChunks {
    /// Swift `chunks(_:)` with `maxCharacters: 2_500` and `maxLines: 40`.
    pub fn chunks(lines: &[String]) -> Vec<Vec<String>> {
        Self::chunks_with(lines, 2_500, 40)
    }

    /// Swift `chunks(_:maxCharacters:maxLines:)`.
    pub fn chunks_with(lines: &[String], max_characters: i64, max_lines: i64) -> Vec<Vec<String>> {
        let mut result = Vec::new();
        let mut current: Vec<String> = Vec::new();
        let mut size = 0;
        for line in lines {
            let count = swift_compat::count(line) as i64;
            if !current.is_empty() && (current.len() as i64 >= max_lines || size + count > max_characters) {
                result.push(std::mem::take(&mut current));
                size = 0;
            }
            current.push(line.clone());
            size += count;
        }
        if !current.is_empty() {
            result.push(current);
        }
        result
    }

    /// Numbered lines sent to the model: `1|text`.
    pub fn request(texts: &[String]) -> String {
        let lines: Vec<String> = texts
            .iter()
            .enumerate()
            .map(|(offset, text)| format!("{}|{}", offset + 1, swift_compat::replacing_occurrences(text, "\n", " ")))
            .collect();
        lines.join("\n")
    }

    /// The model's numbered answer back to one text per input line; nil when
    /// a line is missing (the chunk then keeps its original text).
    ///
    /// PORT-NOTE: lines are cut at the character `"\n"`, so an answer with
    /// `"\r\n"` line ends is one line, as in Swift. With a `count` of 0 and a
    /// numbered line in the answer Swift traps (`1...0`); here the line is
    /// ignored.
    pub fn parse(answer: &str, count: usize) -> Option<Vec<String>> {
        let mut texts: Vec<Option<String>> = vec![None; count];
        for line in swift_compat::split_character(answer, "\n") {
            let Some(bar) = swift_compat::first_index_of(line, "|") else {
                continue;
            };
            let Ok(number) = swift_compat::trim_whitespaces(&line[..bar]).parse::<i64>() else {
                continue;
            };
            if number < 1 || number > count as i64 {
                continue;
            }
            texts[number as usize - 1] = Some(swift_compat::trim_whitespaces(&line[bar + 1..]).to_string());
        }
        texts.into_iter().collect()
    }

    pub const SYSTEM_PROMPT: &'static str = r#"You translate meeting transcript lines into English.
Each input line is "N|text". Answer with exactly one line per input line, in the same order, as "N|English text".
Translate Greek (or any other language) into natural English. Keep lines that are already English unchanged.
Keep names, numbers and technical terms. Never merge, split, drop, explain or summarize lines. Output nothing else."#;
}

/// Naming a saved meeting. Folders follow the ntakker convention:
/// `recording-yyyy-MM-dd-HH-mm` until the meeting has a title, then
/// `<title>-recording-yyyy-MM-dd-HH-mm`, the title made from what the user
/// said, with `-` for spaces. Folders made before (`yyyy-MM-dd HH.mm`, then
/// `yyyy-MM-dd HH.mm – <title>`) are still understood, and take the new
/// form when they are named again.
pub enum MeetingNaming {}

/// The first match of `pattern`, widened to whole characters as Foundation's
/// `range(of:options: .regularExpression)` gives it.
fn regex_match<'a>(text: &'a str, pattern: &fancy_regex::Regex) -> Option<&'a str> {
    let found = pattern.find(text).ok()??;
    let mut start = 0;
    let mut end = text.len();
    for (offset, _) in text.grapheme_indices(true) {
        if offset <= found.start() {
            start = offset;
        }
        if offset >= found.end() {
            end = offset;
            break;
        }
    }
    Some(&text[start..end])
}

/// The value of a decimal digit of any script (`\d`): the digits of a script
/// stand together in tens, from its zero to its nine.
fn decimal_digit(scalar: char) -> Option<i64> {
    static DIGIT: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^\d$").expect("valid pattern"));
    if scalar.is_ascii() {
        return scalar.to_digit(10).map(i64::from);
    }
    let is_digit = |value: u32| {
        char::from_u32(value).is_some_and(|scalar| DIGIT.is_match(scalar.encode_utf8(&mut [0u8; 4])))
    };
    let value = scalar as u32;
    if !is_digit(value) {
        return None;
    }
    let mut first = value;
    while is_digit(first - 1) {
        first -= 1;
    }
    Some(i64::from((value - first) % 10))
}

/// Membership in `CharacterSet.controlCharacters` (general categories Cc and Cf).
fn is_in_control_characters(scalar: char) -> bool {
    matches!(
        scalar as u32,
        0x00..=0x1F | 0x7F..=0x9F | 0xAD | 0x600..=0x605 | 0x61C | 0x6DD | 0x70F | 0x890..=0x891 | 0x8E2 | 0x180E
            | 0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x2064 | 0x2066..=0x206F | 0xFEFF | 0xFFF9..=0xFFFB
            | 0x110BD | 0x110CD | 0x13430..=0x1343F | 0x1BCA0..=0x1BCA3 | 0x1D173..=0x1D17A | 0xE0001
            | 0xE0020..=0xE007F
    )
}

/// `url.lastPathComponent`.
fn last_path_component(path: &Path) -> String {
    path.file_name().map_or_else(|| swift_compat::path_string(path), |name| name.to_string_lossy().into_owned())
}

/// A path as a Swift file `URL`: its names are decomposed (see
/// `swift_compat::file_system_representation`), so a folder named with a
/// Greek title is written to disk as Swift writes it.
fn file_url(path: &Path) -> PathBuf {
    PathBuf::from(swift_compat::file_system_representation(&swift_compat::path_string(path)))
}

/// `url.appendingPathComponent(component)`.
fn appending(base: &Path, component: &str) -> PathBuf {
    file_url(&swift_compat::appending_path_component(base, component))
}

/// `url.standardizedFileURL`, for comparing two paths.
fn standardized(path: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                result.pop();
            }
            other => result.push(other),
        }
    }
    result
}

impl MeetingNaming {
    /// Between date and title in the folder names made before.
    pub const SEPARATOR: &'static str = " – ";

    /// The leading `yyyy-MM-dd HH.mm` of a folder name made before (nil
    /// when the name does not start with one).
    pub fn date_prefix(folder_name: &str) -> Option<String> {
        static PATTERN: LazyLock<fancy_regex::Regex> =
            LazyLock::new(|| fancy_regex::Regex::new(r"^\d{4}-\d{2}-\d{2} \d{2}\.\d{2}").expect("valid pattern"));
        regex_match(folder_name, &PATTERN).map(str::to_string)
    }

    /// The `recording-yyyy-MM-dd-HH-mm` of a folder name (the last one, so
    /// a title that itself says "recording-…" does no harm); nil when it
    /// has none.
    pub fn stem(folder_name: &str) -> Option<String> {
        // ICU's `.` stops at every line terminator, not only at "\n".
        static PATTERN: LazyLock<fancy_regex::Regex> = LazyLock::new(|| {
            fancy_regex::Regex::new(
                r"recording-\d{4}-\d{2}-\d{2}-\d{2}-\d{2}(?![^\n\x0B\x0C\r\x{85}\x{2028}\x{2029}]*recording-\d{4}-\d{2}-\d{2}-\d{2}-\d{2})",
            )
            .expect("valid pattern")
        });
        regex_match(folder_name, &PATTERN).map(str::to_string)
    }

    /// The title part of a folder name (nil when it has none), in either
    /// form.
    pub fn title(folder_name: &str) -> Option<String> {
        if let Some(stem) = Self::stem(folder_name)
            && let Some(start) = folder_name.rfind(&stem)
        {
            let before = folder_name[..start].trim_matches('-');
            return (!before.is_empty()).then(|| before.to_string());
        }
        Self::date_prefix(folder_name)?;
        let range = swift_compat::range_of(folder_name, Self::SEPARATOR)?;
        let title = &folder_name[range.end..];
        (!title.is_empty()).then(|| title.to_string())
    }

    /// A title as it goes in a folder name: sanitized, the `·` between
    /// topic and people dropped, and every run of spaces a single `-`.
    pub fn slug(title: &str) -> String {
        // Foundation also finds the canonically equivalent Greek ano teleia.
        let title = swift_compat::replacing_occurrences(title, "\u{B7}", " ");
        let title = swift_compat::replacing_occurrences(&title, "\u{387}", " ");
        split_characters(&Self::sanitize(&title), |character| character == " " || character == "-").join("-")
    }

    /// When the meeting started, read from its folder name (either form).
    ///
    /// The `DateFormatter` behind the Swift function takes the digits of any
    /// script, rolls a 31 February or an hour 24 over to the day it falls on,
    /// moves a time the clocks skip forward, takes the second of two equal
    /// times, and refuses everything else out of range.
    #[doc(hidden)]
    pub fn date(folder_name: &str, time_zone: &TimeZone) -> Option<Timestamp> {
        let text = match Self::stem(folder_name) {
            Some(stem) => swift_compat::drop_first(&stem, MeetingFileNames::STEM_PREFIX.len()).to_string(),
            None => Self::date_prefix(folder_name)?,
        };
        // The patterns leave only the length open: a mark that shares the
        // last character makes the formatter refuse the text.
        let characters: Vec<char> = text.chars().collect();
        if characters.len() != 16 {
            return None;
        }
        let number = |from: usize, to: usize| {
            characters[from..to].iter().try_fold(0, |value, digit| Some(value * 10 + decimal_digit(*digit)?))
        };
        let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
        let (hour, minute) = (number(11, 13)?, number(14, 16)?);
        if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 24 || minute > 59 {
            return None;
        }
        let wall = jiff::civil::Date::new(year as i16, month as i8, 1)
            .ok()?
            .at(0, minute as i8, 0, 0)
            .checked_add(jiff::Span::new().days(day - 1 + hour / 24).hours(hour % 24))
            .ok()?;
        time_zone.to_ambiguous_timestamp(wall).later().ok()
    }

    /// Swift `friendlyDate(of:)`, now and in the current calendar.
    pub fn friendly_date(folder_name: &str) -> Option<String> {
        Self::friendly_date_with(folder_name, Timestamp::now(), &TimeZone::system())
    }

    /// The date of a folder name as people say it: "Today 22:38",
    /// "Yesterday 09:05", "11 Nov 22:38" (nil when the name has no date).
    ///
    /// Swift `friendlyDate(of:now:calendar:)`.
    pub fn friendly_date_with(folder_name: &str, now: Timestamp, time_zone: &TimeZone) -> Option<String> {
        const MONTHS: [&str; 12] =
            ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
        let date = time_zone.to_datetime(Self::date(folder_name, time_zone)?);
        let time = format!("{:02}:{:02}", date.hour(), date.minute());
        match days_between(date.date(), time_zone.to_datetime(now).date(), time_zone) {
            Some(0) => Some(format!("Today {time}")),
            Some(1) => Some(format!("Yesterday {time}")),
            _ => Some(format!("{} {} {time}", date.day(), MONTHS[date.month() as usize - 1])),
        }
    }

    /// Swift `sanitize(_:)` with `maxLength: 100`.
    pub fn sanitize(title: &str) -> String {
        Self::sanitize_with(title, 100)
    }

    /// A title safe as a file name: no path or reserved characters, no
    /// quotes or trailing period, single spaces, at most `max_length`.
    pub fn sanitize_with(title: &str, max_length: usize) -> String {
        let forbidden = |scalar: char| {
            matches!(
                scalar,
                '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\u{201C}' | '\u{201D}' | '\u{2018}' | '\u{2019}' | '`'
            ) || swift_compat::is_newline_scalar(scalar)
                || is_in_control_characters(scalar)
        };
        let cleaned: String = title.chars().map(|scalar| if forbidden(scalar) { ' ' } else { scalar }).collect();
        let cleaned = single_spaced(&cleaned);
        let cleaned = cleaned.trim_matches([' ', '.', '\'', '-', '–', '—']);
        if swift_compat::count(cleaned) > max_length {
            return swift_compat::trim_whitespaces(swift_compat::prefix(cleaned, max_length)).to_string();
        }
        cleaned.to_string()
    }

    /// Swift `folderName(current:title:)` with the current calendar.
    pub fn folder_name(current: &str, title: &str) -> String {
        Self::folder_name_with(current, title, &TimeZone::system())
    }

    /// `<title>-recording-yyyy-MM-dd-HH-mm`; the date comes from the current
    /// name in either form (the whole current name when it has no date).
    ///
    /// Swift `folderName(current:title:calendar:)`.
    pub fn folder_name_with(current: &str, title: &str, time_zone: &TimeZone) -> String {
        let base = if let Some(stem) = Self::stem(current) {
            stem
        } else if let Some(date) = Self::date(current, time_zone) {
            MeetingFileNames::from_start_with(date, time_zone).stem
        } else {
            current.to_string()
        };
        let clean = Self::slug(title);
        if clean.is_empty() { base } else { format!("{clean}-{base}") }
    }

    /// The meeting's main transcript: `<stem>.transcript.txt`. Meetings
    /// recorded before the files carried the stem have `<folder name>.txt`
    /// (once named) or `transcript.txt`.
    ///
    /// Swift `mainTranscript(in:)`.
    pub fn main_transcript(folder: &Path) -> PathBuf {
        let folder = &file_url(folder);
        if let Some(found) = Self::transcript(folder, MeetingFileNames::MAIN_TRANSCRIPT_SUFFIX) {
            return found;
        }
        let named = appending(folder, &(last_path_component(folder) + ".txt"));
        if swift_compat::file_exists(&named) {
            return named;
        }
        appending(folder, "transcript.txt")
    }

    /// The transcript as spoken (nil when the folder has none).
    ///
    /// Swift `originalTranscript(in:)`.
    pub fn original_transcript(folder: &Path) -> Option<PathBuf> {
        if let Some(found) = Self::transcript(folder, MeetingFileNames::ORIGINAL_TRANSCRIPT_SUFFIX) {
            return Some(found);
        }
        let old = appending(folder, "transcript.original.txt");
        swift_compat::file_exists(&old).then_some(old)
    }

    fn transcript(folder: &Path, suffix: &str) -> Option<PathBuf> {
        std::fs::read_dir(folder)
            .ok()?
            .filter_map(|entry| Some(entry.ok()?.file_name().to_string_lossy().into_owned()))
            .filter(|name| {
                swift_compat::has_prefix(name, MeetingFileNames::STEM_PREFIX) && swift_compat::has_suffix(name, suffix)
            })
            .min_by(|left, right| swift_compat::compare_strings(left, right))
            .map(|name| appending(folder, &name))
    }

    /// Renames the folder to `<title>-recording-<date>` (adding " (2)", …
    /// when taken). The files keep their names (their stem is the recording's);
    /// only a meeting recorded before the files carried the stem has its
    /// main transcript renamed to `<new folder name>.txt`.
    pub fn rename(folder: &Path, title: &str) -> anyhow::Result<PathBuf> {
        let folder = &file_url(folder);
        let wanted = Self::folder_name(&last_path_component(folder), title);
        let parent = swift_compat::deleting_last_path_component(folder);
        let mut target = appending(&parent, &wanted);
        let mut counter = 2;
        while standardized(&target) != standardized(folder) && swift_compat::file_exists(&target) {
            target = appending(&parent, &format!("{wanted} ({counter})"));
            counter += 1;
        }
        let old_main = last_path_component(&Self::main_transcript(folder));
        if standardized(&target) != standardized(folder) {
            swift_compat::move_item(folder, &target)?;
        }
        if swift_compat::has_prefix(&old_main, MeetingFileNames::STEM_PREFIX) {
            return Ok(target);
        }
        let from = appending(&target, &old_main);
        let to = appending(&target, &(last_path_component(&target) + ".txt"));
        if from != to && swift_compat::file_exists(&from) {
            swift_compat::move_item(&from, &to)?;
        }
        Ok(target)
    }

    pub const TITLE_PROMPT: &'static str = r#"You turn the user's spoken description of a meeting (Greek or English) into the meeting's title, written in English.
Format: "<topic> · <people>", for example "Onboarding plan · Maria" or "Release procedure · George, Helen, John Smith".
Topic: 2 to 8 words in sentence case, keeping the user's own words and the details they gave (subject, decisions, points); drop filler words and false starts, fix grammar, translate Greek into English.
People: the names the user mentioned, as they said them, separated by commas, without "with" or "and". When no person or team is mentioned, write only the topic.
Every title names a meeting, so never use words that only say it was one (meeting, discussion, call, chat, talk, conversation, sync, catch-up, get-together) or linking words like "about", "on", "regarding".
No date, no quotes, no trailing period, no slashes or colons. Output only the title."#;
}

/// `calendar.dateComponents([.day], from: startOfDay(from), to: startOfDay(to)).day`
/// as far as "Today" and "Yesterday" need it: 0, 1, or nil for any other
/// number of days.
///
/// PORT-NOTE: not the difference of the two dates. The calendar adds days to
/// the start of the first day and compares moments, so where the clocks skip
/// midnight (Beirut, Cairo, Santiago) a day that starts at 01:00 is still
/// "Today" on the day after it, and "Yesterday" two days after it.
fn days_between(from: jiff::civil::Date, to: jiff::civil::Date, time_zone: &TimeZone) -> Option<i64> {
    let start_of_day =
        |day: jiff::civil::Date| time_zone.clone().into_ambiguous_zoned_datetime(day.at(0, 0, 0, 0)).compatible().ok();
    let start = start_of_day(from)?;
    let target = start_of_day(to)?;
    if start >= target {
        return (start == target).then_some(0);
    }
    for days in 1..=2 {
        let moved = start.checked_add(jiff::Span::new().days(days)).ok()?;
        if moved == target {
            return (days == 1).then_some(1);
        }
        if moved > target {
            return Some(days - 1);
        }
    }
    None
}
