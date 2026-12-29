//! Whole meetings played by a script, compared with what the Swift
//! `MeetingRecorder` and `MeetingNamer` did with the same script
//! (`fixtures/recorder_group.json`): the frames every stream sent and when,
//! the log lines and handler calls in order, and the files on disk.
//!
//! The Swift side ran the unchanged source with the clock, the capture, the
//! sockets and the language model replaced; `MeetingEnvironment` replaces the
//! same here. Nothing touches the microphone, the screen or the network.
#![cfg(feature = "recorder")]

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::Path;
use std::ptr::{self, NonNull};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use dispatch2::{DispatchQoS, DispatchQueue, DispatchQueueAttr, GlobalQueueIdentifier};
use futures_util::StreamExt as _;
use jiff::Timestamp;
use objc2_core_audio_types::{
    AudioStreamBasicDescription, kAudioFormatFlagIsFloat, kAudioFormatFlagIsNonInterleaved, kAudioFormatFlagIsPacked,
    kAudioFormatFlagIsSignedInteger, kAudioFormatLinearPCM,
};
use objc2_core_foundation::CFRetained;
use objc2_core_media::{
    CMAudioFormatDescriptionCreate, CMAudioSampleBufferCreateReadyWithPacketDescriptions, CMBlockBuffer,
    CMFormatDescription, CMSampleBuffer, CMTime,
};
use objc2_screen_capture_kit::SCStreamOutputType;
use regex::Regex;
use serde_json::Value;
use tokio::sync::oneshot;
use untype_core::config_resolver::ConfigResolver;
use untype_core::llm_refiners::LLMTextRefining;
use untype_core::meeting_transcript::{
    MeetingFileNames, MeetingSegment, MeetingSide, MeetingTranscriptFormat, MeetingTranscriptLanguage,
};
use untype_core::resolved_config::{LLMConfig, LLMProvider, ProviderConfig};
use untype_core::soniox_transcriber::{RealtimeWebSocketClient, RealtimeWebSocketHandlers};
use untype_core::swift_json::{self, Options};
use untype_core::text_refining::TextRefining;
use untype_core::transcription_session_types::{AudioSourceEventHandlers, RuntimeAudioSource};
use untype_core::untype_error::UntypeError;
use untype_core::voice_filter::VoiceSample;
use untype_mac::meeting_attachments::MeetingClipboardContent;
use untype_mac::meeting_audio::{MeetingAudioLayout, MeetingAudioSettings, MeetingAudioSources};
use untype_mac::meeting_recorder::{
    MeetingEnvironment, MeetingError, MeetingErrorHandler, MeetingNamer, MeetingPCMHandler, MeetingRecorder,
    MeetingRecordingOptions, MeetingStopReason, MeetingSystemAudio, MeetingSystemAudioCapture,
};

#[derive(Default)]
struct World {
    clock: Mutex<Clock>,
    log: Mutex<Vec<String>>,
    sockets: Mutex<Vec<Arc<Socket>>>,
    refuse: Mutex<VecDeque<String>>,
    flags: Mutex<Flags>,
    microphone: Mutex<Option<AudioSourceEventHandlers>>,
    system: Mutex<Option<Arc<System>>>,
    llm: Mutex<Value>,
}

#[derive(Default)]
struct Flags {
    no_access: bool,
    fail_system: bool,
    fail_microphone: bool,
    fail_binary: bool,
}

#[derive(Default)]
struct Clock {
    ns: i64,
    seq: u64,
    waiters: Vec<(i64, u64, oneshot::Sender<()>)>,
}

impl World {
    fn uptime(&self) -> f64 {
        1000.0 + self.clock.lock().unwrap().ns as f64 / 1e9
    }

    fn now(&self) -> Timestamp {
        Timestamp::from_nanosecond(1_794_000_000_250_000_000 + i128::from(self.clock.lock().unwrap().ns)).unwrap()
    }

    fn stamped(&self, line: &str) -> String {
        format!("{:.3} {line}", self.uptime() - 1000.0)
    }

    fn say(&self, line: impl AsRef<str>) {
        let line = self.stamped(line.as_ref());
        self.log.lock().unwrap().push(line);
    }

    fn sleep(&self, seconds: f64) -> oneshot::Receiver<()> {
        let (go, gone) = oneshot::channel();
        let mut clock = self.clock.lock().unwrap();
        clock.seq += 1;
        let entry = (clock.ns + (seconds * 1e9).round() as i64, clock.seq, go);
        clock.waiters.push(entry);
        gone
    }

    /// Lets everything that was set off come to rest: until nothing new was
    /// written for a while, which is longer when the machine is busy.
    async fn settle(&self) {
        let written = || {
            let sockets = self.sockets.lock().unwrap();
            let frames: usize = sockets.iter().map(|socket| socket.log.lock().unwrap().len()).sum();
            (self.log.lock().unwrap().len(), sockets.len(), frames, self.clock.lock().unwrap().seq)
        };
        let mut before = written();
        let mut quiet = 0;
        while quiet < 2 {
            // As many hops between threads as any step of the recorder takes.
            for _ in 0..50 {
                let (hop, hopped) = oneshot::channel();
                DispatchQueue::global_queue(GlobalQueueIdentifier::QualityOfService(DispatchQoS::Utility))
                    .exec_async(move || {
                        let _ = hop.send(());
                    });
                hopped.await.unwrap();
                tokio::spawn(async {}).await.unwrap();
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
            let now = written();
            quiet = if now == before { quiet + 1 } else { 0 };
            before = now;
        }
    }

    async fn advance(&self, seconds: f64) {
        let target = self.clock.lock().unwrap().ns + (seconds * 1e9).round() as i64;
        loop {
            let next = {
                let mut clock = self.clock.lock().unwrap();
                clock.waiters.retain(|waiter| !waiter.2.is_closed());
                let first = (0..clock.waiters.len()).min_by_key(|index| {
                    let waiter = &clock.waiters[*index];
                    (waiter.0, waiter.1)
                });
                match first {
                    Some(index) if clock.waiters[index].0 <= target => {
                        let waiter = clock.waiters.remove(index);
                        clock.ns = clock.ns.max(waiter.0);
                        waiter.2
                    }
                    _ => {
                        clock.ns = target;
                        return;
                    }
                }
            };
            let _ = next.send(());
            self.settle().await;
        }
    }
}

struct Socket {
    world: Arc<World>,
    log: Mutex<Vec<String>>,
    handlers: Mutex<RealtimeWebSocketHandlers>,
    closed: Mutex<bool>,
}

impl Socket {
    fn say(&self, line: String) {
        let line = self.world.stamped(&line);
        self.log.lock().unwrap().push(line);
    }

    fn check_open(&self) -> anyhow::Result<()> {
        anyhow::ensure!(!*self.closed.lock().unwrap(), "closed");
        Ok(())
    }
}

#[async_trait::async_trait]
impl RealtimeWebSocketClient for Socket {
    fn set_handlers(&self, handlers: RealtimeWebSocketHandlers) {
        *self.handlers.lock().unwrap() = handlers;
    }

    async fn connect(&self) -> anyhow::Result<()> {
        let refused = self.world.refuse.lock().unwrap().pop_front();
        self.say(format!("connect{}", if refused.is_some() { " refused" } else { "" }));
        refused.map_or(Ok(()), |message| Err(anyhow::anyhow!(message)))
    }

    async fn send_text(&self, text: &str) -> anyhow::Result<()> {
        self.say(format!("text {text}"));
        self.check_open()
    }

    async fn send_binary(&self, data: Bytes) -> anyhow::Result<()> {
        self.say(format!("binary {} {}", data.len(), fnv(&data)));
        anyhow::ensure!(!self.world.flags.lock().unwrap().fail_binary, "cannot send");
        self.check_open()
    }

    fn close(&self) {
        self.say("close".to_string());
        *self.closed.lock().unwrap() = true;
    }
}

struct Microphone(Arc<World>);

#[async_trait::async_trait]
impl RuntimeAudioSource for Microphone {
    async fn start(&self, handlers: AudioSourceEventHandlers) -> anyhow::Result<()> {
        self.0.say("microphone start");
        anyhow::ensure!(!std::mem::take(&mut self.0.flags.lock().unwrap().fail_microphone), "no microphone");
        *self.0.microphone.lock().unwrap() = Some(handlers);
        Ok(())
    }

    async fn stop(&self) -> anyhow::Result<()> {
        self.0.say("microphone stop");
        *self.0.microphone.lock().unwrap() = None;
        Ok(())
    }
}

struct System {
    world: Arc<World>,
    on_pcm: MeetingPCMHandler,
    on_error: MeetingErrorHandler,
    on: Mutex<bool>,
}

#[async_trait::async_trait]
impl MeetingSystemAudio for System {
    async fn start(&self) -> Result<(), MeetingError> {
        self.world.say("system start");
        if self.world.flags.lock().unwrap().fail_system {
            return Err(MeetingError::ScreenRecordingPermission);
        }
        *self.on.lock().unwrap() = true;
        Ok(())
    }

    async fn stop(&self) {
        self.world.say("system stop");
        *self.on.lock().unwrap() = false;
    }
}

struct Model {
    world: Arc<World>,
    answers: Mutex<VecDeque<Value>>,
}

#[async_trait::async_trait]
impl TextRefining for Model {
    async fn refine(&self, text: &str) -> anyhow::Result<String> {
        self.world.say(format!("model asked {text}"));
        let answer = self.answers.lock().unwrap().pop_front().unwrap_or_else(|| "".into());
        match answer {
            Value::String(echo) if echo == "<echo>" => {
                let lines: Vec<String> =
                    text.split('\n').filter(|line| !line.is_empty()).map(|line| format!("{line} EN")).collect();
                Ok(lines.join("\n"))
            }
            Value::String(answer) => Ok(answer),
            failure => anyhow::bail!("{}", string(&failure, "fail")),
        }
    }

    fn dispose(&self) {
        self.world.say("model disposed");
    }
}

impl LLMTextRefining for Model {}

fn make_model(world: &Arc<World>, prompt: &str) -> Result<Option<Arc<dyn LLMTextRefining>>, UntypeError> {
    world.say(format!("model made {}", fnv(prompt.as_bytes())));
    match &*world.llm.lock().unwrap() {
        Value::String(_) => Err(UntypeError::invalid_configuration("bad model")),
        Value::Array(answers) => {
            Ok(Some(Arc::new(Model { world: world.clone(), answers: Mutex::new(answers.clone().into()) })))
        }
        _ => Ok(None),
    }
}

fn fnv(data: &[u8]) -> String {
    let hash = data
        .iter()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3));
    format!("{hash:x}")
}

fn pcm(samples: i64, step: i64) -> Bytes {
    (0..samples).flat_map(|index| (((index * step) % 2000 - 1000) as i16).to_le_bytes()).collect::<Vec<u8>>().into()
}

fn string(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap().to_string()
}

fn side(value: &Value) -> MeetingSide {
    MeetingSide::from_raw(value["side"].as_str().unwrap()).unwrap()
}

fn environment(world: &Arc<World>) -> MeetingEnvironment {
    let queue = DispatchQueue::new("untype.test.main", DispatchQueueAttr::SERIAL);
    let worlds: [Arc<World>; 8] = std::array::from_fn(|_| world.clone());
    let [uptime, now, sleep, access, microphone, system, socket, model] = worlds;
    MeetingEnvironment {
        hop: Arc::new(move |block| queue.exec_async(block)),
        uptime: Arc::new(move || uptime.uptime()),
        now: Arc::new(move || now.now()),
        sleep: Arc::new(move |seconds| {
            let gone = sleep.sleep(seconds);
            Box::pin(async move {
                if gone.await.is_err() {
                    std::future::pending::<()>().await;
                }
            })
        }),
        screen_access: Arc::new(move || !access.flags.lock().unwrap().no_access),
        microphone: Arc::new(move || Arc::new(Microphone(microphone.clone()))),
        system_audio: Arc::new(move |on_pcm, on_error| {
            let made = Arc::new(System { world: system.clone(), on_pcm, on_error, on: Mutex::new(false) });
            *system.system.lock().unwrap() = Some(made.clone());
            made
        }),
        socket: Arc::new(move |endpoint| {
            let made = Arc::new(Socket {
                world: socket.clone(),
                log: Mutex::default(),
                handlers: Mutex::default(),
                closed: Mutex::default(),
            });
            made.say(format!("made {endpoint}"));
            socket.sockets.lock().unwrap().push(made.clone());
            made
        }),
        translator: Arc::new(move |_, prompt| make_model(&model, prompt)),
    }
}

fn llm() -> LLMConfig {
    LLMConfig::new(
        false,
        LLMProvider::AzureOpenAI,
        "m",
        "",
        1_000,
        ProviderConfig::AzureOpenAI {
            api_key: String::new(),
            endpoint: String::new(),
            deployment: "m".to_string(),
            api_version: "v".to_string(),
        },
        false,
    )
}

fn options(root: &Path, given: &Value) -> MeetingRecordingOptions {
    let language = match given["language"].as_str() {
        Some("original") => MeetingTranscriptLanguage::Original,
        _ => MeetingTranscriptLanguage::English,
    };
    MeetingRecordingOptions::new(
        "key/1",
        "stt-rt-v3",
        "wss://example.invalid/transcribe",
        root,
        given["silence"].as_i64().unwrap_or(3),
        language,
        llm(),
    )
    .with_audio(MeetingAudioSettings::new(
        MeetingAudioSources::from_raw(given["audio"].as_str().unwrap_or("none")).unwrap(),
        MeetingAudioLayout::from_raw(given["layout"].as_str().unwrap_or("separate")).unwrap(),
    ))
    .with_echo_cancellation(given["echo"].as_bool().unwrap_or(false))
    .with_voice_sample(given["voice"].as_i64().map(|samples| VoiceSample::new(pcm(samples, 13).to_vec(), 16_000)))
    .with_room_speakers(given["room"].as_bool().unwrap_or(false))
}

struct Clean {
    root: String,
    folder: String,
    stem: String,
    id: Regex,
    held: Regex,
    size: Regex,
}

impl Clean {
    fn text(&self, text: &str) -> String {
        let text = text.replace(&self.root, "<ROOT>").replace(&self.folder, "<FOLDER>").replace(&self.stem, "<STEM>");
        let text = self.id.replace_all(&text, r#""id":"<ID>""#);
        let text = self.held.replace_all(&text, "held <T>");
        self.size.replace_all(&text, "(<N> KB)").into_owned()
    }

    fn files(&self, root: &Path) -> BTreeMap<String, String> {
        let mut found = BTreeMap::new();
        let mut folders = vec![root.to_path_buf()];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                    continue;
                }
                let name = path.strip_prefix(root).unwrap().to_str().unwrap().to_string();
                let text = if name.ends_with(".m4a") {
                    "audio".to_string()
                } else {
                    self.text(&String::from_utf8(std::fs::read(&path).unwrap()).unwrap())
                };
                found.insert(self.text(&name), text);
            }
        }
        found
    }
}

fn describe(reason: &MeetingStopReason) -> String {
    match reason {
        MeetingStopReason::User => "user".to_string(),
        MeetingStopReason::Silence { minutes } => format!("silence(minutes: {minutes})"),
        MeetingStopReason::Failure(message) => format!("failure({message:?})"),
    }
}

struct Outcome {
    log: Vec<String>,
    sockets: Vec<Vec<String>>,
    files: Vec<BTreeMap<String, String>>,
}

async fn play(scenario: &Value) -> Outcome {
    let world = Arc::new(World::default());
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().to_path_buf();
    let clean = Clean {
        root: root.to_str().unwrap().to_string(),
        folder: MeetingTranscriptFormat::folder_name(world.now()),
        stem: MeetingFileNames::from_start(world.now()).stem,
        id: Regex::new(r#""id":"[0-9A-F]{8}-[0-9A-F-]{27}""#).unwrap(),
        held: Regex::new("held [0-9]+ ms on average, [0-9]+ ms at most").unwrap(),
        // AVAssetWriter's fragments, and so the size, vary a little from run to run.
        size: Regex::new(r"\([1-9][0-9]* KB\)").unwrap(),
    };
    *world.llm.lock().unwrap() = scenario["options"]["llm"].clone();
    let options = options(&root, &scenario["options"]);
    let recorder = MeetingRecorder::with_environment(environment(&world));
    let namer = MeetingNamer::with_environment(environment(&world));
    let kept: Arc<Mutex<Vec<MeetingSegment>>> = Arc::default();
    let said = || world.clone();
    let world_ = said();
    recorder.set_on_event(move |line| world_.say(format!("event {line}")));
    let world_ = said();
    recorder.set_on_finished(move |reason, folder| {
        let folder = folder.map_or("-".to_string(), |folder| folder.to_str().unwrap().to_string());
        world_.say(format!("finished {} {folder}", describe(&reason)));
    });
    let (world_, kept_) = (said(), kept.clone());
    recorder.set_on_segment(move |segment| {
        world_.say(format!(
            "segment {}",
            swift_json::encode(&segment, Options::SORTED_KEYS_WITHOUT_ESCAPING_SLASHES).unwrap()
        ));
        kept_.lock().unwrap().push(segment);
    });
    let world_ = said();
    recorder.set_on_in_progress(move |side, text| world_.say(format!("progress {} {text}", side.as_str())));
    let world_ = said();
    recorder.set_on_transcription_lost(move |side, lost| world_.say(format!("lost {} {lost}", side.as_str())));
    let world_ = said();
    namer.set_on_done(move |text| world_.say(format!("done {}", text.as_deref().unwrap_or("-"))));
    let world_ = said();
    namer.set_on_heard(move |text| world_.say(format!("heard {text}")));

    let mut files = Vec::new();
    for step in scenario["steps"].as_array().unwrap() {
        let socket = || {
            let index = step["socket"].as_u64().unwrap() as usize;
            let socket = world.sockets.lock().unwrap().get(index).cloned();
            if socket.is_none() {
                world.say(format!("no socket {index}"));
            }
            socket.filter(|socket| !*socket.closed.lock().unwrap()).map(|socket| socket.handlers.lock().unwrap().clone())
        };
        let audio = || pcm(step["samples"].as_i64().unwrap(), step["step"].as_i64().unwrap());
        let captured_at = |pcm: &Bytes| world.uptime() - (pcm.len() / 2) as f64 / 16_000.0;
        let microphone = || world.microphone.lock().unwrap().clone();
        let system = || world.system.lock().unwrap().clone();
        match step["op"].as_str().unwrap() {
            "start" => {
                let (recorder, options, world) = (recorder.clone(), options.clone(), world.clone());
                tokio::spawn(async move {
                    match recorder.start(options).await {
                        Ok(()) => world.say(format!("start ok {}", recorder.is_recording())),
                        Err(error) => world.say(format!("start failed {error}")),
                    }
                });
            }
            "stop" => {
                let recorder = recorder.clone();
                tokio::spawn(async move { recorder.stop(MeetingStopReason::User).await });
            }
            "mic" => {
                if let Some(timed_audio) = microphone().and_then(|handlers| handlers.timed_audio) {
                    let pcm = audio();
                    let time = captured_at(&pcm);
                    timed_audio(pcm, time).await;
                }
            }
            "micUntimed" => {
                if let Some(handlers) = microphone() {
                    (handlers.audio)(audio()).await;
                }
            }
            "sys" => {
                if let Some(system) = system().filter(|system| *system.on.lock().unwrap()) {
                    let pcm = audio();
                    let time = captured_at(&pcm);
                    (system.on_pcm)(pcm, time);
                }
            }
            "advance" => world.advance(step["seconds"].as_f64().unwrap()).await,
            "say" => {
                if let Some(handlers) = socket() {
                    (handlers.text)(string(step, "text")).await;
                }
            }
            "socketError" => {
                if let Some(handlers) = socket() {
                    (handlers.error)(anyhow::anyhow!(string(step, "message"))).await;
                }
            }
            "socketClose" => {
                if let Some(handlers) = socket() {
                    (handlers.closed)().await;
                }
            }
            "sysError" => {
                if let Some(system) = system() {
                    (system.on_error)(anyhow::anyhow!(string(step, "message")));
                }
            }
            "micError" => {
                if let Some(handlers) = microphone() {
                    (handlers.error)(anyhow::anyhow!(string(step, "message"))).await;
                }
            }
            "refuse" => {
                let messages = step["messages"].as_array().unwrap();
                *world.refuse.lock().unwrap() =
                    messages.iter().map(|message| message.as_str().unwrap().to_string()).collect();
            }
            "noAccess" => world.flags.lock().unwrap().no_access = true,
            "failSystem" => world.flags.lock().unwrap().fail_system = true,
            "failMicrophone" => world.flags.lock().unwrap().fail_microphone = true,
            "failBinary" => world.flags.lock().unwrap().fail_binary = true,
            "pause" => {
                let gives = recorder.set_paused(step["on"].as_bool().unwrap(), side(step));
                world.say(format!("pause gives {gives} {}", recorder.is_paused(side(step))));
            }
            "mute" => recorder.set_microphone_muted(step["on"].as_bool().unwrap()),
            "cut" => {
                let count = recorder.cut_at_last_sentence_end();
                world.say(format!("cut {count}"));
            }
            "remove" => {
                let index = step["index"].as_u64().unwrap() as usize;
                let segment = kept.lock().unwrap().get(index).cloned();
                let segment =
                    segment.unwrap_or_else(|| MeetingSegment::new(0, 0, MeetingSide::You, None, None, "?"));
                let removed = recorder.remove(&segment);
                world.say(format!("removed {removed}"));
            }
            "attach" => {
                let text = Some(string(step, "text")).filter(|text| !text.is_empty());
                let result = recorder.attach(MeetingClipboardContent { text, ..Default::default() }).await;
                world.say(format!(
                    "attached {}",
                    result.map_or("-".to_string(), |result| {
                        let added: Vec<String> =
                            result.added.iter().map(|one| format!("{} {} {}", one.id, one.time, one.file)).collect();
                        format!("{added:?} {:?}", result.failures)
                    })
                ));
            }
            "detach" => {
                let removed = recorder.remove_attachment(step["id"].as_i64().unwrap()).await;
                world.say(format!("detached {}", removed.unwrap_or(false)));
            }
            "files" => files.push(clean.files(&root)),
            "namerStart" => {
                let (namer, options, world) = (namer.clone(), options.clone(), world.clone());
                tokio::spawn(async move {
                    match namer.start(options).await {
                        Ok(()) => world.say(format!("namer ok {}", namer.is_listening())),
                        Err(error) => world.say(format!("namer failed {error}")),
                    }
                });
            }
            "namerFinish" => {
                let namer = namer.clone();
                tokio::spawn(async move { namer.finish().await });
            }
            "namerCancel" => {
                let namer = namer.clone();
                tokio::spawn(async move { namer.cancel().await });
            }
            "title" => {
                *world.llm.lock().unwrap() = step["llm"].clone();
                let model = world.clone();
                let title = MeetingNamer::title_with(step["spoken"].as_str().unwrap(), &llm(), &move |_, prompt| {
                    make_model(&model, prompt)
                })
                .await;
                world.say(format!("title {title}"));
            }
            other => panic!("unknown step {other}"),
        }
        world.settle().await;
    }
    let log = world.log.lock().unwrap().iter().map(|line| clean.text(line)).collect();
    let sockets = world.sockets.lock().unwrap().iter().map(|socket| socket.log.lock().unwrap().clone()).collect();
    Outcome { log, sockets, files }
}

/// The end of the audio (an empty frame) and the closing of a stream that is
/// given up come from two tasks, in Swift too: either may be first.
fn in_order(mut log: Vec<String>) -> Vec<String> {
    for index in 1..log.len() {
        if log[index].ends_with(" text ") && log[index - 1].ends_with(" close") {
            log.swap(index - 1, index);
        }
    }
    log
}

fn check<T: PartialEq + std::fmt::Debug>(failures: &mut Vec<String>, what: String, got: &[T], wanted: &[T]) {
    if got == wanted {
        return;
    }
    let index = (0..got.len().min(wanted.len())).find(|index| got[*index] != wanted[*index]);
    let index = index.unwrap_or(got.len().min(wanted.len()));
    failures.push(format!(
        "{what} [{index}] of {}/{}\n  rust  {:?}\n  swift {:?}",
        got.len(),
        wanted.len(),
        got.get(index),
        wanted.get(index)
    ));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn scripted_meetings_go_as_in_swift() {
    let fixture: Value = serde_json::from_str(include_str!("fixtures/recorder_group.json")).unwrap();
    let scenarios = fixture["scenarios"].as_array().unwrap();
    let results = fixture["results"].as_array().unwrap();
    assert_eq!(scenarios.len(), 49);
    assert_eq!(results.len(), scenarios.len());
    let mut failures = Vec::new();
    // Every scenario has a world of its own.
    let played: Vec<Outcome> = futures_util::stream::iter(scenarios.iter().map(play)).buffered(8).collect().await;
    for ((scenario, wanted), got) in scenarios.iter().zip(results).zip(played) {
        let name = scenario["name"].as_str().unwrap();
        let size = Regex::new(r"\([1-9][0-9]* KB\)").unwrap();
        let log: Vec<String> = serde_json::from_value(wanted["log"].clone()).unwrap();
        let log: Vec<String> = log.iter().map(|line| size.replace_all(line, "(<N> KB)").into_owned()).collect();
        check(&mut failures, format!("{name}: log"), &got.log, &log);
        let sockets: Vec<Vec<String>> = serde_json::from_value(wanted["sockets"].clone()).unwrap();
        assert_eq!(got.sockets.len(), sockets.len(), "{name}: sockets");
        for (index, (got, wanted)) in got.sockets.into_iter().zip(sockets).enumerate() {
            check(&mut failures, format!("{name}: socket {index}"), &in_order(got), &in_order(wanted));
        }
        let files: Vec<BTreeMap<String, String>> = serde_json::from_value(wanted["files"].clone()).unwrap();
        check(&mut failures, format!("{name}: files"), &got.files, &files);
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// A sample buffer of PCM audio, as the Swift generator makes it.
fn sample_buffer(chunk: &Value, phase: i64, value: i64) -> CFRetained<CMSampleBuffer> {
    let (rate, channels) = (chunk[0].as_f64().unwrap(), chunk[1].as_i64().unwrap());
    let (is_float, interleaved) = (chunk[2].as_bool().unwrap(), chunk[3].as_bool().unwrap());
    let frames = chunk[4].as_i64().unwrap();
    let size: u32 = if is_float { 4 } else { 2 };
    let kind = if is_float { kAudioFormatFlagIsFloat } else { kAudioFormatFlagIsSignedInteger };
    let layout = if interleaved { 0 } else { kAudioFormatFlagIsNonInterleaved };
    let per_frame = if interleaved { size * channels as u32 } else { size };
    let mut description = AudioStreamBasicDescription {
        mSampleRate: rate,
        mFormatID: kAudioFormatLinearPCM,
        mFormatFlags: kind | kAudioFormatFlagIsPacked | layout,
        mBytesPerPacket: per_frame,
        mFramesPerPacket: 1,
        mBytesPerFrame: per_frame,
        mChannelsPerFrame: channels as u32,
        mBitsPerChannel: size * 8,
        mReserved: 0,
    };
    let places: Vec<(i64, i64)> = if interleaved {
        (0..frames).flat_map(|frame| (0..channels).map(move |channel| (frame, channel))).collect()
    } else {
        (0..channels).flat_map(|channel| (0..frames).map(move |frame| (frame, channel))).collect()
    };
    let mut data = Vec::new();
    for (frame, channel) in places {
        let value = ((frame + phase) * (7 + 4 * channel)) % 2000 - 1000;
        if is_float {
            data.extend((value as f32 / 2000.0).to_ne_bytes());
        } else {
            data.extend((value as i16).to_ne_bytes());
        }
    }
    // SAFETY: every pointer is to a live variable, the block has the size of
    // the data, and the "Create" functions give retained objects.
    unsafe {
        let mut format: *const CMFormatDescription = ptr::null();
        let status = CMAudioFormatDescriptionCreate(
            None,
            NonNull::from(&mut description),
            0,
            ptr::null(),
            0,
            ptr::null(),
            None,
            NonNull::from(&mut format),
        );
        assert_eq!(status, 0);
        let format = CFRetained::from_raw(NonNull::new(format.cast_mut()).unwrap());
        let mut block: *mut CMBlockBuffer = ptr::null_mut();
        let status = CMBlockBuffer::create_with_memory_block(
            None,
            ptr::null_mut(),
            data.len(),
            None,
            ptr::null(),
            0,
            data.len(),
            0,
            NonNull::from(&mut block),
        );
        assert_eq!(status, 0);
        let block = CFRetained::from_raw(NonNull::new(block).unwrap());
        let bytes = NonNull::from(data.as_slice()).cast();
        assert_eq!(CMBlockBuffer::replace_data_bytes(bytes, &block, 0, data.len()), 0);
        let mut sample: *mut CMSampleBuffer = ptr::null_mut();
        let status = CMAudioSampleBufferCreateReadyWithPacketDescriptions(
            None,
            &block,
            &format,
            frames as isize,
            CMTime::new(value, 48_000),
            ptr::null(),
            NonNull::from(&mut sample),
        );
        assert_eq!(status, 0);
        CFRetained::from_raw(NonNull::new(sample).unwrap())
    }
}

/// Sample buffers as ScreenCaptureKit gives them become the same PCM, with
/// the same times, also when the format changes on the way.
#[test]
fn sample_buffers_are_converted_as_in_swift() {
    let fixture: Value = serde_json::from_str(include_str!("fixtures/recorder_group.json")).unwrap();
    let runs = fixture["buffers"].as_array().unwrap();
    assert_eq!(runs.len(), 4);
    for run in runs {
        let got: Arc<Mutex<Vec<(usize, String, f64)>>> = Arc::default();
        let sink = got.clone();
        let capture = MeetingSystemAudioCapture::new(
            16_000,
            Arc::new(move |pcm, time| sink.lock().unwrap().push((pcm.len(), fnv(&pcm), time))),
            Arc::new(|error| panic!("{error}")),
        );
        let mut phase = 0;
        for (index, chunk) in run["chunks"].as_array().unwrap().iter().enumerate() {
            let sample = sample_buffer(chunk, phase, 48_000 * 100 + index as i64 * 960);
            phase += chunk[4].as_i64().unwrap();
            capture.handle_sample_buffer(&sample, SCStreamOutputType::Audio);
            capture.handle_sample_buffer(&sample, SCStreamOutputType::Screen);
        }
        let wanted: Vec<(usize, String, f64)> = serde_json::from_value(run["got"].clone()).unwrap();
        assert_eq!(*got.lock().unwrap(), wanted);
    }
}

#[test]
fn options_come_from_the_configuration_or_say_what_is_wrong() {
    let home = tempfile::tempdir().unwrap();
    let make = |pairs: &[(&str, &str)], voice_sample: Option<VoiceSample>| {
        let shell: HashMap<String, String> =
            pairs.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect();
        let mut config = ConfigResolver::new(home.path(), home.path(), shell).resolve(&["--no-refine".to_string()]).unwrap();
        if let Some((_, endpoint)) = pairs.iter().find(|(key, _)| *key == "endpoint") {
            config.endpoint = endpoint.to_string();
        }
        MeetingRecordingOptions::from_config(
            &config,
            home.path(),
            5,
            MeetingTranscriptLanguage::Original,
            MeetingAudioSettings::OFF,
            true,
            voice_sample,
            true,
        )
    };
    let soniox = ("SONIOX_API_KEY", "k");
    let options = make(&[soniox], Some(VoiceSample::new(vec![0; 4], 16_000))).unwrap();
    assert_eq!((options.api_key.as_str(), options.silence_minutes), ("k", 5));
    assert!(options.echo_cancellation && options.room_speakers && options.voice_sample.is_some());
    assert!(options.endpoint.starts_with("wss://"));

    let message = |result: Result<MeetingRecordingOptions, MeetingError>| result.unwrap_err().to_string();
    assert_eq!(
        message(make(&[soniox], Some(VoiceSample::new(vec![0; 4], 24_000)))),
        "Meeting audio capture failed: the saved voice sample is at 24000 Hz but meetings are recorded at 16000 Hz; learn your voice again (Settings → Speech → Learn)"
    );
    assert_eq!(
        message(make(&[("UNTYPE_STT_PROVIDER", "elevenlabs"), ("ELEVENLABS_API_KEY", "e")], None)),
        "Meeting recording uses Soniox, but the speech provider is elevenlabs. Set the speech provider to Soniox (with SONIOX_API_KEY) in Settings."
    );
    assert_eq!(
        message(make(&[soniox, ("endpoint", "https://example.com")], None)),
        "Meeting transcription failed: The Soniox endpoint must be a ws:// or wss:// URL. Got: 'https://example.com'."
    );
}
