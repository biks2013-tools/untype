cd "/Volumes/My Shared Files/aiwork/tools/Untype-2/crates/untype-mac/tests"
mkdir -p models_support
cat > models_support/mod.rs <<'E'
//! What the fixture tests of the models group share.
#![allow(dead_code)]

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

/// `fixtures/models_group.json`: inputs, and what the real Swift code of
/// untype-s made of them (macOS 27).
pub static FIXTURE: LazyLock<Value> = LazyLock::new(|| {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/models_group.json");
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
});

pub fn program(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// Takes out of `text` what differs from run to run.
pub fn clean(text: &str, replacements: &[(&str, &str)]) -> String {
    static WORK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"/[^\s"]*untype-video-[0-9A-F-]{36}"#).unwrap());
    static SECONDS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[0-9]+\.[0-9] s").unwrap());
    let mut text = text.to_string();
    for (from, to) in replacements {
        text = text.replace(from, to);
    }
    let text = WORK.replace_all(&text, "WORK");
    SECONDS.replace_all(&text, "N s").into_owned()
}
E
cat > models_swift_cases.rs <<'E'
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
use models_support::{FIXTURE, clean, program};
use serde_json::{Value, json};
use untype_core::dotenv_editor::DotenvEditor;
use untype_core::meeting_transcript::{MeetingSegment, MeetingSide};
use untype_core::video_digest_models::VideoInfo;
use untype_core::video_digest_pipeline::VideoMediaSource as _;
use untype_mac::meeting_assistant::*;
use untype_mac::meeting_attachments::{MeetingAttachment, MeetingAttachmentKind};
use untype_mac::transcription_window::{MeetingTranscriptFeed, TranscriptionChannel};
use untype_mac::untype_updater::{UntypeRelease, UntypeUpdateError, UntypeUpdateInstaller, UntypeUpdatePolicy};
use untype_mac::video_digest_mac::{VideoDigestMacSettings, YtDlpMediaSource};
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

#[test]
fn video_settings_are_checked_as_in_swift() {
    let home = std::env::var("HOME").unwrap();
    check("video_settings", |environment| {
        let environment: HashMap<String, String> = serde_json::from_value(environment.clone()).unwrap();
        match VideoDigestMacSettings::load(&environment) {
            Ok(settings) => json!(
                [settings.library, settings.yt_dlp, settings.ffmpeg, settings.deno]
                    .map(|path| clean(path.to_str().unwrap(), &[(&home, "HOME")]))
            ),
            Err(error) => json!({"error": error.to_string()}),
        }
    });
}

#[tokio::test]
async fn the_video_tools_are_called_as_in_swift() {
    let tool = text(&FIXTURE["inputs"], "ytdlp_tool");
    let inputs = FIXTURE["inputs"]["ytdlp"].as_array().unwrap();
    let outputs = FIXTURE["outputs"]["ytdlp"].as_array().unwrap();
    for (input, expected) in inputs.iter().zip(outputs) {
        let folder = tempfile::tempdir().unwrap();
        let dir = folder.path();
        let settings =
            VideoDigestMacSettings::new(dir, dir.join("yt-dlp"), dir.join("ffmpeg"), dir.join("d/deno"));
        program(&settings.yt_dlp, tool);
        program(&settings.ffmpeg, tool);
        let source = YtDlpMediaSource::new(settings);
        assert!(source.can_download_audio() && source.can_take_screenshots());
        let video = VideoInfo::new(
            "i",
            text(input, "url"),
            "t",
            "c",
            input["duration"].as_i64().unwrap(),
            "",
            Vec::new(),
            "",
        );
        let destination = dir.join("audio.m4a");
        std::fs::write(&destination, "previous").unwrap();
        let mut actual = json!({});
        match source.download_audio(&video, &destination).await {
            Ok(()) => actual["audio"] = json!(std::fs::read_to_string(&destination).unwrap()),
            Err(error) => {
                actual["audio_error"] = json!(error.to_string());
                assert_eq!(std::fs::read_to_string(&destination).unwrap(), "previous");
            }
        }
        match source.frames(&video, input["seconds"].as_i64().unwrap()).await {
            Ok(frames) => {
                actual["frames"] = frames.into_iter().map(|frame| String::from_utf8(frame).unwrap()).collect();
            }
            Err(error) => actual["frames_error"] = json!(error.to_string()),
        }
        let log = std::fs::read_to_string(dir.join("log")).unwrap();
        for line in log.lines().filter(|line| line.contains("untype-video-")) {
            // The working folder is deleted at the end.
            let work = Path::new(line.trim_start_matches("arg ")).parent().unwrap();
            assert!(!work.exists());
        }
        actual["log"] = json!(clean(&log, &[(dir.to_str().unwrap(), "DIR")]));
        assert_eq!(actual, *expected, "{input}");
    }
}

#[tokio::test]
async fn a_missing_video_tool_is_named() {
    let settings = VideoDigestMacSettings::new("/nowhere", "/nowhere/yt-dlp", "/nowhere/ffmpeg", "/nowhere/deno");
    let video = VideoInfo::new("i", "https://youtu.be/x", "t", "c", 0, "", Vec::new(), "");
    let error = YtDlpMediaSource::new(settings).frames(&video, 1).await.unwrap_err();
    // The sentence Foundation gives for it.
    assert_eq!(error.to_string(), "/nowhere/yt-dlp could not be started: The file “yt-dlp” doesn’t exist.");
}
E
cat > assistant_process_swift_cases.rs <<'E'
//! Whole conversations with a stand-in for the assistant's helper (a shell
//! script), against what the real Swift model showed, logged and sent
//! (`fixtures/models_group.json`).
//!
//! One test, because it sets the home folder of the process.
#![cfg(feature = "models")]

mod models_support;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use models_support::{FIXTURE, clean, program};
use serde_json::{Value, json};
use untype_core::dotenv_editor::DotenvEditor;
use untype_mac::main_queue::immediate_hop;
use untype_mac::meeting_assistant::*;

fn sorted(mut values: Vec<Value>) -> Vec<Value> {
    values.sort_by_key(Value::to_string);
    values
}

/// The helper as the Swift app starts it, which the recordings hold.
fn node(program: PathBuf, script: PathBuf) -> MeetingAssistantInstallation {
    let arguments = vec!["--disable-warning=ExperimentalWarning".to_string(), script.to_str().unwrap().to_string()];
    MeetingAssistantInstallation::new(program, arguments, script.parent().unwrap())
}

fn conversation(index: usize, home: &Path) {
    let input = &FIXTURE["inputs"]["conversation"][index];
    let folder = tempfile::tempdir().unwrap();
    let (dir, app) = (folder.path(), folder.path().join("app"));
    let rec = dir.join("recording-2026-11-20-10-10");
    let rec2 = dir.join("Named-recording-2026-11-20-10-10");
    std::fs::create_dir_all(&rec).unwrap();
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(rec.join("note.rtf"), FIXTURE["inputs"]["rtf"].as_str().unwrap()).unwrap();
    program(&dir.join("node"), FIXTURE["inputs"]["node"].as_str().unwrap());
    for (name, text) in input["files"].as_object().unwrap() {
        std::fs::write(app.join(name), text.as_str().unwrap().replace("REC", rec.to_str().unwrap())).unwrap();
    }
    let installation = node(dir.join("node"), app.join("main.js"));
    let model = MeetingAssistantModel::new_with(Some(installation), immediate_hop());
    let events: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = events.clone();
    model.set_on_event(Arc::new(move |line| seen.lock().unwrap().push(line.to_string())));
    let seen = events.clone();
    model.set_before_ask(Arc::new(move || seen.lock().unwrap().push("before".to_string())));

    let read_log = || std::fs::read_to_string(app.join("log")).unwrap_or_default();
    let path = |value: &Value| -> Option<PathBuf> {
        value.as_str().map(|name| match name {
            "REC" => rec.clone(),
            "REC2" => rec2.clone(),
            other => other.into(),
        })
    };
    let names = [(rec2.to_str().unwrap(), "REC2"), (rec.to_str().unwrap(), "REC"), (dir.to_str().unwrap(), "DIR")];
    let steps = input["steps"].as_array().unwrap();
    let expected = &FIXTURE["outputs"]["conversation"][index];
    assert_eq!(steps.len(), expected["steps"].as_array().unwrap().len());
    for (number, step) in steps.iter().enumerate() {
        match step[0].as_str().unwrap() {
            "ask" => model.ask(step[1].as_str().unwrap()),
            "start" => model.start(),
            "stop" => model.stop(),
            "shutdown" => model.shut_down(),
            "meeting" => model.set_meeting(path(&step[1]).as_deref(), step[2].as_bool().unwrap()),
            "rename" => model.folder_renamed(&path(&step[1]).unwrap(), &path(&step[2]).unwrap()),
            "choose" => model.choose(step[1].as_str().unwrap(), step[2].as_str().unwrap()),
            other => panic!("{other}"),
        }
        let shown = || {
            let state = model.state();
            let events: Vec<Value> = events.lock().unwrap().iter().map(|line| json!(clean(line, &names))).collect();
            json!({
                "messages": state.messages.iter()
                    .map(|message| json!([message.id, message.role.as_str(), message.text])).collect::<Vec<_>>(),
                "streaming": state.streaming, "busy": state.is_busy, "activity": state.activity,
                "problem": state.problem, "name": state.meeting_name, "recording": state.is_recording,
                "hasMeeting": state.has_meeting, "label": state.model_label,
                "choice": state.choice.map(|choice| [choice.provider, choice.model]),
                "events": sorted(events),
            })
        };
        let mut wanted = expected["steps"][number].clone();
        wanted["events"] = json!(sorted(wanted["events"].as_array().unwrap().clone()));
        // Until it is as Swift had it; then nothing more may come.
        let start = Instant::now();
        while shown() != wanted && start.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(20));
        }
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(shown(), wanted, "conversation {index}, step {number}: {step}");
        events.lock().unwrap().clear();
    }

    let wanted = expected["log"].as_array().unwrap().clone();
    let mut asked = HashSet::new();
    let mut parsed = || -> Vec<Value> {
        read_log()
            .lines()
            .map(|line| {
                let Some(request) = line.strip_prefix("in ") else {
                    return json!(clean(line, &[(home.to_str().unwrap(), "HOME")]));
                };
                let mut request: Value = serde_json::from_str(request).unwrap();
                if request["type"] == "ask" {
                    asked.insert(request["id"].as_str().unwrap().to_string());
                    request["id"] = json!("Q");
                }
                for value in request.as_object_mut().unwrap().values_mut() {
                    if let Some(text) = value.as_str() {
                        *value = json!(clean(text, &names));
                    }
                }
                request
            })
            .collect()
    };
    // The documents are read side by side, so their answers have no order.
    let order = |log: Vec<Value>| if index == 5 { sorted(log) } else { log };
    let start = Instant::now();
    while parsed().len() < wanted.len() && start.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(20));
    }
    let log = parsed();
    let questions = log.iter().filter(|request| request["type"] == "ask").count();
    assert_eq!(order(log), order(wanted), "conversation {index}");
    assert_eq!(asked.len(), questions, "every question has an id of its own");
    model.shut_down();
}

#[test]
fn conversations_go_as_in_swift() {
    let home = tempfile::tempdir().unwrap();
    // SAFETY: the only test of this program; no other thread runs yet.
    unsafe { std::env::set_var("CFFIXED_USER_HOME", home.path()) };
    let azure = MeetingAssistantChoice::new("azure", "gpt-5.1");
    MeetingAssistantSettings::save(&azure).unwrap();
    // The first one changes the model in the shared settings.
    let count = FIXTURE["inputs"]["conversation"].as_array().unwrap().len();
    std::thread::scope(|scope| {
        for index in 1..count {
            let home = home.path();
            scope.spawn(move || conversation(index, home));
        }
    });
    conversation(0, home.path());
    let saved = std::fs::read_to_string(DotenvEditor::user_env_url(home.path())).unwrap();
    assert!(saved.contains("UNTYPE_AGENT_LLM_PROVIDER=google\n"));

    // The list of models, asked of the helper.
    let folder = tempfile::tempdir().unwrap();
    program(&folder.path().join("node"), FIXTURE["inputs"]["node"].as_str().unwrap());
    let installation = node(folder.path().join("node"), folder.path().join("main.js"));
    let model = MeetingAssistantModel::new_with(Some(installation), immediate_hop());
    let wait = |done: &dyn Fn(&MeetingAssistantState) -> bool| {
        let start = Instant::now();
        while !done(&model.state()) && start.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(20));
        }
        model.state()
    };
    model.load_catalog();
    assert_eq!(
        wait(&|state| state.catalog_problem.is_some()).catalog_problem.as_deref(),
        Some("The list of models could not be read: The data couldn’t be read because it isn’t in the correct format.")
    );
    let catalog = r#"{"providers":[{"id":"xai","name":"xAI","configured":false,"models":[]}]}"#;
    std::fs::write(folder.path().join("catalog"), catalog).unwrap();
    model.load_catalog();
    let state = wait(&|state| state.catalog.is_some());
    assert_eq!(state.catalog.unwrap().providers[0].id, "xai");
    assert_eq!(state.catalog_problem, None);

    // A helper that is not there.
    let installation = node(folder.path().join("none"), folder.path().join("main.js"));
    let model = MeetingAssistantModel::new_with(Some(installation), immediate_hop());
    model.start();
    assert_eq!(
        model.state().problem.as_deref(),
        Some("The assistant could not be started: The file “none” doesn’t exist.")
    );
}
E
