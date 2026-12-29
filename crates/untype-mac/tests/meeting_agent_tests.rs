//! The meeting assistant's agent: what it reads of a meeting, what it asks
//! each provider and how it understands the answers. The first tests are
//! those of the TypeScript agent it took the place of (`agent/test`).
#![cfg(feature = "models")]

use std::io::Write as _;
use std::path::Path;

use base64::Engine as _;
use serde_json::{Value, json};
use tempfile::TempDir;
use agent_rustlib::agent::messages;
use agent_rustlib::entry::{Body, Picture};
use agent_rustlib::llm::{Message, Model, Request};
use agent_rustlib::store::{JsonlStore, Store as _};
use untype_mac::meeting_agent::catalog::{Provider, listing};
use untype_mac::meeting_agent::conversation;
use untype_mac::meeting_agent::images::prepare;
use untype_mac::meeting_agent::meeting_files::*;
use untype_mac::meeting_agent::office::read_office;
use untype_mac::meeting_agent::tools::{self, Meeting};

// MARK: - The meeting

fn meeting() -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    let write = |name: &str, text: &str| std::fs::write(folder.path().join(name), text).unwrap();
    let segments = [
        json!({"startMs": 65_000, "endMs": 70_000, "side": "call", "speaker": "1", "language": "el", "text": "Ο προϋπολογισμός είναι έτοιμος", "english": "The budget is ready"}),
        json!({"startMs": 1_000, "endMs": 4_000, "side": "you", "text": "Καλημέρα"}),
        json!({"startMs": 400_000, "endMs": 405_000, "side": "call", "speaker": "2", "text": "We ship on Friday"}),
    ];
    let lines: Vec<String> = segments.iter().map(Value::to_string).collect();
    write("recording-2026-11-20-10-30.segments.jsonl", &format!("{}\n{{\"startMs\": 9", lines.join("\n")));
    std::fs::create_dir(folder.path().join("attachments")).unwrap();
    write("attachments/001-00-01-10-text.txt", "the note");
    write("attachments/002-00-06-41-report.pdf", "%PDF");
    let attachments = json!({"version": 1, "attachments": [
        {"id": 1, "clip": 1, "offsetMs": 70_500, "time": "00:01:10", "attachedAt": "x", "kind": "text", "file": "attachments/001-00-01-10-text.txt", "characters": 8},
        {"id": 2, "clip": 2, "offsetMs": 401_000, "time": "00:06:41", "attachedAt": "x", "kind": "file", "file": "attachments/002-00-06-41-report.pdf", "originalName": "report.pdf", "bytes": 4},
    ]});
    write("recording-2026-11-20-10-30.attachments.json", &attachments.to_string());
    folder
}

#[test]
fn the_transcript_is_read_in_time_order_without_the_line_still_being_written() {
    let folder = meeting();
    let segments = read_segments(folder.path());
    assert_eq!(segments.iter().map(|segment| segment.start_ms).collect::<Vec<_>>(), [1_000.0, 65_000.0, 400_000.0]);
    let text = transcript_text(&segments, &read_attachments(folder.path()));
    assert_eq!(
        text.lines().collect::<Vec<_>>(),
        [
            "[00:00:01] You: Καλημέρα",
            "[00:01:05] Speaker 1: Ο προϋπολογισμός είναι έτοιμος  (English: The budget is ready)",
            "[00:01:10] (attachment #1 at 00:01:10: text, 8 characters)",
            "[00:06:40] Speaker 2: We ship on Friday",
            "[00:06:41] (attachment #2 at 00:06:41: file \"report.pdf\", 4 bytes)",
        ]
    );
}

#[test]
fn times_ranges_and_search() {
    let folder = meeting();
    let segments = read_segments(folder.path());
    assert_eq!(clock(754_300.0), "00:12:34");
    assert_eq!(parse_clock("12:34"), Some(754_000.0));
    assert_eq!(parse_clock("01:00:00"), Some(3_600_000.0));
    assert_eq!(parse_clock("90"), Some(90_000.0));
    assert_eq!(parse_clock("1.5"), Some(1_500.0));
    for no_time in ["soon", "", "1:2:3:4", "-5", "inf", "a:b"] {
        assert_eq!(parse_clock(no_time), None, "{no_time}");
    }
    let starts = |range| segments_in(&segments, range).iter().map(|segment| segment.start_ms).collect::<Vec<_>>();
    assert_eq!(starts(TranscriptRange { from_ms: Some(60_000.0), to_ms: Some(120_000.0), last_minutes: None }), [65_000.0]);
    assert_eq!(starts(TranscriptRange { last_minutes: Some(2), ..Default::default() }), [400_000.0]);
    // Accents and case are ignored; the English text counts too.
    assert_eq!(search(&segments, "προυπολογισμος", 5).len(), 1);
    assert_eq!(search(&segments, "BUDGET ready", 5).len(), 1);
    assert_eq!(search(&segments, "nothing here", 5).len(), 0);
    assert_eq!(search(&segments, "  ", 5).len(), 0);
}

#[test]
fn attachments_say_what_they_hold_and_nothing_outside_the_folder_is_read() {
    let folder = meeting();
    let attachments = read_attachments(folder.path());
    let [note, pdf] = &attachments[..] else { panic!() };
    let content = |attachment: &Attachment, file: &str| {
        attachment_content(folder.path(), &Attachment { file: file.to_string(), ..attachment.clone() })
    };
    assert_eq!(content(note, &note.file), AttachmentContent::Text("the note".to_string()));
    assert_eq!(content(pdf, &pdf.file), AttachmentContent::System(folder.path().join(&pdf.file)));
    std::fs::write(folder.path().join("attachments/003-x.docx"), "").unwrap();
    std::fs::write(folder.path().join("attachments/004-x.zip"), "").unwrap();
    assert!(matches!(content(pdf, "attachments/003-x.docx"), AttachmentContent::Office(_)));
    for file in ["attachments/004-x.zip", "../secret.txt", "/etc/hosts", "attachments/none.txt"] {
        assert!(matches!(content(note, file), AttachmentContent::Unreadable(_)) || file.ends_with("zip"), "{file}");
    }
    assert!(matches!(content(pdf, "attachments/004-x.zip"), AttachmentContent::Unreadable(_)));
}

#[test]
fn every_question_carries_the_last_minutes_of_the_meeting() {
    let folder = meeting();
    let now = meeting_now(folder.path(), true, 3);
    for part in ["being recorded", "3 lines, up to 00:06:45", "We ship on Friday", "attachment #2"] {
        assert!(now.contains(part), "{part}");
    }
    assert!(!now.contains("Καλημέρα"));
    let empty = tempfile::tempdir().unwrap();
    assert!(meeting_now(empty.path(), false, 3).contains("Nothing has been said yet."));
}

#[test]
fn a_long_document_is_read_in_parts() {
    // Offsets count as JavaScript did: an emoji is two.
    let text = format!("{}{}", "a".repeat(MAX_TEXT_CHARS), "😀".repeat(5));
    let first = text_page(&text, 0);
    assert!(first.starts_with(&"a".repeat(100)));
    let total = MAX_TEXT_CHARS + 10;
    assert!(first.ends_with(&format!("[characters 0–{MAX_TEXT_CHARS} of {total}: read on with offset {MAX_TEXT_CHARS}]")));
    assert_eq!(text_page(&text, MAX_TEXT_CHARS), "😀".repeat(5));
    assert!(text_page(&text, MAX_TEXT_CHARS + 500).contains("nothing from character"));
    assert_eq!(text_page("short", 0), "short");
}

// MARK: - Documents and pictures

/// A ZIP with deflated entries.
fn zip(files: &[(&str, &str)]) -> Vec<u8> {
    let (mut archive, mut directory) = (Vec::new(), Vec::new());
    for (name, text) in files {
        let mut encoder = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(text.as_bytes()).unwrap();
        let data = encoder.finish().unwrap();
        let offset = archive.len() as u32;
        let mut common = Vec::new();
        for field in [20u16, 0x0800, 8, 0, 0x21] {
            common.extend(field.to_le_bytes());
        }
        for field in [0, data.len() as u32, text.len() as u32] {
            common.extend(field.to_le_bytes());
        }
        common.extend((name.len() as u16).to_le_bytes());
        common.extend(0u16.to_le_bytes());
        archive.extend(0x0403_4b50u32.to_le_bytes());
        archive.extend(&common);
        archive.extend(name.as_bytes());
        archive.extend(data);
        directory.extend(0x0201_4b50u32.to_le_bytes());
        directory.extend(20u16.to_le_bytes());
        directory.extend(&common);
        directory.extend([0; 10]);
        directory.extend(offset.to_le_bytes());
        directory.extend(name.as_bytes());
    }
    let start = archive.len() as u32;
    archive.extend(&directory);
    archive.extend(0x0605_4b50u32.to_le_bytes());
    archive.extend([0; 4]);
    archive.extend((files.len() as u16).to_le_bytes());
    archive.extend((files.len() as u16).to_le_bytes());
    archive.extend((directory.len() as u32).to_le_bytes());
    archive.extend(start.to_le_bytes());
    archive.extend([0; 2]);
    archive
}

fn office(name: &str, files: &[(&str, &str)], max_rows: usize) -> String {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join(name);
    std::fs::write(&path, zip(files)).unwrap();
    read_office(&path, max_rows).unwrap()
}

const RELATIONSHIPS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

#[test]
fn word_files_are_read_as_text() {
    let document = r#"<w:document><w:body>
        <w:p><w:pPr><w:pStyle w:val="berschrift1"/></w:pPr><w:r><w:t>Budget plan</w:t></w:r></w:p>
        <w:p><w:r><w:t xml:space="preserve">Second &amp; </w:t><w:tab/><w:t>l&#x3B1;st</w:t></w:r></w:p>
        <w:p><w:pPr><w:numPr></w:numPr></w:pPr><w:r><w:t>a point</w:t></w:r></w:p>
        <w:tbl><w:tr><w:tc><w:p><w:r><w:t>A</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>B</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
        </w:body></w:document>"#;
    let styles = r#"<w:styles><w:style w:type="paragraph" w:styleId="berschrift1"><w:name w:val="heading 2"/></w:style></w:styles>"#;
    let text = office("a.docx", &[("word/document.xml", document), ("word/styles.xml", styles)], 10);
    assert_eq!(text, "## Budget plan\nSecond & \tlαst\n- a point\n| A | B |");
}

#[test]
fn powerpoint_files_are_read_as_text() {
    let relationship = |id: &str, kind: &str, target: &str| {
        format!(r#"<Relationships><Relationship Id="{id}" Type="{RELATIONSHIPS}/{kind}" Target="{target}"/></Relationships>"#)
    };
    let text = office(
        "a.pptx",
        &[
            ("ppt/presentation.xml", r#"<p:presentation><p:sldIdLst><p:sldId id="256" r:id="rId1"/></p:sldIdLst></p:presentation>"#),
            ("ppt/_rels/presentation.xml.rels", &relationship("rId1", "slide", "slides/slide1.xml")),
            ("ppt/slides/slide1.xml", "<p:sld><p:sp><a:p><a:r><a:t>Roadmap 2027</a:t></a:r></a:p></p:sp></p:sld>"),
            ("ppt/slides/_rels/slide1.xml.rels", &relationship("rId9", "notesSlide", "../notesSlides/notesSlide1.xml")),
            (
                "ppt/notesSlides/notesSlide1.xml",
                r#"<p:notes><p:sp><a:p><a:t>Say it slowly</a:t></a:p></p:sp><p:sp><p:ph type="sldNum" idx="5"/><a:p><a:t>1</a:t></a:p></p:sp></p:notes>"#,
            ),
        ],
        10,
    );
    assert_eq!(text, "## Slide 1\nRoadmap 2027\n\nNotes:\nSay it slowly");
}

#[test]
fn excel_files_are_read_as_text() {
    let relationships = format!(
        r#"<Relationships><Relationship Id="rId1" Type="{RELATIONSHIPS}/worksheet" Target="/xl/worksheets/sheet1.xml"/></Relationships>"#
    );
    // As some reporting tools write it, with a prefix on every element.
    let sheet = r#"<x:worksheet><x:sheetData>
        <x:row r="1"><x:c r="A1" t="s"><x:v>0</x:v></x:c><x:c r="C1"><x:v>12</x:v></x:c></x:row>
        <x:row r="2"><x:c r="A2" t="s"><x:v>1</x:v></x:c><x:c r="B2" s="1"><x:v>45992</x:v></x:c><x:c r="C2" s="1"><x:v>45992.5</x:v></x:c></x:row>
        <x:row r="3"><x:c r="A3" t="b"><x:v>1</x:v></x:c><x:c r="B3"><x:f>A1+1</x:f></x:c><x:c r="C3" t="inlineStr"><x:is><x:t>in</x:t></x:is></x:c></x:row>
        <x:row r="4"/><x:row r="5"><x:c r="A5"><x:v>1</x:v></x:c></x:row>
        </x:sheetData></x:worksheet>"#;
    let text = office(
        "a.xlsx",
        &[
            ("xl/workbook.xml", r#"<workbook><sheets><sheet name="Costs" sheetId="1" r:id="rId1"/></sheets></workbook>"#),
            ("xl/_rels/workbook.xml.rels", &relationships),
            ("xl/sharedStrings.xml", "<sst><si><t>Item</t></si><si><t>Licen</t><t>ces</t></si></sst>"),
            ("xl/styles.xml", r#"<styleSheet><cellXfs count="2"><xf numFmtId="0"/><xf numFmtId="14"/></cellXfs></styleSheet>"#),
            ("xl/worksheets/sheet1.xml", sheet),
        ],
        3,
    );
    let lines: Vec<&str> = text.lines().collect();
    assert!(lines[0].starts_with("## Sheet \"Costs\" ("));
    assert_eq!(lines[1..4], ["1\tItem\t\t12", "2\tLicences\t2025-12-01\t2025-12-01 12:00:00", "3\tTRUE\t=A1+1\tin"]);
    assert!(lines[4].ends_with("more row(s) not shown]"));
}

#[test]
fn a_damaged_document_is_an_error_not_a_crash() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("a.docx");
    let whole = zip(&[("word/document.xml", "<w:body><w:p><w:t>x</w:t></w:p></w:body>")]);
    for length in 0..whole.len() {
        std::fs::write(&path, &whole[..length]).unwrap();
        assert!(read_office(&path, 10).is_err(), "{length}");
    }
    for index in 0..whole.len() {
        let mut broken = whole.clone();
        broken[index] ^= 0xff;
        std::fs::write(&path, &broken).unwrap();
        let _ = read_office(&path, 10);
    }
}

fn png(width: u32, height: u32) -> Vec<u8> {
    let mut file = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |kind: &[u8], data: &[u8]| {
        file.extend((data.len() as u32).to_be_bytes());
        file.extend([kind, data].concat());
        let mut sum = flate2::Crc::new();
        sum.update(&[kind, data].concat());
        file.extend(sum.sum().to_be_bytes());
    };
    chunk(b"IHDR", &[&width.to_be_bytes()[..], &height.to_be_bytes(), &[8, 0, 0, 0, 0]].concat());
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    for _ in 0..height {
        encoder.write_all(&vec![0; width as usize + 1]).unwrap();
    }
    chunk(b"IDAT", &encoder.finish().unwrap());
    chunk(b"IEND", &[]);
    file
}

fn bytes(picture: &Picture) -> Vec<u8> {
    base64::engine::general_purpose::STANDARD.decode(&picture.data).unwrap()
}

fn png_size(bytes: &[u8]) -> (u32, u32) {
    let at = |at: usize| u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap());
    (at(16), at(20))
}

#[test]
fn pictures_are_made_ready_for_the_model() {
    let small = png(20, 10);
    assert_eq!(bytes(&prepare(&small).unwrap()), small, "sent as it is");
    let large = prepare(&png(4000, 1000)).unwrap();
    assert_eq!((large.media_type.as_str(), png_size(&bytes(&large))), ("image/png", (2000, 500)));
    // A photograph taken sideways (60×40, EXIF orientation 6) is turned upright.
    let upright = prepare(include_bytes!("fixtures/meeting_agent_sideways.jpg")).unwrap();
    assert_eq!(upright.media_type, "image/jpeg");
    let upright = bytes(&upright);
    let frame = upright.windows(2).position(|pair| pair[0] == 0xff && matches!(pair[1], 0xc0..=0xc2)).unwrap();
    assert_eq!(upright[frame + 5..frame + 9], [0, 60, 0, 40], "height 60, width 40");
    // Windows bitmaps are not taken by the providers.
    let mut bitmap = b"BM".to_vec();
    for field in [58u32, 0, 54, 40, 1, 1, 1 | 24 << 16, 0, 4, 0, 0, 0, 0, 0x00ff_0000] {
        bitmap.extend(field.to_le_bytes());
    }
    assert_eq!(prepare(&bitmap).unwrap().media_type, "image/png");
    assert_eq!(prepare(b"no picture"), None);
    assert_eq!(prepare(&small[..40]), None);
}

// MARK: - Tools

#[test]
fn tools_answer_and_say_what_is_wrong() {
    let folder = meeting();
    let meeting = Meeting { folder: folder.path().to_path_buf(), is_recording: true };
    let run = |name: &str, arguments: &str| tools::run(name, &serde_json::from_str(arguments).unwrap(), &meeting).map(|(text, _)| text);
    let overview = run("meeting_overview", "{}").unwrap();
    assert!(overview.starts_with(
        "The meeting is being recorded now.\nTranscript: 3 lines, from 00:00:01 to 00:06:45.\nLines per speaker: You 1, Speaker 1 1, Speaker 2 1.\nAttachments:\n#1 at"
    ));
    assert_eq!(run("read_attachment", r#"{"id":1}"#).unwrap(), "Attachment #1 at 00:01:10: text, 8 characters:\n\nthe note");
    assert_eq!(run("read_attachment", r#"{"id":2}"#).unwrap_err(), "the PDF cannot be opened");
    assert_eq!(run("read_attachment", r#"{"id":99}"#).unwrap_err(), "there is no attachment #99");
    assert_eq!(run("search_transcript", r#"{"query":"xyz"}"#).unwrap(), "No line contains \"xyz\".");
    assert_eq!(run("read_transcript", r#"{"from":"xx"}"#).unwrap_err(), "\"xx\" is not a time: use HH:MM:SS, MM:SS or seconds");
    assert_eq!(run("nope", "{}").unwrap_err(), "Tool nope is not available");
    // The words of the first version.
    assert_eq!(
        run("read_attachment", r#"{"id":"x"}"#).unwrap_err(),
        "Validation failed for tool \"read_attachment\":\n  - id: expected integer, got string"
    );
    assert!(run("search_transcript", r#"{"query":"a","max_results":99}"#).unwrap_err().contains("  - max_results: expected <= 50"));
    assert!(run("search_transcript", "{}").unwrap_err().contains("query: required"));
}

/// A PDF of one page that says `text`.
fn pdf(text: &str) -> Vec<u8> {
    let content = format!("BT /F1 24 Tf 20 100 Td ({text}) Tj ET");
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 200] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_string(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
    ];
    let mut file = "%PDF-1.4\n".to_string();
    let mut table = format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for (index, object) in objects.iter().enumerate() {
        table += &format!("{:010} 00000 n \n", file.len());
        file += &format!("{} 0 obj\n{object}\nendobj\n", index + 1);
    }
    let start = file.len();
    file += &format!("{table}trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n", objects.len() + 1);
    file.into_bytes()
}

#[test]
fn documents_of_the_system_are_read_without_asking_untype() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("a.pdf"), pdf("Budget plan")).unwrap();
    std::fs::write(folder.path().join("b.rtf"), r"{\rtf1\ansi Second plan}").unwrap();
    let file = |id: u32, name: &str| json!({"id": id, "offsetMs": 0, "time": "00:00:00", "kind": "file", "file": name, "originalName": name});
    let index = json!({"attachments": [file(1, "a.pdf"), file(2, "b.rtf")]});
    std::fs::write(folder.path().join("recording-x.attachments.json"), index.to_string()).unwrap();
    let meeting = Meeting { folder: folder.path().to_path_buf(), is_recording: false };
    let read = |id: u32| tools::run("read_attachment", &json!({"id": id}), &meeting).unwrap().0;
    assert_eq!(read(1), "Attachment #1 at 00:00:00: file \"a.pdf\":\n\n--- Page 1 of 1 ---\nBudget plan");
    assert_eq!(read(2).trim_end(), "Attachment #2 at 00:00:00: file \"b.rtf\":\n\nSecond plan");
}

// MARK: - The conversation

// MARK: - The conversation

fn history(store: &JsonlStore, id: i64) -> Vec<(bool, String)> {
    conversation::history(store.entries(id).unwrap())
}

/// A file of build 124 is taken over with all it holds.
#[test]
fn a_conversation_of_the_first_version_goes_on() {
    let home = tempfile::tempdir().unwrap();
    let folder = home.path().join("conversations");
    std::fs::create_dir(&folder).unwrap();
    let file = folder.join("recording-2026-12-29 (2).jsonl");
    let lines = [
        json!({"type": "conversation", "version": 1, "id": "x", "key": "recording-2026-12-29 (2)"}),
        json!({"type": "question", "id": "q1", "text": "Q", "content": "Q now"}),
        json!({"type": "answer", "provider": "azure", "model": "gpt-5.4", "text": "", "calls": [
            {"id": "c1", "name": "read_attachment", "arguments": "{\"id\":1}"}, {"id": "c2", "name": "meeting_overview", "arguments": ""},
            {"id": "c3", "name": "f", "arguments": "{\"a"}], "native": [{"type": "reasoning", "encrypted_content": "E"}]}),
        json!({"type": "tool_results", "results": [
            {"call": "c1", "name": "read_attachment", "text": "R", "picture": {"media_type": "image/png", "data": "P"}, "is_error": false},
            {"call": "c2", "name": "meeting_overview", "text": "bad", "is_error": true}]}),
        json!({"type": "shortened", "results_before": 0, "from": 0}),
        json!({"type": "stopped", "text": "half"}),
        json!({"type": "question", "id": "q2", "text": "R", "content": "R now"}),
        json!({"type": "answer", "provider": "azure-anthropic", "model": "claude-sonnet-5-5", "text": "A", "native": [{"type": "text", "text": "A"}]}),
    ];
    let old: String = lines.iter().map(|line| format!("{line}\n")).collect::<String>() + "{\"type\":\"answ";
    std::fs::write(&file, &old).unwrap();

    let store = conversation::store(home.path()).unwrap();
    let id = conversation::open(&store, "recording-2026-12-29 (2)").unwrap();
    let shown = [(true, "Q"), (false, "half"), (true, "R"), (false, "A")].map(|(user, text)| (user, text.to_string()));
    assert_eq!(history(&store, id), shown);
    assert_eq!(std::fs::read_to_string(folder.join("recording-2026-12-29 (2).jsonl.v1")).unwrap(), old, "the old file stays");
    let entries = store.entries(id).unwrap();
    let Body::Assistant { tool_calls, raw: Some(raw), .. } = &entries[1].body else { panic!() };
    assert_eq!(raw.of, "azure-openai/gpt-5.4", "its thinking goes back to the model that made it");
    assert_eq!(tool_calls.iter().map(|call| &call.arguments).collect::<Vec<_>>(), [&json!({"id": 1}), &json!({}), &json!("{\"a")]);
    let Body::Tool { picture: Some(picture), .. } = &entries[2].body else { panic!() };
    assert_eq!(picture.data, "P");
    // What was stopped is shown, not sent; a call without a result has one.
    let sent = messages(&entries, false);
    assert!(matches!(&sent[0], Message::User(text) if text == "Q now"));
    assert_eq!(sent.iter().filter(|message| matches!(message, Message::Tool { .. })).count(), 3);
    assert_eq!(sent.len(), 7);

    // From now on it is found as any other.
    let store = conversation::store(home.path()).unwrap();
    assert_eq!(conversation::open(&store, "recording-2026-12-29 (2)").unwrap(), id);
    assert_eq!(history(&store, id), shown);
}

#[test]
fn any_name_of_a_folder_has_a_conversation_of_its_own() {
    let home = tempfile::tempdir().unwrap();
    let long = "α".repeat(200);
    let keys = ["../../x", "a/b", "a:b", ".", "", "Σύσκεψη", &long];
    let store = conversation::store(home.path()).unwrap();
    for key in keys {
        let id = conversation::open(&store, key).unwrap();
        store.append(id, Body::user(key)).unwrap();
    }
    assert_eq!(std::fs::read_dir(home.path().join("conversations")).unwrap().count(), keys.len());
    let store = conversation::store(home.path()).unwrap();
    for key in keys {
        assert_eq!(history(&store, conversation::open(&store, key).unwrap()), [(true, key.to_string())]);
    }
}

#[test]
fn a_damaged_or_newer_file_is_not_written_over() {
    let home = tempfile::tempdir().unwrap();
    conversation::open(&conversation::store(home.path()).unwrap(), "k").unwrap();
    let file = home.path().join("conversations/k.jsonl");
    for text in ["garbage\n", "{\"kind\":\"conversation\",\"version\":9,\"id\":1,\"subject\":\"k\",\"title\":\"k\",\"at\":1}\n"] {
        std::fs::write(&file, text).unwrap();
        let store = conversation::store(home.path()).unwrap();
        assert!(conversation::open(&store, "k").is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
        assert!(conversation::open(&store, "another meeting").is_ok());
    }
}

// MARK: - How the app finds its helper

fn bundle(path: &Path) -> untype_mac::meeting_assistant::MeetingAssistantInstallation {
    found(path).expect("the app is its own helper")
}

fn found(path: &Path) -> Option<untype_mac::meeting_assistant::MeetingAssistantInstallation> {
    let path = objc2_foundation::NSString::from_str(path.to_str().unwrap());
    let bundle = objc2_foundation::NSBundle::bundleWithPath(&path)?;
    untype_mac::meeting_assistant::MeetingAssistantInstallation::bundled_in(&bundle)
}

#[test]
fn only_a_packaged_app_is_its_own_helper() {
    use std::os::unix::fs::PermissionsExt as _;
    let folder = tempfile::tempdir().unwrap();
    let make = |name: &str, program: &str, mode: u32| {
        let macos = folder.path().join(name).join("Contents/MacOS");
        std::fs::create_dir_all(&macos).unwrap();
        let info = format!(
            r#"<plist version="1.0"><dict><key>CFBundleExecutable</key><string>{program}</string><key>CFBundleIdentifier</key><string>test.{name}</string><key>CFBundlePackageType</key><string>APPL</string></dict></plist>"#
        );
        std::fs::write(folder.path().join(name).join("Contents/Info.plist"), info).unwrap();
        std::fs::write(macos.join(program), "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(macos.join(program), std::fs::Permissions::from_mode(mode)).unwrap();
        folder.path().join(name)
    };
    let installation = bundle(&make("a.app", "untype", 0o755));
    assert!(installation.program.ends_with("a.app/Contents/MacOS/untype"));
    assert_eq!(installation.arguments, ["meeting-agent"]);
    assert_eq!(found(&make("b.app", "probe", 0o755)), None);
    assert_eq!(found(&make("c.bundle", "untype", 0o755)), None);
    assert_eq!(untype_mac::meeting_assistant::MeetingAssistantInstallation::bundled(), None, "a test is no app");
}

/// `UNTYPE_TEST_APP=/path/untype-2.app cargo test … -- --ignored a_packaged_app`
#[tokio::test]
#[ignore = "needs a packaged app"]
async fn a_packaged_app_lists_its_models() {
    let app = std::env::var("UNTYPE_TEST_APP").unwrap();
    let installation = bundle(Path::new(&app));
    let catalog = untype_mac::meeting_assistant::MeetingAssistantCatalog::load(&installation, &Default::default()).await;
    assert_eq!(catalog.unwrap().providers.len(), 5);
}

// MARK: - The providers

/// The models the settings list are those of the library, each with all it
/// needs to be asked. How each is asked is tested there.
#[test]
fn every_model_of_the_settings_can_be_asked() {
    let environment = |name: &str| match name {
        "ANTHROPIC_FOUNDRY_BASE_URL" => Some("https://x.y/anthropic".to_string()),
        "AZURE_OPENAI_BASE_URL" => Some("http://127.0.0.1:1/v9".to_string()),
        "AZURE_OPENAI_DEPLOYMENT_NAME_MAP" => Some("gpt-5.1=mine".to_string()),
        name => name.ends_with("_API_KEY").then(|| "k".to_string()),
    };
    let request = || Request { system: "S".to_string(), messages: vec![Message::User("Q".to_string())], tools: vec![], cache_key: String::new(), max_output: None };
    let mut count = 0;
    for provider in Provider::ALL {
        for model in provider.models() {
            let asked = Model::new(provider.settings(model, &environment).unwrap()).unwrap().prepare(&request());
            if provider == Provider::Azure {
                assert_eq!(asked.url(), "http://127.0.0.1:1/v9/responses");
                assert_eq!(asked.body["model"], if model.id == "gpt-5.1" { "mine" } else { &model.id });
            }
            count += 1;
        }
    }
    assert_eq!(count, 147);
}

#[test]
fn a_provider_is_where_its_settings_say() {
    let endpoint = |provider: Provider, settings: &[(&str, &str)]| {
        let settings: std::collections::HashMap<_, _> = settings.iter().copied().collect();
        provider.endpoint(&|name| settings.get(name).map(|value| value.to_string())).map(|endpoint| endpoint.base_url.unwrap_or_default())
    };
    let foundry = |settings: &[(&str, &str)]| {
        endpoint(Provider::AzureAnthropic, &[&[("ANTHROPIC_FOUNDRY_API_KEY", "k")], settings].concat())
    };
    assert_eq!(foundry(&[("ANTHROPIC_FOUNDRY_RESOURCE", "r")]).unwrap(), "https://r.services.ai.azure.com/anthropic");
    for address in ["https://x.y/anthropic/", "https://x.y/anthropic/v1/messages?a=b", "https://x.y/anthropic/v1/"] {
        assert_eq!(foundry(&[("ANTHROPIC_FOUNDRY_BASE_URL", address)]).unwrap(), "https://x.y/anthropic");
    }
    assert!(foundry(&[]).is_err());
    assert!(foundry(&[("ANTHROPIC_FOUNDRY_RESOURCE", "r"), ("ANTHROPIC_FOUNDRY_BASE_URL", "https://x")]).is_err());
    assert!(foundry(&[("ANTHROPIC_FOUNDRY_BASE_URL", "no address")]).is_err());
    let azure = |settings: &[(&str, &str)]| endpoint(Provider::Azure, &[&[("AZURE_OPENAI_API_KEY", "k")], settings].concat());
    for address in ["https://r.openai.azure.com", "https://r.openai.azure.com/openai/", "https://r.openai.azure.com/openai/v1/responses?api-version=1"] {
        assert_eq!(azure(&[("AZURE_OPENAI_BASE_URL", address)]).unwrap(), "https://r.openai.azure.com/openai/v1");
    }
    assert_eq!(azure(&[("AZURE_OPENAI_RESOURCE_NAME", "r")]).unwrap(), "https://r.openai.azure.com/openai/v1");
    assert_eq!(azure(&[("AZURE_OPENAI_BASE_URL", "http://127.0.0.1:1/v9")]).unwrap(), "http://127.0.0.1:1/v9");
    assert!(azure(&[]).is_err());
    assert!(endpoint(Provider::OpenAI, &[]).unwrap_err().contains("no API key"));
    assert!(endpoint(Provider::Google, &[("GOOGLE_API_KEY", "k")]).is_ok());
    let map = |name: &str| (name == "AZURE_OPENAI_DEPLOYMENT_NAME_MAP").then(|| "a=b, gpt-5.1 = mine".to_string());
    assert_eq!(Provider::Azure.deployment(Provider::Azure.model("gpt-5.1").unwrap(), &map), "mine");
    assert_eq!(Provider::OpenAI.deployment(Provider::OpenAI.model("gpt-5.1").unwrap(), &map), "gpt-5.1");

    let listing = listing(&|name| (name == "OPENAI_API_KEY").then(|| "k".to_string()));
    let configured: Vec<&str> = listing["providers"].as_array().unwrap().iter()
        .filter(|provider| provider["configured"] == true).map(|provider| provider["id"].as_str().unwrap()).collect();
    assert_eq!(configured, ["openai"]);
}
