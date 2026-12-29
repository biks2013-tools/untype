//! The runtime factory and the command line against the Swift originals
//! (`fixtures/cli_group.json`).
//!
//! Every case is a process of its own, with an empty environment, a home and
//! a working folder of its own, and a local server that stands for the
//! speech provider (WebSocket) and the language model (HTTP). The process is
//! either the Swift driver (a small program around the unchanged source,
//! which recorded the fixture) or the test `driver` below; both read the
//! same case and write the same report. Compared: the report, standard
//! error, the exit code, the files left in the home, and everything the
//! server was sent. What differs from run to run (ports, folders, times,
//! identifiers, durations) is replaced by a name first.
//!
//! No case touches the microphone, the clipboard, the focused control or the
//! internet.
//!
//! To record again: `UNTYPE_CLI_CASES=<cases.json> UNTYPE_CLI_SWIFT_DRIVER=<program>
//! cargo test -p untype-mac --features cli --test cli_swift_cases -- --ignored record`.
#![cfg(feature = "cli")]

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use bytes::Bytes;
use futures_util::{FutureExt as _, StreamExt as _};
use regex::Regex;
use serde_json::{Map, Value, json};
use sha2::{Digest as _, Sha256};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::handshake::derive_accept_key;
use untype_core::config_resolver::ConfigResolver;
use untype_core::llm_failure_notice::LLMOperatorFailure;
use untype_core::llm_refiners::LLMImageAttachment;
use untype_core::protocol_state_machine::OperatorKey;
use untype_core::resolved_config::{OperatorState, TranslationPolicy};
use untype_core::stream_writer::{MemoryOutput, StandardStreamWriter, TextOutput};
use untype_core::swift_compat::localized_description;
use untype_core::transcript_renderer::TranscriptRendering as _;
use untype_core::transcription_session_types::{
    AudioSourceEventHandlers, RuntimeAudioGate, RuntimeAudioSource, TranscriptionSessionEvent, UITranscriptEvent,
};
use untype_core::untype_error::UntypeError;
use untype_core::user_dictionary::{DictionaryEntry, UserDictionary};
use untype_core::voice_filter::{SonioxVoiceFilterMode, VoiceFilterEvent, VoiceSample};
use untype_mac::av_foundation_audio_source::AVFoundationAudioSourceOptions;
use untype_mac::focused_input_delivery::FocusedInputDeliveryResult;
use untype_mac::live_focused_input_typer::LiveInputReconciliation;
use untype_mac::sentence_context::SentenceDeliveryPlan;
use untype_mac::untype_command::UntypeCommand;
use untype_mac::untype_runtime_factory::{
    SelectionHotkeyRun, UIRuntimeOptions, UITranscriptRenderer, UntypeRuntimeFactory, UntypeRuntimeSession,
};
use untype_mac::untype_turn_context::{
    AskConversation, AskExchange, SelectionRole, UntypeTurnContext, WindowScreenshot,
};

// MARK: The local server

/// What the server does, from the case's `server`:
/// `onAudio`: frames sent after the first audio of a connection, `onCommit`:
/// frames sent after each finalize or commit, `onOpen`: frames sent after the
/// first text frame; `replies`: the language model's answers in order (the
/// last one repeats), each a text or `{"status", "body"}`.
#[derive(Default)]
struct Server {
    script: Value,
    seen: Mutex<Vec<String>>,
    replies: Mutex<usize>,
}

impl Server {
    fn see(&self, line: String) {
        self.seen.lock().unwrap().push(line);
    }

    fn frames(&self, when: &str) -> Vec<String> {
        strings(&self.script[when])
    }

    async fn serve(self: Arc<Self>, mut stream: TcpStream) {
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            let Ok(byte) = stream.read_u8().await else { return };
            head.push(byte);
        }
        let head = String::from_utf8_lossy(&head).into_owned();
        let header = |name: &str| {
            head.lines().find_map(|line| {
                let (key, value) = line.split_once(':')?;
                key.eq_ignore_ascii_case(name).then(|| value.trim().to_string())
            })
        };
        let mut line = head.lines().next().unwrap_or_default().to_string();
        for name in ["api-key", "x-api-key", "xi-api-key", "x-goog-api-key", "authorization", "anthropic-version", "content-type"] {
            if let Some(value) = header(name) {
                line.push_str(&format!(" | {name}: {value}"));
            }
        }
        match header("sec-websocket-key") {
            Some(key) => {
                self.see(line);
                let accept = derive_accept_key(key.as_bytes());
                let answer = format!(
                    "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
                );
                let _ = stream.write_all(answer.as_bytes()).await;
                self.speech(stream).await;
            }
            None => {
                let length = header("content-length").and_then(|length| length.parse().ok()).unwrap_or(0);
                let mut body = vec![0; length];
                if stream.read_exact(&mut body).await.is_err() {
                    return;
                }
                let body = String::from_utf8_lossy(&body).into_owned();
                // Swift writes the keys of these bodies in no fixed order.
                let sent = serde_json::from_str(&body).map_or_else(|_| body.clone(), |body| sorted(&body).to_string());
                self.see(format!("{line} {sent}"));
                self.language_model(stream, &body).await;
            }
        }
    }

    async fn speech(&self, mut stream: TcpStream) {
        let (mut heard, mut opened) = (false, false);
        while let Ok((kind, payload)) = read_frame(&mut stream).await {
            let mut answers = Vec::new();
            match kind {
                0x1 => {
                    let text = String::from_utf8_lossy(&payload).into_owned();
                    self.see(format!("text {}", shortened(&text)));
                    if !opened {
                        opened = true;
                        answers.extend(self.frames("onOpen"));
                    }
                    let is_audio = text.contains("audio_base_64") || text.contains("\"audio\":{");
                    let commits = text.contains("\"finalize\"")
                        || text.contains("\"commit\":true")
                        || text.contains("audioStreamEnd")
                        || text.contains("activityEnd");
                    if is_audio && !commits && !std::mem::replace(&mut heard, true) {
                        answers.extend(self.frames("onAudio"));
                    }
                    if commits {
                        answers.extend(self.frames("onCommit"));
                    }
                }
                0x2 => {
                    self.see(format!("binary {} {}", payload.len(), digest(&payload)));
                    if !std::mem::replace(&mut heard, true) {
                        answers.extend(self.frames("onAudio"));
                    }
                }
                0x8 => return,
                _ => {}
            }
            for answer in answers {
                if stream.write_all(&text_frame(answer.as_bytes())).await.is_err() {
                    return;
                }
            }
        }
    }

    async fn language_model(&self, mut stream: TcpStream, body: &str) {
        let replies = self.script["replies"].as_array().cloned().unwrap_or_default();
        let number = {
            let mut number = self.replies.lock().unwrap();
            *number += 1;
            *number - 1
        };
        let reply = replies.get(number).or(replies.last()).cloned().unwrap_or_else(|| json!("reply"));
        let (status, kind, answer) = match reply.as_str() {
            Some(text) if body.contains("\"stream\":true") => {
                let half = text.char_indices().nth(text.chars().count() / 2).map_or(0, |(index, _)| index);
                let chunk = |text: &str| json!({"choices": [{"index": 0, "delta": {"content": text}}]});
                let end = json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]});
                let lines = [chunk(&text[..half]), chunk(&text[half..]), end];
                let lines: String = lines.iter().map(|line| format!("data: {line}\n\n")).collect();
                (200, "text/event-stream", format!("{lines}data: [DONE]\n\n"))
            }
            // Both shapes at once: Chat Completions and the Messages API.
            Some(text) => (
                200,
                "application/json",
                json!({
                    "choices": [{"index": 0, "finish_reason": "stop", "message": {"role": "assistant", "content": text}}],
                    "content": [{"type": "text", "text": text}],
                    "stop_reason": "end_turn"
                })
                .to_string(),
            ),
            None => (reply["status"].as_i64().unwrap(), "application/json", reply["body"].to_string()),
        };
        let answer = format!(
            "HTTP/1.1 {status} Status\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
            answer.len()
        );
        let _ = stream.write_all(answer.as_bytes()).await;
    }
}

async fn read_frame(stream: &mut TcpStream) -> std::io::Result<(u8, Vec<u8>)> {
    let first = stream.read_u8().await?;
    let length = match stream.read_u8().await? & 0x7F {
        126 => stream.read_u16().await? as usize,
        127 => stream.read_u64().await? as usize,
        short => short as usize,
    };
    let mut mask = [0; 4];
    stream.read_exact(&mut mask).await?;
    let mut payload = vec![0; length];
    stream.read_exact(&mut payload).await?;
    payload.iter_mut().enumerate().for_each(|(index, byte)| *byte ^= mask[index % 4]);
    Ok((first & 0x0F, payload))
}

fn text_frame(payload: &[u8]) -> Vec<u8> {
    let mut out = vec![0x81];
    if payload.len() < 126 {
        out.push(payload.len() as u8);
    } else {
        out.push(126);
        out.extend((payload.len() as u16).to_be_bytes());
    }
    out.extend(payload);
    out
}

fn sorted(value: &Value) -> Value {
    match value {
        Value::Object(object) => {
            let members: BTreeMap<&String, Value> = object.iter().map(|(key, item)| (key, sorted(item))).collect();
            json!(members)
        }
        Value::Array(items) => items.iter().map(sorted).collect(),
        other => other.clone(),
    }
}

fn digest(data: &[u8]) -> String {
    Sha256::digest(data)[..6].iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The frame with its base64 audio as a digest.
fn shortened(text: &str) -> String {
    static AUDIO: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[A-Za-z0-9+/=]{200,}").unwrap());
    AUDIO
        .replace_all(text, |found: &regex::Captures| format!("<{} {}>", found[0].len(), digest(found[0].as_bytes())))
        .into_owned()
}

// MARK: Running a case

/// The program that runs a case: its path and its arguments.
type Driver = (PathBuf, Vec<String>);

fn strings(value: &Value) -> Vec<String> {
    value.as_array().into_iter().flatten().filter_map(|item| item.as_str().map(str::to_string)).collect()
}

/// Every text in the value with `<PORT>` and `<T>` filled in.
fn filled(value: &Value, port: &str, root: &str) -> Value {
    let fill = |text: &str| text.replace("<PORT>", port).replace("<T>", root);
    match value {
        Value::String(text) => Value::String(fill(text)),
        Value::Array(items) => items.iter().map(|item| filled(item, port, root)).collect(),
        Value::Object(object) => {
            Value::Object(object.iter().map(|(key, item)| (fill(key), filled(item, port, root))).collect())
        }
        other => other.clone(),
    }
}

/// The text with what differs from run to run named.
fn named(text: &str, port: &str, root: &str) -> String {
    static VARYING: LazyLock<[(Regex, &str); 8]> = LazyLock::new(|| {
        [
            (Regex::new(r"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z").unwrap(), "<TIME.MS>"),
            (Regex::new(r"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ").unwrap(), "<TIME>"),
            (Regex::new(r"[0-9A-F]{8}(-[0-9A-F]{4}){3}-[0-9A-F]{12}").unwrap(), "<UUID>"),
            (Regex::new(r"[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}").unwrap(), "<uuid>"),
            (Regex::new(r#"(_ms\\?" ?: ?)[0-9.e+-]+"#).unwrap(), "${1}0"),
            (Regex::new(r"\b\d+ ms\b").unwrap(), "<N> ms"),
            (Regex::new(r"\bafter \d+ s\b").unwrap(), "after <N> s"),
            (Regex::new(r"\b\d+ days ago\b").unwrap(), "<N> days ago"),
        ]
    });
    let mut text = text.replace(&format!("/private{root}"), "<T>").replace(root, "<T>").replace(port, "<PORT>");
    for (pattern, name) in VARYING.iter() {
        text = pattern.replace_all(&text, *name).into_owned();
    }
    // Foundation's error texts name the folder alone.
    text.replace(root.rsplit('/').next().unwrap(), "<T>")
}

fn named_value(value: &Value, port: &str, root: &str) -> Value {
    match value {
        Value::String(text) => Value::String(named(text, port, root)),
        Value::Array(items) => items.iter().map(|item| named_value(item, port, root)).collect(),
        Value::Object(object) => {
            object.iter().map(|(key, item)| (key.clone(), named_value(item, port, root))).collect::<Map<_, _>>().into()
        }
        other => other.clone(),
    }
}

/// Every file under `folder` with its contents, but for the prompt files and
/// the settings template, which every run writes (they have their own tests).
fn files(folder: &Path, root: &Path, found: &mut BTreeMap<String, String>) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|name| name == "Library") {
                continue;
            }
            files(&path, root, found);
        } else {
            let name = path.strip_prefix(root).unwrap().to_string_lossy().into_owned();
            if name.contains("/prompts/") {
                continue;
            }
            // Pages and documents hold the day they were made; what is in
            // them is compared in untype-core.
            let is_page = path.extension().is_some_and(|extension| extension == "html" || extension == "docx");
            let contents =
                if is_page { "<page>".into() } else { String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned() };
            found.insert(name, contents);
        }
    }
}

async fn run_case(case: &Value, driver: &Driver) -> Value {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().to_str().unwrap().to_string();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port().to_string();
    let server = Arc::new(Server { script: case["server"].clone(), ..Server::default() });
    let serving = {
        let server = server.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(server.clone().serve(stream));
            }
        })
    };

    for folder in ["home", "cwd"] {
        std::fs::create_dir(temp.path().join(folder)).unwrap();
    }
    let case = filled(case, &port, &root);
    let mut given = BTreeMap::new();
    for (name, contents) in case["files"].as_object().into_iter().flatten() {
        let path = temp.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        match contents.as_str() {
            Some(text) => std::fs::write(path, text).unwrap(),
            // Silence of this many bytes.
            None => std::fs::write(path, vec![0; contents.as_u64().unwrap() as usize]).unwrap(),
        }
        given.insert(name.clone(), contents.clone());
    }
    std::fs::write(temp.path().join("in.json"), case.to_string()).unwrap();

    let mut command = tokio::process::Command::new(&driver.0);
    command
        .args(&driver.1)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", temp.path().join("home"))
        .env("CFFIXED_USER_HOME", temp.path().join("home"))
        .env("DRIVER_IN", temp.path().join("in.json"))
        .env("DRIVER_OUT", temp.path().join("out.json"))
        .current_dir(temp.path().join("cwd"))
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    for (name, value) in case["env"].as_object().into_iter().flatten() {
        command.env(name, value.as_str().unwrap());
    }
    let mut child = command.spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(case["stdin"].as_str().unwrap_or_default().as_bytes()).await.unwrap();
    drop(stdin);
    let ended = tokio::time::timeout(Duration::from_secs(90), child.wait_with_output()).await;
    let ended = ended.unwrap_or_else(|_| panic!("{} did not end", case["name"])).unwrap();
    // What was sent last may still be on its way to the server's log.
    tokio::time::sleep(Duration::from_millis(50)).await;
    serving.abort();

    let report = std::fs::read(temp.path().join("out.json"))
        .ok()
        .and_then(|report| serde_json::from_slice::<Value>(&report).ok())
        .unwrap_or_else(|| json!("no report"));
    let mut left = BTreeMap::new();
    files(temp.path(), temp.path(), &mut left);
    left.retain(|name, contents| {
        let unchanged = given.get(name).is_some_and(|given| given.as_str().is_none_or(|given| given == contents));
        !unchanged && !["in.json", "out.json", "home/.tool-agents/untype/.env"].contains(&name.as_str())
    });
    let result = json!({
        "report": report,
        "stderr": String::from_utf8_lossy(&ended.stderr),
        "files": left,
        "server": *server.seen.lock().unwrap(),
    });
    named_value(&result, &port, &root)
}

/// All cases, a few at a time.
async fn run_all(cases: &[Value], driver: &Driver) -> Vec<Value> {
    futures_util::stream::iter(cases.iter().map(|case| run_case(case, driver))).buffered(6).collect().await
}

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/cli_group.json")
}

fn own_driver() -> Driver {
    let arguments = ["--exact", "driver", "--ignored", "--nocapture", "--test-threads", "1"];
    (std::env::current_exe().unwrap(), arguments.map(str::to_string).to_vec())
}

#[tokio::test(flavor = "multi_thread")]
async fn the_factory_and_the_command_do_what_swift_does() {
    let recorded: Vec<Value> = serde_json::from_slice(&std::fs::read(fixture()).unwrap()).unwrap();
    // The video subcommands are Untype-iOS-2's since 2026-12-28; here they are no command.
    let of_videos =
        |entry: &Value| entry["case"]["argv"][0].as_str().is_some_and(|command| command.starts_with("video-"));
    let recorded: Vec<Value> = recorded.into_iter().filter(|entry| !of_videos(entry)).collect();
    let cases: Vec<Value> = recorded.iter().map(|entry| entry["case"].clone()).collect();
    assert!(cases.len() > 100);
    let results = run_all(&cases, &own_driver()).await;
    let mut wrong = 0;
    for (entry, result) in recorded.iter().zip(&results) {
        if entry["expected"] != *result {
            wrong += 1;
            println!("--- {}", entry["case"]["name"]);
            for part in ["report", "stderr", "files", "server"] {
                if entry["expected"][part] != result[part] {
                    println!("{part}\n  swift: {}\n  rust:  {}", entry["expected"][part], result[part]);
                }
            }
        }
    }
    assert_eq!(wrong, 0, "of {} cases", cases.len());
}

/// Writes the fixture with the Swift driver.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the Swift driver"]
async fn record() {
    let (Some(cases), Some(program)) =
        (std::env::var_os("UNTYPE_CLI_CASES"), std::env::var_os("UNTYPE_CLI_SWIFT_DRIVER"))
    else {
        return;
    };
    let cases: Vec<Value> = serde_json::from_slice(&std::fs::read(cases).unwrap()).unwrap();
    let results = run_all(&cases, &(program.into(), Vec::new())).await;
    let entries: Vec<String> = cases
        .iter()
        .zip(&results)
        .map(|(case, expected)| json!({"case": case, "expected": expected}).to_string())
        .collect();
    std::fs::write(fixture(), format!("[\n{}\n]\n", entries.join(",\n"))).unwrap();
}

// MARK: The driver

/// What happened, by channel, in order.
#[derive(Clone, Default)]
struct Channels(Arc<Mutex<BTreeMap<String, Vec<String>>>>);

impl Channels {
    fn add(&self, channel: &str, line: impl Into<String>) {
        self.0.lock().unwrap().entry(channel.to_string()).or_default().push(line.into());
    }

    fn lines(&self, channel: &str) -> Vec<String> {
        self.0.lock().unwrap().get(channel).cloned().unwrap_or_default()
    }

    fn all(&self) -> Value {
        json!(*self.0.lock().unwrap())
    }
}

struct ChannelOutput(Channels, &'static str);

impl TextOutput for ChannelOutput {
    fn write(&self, text: &str) {
        self.0.add(self.1, text);
    }
}

fn describe_error(error: &anyhow::Error) -> String {
    match error.downcast_ref::<UntypeError>() {
        Some(error) => format!("UntypeError {} {}", error.exit_code.raw_value(), error.diagnostic_line()),
        None => format!("other {}", localized_description(error)),
    }
}

fn made_error(text: &str) -> anyhow::Error {
    match text.strip_prefix("untype:") {
        Some(message) => UntypeError::invalid_configuration(message).into(),
        None => anyhow::anyhow!(text.to_string()),
    }
}

fn operators(names: &[String]) -> OperatorState {
    let on = |name: &str| names.iter().any(|given| given == name);
    OperatorState {
        refine: on("refine"),
        translate: on("translate"),
        clipboard: on("clipboard"),
        input: on("input"),
        ask: on("ask"),
        followup: on("followup"),
        selection: on("selection"),
        alternative: on("alternative"),
        screenshot: on("screenshot"),
        window_text: on("windowText"),
    }
}

fn describe_failure(failure: &LLMOperatorFailure) -> String {
    let llm = failure.llm.as_ref().map_or("none".to_string(), |llm| {
        format!("{} {} {}", llm.slot.as_str(), llm.provider.as_str(), llm.model).to_lowercase()
    });
    format!("failure steps={} llm={llm} cause={} detail={}", failure.steps.raw_value, failure.cause.tag(), failure.detail)
}

fn describe_event(event: &UITranscriptEvent) -> String {
    match event {
        UITranscriptEvent::Partial(text) => format!("partial:{text}"),
        UITranscriptEvent::Final(text) => format!("final:{text}"),
        UITranscriptEvent::TurnBoundary => "boundary".to_string(),
        UITranscriptEvent::Processed(text) => format!("processed:{text}"),
    }
}

fn tone(amplitude: f64, ms: i64) -> Bytes {
    (0..16 * ms)
        .flat_map(|index| {
            let sign = if index % 2 == 0 { 1.0 } else { -1.0 };
            ((sign * amplitude * 32767.0) as i16).to_le_bytes()
        })
        .collect()
}

struct ScriptedAudio {
    channels: Channels,
    handlers: Mutex<Option<AudioSourceEventHandlers>>,
}

#[async_trait::async_trait]
impl RuntimeAudioSource for ScriptedAudio {
    async fn start(&self, handlers: AudioSourceEventHandlers) -> anyhow::Result<()> {
        self.channels.add("calls", "audio.start");
        *self.handlers.lock().unwrap() = Some(handlers);
        Ok(())
    }

    async fn stop(&self) -> anyhow::Result<()> {
        self.channels.add("calls", "audio.stop");
        Ok(())
    }
}

struct Gate(bool);

impl RuntimeAudioGate for Gate {
    fn is_open(&self) -> bool {
        self.0
    }
}

struct FakeSession {
    output: Arc<dyn TextOutput>,
    start_error: Option<String>,
    failure: Option<String>,
}

#[async_trait::async_trait]
impl UntypeRuntimeSession for FakeSession {
    async fn start(&self) -> Result<(), Arc<anyhow::Error>> {
        self.output.write("start\n");
        self.start_error.as_deref().map_or(Ok(()), |error| Err(Arc::new(made_error(error))))
    }

    async fn submit_pending(&self) -> anyhow::Result<()> {
        self.output.write("submit\n");
        Ok(())
    }

    async fn stop(&self, reason: &str, submit_pending: bool) {
        self.output.write(&format!("stop {reason} {submit_pending}\n"));
    }

    fn recorded_failure(&self) -> Option<Arc<anyhow::Error>> {
        self.failure.as_deref().map(|failure| Arc::new(made_error(failure)))
    }

    async fn toggle_operator(&self, _key: OperatorKey) -> anyhow::Result<()> {
        Ok(())
    }
}

/// `"untouched:why"` → `("untouched", "why")`.
fn plan(text: &Value) -> (String, String) {
    let text = text.as_str().unwrap_or_default();
    let (name, rest) = text.split_once(':').unwrap_or((text, ""));
    (name.to_string(), rest.to_string())
}

fn sentence_plan(text: &Value) -> SentenceDeliveryPlan {
    let (name, rest) = plan(text);
    match name.as_str() {
        "dictationOnly" => SentenceDeliveryPlan::DictationOnly(rest),
        "typed" => SentenceDeliveryPlan::Typed,
        "untouched" => SentenceDeliveryPlan::Untouched(rest),
        _ => SentenceDeliveryPlan::NotUsed,
    }
}

fn reconciliation(text: &Value) -> LiveInputReconciliation {
    let (name, rest) = plan(text);
    // Never NotLive: that would type into the focused application.
    if name == "untouched" { LiveInputReconciliation::Untouched(rest) } else { LiveInputReconciliation::Completed }
}

fn owned(value: &Value) -> Option<String> {
    value.as_str().map(str::to_string)
}

fn exchanges(conversation: &AskConversation) -> Value {
    conversation.exchanges().iter().map(|exchange| json!([exchange.request, exchange.answer])).collect()
}

/// One case, as the Swift driver runs it.
async fn drive(input: Value) -> Value {
    match input["kind"].as_str().unwrap() {
        "command" => drive_command(input).await,
        "make" => drive_make(input).await,
        "ui" => drive_ui(input).await,
        "hotkey" => drive_hotkey(input).await,
        "renderer" => drive_renderer(&input),
        other => panic!("{other}"),
    }
}

async fn drive_command(input: Value) -> Value {
    let stdout = Arc::new(MemoryOutput::new());
    let (session, ui) = (input["session"].clone(), input["ui"].clone());
    let command = UntypeCommand::new(
        stdout.clone(),
        Arc::new(StandardStreamWriter::stderr()),
        Arc::new(move || {
            let result = match ui["error"].as_str() {
                Some(error) => Err(made_error(error)),
                None => Ok(ui["code"].as_i64().unwrap_or(0) as i32),
            };
            async { result }.boxed()
        }),
    )
    .with_stdout_is_tty(input["tty"].as_bool().unwrap_or(false))
    .with_runtime_factory(Arc::new(move |config, stdout, _, tty| {
        stdout.write(&format!("factory {} {} tty={tty}\n", config.stt_provider.as_str(), config.model));
        if let Some(error) = session["make"].as_str() {
            return Err(made_error(error));
        }
        Ok(Arc::new(FakeSession {
            output: stdout,
            start_error: owned(&session["start"]),
            failure: owned(&session["failure"]),
        }))
    }))
    .with_wait_for_shutdown(Arc::new(|| async { "signal-test".to_string() }.boxed()));
    let code = command.run(&strings(&input["argv"])).await;
    json!({"code": code, "stdout": stdout.text()})
}

async fn drive_make(input: Value) -> Value {
    let (out, err) = (Arc::new(MemoryOutput::new()), Arc::new(MemoryOutput::new()));
    let channels = Channels::default();
    let config = match ConfigResolver::from_process().resolve(&strings(&input["argv"])) {
        Ok(config) => config,
        Err(error) => {
            return json!({"config": describe_error(&error.into()), "stdout": out.text(), "stderr": err.text()});
        }
    };
    let audio = AVFoundationAudioSourceOptions::from_config(&config);
    channels.add("audio", format!("{} {}", audio.sample_rate, audio.buffer_frame_count));
    match UntypeRuntimeFactory::make(&config, out.clone(), err.clone(), input["tty"].as_bool().unwrap_or(false)) {
        Ok(session) => {
            for name in strings(&input["toggles"]) {
                if let Err(error) = session.toggle_operator(OperatorKey::from_raw(&name).unwrap()).await {
                    channels.add("errors", describe_error(&error));
                }
            }
            if let Err(error) = session.submit_pending().await {
                channels.add("errors", describe_error(&error));
            }
            session.stop("fixture", input["submitPending"].as_bool().unwrap_or(false)).await;
            if let Some(failure) = session.recorded_failure() {
                channels.add("errors", describe_error(&failure));
            }
        }
        Err(error) => channels.add("errors", describe_error(&error)),
    }
    json!({"stdout": out.text(), "stderr": err.text(), "channels": channels.all()})
}

fn ui_options(input: &Value, channels: &Channels, audio: Arc<ScriptedAudio>, asked: Arc<AskConversation>) -> UIRuntimeOptions {
    let to = |channel: &'static str| {
        let channels = channels.clone();
        move |line: String| channels.add(channel, line)
    };
    let (transcript, events, activity, voice) = (to("transcript"), to("events"), to("activity"), to("voice"));
    let levels = Mutex::new(HashSet::new());
    let mut options = UIRuntimeOptions::new(
        Arc::new(move |event| transcript(describe_event(&event))),
        Arc::new(ChannelOutput(channels.clone(), "protocol")),
        Arc::new(ChannelOutput(channels.clone(), "diagnostics")),
        Arc::new(move |event| match event {
            TranscriptionSessionEvent::Ready { message } => events(format!("ready:{message}")),
            TranscriptionSessionEvent::StateChanged(state, reason) => {
                events(format!("state:{}:{}", state.as_str(), reason.as_deref().unwrap_or("nil")));
            }
            TranscriptionSessionEvent::Diagnostic { message, warning } => {
                events(format!("diagnostic:{warning}:{message}"));
            }
            TranscriptionSessionEvent::AudioActivity(level) => {
                let line = format!("{:.4} {} {}", level.peak, level.byte_count, level.muted_by_gate);
                if levels.lock().unwrap().insert(line.clone()) {
                    activity(line);
                }
            }
            TranscriptionSessionEvent::LlmFailure(failure) => events(describe_failure(&failure)),
        }),
    );
    if let Some(open) = input["gate"].as_bool() {
        options.audio_gate = Some(Arc::new(Gate(open)));
    }
    options.audio_source = Some(audio);
    let (prepare, complete) = (to("delivery"), to("delivery"));
    options.focused_input_preparation = Arc::new(move || {
        prepare("prepare".to_string());
        async {}.boxed()
    });
    options.focused_input_completion = Arc::new(move |delivered| {
        complete(format!("complete:{delivered}"));
        async {}.boxed()
    });
    let (reconcile, planned) = (to("delivery"), input["reconcile"].clone());
    options.focused_input_reconciliation = Arc::new(move |text| {
        reconcile(format!("reconcile:{text}"));
        let plan = reconciliation(&planned);
        async { plan }.boxed()
    });
    let (sentence, planned) = (to("delivery"), input["sentence"].clone());
    options.focused_input_sentence_delivery = Arc::new(move |text| {
        sentence(format!("sentence:{text}"));
        let plan = sentence_plan(&planned);
        async { plan }.boxed()
    });
    options.streaming_progress = Some(Arc::new(to("progress")));
    if let Some(selection) = owned(&input["selection"]) {
        let role =
            if input["selectionIsContext"] == true { SelectionRole::Context } else { SelectionRole::Material };
        options.turn_context = Some(Arc::new(UntypeTurnContext::with(Some(selection), role, None, None)));
    }
    options.ask_conversation = asked;
    options.voice_filter = input["voiceFilter"].as_str().map(|filter| match filter {
        "learn" => SonioxVoiceFilterMode::Learn,
        _ => SonioxVoiceFilterMode::Filter { sample: VoiceSample::new(tone(0.2, 2_000).to_vec(), 16_000) },
    });
    options.voice_filter_events = Some(Arc::new(move |event| {
        voice(match event {
            VoiceFilterEvent::Summary(text) => format!("summary:{text}"),
            VoiceFilterEvent::Learned { sample, words } => format!("learned:{}:{words}", sample.pcm.len()),
            VoiceFilterEvent::NotLearned { words } => format!("notLearned:{words}"),
            // Not in Swift.
            _ => return,
        });
    }));
    let entries = input["dictionary"].as_array().into_iter().flatten();
    options.dictionary = UserDictionary::new(
        entries
            .map(|entry| DictionaryEntry::new(entry["term"].as_str().unwrap()).with_heard_as(strings(&entry["heard"])))
            .collect(),
    );
    options
}

async fn drive_step(step: &Value, session: &dyn UntypeRuntimeSession, audio: &ScriptedAudio, channels: &Channels) {
    if !step["start"].is_null()
        && let Err(error) = session.start().await
    {
        channels.add("errors", describe_error(&error));
        return;
    }
    if let Some(ms) = step["audio"].as_i64() {
        let handlers = audio.handlers.lock().unwrap().clone();
        if let Some(handlers) = handlers {
            (handlers.audio)(tone(step["level"].as_f64().unwrap_or(0.3), ms)).await;
        }
    }
    if let Some(channel) = step["wait"].as_str() {
        for _ in 0..1_000 {
            let lines = channels.lines(channel);
            let done = match step["contains"].as_str() {
                Some(text) => lines.iter().any(|line| line.contains(text)),
                None => lines.len() as u64 >= step["count"].as_u64().unwrap_or(1),
            };
            if done {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
    if let Some(ms) = step["pause"].as_u64() {
        tokio::time::sleep(Duration::from_millis(ms)).await;
    }
    if let Some(key) = step["toggle"].as_str()
        && let Err(error) = session.toggle_operator(OperatorKey::from_raw(key).unwrap()).await
    {
        channels.add("errors", describe_error(&error));
        return;
    }
    if !step["submit"].is_null()
        && let Err(error) = session.submit_pending().await
    {
        channels.add("errors", describe_error(&error));
        return;
    }
    if let Some(reason) = step["stop"].as_str() {
        session.stop(reason, step["submitPending"].as_bool().unwrap_or(false)).await;
    }
}

async fn drive_ui(input: Value) -> Value {
    let resolver = ConfigResolver::from_process().with_require_protocol_output_for_hybrid(false);
    let config = match resolver.resolve(&strings(&input["argv"])) {
        Ok(config) => config,
        Err(error) => return json!({"config": describe_error(&error.into())}),
    };
    let channels = Channels::default();
    let audio = Arc::new(ScriptedAudio { channels: channels.clone(), handlers: Mutex::default() });
    let asked = Arc::new(AskConversation::new());
    for exchange in input["exchanges"].as_array().into_iter().flatten() {
        let exchange = strings(exchange);
        asked.append(AskExchange::new(&exchange[0], &exchange[1]));
    }
    match UntypeRuntimeFactory::make_for_ui(&config, ui_options(&input, &channels, audio.clone(), asked.clone())) {
        Ok(session) => {
            for step in input["steps"].as_array().into_iter().flatten() {
                drive_step(step, &*session, &audio, &channels).await;
            }
            if let Some(failure) = session.recorded_failure() {
                channels.add("errors", format!("recorded {}", describe_error(&failure)));
            }
        }
        Err(error) => channels.add("errors", format!("make {}", describe_error(&error))),
    }
    json!({"channels": channels.all(), "exchanges": exchanges(&asked)})
}

async fn drive_hotkey(input: Value) -> Value {
    let resolver = ConfigResolver::from_process().with_require_protocol_output_for_hybrid(false);
    let config = match resolver.resolve(&strings(&input["argv"])) {
        Ok(config) => config,
        Err(error) => return json!({"config": describe_error(&error.into())}),
    };
    let channels = Channels::default();
    let asked = Arc::new(AskConversation::new());
    let to = |channel: &'static str| {
        let channels = channels.clone();
        move |line: String| channels.add(channel, line)
    };
    let diagnostics = to("diagnostics");
    let mut run = SelectionHotkeyRun::new(
        operators(&strings(&input["operators"])),
        input["selected"].as_str().unwrap_or_default(),
        asked.clone(),
        Arc::new(ChannelOutput(channels.clone(), "protocol")),
        Arc::new(move |line, warning| diagnostics(format!("{warning}:{line}"))),
    );
    run.translation_policy = input["policy"].as_str().and_then(TranslationPolicy::from_raw);
    run.second_alternative = input["second"].as_bool().unwrap_or(false);
    if !input["screenshot"].is_null() {
        run.screenshot =
            Some(WindowScreenshot::new(LLMImageAttachment::new(vec![1, 2, 3, 4], "image/png", 10, 20), "Mail"));
    }
    let (failures, prepare, replace) = (to("failures"), to("delivery"), to("delivery"));
    run.llm_failure = Arc::new(move |failure| failures(describe_failure(&failure)));
    run.focused_input_preparation = Arc::new(move || {
        prepare("prepare".to_string());
        async {}.boxed()
    });
    let replacement = owned(&input["replacer"]).unwrap_or_else(|| "ok".to_string());
    run.selection_replacer = Some(Arc::new(move |text| {
        replace(format!("replace:{text}"));
        let result = if replacement == "ok" {
            FocusedInputDeliveryResult::success("selection")
        } else {
            FocusedInputDeliveryResult::failure(&replacement, "no")
        };
        async { Some(result) }.boxed()
    }));
    run.streaming_progress = Some(Arc::new(to("progress")));
    match UntypeRuntimeFactory::run_selection_hotkey(&config, run).await {
        Ok(Some(summary)) => channels.add(
            "summary",
            format!(
                "sections={} refine={} translate={} ask={} clipboard={} input={} ok={}",
                summary.sections_processed,
                summary.refine_ms.is_some(),
                summary.translate_ms.is_some(),
                summary.ask_ms.is_some(),
                summary.clipboard_ms.is_some(),
                summary.focused_input_ms.is_some(),
                summary.focused_input.and_then(|input| input.ok).map_or("nil".to_string(), |ok| ok.to_string())
            ),
        ),
        Ok(None) => channels.add("summary", "nil"),
        Err(error) => channels.add("errors", describe_error(&error)),
    }
    json!({"channels": channels.all(), "exchanges": exchanges(&asked)})
}

fn drive_renderer(input: &Value) -> Value {
    let results: Vec<Vec<String>> = input["sequences"]
        .as_array()
        .unwrap()
        .iter()
        .map(|sequence| {
            let lines = Arc::new(Mutex::new(Vec::new()));
            let emitted = lines.clone();
            let renderer =
                UITranscriptRenderer::new(Arc::new(move |event| emitted.lock().unwrap().push(describe_event(&event))));
            for call in sequence.as_array().unwrap() {
                let call = strings(call);
                match call[0].as_str() {
                    "partial" => renderer.partial(&call[1]),
                    "final" => renderer.r#final(&call[1]),
                    "refined" => renderer.refined(&call[1]),
                    "boundary" => renderer.turn_boundary(),
                    _ => renderer.dispose(),
                }
            }
            lines.lock().unwrap().clone()
        })
        .collect();
    json!({"results": results})
}

/// Not a test of its own: the process that runs one case.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "run by the test of the cases"]
async fn driver() {
    let (Some(input), Some(output)) = (std::env::var_os("DRIVER_IN"), std::env::var_os("DRIVER_OUT")) else {
        return;
    };
    let input = serde_json::from_slice(&std::fs::read(input).unwrap()).unwrap();
    let report = drive(input).await;
    std::fs::write(output, report.to_string()).unwrap();
    std::process::exit(0);
}
