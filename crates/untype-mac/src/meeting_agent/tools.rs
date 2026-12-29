//! What the assistant can do: read the meeting. No tool changes anything.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use agent_rustlib::Error;
use agent_rustlib::agent::App;
use agent_rustlib::entry::Picture;
use agent_rustlib::store::Conversation;
use agent_rustlib::tools::{Cx, Tool, aside};
use serde_json::{Value, json};

use super::images;
use super::meeting_files::{
    AttachmentContent, Segment, TranscriptRange, attachment_content, clock, describe_attachment, parse_clock,
    read_attachments, read_segments, search, segments_in, speaker, text_page, transcript_text,
};
use super::office::read_office;
use crate::meeting_assistant::MeetingDocumentText;

pub const INSTRUCTIONS: &str = include_str!("instructions.txt");

const MAX_OUTPUT_CHARS: usize = 30_000;
/// Rows read of each sheet of a workbook.
const MAX_SHEET_ROWS: usize = 500;

/// The meeting the assistant looks at: set by untype, read by every tool.
#[derive(Clone, Debug, Default)]
pub struct Meeting {
    pub folder: PathBuf,
    pub is_recording: bool,
}

/// The assistant, for Agent-RustLib.
#[derive(Default)]
pub struct Assistant {
    pub meeting: Mutex<Meeting>,
}

impl Assistant {
    pub fn meeting(&self) -> MutexGuard<'_, Meeting> {
        self.meeting.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl App for Assistant {
    type Place = ();

    fn instructions(&self, _: &Conversation, _: Option<&()>) -> String {
        INSTRUCTIONS.to_string()
    }
}

struct Definition {
    name: &'static str,
    description: &'static str,
    /// JSON Schemas of the arguments.
    properties: Value,
    required: &'static [&'static str],
}

fn definitions() -> Vec<Definition> {
    vec![
        Definition {
            name: "meeting_overview",
            description: "How long the meeting is so far, how many lines its transcript has, who speaks, and the list of attachments.",
            properties: json!({}),
            required: &[],
        },
        Definition {
            name: "read_transcript",
            description: "Read the transcript of the meeting, whole or a part of it by time. Attachments are mentioned at their moments. Long answers are cut: read a narrower range then.",
            properties: json!({
                "from": {"type": "string", "description": "Start, as HH:MM:SS, MM:SS or seconds since the recording started. The beginning when omitted."},
                "to": {"type": "string", "description": "End, in the same form. The latest line when omitted."},
                "last_minutes": {"type": "integer", "minimum": 1, "maximum": 600, "description": "Only the last N minutes of what has been said so far."},
            }),
            required: &[],
        },
        Definition {
            name: "search_transcript",
            description: "Find the lines of the transcript that contain all the given words (case and accents ignored), each with the line before and after it. Try the word as speech recognition may have written it, in Greek and in English.",
            properties: json!({
                "query": {"type": "string", "description": "One or more words"},
                "max_results": {"type": "integer", "minimum": 1, "maximum": 50, "description": "15 when omitted"},
            }),
            required: &["query"],
        },
        Definition {
            name: "read_attachment",
            description: "Look at one attachment of the meeting by its number (from meeting_overview or the transcript): a picture is shown to you; text, text files, PDF, Word (.docx, .doc, .rtf), Excel (.xlsx) and PowerPoint (.pptx) files are returned as text. A long document comes in parts of 40 000 characters: read on with offset. A PDF of scanned pages has no text to return.",
            properties: json!({
                "id": {"type": "integer", "minimum": 1, "description": "The attachment's number"},
                "offset": {"type": "integer", "minimum": 0, "description": "Where to read on in a long document, in characters (given at the end of the previous part)"},
            }),
            required: &["id"],
        },
    ]
}

/// The tools, as the library runs them.
pub fn tools() -> Vec<Tool<Assistant>> {
    let tool = |definition: Definition| {
        let Definition { name, description, properties, required } = definition;
        Tool::new("meeting", name, description, properties, required, move |arguments, cx: Cx<Assistant>| {
            let meeting = cx.app().meeting().clone();
            // Reading a document keeps a thread busy.
            aside(move || {
                let (text, picture) = run(name, &arguments.0, &meeting).map_err(Error::bad)?;
                Ok(agent_rustlib::tools::Output { picture, ..agent_rustlib::tools::Output::new(text, Value::Null) })
            })
        })
    };
    definitions().into_iter().map(tool).collect()
}

/// What a tool answered; an error is told to the model, which can try again.
pub type Output = Result<(String, Option<Picture>), String>;

/// What is wrong with the arguments of a call, `None` when nothing is.
fn problems(tool: &Definition, arguments: &Value) -> Option<String> {
    let Some(arguments) = arguments.as_object() else {
        return Some("  - expected object".to_string());
    };
    let mut problems = Vec::new();
    for name in tool.required {
        if !arguments.contains_key(*name) {
            problems.push(format!("  - {name}: required"));
        }
    }
    for (name, property) in tool.properties.as_object().into_iter().flatten() {
        let Some(value) = arguments.get(name) else {
            continue;
        };
        let got = match value {
            Value::Null => "null",
            Value::Bool(_) => "boolean",
            Value::Number(_) => "number",
            Value::String(_) => "string",
            Value::Array(_) => "array",
            Value::Object(_) => "object",
        };
        if property["type"] == "string" {
            if !value.is_string() {
                problems.push(format!("  - {name}: expected string, got {got}"));
            }
            continue;
        }
        let Some(number) = value.as_f64().filter(|number| number.fract() == 0.0) else {
            problems.push(format!("  - {name}: expected integer, got {got}"));
            continue;
        };
        if let Some(minimum) = property["minimum"].as_i64().filter(|minimum| number < *minimum as f64) {
            problems.push(format!("  - {name}: expected >= {minimum}"));
        }
        if let Some(maximum) = property["maximum"].as_i64().filter(|maximum| number > *maximum as f64) {
            problems.push(format!("  - {name}: expected <= {maximum}"));
        }
    }
    (!problems.is_empty()).then(|| problems.join("\n"))
}

/// Runs a tool.
pub fn run(name: &str, arguments: &Value, meeting: &Meeting) -> Output {
    let Some(tool) = definitions().into_iter().find(|tool| tool.name == name) else {
        return Err(format!("Tool {name} is not available"));
    };
    if let Some(problems) = problems(&tool, arguments) {
        return Err(format!("Validation failed for tool \"{name}\":\n{problems}"));
    }
    let integer = |key: &str| arguments.get(key).and_then(Value::as_f64).map(|number| number as i64);
    let folder = &meeting.folder;
    match name {
        "meeting_overview" => Ok(text(overview(meeting))),
        "read_transcript" => read_transcript(folder, arguments, integer("last_minutes")).map(text),
        "search_transcript" => {
            let query = arguments["query"].as_str().unwrap_or_default();
            let blocks = search(&read_segments(folder), query, integer("max_results").unwrap_or(15) as usize);
            Ok(text(if blocks.is_empty() { format!("No line contains \"{query}\".") } else { blocks.join("\n--\n") }))
        }
        _ => read_attachment(folder, integer("id").unwrap_or_default(), integer("offset").unwrap_or(0) as usize),
    }
}

fn text(value: String) -> (String, Option<Picture>) {
    let units: Vec<u16> = value.encode_utf16().collect();
    if units.len() <= MAX_OUTPUT_CHARS {
        return (value, None);
    }
    let shown = String::from_utf16_lossy(&units[..MAX_OUTPUT_CHARS]);
    (format!("{shown}\n\n[cut: {} characters in all; ask for a narrower range]", units.len()), None)
}

fn span(segments: &[Segment]) -> (f64, f64) {
    let first = segments.first().map_or(0.0, |segment| segment.start_ms);
    (first, segments.last().map_or(0.0, |segment| segment.end_ms))
}

fn overview(meeting: &Meeting) -> String {
    let segments = read_segments(&meeting.folder);
    let attachments = read_attachments(&meeting.folder);
    let mut speakers: Vec<(String, usize)> = Vec::new();
    for segment in &segments {
        let name = speaker(segment);
        match speakers.iter_mut().find(|(known, _)| *known == name) {
            Some((_, count)) => *count += 1,
            None => speakers.push((name, 1)),
        }
    }
    let speakers: Vec<String> = speakers.into_iter().map(|(name, count)| format!("{name} {count}")).collect();
    let (first, last) = span(&segments);
    [
        if meeting.is_recording { "The meeting is being recorded now." } else { "The recording has ended." }.to_string(),
        format!("Transcript: {} lines, from {} to {}.", segments.len(), clock(first), clock(last)),
        format!("Lines per speaker: {}.", if speakers.is_empty() { "none yet".to_string() } else { speakers.join(", ") }),
        if attachments.is_empty() {
            "No attachments.".to_string()
        } else {
            let list: Vec<String> = attachments.iter().map(describe_attachment).collect();
            format!("Attachments:\n{}", list.join("\n"))
        },
    ]
    .join("\n")
}

fn read_transcript(folder: &Path, arguments: &Value, last_minutes: Option<i64>) -> Result<String, String> {
    let time = |key: &str| match arguments.get(key).and_then(Value::as_str) {
        None => Ok(None),
        Some(value) => {
            parse_clock(value).map(Some).ok_or_else(|| format!("\"{value}\" is not a time: use HH:MM:SS, MM:SS or seconds"))
        }
    };
    let range = TranscriptRange { from_ms: time("from")?, to_ms: time("to")?, last_minutes };
    let segments = segments_in(&read_segments(folder), range);
    if segments.is_empty() {
        return Ok("Nothing was said in that part of the meeting.".to_string());
    }
    let (first, last) = span(&segments);
    let attachments = read_attachments(folder);
    let within = attachments.iter().filter(|attachment| (first..=last).contains(&attachment.offset_ms));
    Ok(transcript_text(&segments, within))
}

fn read_attachment(folder: &Path, id: i64, offset: usize) -> Output {
    let attachments = read_attachments(folder);
    let found = attachments
        .iter()
        .find(|attachment| attachment.id == id)
        .ok_or_else(|| format!("there is no attachment #{id}"))?;
    let title = format!("Attachment {}", describe_attachment(found));
    let whole = match attachment_content(folder, found) {
        AttachmentContent::Unreadable(reason) => return Ok((format!("{title} — {reason}."), None)),
        AttachmentContent::Image(path) => {
            let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
            return Ok(match images::prepare(&bytes) {
                Some(picture) => (format!("{title}:"), Some(picture)),
                None => (format!("{title} — the picture is damaged or of a kind that cannot be read."), None),
            });
        }
        AttachmentContent::Text(text) => text,
        AttachmentContent::Office(path) => read_office(&path, MAX_SHEET_ROWS)?,
        AttachmentContent::System(path) => MeetingDocumentText::extract(&path).map_err(|failure| failure.message)?,
    };
    if whole.trim().is_empty() {
        let reason = "has no text that can be read (a PDF of scanned pages, or an empty document)";
        return Ok((format!("{title} {reason}."), None));
    }
    // Parts of MAX_TEXT_CHARS, not cut again by the general limit.
    Ok((format!("{title}:\n\n{}", text_page(&whole, offset)), None))
}
