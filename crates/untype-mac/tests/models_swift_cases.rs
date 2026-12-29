//! The models group against what the real Swift code gave for the same
//! inputs (`fixtures/models_group.json`). yt-dlp and ffmpeg are shell
//! scripts that write down how they were called.
#![cfg(feature = "models")]

mod models_support;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use jiff::Timestamp;
use models_support::{FIXTURE, clean};
use serde_json::{Value, json};
use untype_core::dotenv_editor::DotenvEditor;
use untype_core::meeting_transcript::{MeetingSegment, MeetingSide};
use untype_mac::meeting_assistant::*;
use untype_mac::meeting_attachments::{MeetingAttachment, MeetingAttachmentKind};
use untype_mac::transcription_window::{MeetingTranscriptFeed, TranscriptionChannel};
use untype_mac::untype_updater::{UntypeRelease, UntypeUpdateError, UntypeUpdateInstaller, UntypeUpdatePolicy};
use url::Url;

/// Every input of a section with what Swift made of it.
fn check(name: &str, port: impl Fn(&Value) -> Value) {
    let inputs = FIXTURE["inputs"][name].as_array().unwrap();
    let outputs = FIXTURE["outputs"][name].as_array().unwrap();
    assert_eq!(inputs.len(), outputs.len());
    assert!(!inputs.is_empty());
    let mut wrong = Vec::new();
    for (index, (input, expected)) in inputs.iter().zip(outputs).enumerate() {
        let actual = port(input);
        if actual != *expected {
            wrong.push(format!("#{index} {input}\n  swift {expected}\n  rust  {actual}"));
        }
    }
    let count = wrong.len();
    wrong.truncate(6);
    assert!(wrong.is_empty(), "{count} of {} differ in {name}:\n{}", inputs.len(), wrong.join("\n"));
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap()
}

fn made(build: i64, notes: &str) -> UntypeRelease {
    UntypeRelease {
        tag: "t".into(),
        version: "1".into(),
        build,
        notes: notes.into(),
        page: "https://e/".into(),
        archive: "https://e/".into(),
        archive_name: "a".into(),
        checksums: "https://e/".into(),
    }
}

#[test]
fn releases_are_read_as_swift_reads_them() {
    check("tag", |tag| {
        UntypeRelease::parse_tag(tag.as_str().unwrap()).map_or(Value::Null, |(version, build)| json!([version, build]))
    });
    check("changes", |notes| json!(made(1, notes.as_str().unwrap()).changes()));
    check("latest", |data| {
        UntypeRelease::parse_latest_release(data.as_str().unwrap().as_bytes()).map_or(Value::Null, |release| {
            json!({
                "tag": release.tag, "version": release.version, "build": release.build, "notes": release.notes,
                "page": release.page, "archive": release.archive, "archiveName": release.archive_name,
                "checksums": release.checksums, "changes": release.changes(),
            })
        })
    });
    check("checksum", |input| json!(UntypeRelease::checksum(text(input, "name"), text(input, "sums"))));
}

#[test]
fn update_policy_decides_as_in_swift() {
    check("policy", |input| {
        let at = |key: &str| input[key].as_i64().map(|second| Timestamp::from_second(second).unwrap());
        let policy = UntypeUpdatePolicy {
            last_check: at("last"),
            skipped_build: input["skipped"].as_i64(),
            offered_build: input["offered"].as_i64(),
        };
        let release = made(input["build"].as_i64().unwrap(), "");
        let current = input["current"].as_i64();
        json!([
            policy.is_check_due(at("now").unwrap()),
            UntypeUpdatePolicy::is_newer(&release, current),
            policy.should_offer(&release, current, input["busy"].as_bool().unwrap()),
        ])
    });
}

#[test]
fn update_texts_and_swap_script_are_the_same() {
    use UntypeUpdateError::*;
    let errors = [
        NotAnApp,
        NotWritable("/x".into()),
        Network("n".into()),
        Checksum,
        Unpack("u".into()),
        Signature("s".into()),
        NotNewer,
        Busy("A meeting is being recorded.".into()),
    ];
    assert_eq!(json!(errors.map(|error| error.to_string())), FIXTURE["outputs"]["update_errors"]);
    check("swap", |input| {
        let path = |key: &str| PathBuf::from(untype_core::swift_compat::file_url_path(text(input, key)));
        json!(UntypeUpdateInstaller::swap_script(
            input["pid"].as_i64().unwrap() as i32,
            &path("new"),
            &path("installed"),
            &path("backup"),
            &path("log"),
        ))
    });
}

fn message(message: &AssistantMessage) -> Value {
    json!([message.id, message.role.as_str(), message.text])
}

#[test]
fn assistant_events_and_catalogs_are_read_as_in_swift() {
    use MeetingAssistantEvent::*;
    check("event", |line| match MeetingAssistantEvent::parse(line.as_str().unwrap()) {
        None => Value::Null,
        Some(Ready { provider, model }) => json!(["ready", provider, model]),
        Some(Opened { key, history }) => json!(["opened", key, history.iter().map(message).collect::<Vec<_>>()]),
        Some(RunStart) => json!(["runStart"]),
        Some(Tool(name)) => json!(["tool", name]),
        Some(Text { delta, reset }) => json!(["text", delta, reset]),
        Some(RunEnd { failure }) => json!(["runEnd", failure]),
        Some(Error(message)) => json!(["error", message]),
        Some(Fatal(message)) => json!(["fatal", message]),
        Some(Extract { id, path }) => json!(["extract", id, path]),
    });
    check("catalog", |data| match MeetingAssistantCatalog::decode(data.as_str().unwrap().as_bytes()) {
        Ok(catalog) => catalog
            .providers
            .iter()
            .map(|provider| {
                let models: Vec<Value> = provider.models.iter().map(|model| json!([model.id, model.name])).collect();
                json!([provider.id, provider.name, provider.configured, models])
            })
            .collect(),
        Err(error) => json!({"error": error.to_string()}),
    });
    check("activity", |name| json!(MeetingAssistantModel::activity(name.as_str().unwrap())));
    check("key", |path| {
        let path = untype_core::swift_compat::file_url_path(path.as_str().unwrap());
        json!(MeetingAssistantSettings::key(Path::new(&path)))
    });
}

#[test]
fn assistant_environment_is_the_same() {
    check("environment", |input| {
        let folder = tempfile::tempdir().unwrap();
        let home = folder.path().to_str().unwrap();
        if let Some(contents) = input["file"].as_str() {
            let file = DotenvEditor::user_env_url(folder.path());
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, contents).unwrap();
        }
        let shell: HashMap<String, String> = serde_json::from_value(input["shell"].clone()).unwrap();
        match MeetingAssistantSettings::environment_with(&shell, folder.path()) {
            Ok(environment) => {
                let choice = MeetingAssistantSettings::choice(&environment);
                let environment: HashMap<&String, String> =
                    environment.iter().map(|(key, value)| (key, clean(value, &[(home, "HOME")]))).collect();
                json!({"environment": environment, "choice": choice.map(|choice| [choice.provider, choice.model])})
            }
            Err(error) => json!({"error": clean(&error.to_string(), &[(home, "HOME")])}),
        }
    });
}

fn side(input: &Value) -> MeetingSide {
    MeetingSide::from_raw(text(input, "side")).unwrap()
}

fn attachment(id: i64) -> MeetingAttachment {
    MeetingAttachment {
        id,
        clip: id,
        offset_ms: 0,
        time: "00:00:00".into(),
        attached_at: Timestamp::UNIX_EPOCH,
        kind: MeetingAttachmentKind::Text,
        file: format!("attachments/{id}.txt"),
        bytes: None,
        original_name: None,
        characters: None,
        width: None,
        height: None,
    }
}

#[test]
fn the_transcript_feed_shows_the_same_after_every_step() {
    check("feed", |operations| {
        let feed = MeetingTranscriptFeed::new();
        let asked: Arc<Mutex<Vec<String>>> = Arc::default();
        let note = |asked: &Arc<Mutex<Vec<String>>>| {
            let asked = asked.clone();
            move |line: String| asked.lock().unwrap().push(line)
        };
        let (say, answer) = (note(&asked), Arc::downgrade(&feed));
        feed.set_on_pause_request(Some(Arc::new(move |side: MeetingSide, paused| {
            say(format!("pause {} {paused}", side.as_str()));
            answer.upgrade().unwrap().set_paused(paused, side);
        })));
        let say = note(&asked);
        feed.set_on_delete_request(Some(Arc::new(move |row| say(format!("delete {}", row.id())))));
        let say = note(&asked);
        feed.set_on_cut_request(Some(Arc::new(move || say("cut".into()))));
        let say = note(&asked);
        feed.set_on_attach_request(Some(Arc::new(move || say("clip".into()))));
        let say = note(&asked);
        feed.set_on_attach_files_request(Some(Arc::new(move |files: Vec<PathBuf>| {
            say(format!("files {}", files.iter().map(|file| file.to_str().unwrap()).collect::<Vec<_>>().join("|")));
        })));
        let steps = operations.as_array().unwrap().iter().map(|step| {
            let mut result = Value::Null;
            match text(step, "op") {
                "add" => {
                    let ms = step["ms"].as_i64().unwrap();
                    feed.add(MeetingSegment {
                        start_ms: ms,
                        end_ms: ms + 5,
                        side: side(step),
                        speaker: step["speaker"].as_str().map(str::to_string),
                        language: None,
                        text: text(step, "text").to_string(),
                        english: step["english"].as_str().map(str::to_string),
                    });
                }
                "progress" => feed.set_in_progress(text(step, "text"), side(step)),
                "begin" => feed.begin(text(step, "name")),
                "end" => feed.end(),
                "clear" => feed.clear(),
                "attach" => {
                    let ids = step["ids"].as_array().unwrap();
                    feed.note_attach(ids.iter().map(|id| attachment(id.as_i64().unwrap())).collect(), text(step, "note"));
                }
                "paused" => feed.set_paused(step["on"].as_bool().unwrap(), side(step)),
                "toggle" => feed.toggle_pause(side(step)),
                operation @ ("delete" | "removed") => {
                    let rows = feed.rows(TranscriptionChannel::Both);
                    if let Some(row) = rows.get(step["index"].as_u64().unwrap() as usize) {
                        if operation == "delete" { feed.delete(row) } else { feed.removed(row) }
                    }
                }
                "warning" => feed.set_account_warning(step["text"].as_str()),
                "dismiss" => feed.dismiss_account_warning(),
                "folder" => feed.set_meeting_folder(
                    step["path"].as_str().map(|path| untype_core::swift_compat::file_url_path(path).into()),
                ),
                "rename" => feed.folder_renamed(Path::new(text(step, "old")), Path::new(text(step, "new"))),
                "name" => feed.set_meeting_name(text(step, "text")),
                "cut" => feed.cut_at_last_sentence_end(),
                "clip" => feed.attach_clipboard(),
                "files" => {
                    let urls: Vec<Url> = step["urls"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|url| Url::parse(url.as_str().unwrap()).unwrap())
                        .collect();
                    result = json!(feed.attach_files(&urls));
                }
                other => panic!("{other}"),
            }
            let state = feed.state();
            let mut paused: Vec<&str> = state.paused.iter().map(|side| side.as_str()).collect();
            paused.sort_unstable();
            let progress: HashMap<&str, &String> =
                state.in_progress.iter().map(|(side, text)| (side.as_str(), text)).collect();
            let mut shown = json!({
                "result": result, "recording": state.is_recording, "name": state.meeting_name,
                "clearedBefore": state.cleared_before, "attachmentCount": state.attachment_count(),
                "note": state.attach_note, "warning": state.account_warning, "folder": state.meeting_folder,
                "paused": paused, "progress": progress, "asked": *asked.lock().unwrap(),
                "url": state.attachments.first().and_then(|first| state.url_of(&first.attachment)),
            });
            for channel in TranscriptionChannel::ALL_CASES {
                shown[channel.as_str()] = json!({
                    "rows": state.rows(channel).iter().map(|row| row.id()).collect::<Vec<_>>(),
                    "text": state.text(channel),
                    "sides": state.in_progress_sides(channel).iter().map(|side| side.as_str()).collect::<Vec<_>>(),
                });
            }
            shown
        });
        steps.collect()
    });
}

#[test]
fn documents_give_the_same_text_and_errors() {
    let folder = tempfile::tempdir().unwrap();
    for document in FIXTURE["outputs"]["documents"].as_array().unwrap() {
        let file = folder.path().join(text(document, "name"));
        if let Some(data) = document["data"].as_str() {
            std::fs::write(&file, base64::engine::general_purpose::STANDARD.decode(data).unwrap()).unwrap();
        }
        let result = match MeetingDocumentText::extract(&file) {
            Ok(text) => json!(text),
            Err(error) => json!({"error": error.to_string()}),
        };
        assert_eq!(result, document["result"], "{}", document["name"]);
    }
}
