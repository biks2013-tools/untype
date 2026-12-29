//! What the assistant reads of a meeting: `<stem>.segments.jsonl` (the
//! transcript, written while the meeting goes on) and
//! `<stem>.attachments.json`, as untype's recorder writes them.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;
use unicode_normalization::UnicodeNormalization as _;

/// One line of the transcript. Times are milliseconds since the start.
#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub start_ms: f64,
    pub end_ms: f64,
    pub is_you: bool,
    pub speaker: Option<String>,
    pub text: String,
    pub english: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Attachment {
    pub id: i64,
    pub offset_ms: f64,
    pub time: String,
    /// `text`, `image`, `file` or `folder`.
    pub kind: String,
    /// Its path inside the meeting folder.
    pub file: String,
    pub bytes: Option<i64>,
    pub original_name: Option<String>,
    pub characters: Option<i64>,
    pub width: Option<i64>,
    pub height: Option<i64>,
}

fn file_with_suffix(folder: &Path, suffix: &str) -> Option<PathBuf> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .ok()?
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.starts_with("recording-") && name.ends_with(suffix))
        .collect();
    names.sort();
    names.into_iter().next().map(|name| folder.join(name))
}

fn string(value: &Value, key: &str) -> Option<String> {
    value.get(key)?.as_str().map(str::to_string)
}

/// The transcript so far, in time order. A line still being written is left
/// out until it is whole.
pub fn read_segments(folder: &Path) -> Vec<Segment> {
    let Some(bytes) = file_with_suffix(folder, ".segments.jsonl").and_then(|file| std::fs::read(file).ok()) else {
        return Vec::new();
    };
    let mut segments: Vec<Segment> = String::from_utf8_lossy(&bytes)
        .lines()
        .filter_map(|line| {
            let value: Value = serde_json::from_str(line).ok()?;
            let start_ms = value.get("startMs")?.as_f64()?;
            Some(Segment {
                start_ms,
                end_ms: value.get("endMs").and_then(Value::as_f64).unwrap_or(start_ms),
                is_you: value.get("side").and_then(Value::as_str) == Some("you"),
                speaker: string(&value, "speaker"),
                text: string(&value, "text")?,
                english: string(&value, "english"),
            })
        })
        .collect();
    segments.sort_by(|a, b| a.start_ms.total_cmp(&b.start_ms));
    segments
}

pub fn read_attachments(folder: &Path) -> Vec<Attachment> {
    let index: Option<Value> = file_with_suffix(folder, ".attachments.json")
        .and_then(|file| std::fs::read(file).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok());
    let items = index.as_ref().and_then(|index| index.get("attachments")?.as_array());
    items
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let number = |key: &str| item.get(key).and_then(Value::as_f64).map(|number| number as i64);
            Some(Attachment {
                id: number("id")?,
                offset_ms: item.get("offsetMs")?.as_f64()?,
                time: string(item, "time").unwrap_or_default(),
                kind: string(item, "kind")?,
                file: string(item, "file")?,
                bytes: number("bytes"),
                original_name: string(item, "originalName"),
                characters: number("characters"),
                width: number("width"),
                height: number("height"),
            })
        })
        .collect()
}

/// `00:12:34`
pub fn clock(ms: f64) -> String {
    let seconds = (ms / 1000.0).floor().max(0.0) as u64;
    format!("{:02}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60)
}

/// `12:34`, `00:12:34` or a number of seconds, as milliseconds.
pub fn parse_clock(value: &str) -> Option<f64> {
    let text = value.trim();
    let is_number = |text: &str| {
        !text.is_empty()
            && !text.starts_with('.')
            && !text.ends_with('.')
            && text.chars().all(|c| c.is_ascii_digit() || c == '.')
    };
    if is_number(text) && !text.contains(':') {
        return text.parse::<f64>().ok().map(|seconds| (seconds * 1000.0).round());
    }
    let parts: Vec<f64> = text
        .split(':')
        .map(|part| Some(part.trim()).filter(|part| is_number(part)).and_then(|part| part.parse().ok()))
        .collect::<Option<_>>()?;
    let (hours, minutes, seconds) = match parts[..] {
        [hours, minutes, seconds] => (hours, minutes, seconds),
        [minutes, seconds] => (0.0, minutes, seconds),
        _ => return None,
    };
    Some(((hours * 60.0 + minutes) * 60.0 + seconds) * 1000.0)
}

pub fn speaker(segment: &Segment) -> String {
    match (&segment.speaker, segment.is_you) {
        (None, true) => "You".to_string(),
        (Some(speaker), true) => format!("Person {speaker}"),
        (None, false) => "Call".to_string(),
        (Some(speaker), false) => format!("Speaker {speaker}"),
    }
}

/// `[00:12:15] Speaker 3: text`, with the English text after it when the
/// meeting has one.
pub fn line(segment: &Segment) -> String {
    let english = match &segment.english {
        Some(english) if *english != segment.text => format!("  (English: {english})"),
        _ => String::new(),
    };
    format!("[{}] {}: {}{english}", clock(segment.start_ms), speaker(segment), segment.text)
}

#[derive(Clone, Copy, Debug, Default)]
pub struct TranscriptRange {
    pub from_ms: Option<f64>,
    pub to_ms: Option<f64>,
    pub last_minutes: Option<i64>,
}

pub fn segments_in(segments: &[Segment], range: TranscriptRange) -> Vec<Segment> {
    let mut from = range.from_ms.unwrap_or(0.0);
    let to = range.to_ms.unwrap_or(f64::INFINITY);
    if let Some(minutes) = range.last_minutes {
        let end = segments.last().map_or(0.0, |segment| segment.end_ms);
        from = from.max(end - minutes as f64 * 60_000.0);
    }
    segments.iter().filter(|segment| segment.end_ms >= from && segment.start_ms <= to).cloned().collect()
}

pub fn describe_attachment(attachment: &Attachment) -> String {
    let number = |number: Option<i64>| number.map_or("?".to_string(), |number| number.to_string());
    let name = attachment.original_name.as_deref().unwrap_or_default();
    let what = match attachment.kind.as_str() {
        "image" => format!("picture {}×{}", number(attachment.width), number(attachment.height)),
        "text" => format!("text, {} characters", number(attachment.characters)),
        "folder" => format!("folder \"{name}\""),
        _ => format!(
            "file \"{name}\"{}",
            attachment.bytes.map(|bytes| format!(", {bytes} bytes")).unwrap_or_default()
        ),
    };
    format!("#{} at {}: {what}", attachment.id, attachment.time)
}

/// The transcript with each attachment mentioned at its moment.
pub fn transcript_text<'a>(segments: &[Segment], attachments: impl IntoIterator<Item = &'a Attachment>) -> String {
    let mut rows: Vec<(f64, String)> = segments.iter().map(|segment| (segment.start_ms, line(segment))).collect();
    rows.extend(attachments.into_iter().map(|attachment| {
        let text = format!("[{}] (attachment {})", attachment.time, describe_attachment(attachment));
        (attachment.offset_ms, text)
    }));
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    rows.into_iter().map(|(_, text)| text).collect::<Vec<_>>().join("\n")
}

/// Without accents and case.
fn fold(text: &str) -> String {
    static MARKS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{M}").expect("valid pattern"));
    MARKS.replace_all(&text.nfd().collect::<String>(), "").to_lowercase()
}

/// Lines that hold every word of `query` (case and accents ignored), each
/// with the line before and after it.
pub fn search(segments: &[Segment], query: &str, max_results: usize) -> Vec<String> {
    let folded = fold(query);
    let words: Vec<&str> = folded.split_whitespace().collect();
    if words.is_empty() {
        return Vec::new();
    }
    segments
        .iter()
        .enumerate()
        .filter(|(_, segment)| {
            let text = fold(&format!("{} {}", segment.text, segment.english.as_deref().unwrap_or_default()));
            words.iter().all(|word| text.contains(word))
        })
        .take(max_results)
        .map(|(index, _)| {
            let around = &segments[index.saturating_sub(1)..(index + 2).min(segments.len())];
            around.iter().map(line).collect::<Vec<_>>().join("\n")
        })
        .collect()
}

/// The last `minutes` of the transcript, sent along with every question.
pub fn meeting_now(folder: &Path, is_recording: bool, minutes: i64) -> String {
    let segments = read_segments(folder);
    let attachments = read_attachments(folder);
    let end = segments.last().map_or(0.0, |segment| segment.end_ms);
    let recent = segments_in(&segments, TranscriptRange { last_minutes: Some(minutes), ..Default::default() });
    let from = recent.first().map_or(end, |segment| segment.start_ms);
    [
        format!(
            "{}. Transcript so far: {} lines, up to {}. Attachments: {}.",
            if is_recording { "The meeting is being recorded" } else { "The recording has ended" },
            segments.len(),
            clock(end),
            attachments.len()
        ),
        if recent.is_empty() {
            "Nothing has been said yet.".to_string()
        } else {
            format!("The last {minutes} minutes:")
        },
        transcript_text(&recent, attachments.iter().filter(|attachment| attachment.offset_ms >= from)),
    ]
    .join("\n")
}

const TEXT_EXTENSIONS: [&str; 21] = [
    "txt", "md", "csv", "tsv", "json", "jsonl", "xml", "html", "htm", "yaml", "yml", "log", "swift", "ts", "js", "py",
    "sql", "sh", "css", "ini", "toml",
];
const IMAGE_EXTENSIONS: [&str; 6] = ["png", "jpg", "jpeg", "gif", "webp", "bmp"];
const OFFICE_EXTENSIONS: [&str; 6] = ["docx", "dotx", "xlsx", "xlsm", "pptx", "potx"];
/// Read with the system's readers (`MeetingDocumentText`).
const SYSTEM_EXTENSIONS: [&str; 3] = ["pdf", "doc", "rtf"];

#[derive(Clone, Debug, PartialEq)]
pub enum AttachmentContent {
    Text(String),
    Image(PathBuf),
    Office(PathBuf),
    System(PathBuf),
    Unreadable(String),
}

/// What an attachment holds, as far as the assistant can read it. The file
/// must be inside the meeting folder.
pub fn attachment_content(folder: &Path, attachment: &Attachment) -> AttachmentContent {
    let gone = || AttachmentContent::Unreadable("its file is no longer in the meeting folder".to_string());
    if attachment.file.contains("..") {
        return gone();
    }
    // An absolute path would replace the folder in `join`.
    let path = folder.join(attachment.file.trim_start_matches('/'));
    if !path.exists() {
        return gone();
    }
    if attachment.kind == "folder" || path.is_dir() {
        let mut names: Vec<String> = std::fs::read_dir(&path)
            .into_iter()
            .flatten()
            .filter_map(|entry| Some(entry.ok()?.file_name().to_string_lossy().into_owned()))
            .collect();
        names.sort();
        names.truncate(200);
        return AttachmentContent::Text(format!("A folder with: {}", names.join(", ")));
    }
    let extension = path.extension().map(|extension| extension.to_string_lossy().to_lowercase()).unwrap_or_default();
    let is_one_of = |extensions: &[&str]| extensions.contains(&extension.as_str());
    if attachment.kind == "image" || is_one_of(&IMAGE_EXTENSIONS) {
        return AttachmentContent::Image(path);
    }
    if attachment.kind == "text" || is_one_of(&TEXT_EXTENSIONS) {
        return match std::fs::read(&path) {
            Ok(bytes) => AttachmentContent::Text(String::from_utf8_lossy(&bytes).into_owned()),
            Err(error) => AttachmentContent::Unreadable(format!("its file cannot be read ({error})")),
        };
    }
    if is_one_of(&OFFICE_EXTENSIONS) {
        return AttachmentContent::Office(path);
    }
    if is_one_of(&SYSTEM_EXTENSIONS) {
        return AttachmentContent::System(path);
    }
    let kind = if extension.is_empty() { "(none)".to_string() } else { format!(".{extension}") };
    AttachmentContent::Unreadable(format!(
        "files of type {kind} cannot be read by the assistant (it reads pictures, text files, PDF, Word, Excel and PowerPoint)"
    ))
}

pub const MAX_TEXT_CHARS: usize = 40_000;

/// `MAX_TEXT_CHARS` of `text` from `offset`, saying how to read on when
/// there is more. Offsets are UTF-16 units, as they were in the first
/// version of the assistant (JavaScript).
pub fn text_page(text: &str, offset: usize) -> String {
    let units: Vec<u16> = text.encode_utf16().collect();
    if offset >= units.len() && !units.is_empty() {
        return format!("[nothing from character {offset}: the text has {} characters]", units.len());
    }
    let end = units.len().min(offset + MAX_TEXT_CHARS);
    let page = String::from_utf16_lossy(&units[offset.min(end)..end]);
    if end < units.len() {
        format!("{page}\n\n[characters {offset}–{end} of {}: read on with offset {end}]", units.len())
    } else {
        page
    }
}
