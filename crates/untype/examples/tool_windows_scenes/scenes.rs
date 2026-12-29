use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui_kit::*;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{NSApplication, NSWindow};
use untype::design::*;
use untype::tool_windows::*;
use untype_mac::observable::{ObserverToken, Observers};
use untype_core::meeting_transcript::{MeetingSegment, MeetingSide};
use untype_mac::meeting_assistant::*;
use untype_mac::meeting_attachments::{MeetingAttachment, MeetingAttachmentKind};
use untype_mac::transcription_window::*;
use untype_mac::untype_updater::*;

#[path = "probes.rs"]
mod probes;

type Callback = Arc<dyn Fn() + Send + Sync>;

/// A model's state and its observers.
pub struct Scripted<S> {
    state: Mutex<S>,
    observers: Observers,
    calls: Mutex<Vec<String>>,
}

impl<S: Clone> Scripted<S> {
    pub fn new(state: S) -> Arc<Self> {
        Arc::new(Scripted { state: Mutex::new(state), observers: Observers::new(), calls: Mutex::new(Vec::new()) })
    }

    pub fn get(&self) -> S {
        self.state.lock().unwrap().clone()
    }

    pub fn change(&self, change: impl FnOnce(&mut S)) {
        change(&mut self.state.lock().unwrap());
        self.observers.changed();
    }

    /// What the views asked the model for.
    pub fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    fn call(&self, name: impl Into<String>) {
        let name = name.into();
        println!("CALL {name}");
        self.calls.lock().unwrap().push(name);
    }
}

// ---- update ----

impl UpdateViewModel for Scripted<UntypeUpdateState> {
    fn state(&self) -> UntypeUpdateState {
        self.get()
    }
    fn observe(&self, callback: Callback) -> ObserverToken {
        self.observers.observe(callback)
    }
    fn skip(&self) {
        self.call("skip");
    }
    fn install(&self) {
        self.call("install");
    }
}

fn update_state(phase: UntypeUpdatePhase, with_release: bool) -> UntypeUpdateState {
    let release = UntypeRelease {
        tag: "v0.1.0-b113".into(),
        version: "0.1.0".into(),
        build: 113,
        notes: "## What changed\n\n- A meeting recording goes on when its live transcription loses the connection.\n- The overlay shows the meeting's name while it is saved.\n- Fixes for the Homebrew cask.\n".into(),
        page: "https://example.invalid/release".into(),
        archive: "https://example.invalid/untype.zip".into(),
        archive_name: "untype-0.1.0-b113.zip".into(),
        checksums: "https://example.invalid/checksums.txt".into(),
    };
    UntypeUpdateState { phase, release: with_release.then_some(release), last_checked: None, checks_automatically: true }
}

// ---- transcription ----

const MEETING: &str = "2026-12-27 10.30 Weekly sync";

fn segment(index: i64, side: MeetingSide, speaker: Option<&str>, text: &str, english: Option<&str>) -> MeetingSegment {
    MeetingSegment {
        start_ms: index * 9_000,
        end_ms: index * 9_000 + 6_500,
        side,
        speaker: speaker.map(str::to_string),
        language: Some(if english.is_some() { "el" } else { "en" }.into()),
        text: text.into(),
        english: english.map(str::to_string),
    }
}

fn home() -> std::path::PathBuf {
    std::env::var_os("CFFIXED_USER_HOME").unwrap().into()
}

fn attachment(id: i64, kind: MeetingAttachmentKind, file: &str) -> MeetingAttachment {
    MeetingAttachment {
        id,
        clip: id,
        offset_ms: 20_000,
        time: "00:20".into(),
        attached_at: "2026-12-27T08:30:00Z".parse().unwrap(),
        kind,
        file: file.into(),
        bytes: Some(71),
        original_name: None,
        characters: Some(71),
        width: None,
        height: None,
    }
}

fn add_line(feed: &MeetingTranscriptFeed, index: usize) {
    let lines = [
        (MeetingSide::Call, Some("1"), "Good morning everyone, shall we start with the release?", None),
        (MeetingSide::You, None, "Yes. Build 112 is packaged and notarized, the cask is updated.", None),
        (MeetingSide::Call, Some("2"), "Το πρόγραμμα δοκιμών είναι έτοιμο για την Πέμπτη.", Some("The test plan is ready for Thursday.")),
        (MeetingSide::You, None, "Ωραία, στείλε μου τη λίστα μετά τη συνάντηση.", Some("Good, send me the list after the meeting.")),
        (MeetingSide::Call, Some("1"), "One open point: the meeting recording should go on when the live transcription loses its connection.", None),
    ];
    let (side, speaker, text, english) = lines[index % 5];
    feed.add(segment(index as i64, side, speaker, text, english));
}

pub fn add_lines(feed: &MeetingTranscriptFeed, count: usize) {
    let start = feed.lines().len();
    (start..start + count).for_each(|index| add_line(feed, index));
}

fn transcript(with_attachment: bool) -> Arc<MeetingTranscriptFeed> {
    let feed = MeetingTranscriptFeed::new();
    let folder = home().join("Meetings").join(MEETING);
    std::fs::create_dir_all(folder.join("attachments")).unwrap();
    std::fs::write(folder.join("attachments/001-notes.txt"), "Release checklist\n- notarize\n- update the cask\n- verify focused input").unwrap();
    feed.begin(MEETING);
    feed.set_meeting_folder(Some(folder));
    for index in 0..5 {
        add_line(&feed, index);
        if index == 0 && with_attachment {
            feed.note_attach(vec![attachment(1, MeetingAttachmentKind::Text, "attachments/001-notes.txt")], "");
        }
    }
    feed
}

fn open_feed(feed: Arc<MeetingTranscriptFeed>, cx: &mut App) -> Opened {
    open_transcription(feed, Arc::new(|| println!("CALL open_assistant")), cx)
}

// ---- assistant ----

impl AssistantViewModel for Scripted<MeetingAssistantState> {
    fn state(&self) -> MeetingAssistantState {
        self.get()
    }
    fn observe(&self, callback: Callback) -> ObserverToken {
        self.observers.observe(callback)
    }
    fn is_available(&self) -> bool {
        true
    }
    fn load_catalog(&self) {}
    fn choose(&self, provider: &str, model: &str) {
        self.call(format!("choose {provider} {model}"));
    }
    fn ask(&self, text: &str) {
        self.call(format!("ask {text}"));
    }
    fn stop(&self) {
        self.call("stop");
    }
}

const CATALOG: &str = r#"{"providers":[
  {"id":"azure","name":"Azure OpenAI","configured":true,"models":[{"id":"gpt-5.1","name":"GPT-5.1"},{"id":"gpt-5.4","name":"GPT-5.4"}]},
  {"id":"anthropic","name":"Anthropic","configured":true,"models":[{"id":"claude-sonnet-4-5","name":"Claude Sonnet 4.5"}]},
  {"id":"openai","name":"OpenAI","configured":false,"models":[{"id":"gpt-5.1","name":"GPT-5.1"}]}
]}"#;

pub fn assistant(change: impl FnOnce(&mut MeetingAssistantState)) -> Arc<Scripted<MeetingAssistantState>> {
    let mut state = MeetingAssistantState {
        catalog: MeetingAssistantCatalog::decode(CATALOG.as_bytes()).ok(),
        choice: Some(MeetingAssistantChoice::new("azure", "gpt-5.1")),
        ..Default::default()
    };
    change(&mut state);
    Scripted::new(state)
}

fn said(messages: &[(AssistantRole, &str)]) -> Vec<AssistantMessage> {
    messages.iter().enumerate().map(|(index, (role, text))| AssistantMessage::new(index as i64 + 1, *role, *text)).collect()
}

const LONG: &str = "This is a long question that the user typed or dictated: what did the others say about the release, and is there anything that I promised to do before Thursday, apart from the list?";
const MIXED: &str = "Plain **bold** and *italic* and ***both*** with `code here` and ~~struck out~~ and a [link to a page](https://example.invalid). Then a longer sentence in which **several bold words** and `a_code_word` make the lines wrap at other places.\n\n1. first\n2. second with `code`";

fn assistant_scene(scene: &str) -> Option<Arc<Scripted<MeetingAssistantState>>> {
    use AssistantRole::*;
    Some(assistant(|state| match scene {
        "assistant-conversation" => {
            state.has_meeting = true;
            state.meeting_name = MEETING.into();
            state.messages = said(&[
                (User, "What was decided about the release?"),
                (Assistant, "Build **112** is packaged and notarized, and the Homebrew cask is updated.\n\n- The test plan is ready for Thursday.\n- One open point: recording must go on when live transcription loses its connection."),
                (Note, "The meeting ended; the full transcript was read."),
                (User, "Who owns the open point?"),
                (Assistant, "Nobody was named. Speaker 1 raised it; you may want to assign it."),
            ]);
        }
        "assistant-busy" => {
            state.has_meeting = true;
            state.is_recording = true;
            state.meeting_name = MEETING.into();
            state.messages = said(&[(User, "Summarise what was said so far.")]);
            state.is_busy = true;
            state.streaming = "So far the team confirmed that build 112 is".into();
            state.activity = Some("Reading the transcript…".into());
        }
        "assistant-problem" => {
            state.choice = None;
            state.problem = Some("Choose a model for the assistant first.".into());
        }
        "x-as-md" => {
            state.has_meeting = true;
            state.meeting_name = format!("{MEETING} with a very long name that does not fit");
            state.messages = said(&[(User, LONG), (Assistant, MIXED), (Note, "A note that is so long that it takes more than one line of the window when it is shown at its first size, which is what is wanted here.")]);
        }
        "x-as-many" => {
            state.has_meeting = true;
            state.meeting_name = "M".into();
            state.messages = (0..14)
                .map(|index| if index % 2 == 0 { AssistantMessage::new(index, User, format!("Question {index}")) } else { AssistantMessage::new(index, Assistant, LONG) })
                .collect();
        }
        "x-as-recproblem" => {
            state.has_meeting = true;
            state.is_recording = true;
            state.meeting_name = "M".into();
            state.problem = Some("The assistant could not be started: the helper ended with an error that is explained in the log of the app.".into());
            state.messages = said(&[(User, "Question")]);
        }
        _ => {}
    }))
    .filter(|_| scene.starts_with("assistant-") || scene.starts_with("x-as-"))
}

// ---- running ----

type Opened = Task<gpui_kit::Result<ToolWindow>>;

fn open_scene(scene: &str, cx: &mut App) -> Option<(Opened, bool)> {
    let update = |phase, with_release, cx: &mut App| Some((open_update(Scripted::new(update_state(phase, with_release)), cx), false));
    match scene {
        "update-available" => update(UntypeUpdatePhase::Available, true, cx),
        "update-installing" => update(UntypeUpdatePhase::Installing("Downloading… 42%".into()), true, cx),
        "update-failed" => update(UntypeUpdatePhase::Failed("The download's checksum does not match.".into()), true, cx),
        "update-none" => update(UntypeUpdatePhase::UpToDate, false, cx),
        "transcription-empty" => Some((open_feed(MeetingTranscriptFeed::new(), cx), true)),
        "transcription-lines" => {
            let feed = transcript(true);
            feed.end();
            Some((open_feed(feed, cx), true))
        }
        "transcription-recording" => {
            let feed = transcript(true);
            feed.set_in_progress("and I will send the", MeetingSide::You);
            feed.set_in_progress("so the next step is", MeetingSide::Call);
            feed.set_account_warning(Some("The Soniox balance is low: $3.20 left."));
            Some((open_feed(feed, cx), true))
        }
        "x-tr-paused" | "x-tr-mic" | "x-tr-many" => {
            let defaults = objc2_foundation::NSUserDefaults::standardUserDefaults();
            let key = |name: &str| objc2_foundation::NSString::from_str(name);
            let feed = MeetingTranscriptFeed::new();
            feed.begin(MEETING);
            if scene != "x-tr-many" {
                unsafe { defaults.setObject_forKey(Some(&key("microphone")), &key("untype.transcriptionWindow.channel")) };
            }
            match scene {
                "x-tr-paused" => {
                    defaults.setBool_forKey(false, &key("untype.transcriptionWindow.follow"));
                    add_lines(&feed, 5);
                    feed.set_paused(true, MeetingSide::You);
                }
                "x-tr-mic" => {
                    feed.set_meeting_name(&format!("{MEETING} with a very long name that does not fit into the status line at all"));
                    feed.set_account_warning(Some("The Soniox balance is used up: the transcription has stopped. Add credit to your account at the provider's page, then start the recording again."));
                }
                _ => add_lines(&feed, 60),
            }
            Some((open_feed(feed, cx), true))
        }
        "assistant-model-popover" => {
            let probe = AssistantProbe::default();
            let opened = open_assistant_with(assistant(|_| {}), probe.clone(), cx);
            // The popover opens when the window has the keyboard: one that opens before closes.
            cx.spawn(async move |cx| {
                loop {
                    wait(cx, 0.3).await;
                    if app().isActive() && !cx.update(|cx| probe.popover_is_shown(cx)) {
                        cx.update(|cx| probe.click_model_button(cx));
                        wait(cx, 1.0).await;
                    }
                }
            })
            .detach();
            Some((opened, true))
        }
        _ => {
            let model = assistant_scene(scene)?;
            let probe = AssistantProbe::default();
            let opened = open_assistant_with(model, probe.clone(), cx);
            if scene == "x-as-md" {
                cx.spawn(async move |cx| {
                    wait(cx, 0.3).await;
                    let window = cx.update(|cx| cx.windows()[0]);
                    let _ = cx.update(|cx| window.update(cx, |_, window, cx| probe.set_draft(LONG, window, cx)));
                })
                .detach();
            }
            Some((opened, true))
        }
    }
}

pub fn app() -> Retained<NSApplication> {
    NSApplication::sharedApplication(MainThreadMarker::new().unwrap())
}

/// The preferences of this process (domain `com.local.untype-scenes`, never the app's) do not follow
/// the temporary home: they are emptied at the start and at the end.
fn forget_defaults() {
    let defaults = objc2_foundation::NSUserDefaults::standardUserDefaults();
    if let Some(domain) = objc2_foundation::NSBundle::mainBundle().bundleIdentifier() {
        assert_eq!(domain.to_string(), "com.local.untype-scenes");
        defaults.removePersistentDomainForName(&domain);
        #[allow(deprecated)]
        defaults.synchronize();
    }
}

pub fn finish() -> ! {
    forget_defaults();
    std::process::exit(0)
}

/// The app's show rule, repeated until the window has the keyboard (the machine is shared).
pub async fn show(window: &NSWindow, activates: bool, cx: &mut AsyncApp) {
    if !window.isVisible() {
        window.center();
    }
    if !activates {
        window.orderFrontRegardless();
        return;
    }
    let deadline = Instant::now() + Duration::from_secs(4);
    loop {
        #[allow(deprecated)]
        app().activateIgnoringOtherApps(true);
        window.makeKeyAndOrderFront(None);
        cx.background_executor().timer(Duration::from_millis(150)).await;
        if (app().isActive() && window.isKeyWindow()) || Instant::now() > deadline {
            return;
        }
    }
}

pub fn wait(cx: &AsyncApp, seconds: f64) -> Task<()> {
    cx.background_executor().timer(Duration::from_secs_f64(seconds))
}

pub fn main() {
    let home = std::env::var("CFFIXED_USER_HOME").expect("CFFIXED_USER_HOME must be a temporary folder (see run.sh)");
    assert!(home.contains("/untype-2/tool-windows/") || home.contains("/T/"), "CFFIXED_USER_HOME must be a temporary folder");
    let scene = std::env::var("SCENE").expect("set SCENE");
    let dark = std::env::var("SCENE_APPEARANCE").as_deref() == Ok("dark");
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    let _entered = runtime.enter();
    // A scene that hangs must not stay on the screen.
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(if std::env::var("SCENE").is_ok_and(|scene| scene.starts_with("probe-")) { 60 } else { 25 }));
        println!("TIMEOUT");
        std::process::exit(3);
    });
    gpui_kit::application().with_assets(gpui_kit::assets::Assets).run(move |cx| {
        gpui_kit::init(cx);
        forget_defaults();
        bind_focus_traversal_keys(cx);
        cx.set_activation_policy(ActivationPolicy::Accessory);
        let wanted = if dark { Appearance::Dark } else { Appearance::Light };
        app().setAppearance(Some(&wanted.ns_appearance()));
        if let Some(name) = scene.strip_prefix("probe-") {
            probes::run(name, cx);
            return;
        }
        let Some((opened, activates)) = open_scene(&scene, cx) else { panic!("unknown SCENE {scene}") };
        cx.spawn(async move |cx| {
            let window = opened.await.expect("the window");
            let ns = window.ns_window.clone();
            if let Some((width, height)) = std::env::var("SCENE_SIZE").ok().and_then(|size| {
                let (width, height) = size.split_once('x')?;
                Some((width.parse::<f64>().ok()?, height.parse::<f64>().ok()?))
            }) {
                ns.setContentSize(objc2_foundation::NSSize::new(width, height));
            }
            show(&ns, activates, cx).await;
            // The note of an attachment stands in the status line for 4 seconds.
            wait(cx, if matches!(scene.as_str(), "transcription-lines" | "transcription-recording") { 4.2 } else if scene == "assistant-model-popover" { 2.0 } else { 0.8 }).await;
            let popover = scene == "assistant-model-popover";
            if activates && !popover && !(app().isActive() && ns.isKeyWindow()) {
                show(&ns, activates, cx).await;
                wait(cx, 0.4).await;
            }
            let frame = ns.frame();
            println!(
                "WINDOW {} at {},{} {}x{} styleMask={} level={} collectionBehavior={} key={} active={} min={:?}",
                ns.windowNumber(), frame.origin.x, frame.origin.y, frame.size.width, frame.size.height, ns.styleMask().0, ns.level(), ns.collectionBehavior().0,
                ns.isKeyWindow(), app().isActive(), (ns.contentMinSize().width, ns.contentMinSize().height)
            );
            println!("CAPTURE {scene} {}", ns.windowNumber());
            wait(cx, 1.2).await;
            println!("KEY {}", if popover { app().isActive() } else { ns.isKeyWindow() == activates });
            finish();
        })
        .detach();
    });
}
