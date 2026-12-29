//! Port of Sources/UntypeMac/MeetingAssistant.swift
//!
//! plan-078: the meeting assistant. An agent runs as a helper process of
//! untype.app; it reads the meeting folder (the transcript written live, the
//! attachments) and answers the user's questions. This file is the app's
//! side: the process and the model of the conversation.
//!
//! In the Swift app the agent is a TypeScript program on a bundled Node.js.
//! Here it is `crate::meeting_agent`, run by untype's own executable.
// PORT-NOTE: views ported in the app crate: UntypeAssistantWindowController
// (691-732), MeetingAssistantModelPicker (734-805), UntypeAssistantView with
// its `rendered` (807-1000).

use std::collections::HashMap;
use std::io::{Read, Write as _};
use std::os::unix::process::{CommandExt as _, ExitStatusExt as _};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError, Weak, mpsc};
use std::time::Duration;

use dispatch2::{DispatchQoS, DispatchQueue, GlobalQueueIdentifier};
use jiff::Timestamp;
use objc2::AnyThread as _;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2_app_kit::{
    NSAttributedStringDocumentFormats as _, NSDocFormatTextDocumentType, NSDocumentTypeDocumentOption,
    NSRTFTextDocumentType,
};
use objc2_foundation::{NSAttributedString, NSBundle, NSDictionary, NSFileManager, NSString, NSURL};
use objc2_pdf_kit::PDFDocument;
use regex::Regex;
use serde_json::{Map, Value, json};
use unicode_segmentation::UnicodeSegmentation as _;
use untype_core::dotenv_editor::DotenvEditor;
use untype_core::meeting_transcript::MeetingNaming;
use untype_core::swift_compat::{self, CocoaError, decode_required};
use untype_core::swift_json;
use untype_core::untype_error::UntypeError;
use untype_core::untype_home::untype_home_directory;
use uuid::Uuid;

use crate::main_queue::{MainHop, main_hop};
use crate::observable::{ObserverToken, Observers};
use crate::transcription_window::{last_path_component, standardized};
use crate::untype_updater::path_extension;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `DispatchQueue.global(qos: .userInitiated).async { … }`.
fn in_background(work: impl FnOnce() + Send + 'static) {
    DispatchQueue::global_queue(GlobalQueueIdentifier::QualityOfService(DispatchQoS::UserInitiated)).exec_async(work);
}

/// Swift `AssistantMessage.Role`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AssistantRole {
    User,
    Assistant,
    /// Something untype says (a failed answer).
    Note,
}

impl AssistantRole {
    /// Swift `rawValue`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Assistant => "assistant",
            Self::Note => "note",
        }
    }

    pub fn from_raw(raw_value: &str) -> Option<Self> {
        [Self::User, Self::Assistant, Self::Note].into_iter().find(|case| case.as_str() == raw_value)
    }
}

/// One message of the conversation with the assistant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssistantMessage {
    pub id: i64,
    pub role: AssistantRole,
    pub text: String,
}

impl AssistantMessage {
    pub fn new(id: i64, role: AssistantRole, text: impl Into<String>) -> Self {
        Self { id, role, text: text.into() }
    }
}

/// What the helper process says, one JSON object per line of its output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MeetingAssistantEvent {
    Ready { provider: String, model: String },
    Opened { key: String, history: Vec<AssistantMessage> },
    RunStart,
    Tool(String),
    /// More of the answer; with `reset` it replaces what was shown.
    Text { delta: String, reset: bool },
    RunEnd { failure: Option<String> },
    Error(String),
    Fatal(String),
    /// The helper asks untype for the text of a document (a PDF, an old
    /// Word or rich text file); answered with an `extracted` request.
    // PORT-NOTE: the helper of this app reads them itself and never asks.
    Extract { id: String, path: String },
}

impl MeetingAssistantEvent {
    pub fn parse(line: &str) -> Option<Self> {
        let Some(Value::Object(object)) = swift_compat::json_object(line.as_bytes()) else {
            return None;
        };
        let string = |key: &str| object.get(key).and_then(Value::as_str).map(str::to_string);
        let text = |key: &str| string(key).unwrap_or_default();
        Some(match object.get("type")?.as_str()? {
            "ready" => Self::Ready { provider: text("provider"), model: text("model") },
            "opened" => {
                // `as? [[String: Any]]`: one item that is no object spoils all.
                let items: Vec<&Map<String, Value>> = object
                    .get("history")
                    .and_then(Value::as_array)
                    .and_then(|items| items.iter().map(Value::as_object).collect())
                    .unwrap_or_default();
                let history = items
                    .into_iter()
                    .enumerate()
                    .filter_map(|(index, item)| {
                        let role = AssistantRole::from_raw(item.get("role")?.as_str()?)?;
                        Some(AssistantMessage::new(index as i64, role, item.get("text")?.as_str()?))
                    })
                    .collect();
                Self::Opened { key: text("key"), history }
            }
            "run_start" => Self::RunStart,
            "tool" => Self::Tool(text("name")),
            "text" => Self::Text {
                delta: text("delta"),
                reset: swift_compat::json_as_bool(object.get("reset")).unwrap_or(false),
            },
            "run_end" => Self::RunEnd { failure: string("failure") },
            "error" => Self::Error(text("message")),
            "fatal" => Self::Fatal(text("message")),
            "extract" => Self::Extract { id: string("id")?, path: string("path")? },
            _ => return None,
        })
    }
}

/// The text of the documents that need the system's readers:
/// PDF (PDFKit) and old Word / rich text files (the system's reader).
pub enum MeetingDocumentText {}

/// Swift `MeetingDocumentText.Failure`; also what the system's reader says.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct MeetingDocumentFailure {
    pub message: String,
}

impl MeetingDocumentText {
    /// The document's text; a PDF's pages are marked ("--- Page 3 ---").
    /// Empty when the document has none (scanned pages).
    pub fn extract(url: &Path) -> Result<String, MeetingDocumentFailure> {
        autoreleasepool(|_| Self::read(url))
    }

    fn read(path: &Path) -> Result<String, MeetingDocumentFailure> {
        let failure = |message: &str| MeetingDocumentFailure { message: message.to_string() };
        let url = NSURL::fileURLWithPath(&NSString::from_str(&swift_compat::path_string(path)));
        let extension = path_extension(path);
        match swift_compat::lowercased(&extension).as_str() {
            "pdf" => {
                // SAFETY: the document is made here and used on this thread
                // only; the page numbers are below `pageCount`.
                unsafe {
                    let document = PDFDocument::initWithURL(PDFDocument::alloc(), &url)
                        .ok_or_else(|| failure("the PDF cannot be opened"))?;
                    if document.isLocked() {
                        return Err(failure("the PDF is protected with a password"));
                    }
                    let count = document.pageCount();
                    let mut parts = Vec::new();
                    for index in 0..count {
                        let text = document
                            .pageAtIndex(index)
                            .and_then(|page| page.string())
                            .map(|text| text.to_string())
                            .unwrap_or_default();
                        let text = swift_compat::trim_whitespaces_and_newlines(&text);
                        if !text.is_empty() {
                            parts.push(format!("--- Page {} of {count} ---\n{text}", index + 1));
                        }
                    }
                    Ok(parts.join("\n\n"))
                }
            }
            kind @ ("doc" | "rtf") => {
                // SAFETY: the option's value is a document type, as it must be.
                unsafe {
                    let kind = if kind == "rtf" { NSRTFTextDocumentType } else { NSDocFormatTextDocumentType };
                    let kind: &AnyObject = kind;
                    let options = NSDictionary::from_slices(&[NSDocumentTypeDocumentOption], &[kind]);
                    let text: Retained<NSAttributedString> =
                        NSAttributedString::initWithURL_options_documentAttributes_error(
                            NSAttributedString::alloc(),
                            &url,
                            &options,
                            None,
                        )
                        .map_err(|error| failure(&error.localizedDescription().to_string()))?;
                    Ok(text.string().to_string())
                }
            }
            _ => Err(failure(&format!("files of type .{extension} cannot be read"))),
        }
    }
}

/// How the assistant's program is started.
// PORT-NOTE: in Swift the Node.js binary and the agent's script, both inside
// untype.app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MeetingAssistantInstallation {
    pub program: PathBuf,
    /// Before the helper's own (`catalog`, `serve`).
    pub arguments: Vec<String>,
    /// The folder it runs in.
    pub folder: PathBuf,
}

impl MeetingAssistantInstallation {
    pub fn new(program: impl Into<PathBuf>, arguments: Vec<String>, folder: impl Into<PathBuf>) -> Self {
        Self { program: program.into(), arguments, folder: folder.into() }
    }

    /// The running app itself (nil when untype runs outside its packaged
    /// app: the running program may then be a test or an example, which
    /// would start itself again and again).
    pub fn bundled() -> Option<Self> {
        Self::bundled_in(&NSBundle::mainBundle())
    }

    /// Swift `bundled(_:)`.
    pub fn bundled_in(bundle: &NSBundle) -> Option<Self> {
        let folder = PathBuf::from(bundle.bundlePath().to_string());
        let program = PathBuf::from(bundle.executablePath()?.to_string());
        let is_app = path_extension(&folder) == "app" && last_path_component(&program) == "untype";
        let is_program = NSFileManager::defaultManager()
            .isExecutableFileAtPath(&NSString::from_str(&swift_compat::path_string(&program)));
        let folder = swift_compat::deleting_last_path_component(&program);
        (is_app && is_program).then(|| Self::new(program, vec![crate::meeting_agent::COMMAND.to_string()], folder))
    }

    fn process(&self, command: &str, environment: &HashMap<String, String>) -> Command {
        let mut process = Command::new(&self.program);
        process
            .args(&self.arguments)
            .arg(command)
            .env_clear()
            .envs(environment)
            .current_dir(&self.folder)
            // Foundation's `Process` makes the child the leader of a group.
            .process_group(0);
        process
    }

    fn launch_error(&self, error: std::io::Error) -> CocoaError {
        swift_compat::process_launch_error(&self.program, Some(&self.folder), error)
    }
}

/// Swift `MeetingAssistantSettings.Choice`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MeetingAssistantChoice {
    pub provider: String,
    pub model: String,
}

impl MeetingAssistantChoice {
    pub fn new(provider: impl Into<String>, model: impl Into<String>) -> Self {
        Self { provider: provider.into(), model: model.into() }
    }
}

/// The assistant's own settings: its model, apart from the models of
/// Refine and Translate. Kept in `~/.tool-agents/untype/.env`; neither has
/// a default.
pub enum MeetingAssistantSettings {}

impl MeetingAssistantSettings {
    pub const PROVIDER_KEY: &'static str = "UNTYPE_AGENT_LLM_PROVIDER";
    pub const MODEL_KEY: &'static str = "UNTYPE_AGENT_LLM_MODEL";
    pub const HOME_KEY: &'static str = "UNTYPE_AGENT_HOME";

    /// `environment_with` the app's own environment and the user's home.
    pub fn environment() -> Result<HashMap<String, String>, UntypeError> {
        let shell = std::env::vars_os()
            .map(|(key, value)| (key.to_string_lossy().into_owned(), value.to_string_lossy().into_owned()))
            .collect();
        Self::environment_with(&shell, &untype_home_directory())
    }

    /// What the helper process runs with: the app's environment, over it
    /// the values of the user's .env (API keys, the assistant's model), and
    /// where the conversations are kept. Swift `environment(shell:home:)`.
    pub fn environment_with(
        shell: &HashMap<String, String>,
        home: &Path,
    ) -> Result<HashMap<String, String>, UntypeError> {
        let mut environment = shell.clone();
        for (key, value) in DotenvEditor::read(&DotenvEditor::user_env_url(home))? {
            let trimmed = swift_compat::trim_whitespaces_and_newlines(&value);
            if !trimmed.is_empty() {
                environment.insert(key, trimmed.to_string());
            }
        }
        let folder = swift_compat::appending_path_component(home, ".tool-agents/untype/agent");
        environment.insert(Self::HOME_KEY.to_string(), swift_compat::path_string(&folder));
        Ok(environment)
    }

    /// The chosen model (nil until the user chooses one). Swift `choice(in:)`.
    pub fn choice(environment: &HashMap<String, String>) -> Option<MeetingAssistantChoice> {
        let value = |key: &str| environment.get(key).filter(|value| !value.is_empty());
        Some(MeetingAssistantChoice::new(value(Self::PROVIDER_KEY)?, value(Self::MODEL_KEY)?))
    }

    pub fn save(choice: &MeetingAssistantChoice) -> Result<(), UntypeError> {
        Self::save_with(choice, &untype_home_directory())
    }

    /// Swift `save(_:home:)`.
    pub fn save_with(choice: &MeetingAssistantChoice, home: &Path) -> Result<(), UntypeError> {
        DotenvEditor::upsert(
            &HashMap::from([
                (Self::PROVIDER_KEY.to_string(), choice.provider.clone()),
                (Self::MODEL_KEY.to_string(), choice.model.clone()),
            ]),
            &DotenvEditor::user_env_url(home),
        )
    }

    /// The conversation of a meeting is found again by this: the
    /// recording's stem (`recording-yyyy-MM-dd-HH-mm`) and the " (2)" of a
    /// second folder of the same minute. It survives naming the meeting.
    /// Swift `key(for:)`.
    pub fn key(folder: &Path) -> String {
        let name = last_path_component(folder);
        match MeetingNaming::stem(&name) {
            Some(stem) => stem + counter(&name).unwrap_or_default(),
            None => name,
        }
    }
}

/// The ` \(\d+\)$` of a name. As in Swift the pattern is matched character
/// by character, so `)` with a combining mark is not a `)`.
fn counter(name: &str) -> Option<&str> {
    static DIGIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d").expect("valid pattern"));
    let characters: Vec<(usize, &str)> = name.grapheme_indices(true).collect();
    let before = |end: usize| end.checked_sub(1).map(|at| characters[at]);
    let mut at = characters.len();
    before(at).filter(|(_, last)| *last == ")")?;
    at -= 1;
    let end_of_digits = at;
    while before(at).is_some_and(|(_, digit)| DIGIT.is_match(digit)) {
        at -= 1;
    }
    if at == end_of_digits || before(at)?.1 != "(" {
        return None;
    }
    before(at - 1).filter(|(_, space)| *space == " ").map(|(start, _)| &name[start..])
}

/// Swift `MeetingAssistantCatalog.Model`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MeetingAssistantCatalogModel {
    pub id: String,
    pub name: String,
}

untype_core::swift_decodable!(MeetingAssistantCatalogModel { id: decode_required = "id", name: decode_required = "name" });

/// Swift `MeetingAssistantCatalog.Provider`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MeetingAssistantCatalogProvider {
    pub id: String,
    pub name: String,
    /// An API key for it is set.
    pub configured: bool,
    pub models: Vec<MeetingAssistantCatalogModel>,
}

untype_core::swift_decodable!(MeetingAssistantCatalogProvider {
    id: decode_required = "id",
    name: decode_required = "name",
    configured: decode_required = "configured",
    models: decode_required = "models",
});

/// The model providers the assistant can use and their models, as the
/// helper lists them (`meeting-agent catalog`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MeetingAssistantCatalog {
    pub providers: Vec<MeetingAssistantCatalogProvider>,
}

untype_core::swift_decodable!(MeetingAssistantCatalog { providers: decode_required = "providers" });

impl MeetingAssistantCatalog {
    /// `JSONDecoder().decode(MeetingAssistantCatalog.self, from: data)`.
    pub fn decode(data: &[u8]) -> Result<Self, swift_compat::DecodingError> {
        swift_compat::JSONDecodable::decode_json(&swift_compat::decode_json(data)?)
    }

    pub async fn load(
        installation: &MeetingAssistantInstallation,
        environment: &HashMap<String, String>,
    ) -> anyhow::Result<Self> {
        let (installation, environment) = (installation.clone(), environment.clone());
        let (done, result) = tokio::sync::oneshot::channel();
        in_background(move || {
            let _ = done.send(Self::load_now(&installation, &environment));
        });
        result.await?
    }

    /// `load` on the calling thread, which waits for the helper.
    fn load_now(
        installation: &MeetingAssistantInstallation,
        environment: &HashMap<String, String>,
    ) -> anyhow::Result<Self> {
        let output = installation
            .process("catalog", environment)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| installation.launch_error(error))?
            .wait_with_output()
            .map_err(CocoaError::other)?;
        Ok(Self::decode(&output.stdout)?)
    }
}

type EventHandler = Arc<dyn Fn(MeetingAssistantEvent) + Send + Sync>;
type ExitHandler = Arc<dyn Fn(i32, String) + Send + Sync>;

/// The helper process: requests go in as JSON lines, events come out.
///
/// The handlers run on threads of the process, and only as long as this
/// object lives. Dropping it closes the helper's input; what the helper
/// still writes is read and thrown away, as in Swift.
#[doc(hidden)]
pub struct MeetingAssistantProcess {
    input: Mutex<Option<ChildStdin>>,
    is_running: AtomicBool,
    /// The end was reported: nothing more is.
    has_ended: AtomicBool,
    error_tail: Mutex<String>,
}

/// Reads `pipe` to its end, piece by piece as it comes.
fn read_pieces(mut pipe: impl Read, mut piece: impl FnMut(&[u8])) {
    let mut bytes = vec![0; 1 << 16];
    loop {
        match pipe.read(&mut bytes) {
            Ok(0) => return,
            Ok(count) => piece(&bytes[..count]),
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return,
        }
    }
}

impl MeetingAssistantProcess {
    pub fn new(
        installation: &MeetingAssistantInstallation,
        environment: &HashMap<String, String>,
        on_event: EventHandler,
        on_exit: ExitHandler,
    ) -> Result<Arc<Self>, CocoaError> {
        let mut child = installation
            .process("serve", environment)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| installation.launch_error(error))?;
        let this = Arc::new(Self {
            input: Mutex::new(child.stdin.take()),
            is_running: AtomicBool::new(true),
            has_ended: AtomicBool::new(false),
            error_tail: Mutex::new(String::new()),
        });
        let (output, errors) = (child.stdout.take(), child.stderr.take());
        let (finished, all_read) = mpsc::channel::<()>();
        std::thread::spawn({
            let (this, finished) = (Arc::downgrade(&this), finished.clone());
            move || {
                let mut buffer: Vec<u8> = Vec::new();
                let Some(output) = output else { return };
                read_pieces(output, |data| {
                    let Some(this) = Self::live(&this) else { return };
                    buffer.extend_from_slice(data);
                    while let Some(newline) = buffer.iter().position(|byte| *byte == b'\n') {
                        let line = String::from_utf8_lossy(&buffer[..newline]).into_owned();
                        buffer.drain(..=newline);
                        if this.has_ended.load(Ordering::SeqCst) {
                            return;
                        }
                        if let Some(event) = MeetingAssistantEvent::parse(&line) {
                            on_event(event);
                        }
                    }
                });
                let _ = finished.send(());
            }
        });
        std::thread::spawn({
            let this = Arc::downgrade(&this);
            move || {
                let Some(errors) = errors else { return };
                read_pieces(errors, |data| {
                    let Some(this) = Self::live(&this) else { return };
                    let mut tail = lock(&this.error_tail);
                    let text = format!("{tail}{}", String::from_utf8_lossy(data));
                    *tail = swift_compat::suffix(&text, 600).to_string();
                });
                let _ = finished.send(());
            }
        });
        std::thread::spawn({
            let this = Arc::downgrade(&this);
            move || {
                let status = child.wait();
                if let Some(this) = this.upgrade() {
                    this.is_running.store(false, Ordering::SeqCst);
                }
                // PORT-NOTE: Swift stops reading when the process ends, so
                // its last lines are lost when the end is noticed first.
                // Here what it wrote is read before the end is reported; a
                // child of the helper that holds the pipes open is not
                // waited for longer than a moment.
                for _ in 0..2 {
                    if all_read.recv_timeout(Duration::from_millis(500)).is_err() {
                        break;
                    }
                }
                let Some(this) = this.upgrade() else {
                    return;
                };
                this.has_ended.store(true, Ordering::SeqCst);
                let tail = lock(&this.error_tail).clone();
                drop(this);
                // `terminationStatus` is the signal's number after a signal.
                let status = status.ok().and_then(|status| status.code().or(status.signal())).unwrap_or_default();
                on_exit(status, tail);
            }
        });
        Ok(this)
    }

    fn live(this: &Weak<Self>) -> Option<Arc<Self>> {
        this.upgrade().filter(|this| !this.has_ended.load(Ordering::SeqCst))
    }

    pub fn send(&self, request: &Value) {
        if !self.is_running.load(Ordering::SeqCst) {
            return;
        }
        let mut data = swift_json::serialize(request, swift_json::Options::NONE);
        data.push('\n');
        if let Some(input) = lock(&self.input).as_mut() {
            let _ = input.write_all(data.as_bytes());
        }
    }

    /// Closes the pipe: the helper stores what it has and exits.
    pub fn stop(&self) {
        lock(&self.input).take();
    }
}

/// The published properties of [`MeetingAssistantModel`].
#[derive(Clone, Debug, Default)]
pub struct MeetingAssistantState {
    pub messages: Vec<AssistantMessage>,
    /// The answer being written.
    pub streaming: String,
    pub is_busy: bool,
    /// What the assistant is doing before it answers ("Reading the transcript…").
    pub activity: Option<String>,
    /// Why the assistant cannot answer now (no model chosen, a failed start).
    pub problem: Option<String>,
    pub meeting_name: String,
    pub is_recording: bool,
    pub has_meeting: bool,
    /// The model it runs with ("azure / gpt-5.1"), once it runs.
    pub model_label: String,
    pub choice: Option<MeetingAssistantChoice>,
    pub catalog: Option<MeetingAssistantCatalog>,
    pub catalog_problem: Option<String>,
}

#[derive(Clone)]
struct Question {
    id: String,
    text: String,
}

#[derive(Default)]
struct Inner {
    published: MeetingAssistantState,
    process: Option<Arc<MeetingAssistantProcess>>,
    generation: i64,
    is_ready: bool,
    folder: Option<PathBuf>,
    opened_key: Option<String>,
    pending_question: Option<Question>,
    asked_at: Option<Timestamp>,
    next_id: i64,
}

impl Inner {
    fn append(&mut self, role: AssistantRole, text: impl Into<String>) {
        self.published.messages.push(AssistantMessage::new(self.next_id, role, text));
        self.next_id += 1;
    }

    fn not_busy(&mut self) {
        self.published.is_busy = false;
        self.published.activity = None;
    }
}

#[derive(Clone)]
struct Callbacks {
    on_event: Arc<dyn Fn(&str) + Send + Sync>,
    before_ask: Arc<dyn Fn() + Send + Sync>,
}

/// The conversation with the assistant about one meeting, for the
/// assistant window.
///
/// Main thread (`@MainActor`); what the helper says is brought there by the
/// hop. The callbacks and the observers are called with no lock held.
pub struct MeetingAssistantModel {
    this: Weak<Self>,
    installation: Option<MeetingAssistantInstallation>,
    hop: MainHop,
    inner: Mutex<Inner>,
    callbacks: Mutex<Callbacks>,
    observers: Observers,
}

impl MeetingAssistantModel {
    /// Swift `init()`: the copy inside the running app.
    pub fn new() -> Arc<Self> {
        Self::new_with(MeetingAssistantInstallation::bundled(), main_hop())
    }

    /// Swift `init(installation:)`, and the hop to the main thread.
    pub fn new_with(installation: Option<MeetingAssistantInstallation>, hop: MainHop) -> Arc<Self> {
        let choice = MeetingAssistantSettings::environment()
            .ok()
            .and_then(|environment| MeetingAssistantSettings::choice(&environment));
        Arc::new_cyclic(|this| Self {
            this: this.clone(),
            installation,
            hop,
            inner: Mutex::new(Inner {
                published: MeetingAssistantState { choice, ..Default::default() },
                ..Default::default()
            }),
            callbacks: Mutex::new(Callbacks { on_event: Arc::new(|_| {}), before_ask: Arc::new(|| {}) }),
            observers: Observers::new(),
        })
    }

    /// A copy of the published properties.
    pub fn state(&self) -> MeetingAssistantState {
        lock(&self.inner).published.clone()
    }

    pub fn observe(&self, callback: Arc<dyn Fn() + Send + Sync>) -> ObserverToken {
        self.observers.observe(callback)
    }

    /// Log lines (`diagnostic.info: …`): counts and times only, never text.
    pub fn set_on_event(&self, on_event: Arc<dyn Fn(&str) + Send + Sync>) {
        lock(&self.callbacks).on_event = on_event;
    }

    /// Called before a question goes to the assistant: the owner of the
    /// recorder puts what was said so far into the transcript.
    pub fn set_before_ask(&self, before_ask: Arc<dyn Fn() + Send + Sync>) {
        lock(&self.callbacks).before_ask = before_ask;
    }

    fn event(&self, line: String) {
        let on_event = lock(&self.callbacks).on_event.clone();
        on_event(&line);
    }

    /// Changes the properties, then tells the observers once.
    fn update<T>(&self, change: impl FnOnce(&mut Inner) -> T) -> T {
        let result = change(&mut lock(&self.inner));
        self.observers.changed();
        result
    }

    /// `process?.send(…)`, with no lock held while the pipe takes it.
    fn send(&self, request: Value) {
        let process = lock(&self.inner).process.clone();
        if let Some(process) = process {
            process.send(&request);
        }
    }

    pub fn is_available(&self) -> bool {
        self.installation.is_some()
    }

    // MARK: - The meeting

    /// The meeting the assistant looks at: the one being recorded, or the
    /// last one. Its conversation is opened when the assistant runs.
    pub fn set_meeting(&self, folder: Option<&Path>, recording: bool) {
        let key = |folder: Option<&Path>| folder.map(MeetingAssistantSettings::key);
        let changed = self.update(|inner| {
            let changed = key(folder) != key(inner.folder.as_deref());
            inner.folder = folder.map(Path::to_path_buf);
            inner.published.is_recording = recording;
            inner.published.has_meeting = folder.is_some();
            inner.published.meeting_name = folder.map(last_path_component).unwrap_or_default();
            if folder.is_some() && changed {
                inner.published.messages.clear();
                inner.published.streaming.clear();
                inner.opened_key = None;
            }
            changed
        });
        let Some(folder) = folder else {
            return;
        };
        if changed {
            self.open_meeting_if_ready();
        } else {
            self.send(json!({"type": "meeting", "folder": swift_compat::path_string(folder), "recording": recording}));
        }
    }

    /// The meeting was named: its folder moved.
    pub fn folder_renamed(&self, from: &Path, to: &Path) {
        let (folder, is_recording) = {
            let inner = lock(&self.inner);
            (inner.folder.clone(), inner.published.is_recording)
        };
        if folder.is_some_and(|folder| standardized(&folder) == standardized(from)) {
            self.set_meeting(Some(to), is_recording);
        }
    }

    fn open_meeting_if_ready(&self) {
        let request = {
            let inner = lock(&self.inner);
            let Some(folder) = inner.folder.as_ref().filter(|_| inner.is_ready) else {
                return;
            };
            let key = MeetingAssistantSettings::key(folder);
            if inner.opened_key.as_ref() == Some(&key) {
                return;
            }
            json!({
                "type": "open",
                "folder": swift_compat::path_string(folder),
                "key": key,
                "recording": inner.published.is_recording,
            })
        };
        self.send(request);
    }

    // MARK: - Asking

    pub fn ask(&self, raw: &str) {
        let text = swift_compat::trim_whitespaces_and_newlines(raw);
        if text.is_empty() || !lock(&self.inner).published.has_meeting {
            return;
        }
        let before_ask = lock(&self.callbacks).before_ask.clone();
        before_ask();
        let question = Question { id: Uuid::new_v4().to_string().to_uppercase(), text: text.to_string() };
        self.update(|inner| {
            inner.append(AssistantRole::User, text);
            inner.published.is_busy = true;
            inner.published.activity = Some("Thinking…".to_string());
            inner.published.streaming.clear();
            inner.asked_at = Some(Timestamp::now());
        });
        self.event(format!("diagnostic.info: [untype] assistant asked ({} characters)", swift_compat::count(text)));
        let is_open = {
            let mut inner = lock(&self.inner);
            let is_open = inner.is_ready && inner.opened_key.is_some();
            if !is_open {
                inner.pending_question = Some(question.clone());
            }
            is_open
        };
        if is_open {
            self.send(json!({"type": "ask", "id": question.id, "text": question.text}));
        } else {
            self.start();
        }
    }

    pub fn stop(&self) {
        self.send(json!({"type": "abort"}));
    }

    /// Starts the helper when it does not run (the window opened, or a
    /// question was asked).
    pub fn start(&self) {
        if lock(&self.inner).process.is_some() {
            self.open_meeting_if_ready();
            return;
        }
        let Some(installation) = &self.installation else {
            self.fail("The assistant is not part of this build of untype.");
            return;
        };
        let environment = match MeetingAssistantSettings::environment() {
            Ok(environment) => environment,
            Err(error) => {
                self.fail(&format!("The assistant's settings cannot be read: {error}"));
                return;
            }
        };
        let choice = MeetingAssistantSettings::choice(&environment);
        let is_chosen = choice.is_some();
        self.update(|inner| inner.published.choice = choice);
        if !is_chosen {
            self.fail("Choose the assistant's model first.");
            return;
        }
        let started = self.update(|inner| {
            inner.published.problem = None;
            inner.generation += 1;
            let generation = inner.generation;
            let (this, hop) = (self.this.clone(), self.hop.clone());
            let on_event: EventHandler = Arc::new(move |event| {
                let this = this.clone();
                hop(Box::new(move || {
                    if let Some(this) = this.upgrade() {
                        this.handle(event, generation);
                    }
                }));
            });
            let (this, hop) = (self.this.clone(), self.hop.clone());
            let on_exit: ExitHandler = Arc::new(move |status, last_error| {
                let this = this.clone();
                hop(Box::new(move || {
                    if let Some(this) = this.upgrade() {
                        this.exited(status, &last_error, generation);
                    }
                }));
            });
            // Under the lock: the first event finds the process in place.
            inner.process = Some(MeetingAssistantProcess::new(installation, &environment, on_event, on_exit)?);
            Ok::<(), CocoaError>(())
        });
        if let Err(error) = started {
            self.fail(&format!("The assistant could not be started: {error}"));
        }
    }

    /// Stops the helper (the app quits, or the model was changed).
    pub fn shut_down(&self) {
        let process = self.update(|inner| {
            inner.generation += 1;
            inner.is_ready = false;
            inner.opened_key = None;
            inner.not_busy();
            inner.process.take()
        });
        if let Some(process) = process {
            process.stop();
        }
    }

    // MARK: - Settings

    pub fn load_catalog(&self) {
        let Some(installation) = self.installation.clone().filter(|_| lock(&self.inner).published.catalog.is_none())
        else {
            return;
        };
        let (this, hop) = (self.this.clone(), self.hop.clone());
        in_background(move || {
            let loaded = MeetingAssistantSettings::environment()
                .map_err(anyhow::Error::from)
                .and_then(|environment| MeetingAssistantCatalog::load_now(&installation, &environment));
            hop(Box::new(move || {
                let Some(this) = this.upgrade() else {
                    return;
                };
                this.update(|inner| match loaded {
                    Ok(catalog) => {
                        inner.published.catalog = Some(catalog);
                        inner.published.catalog_problem = None;
                    }
                    Err(error) => {
                        inner.published.catalog_problem = Some(format!(
                            "The list of models could not be read: {}",
                            swift_compat::localized_description(&error)
                        ));
                    }
                });
            }));
        });
    }

    /// Saves the assistant's model; the helper restarts with it on the
    /// next question.
    pub fn choose(&self, provider: &str, model: &str) {
        let chosen = MeetingAssistantChoice::new(provider, model);
        if let Err(error) = MeetingAssistantSettings::save(&chosen) {
            let problem = format!("The assistant's model could not be saved: {error}");
            self.update(|inner| inner.published.problem = Some(problem));
            return;
        }
        let had_process = self.update(|inner| {
            inner.published.choice = Some(chosen);
            inner.published.problem = None;
            inner.process.is_some()
        });
        self.event(format!("config.saved: assistant model {provider} / {model}"));
        self.shut_down();
        if had_process {
            self.start();
        }
    }

    // MARK: - Events

    fn handle(&self, event: MeetingAssistantEvent, generation: i64) {
        if generation != lock(&self.inner).generation {
            return;
        }
        match event {
            MeetingAssistantEvent::Ready { provider, model } => {
                self.update(|inner| {
                    inner.is_ready = true;
                    inner.published.model_label = format!("{provider} / {model}");
                });
                self.event(format!("diagnostic.info: [untype] assistant started ({provider} / {model})"));
                self.open_meeting_if_ready();
            }
            MeetingAssistantEvent::Opened { key, history } => {
                let question = self.update(|inner| {
                    inner.opened_key = Some(key);
                    let question = inner.pending_question.take();
                    if let Some(question) = &question {
                        // The question asked before the helper ran is already shown.
                        let shown = std::mem::take(&mut inner.published.messages);
                        inner.published.messages = history
                            .into_iter()
                            .enumerate()
                            .map(|(index, message)| AssistantMessage { id: index as i64, ..message })
                            .collect();
                        inner.next_id = inner.published.messages.len() as i64;
                        if let Some(message) = shown
                            .into_iter()
                            .find(|message| message.role == AssistantRole::User && message.text == question.text)
                        {
                            inner.append(AssistantRole::User, message.text);
                        }
                    } else {
                        // PORT-NOTE: as in Swift, the ids of a history with a
                        // message left out can be given again to later ones.
                        inner.next_id = history.len() as i64;
                        inner.published.messages = history;
                    }
                    question
                });
                if let Some(question) = question {
                    self.send(json!({"type": "ask", "id": question.id, "text": question.text}));
                }
            }
            MeetingAssistantEvent::RunStart => self.update(|inner| {
                inner.published.is_busy = true;
                inner.published.streaming.clear();
                inner.published.activity.get_or_insert_with(|| "Thinking…".to_string());
            }),
            MeetingAssistantEvent::Tool(name) => {
                self.update(|inner| inner.published.activity = Some(Self::activity(&name).to_string()));
            }
            MeetingAssistantEvent::Text { delta, reset } => self.update(|inner| {
                if reset {
                    inner.published.streaming.clear();
                }
                inner.published.streaming.push_str(&delta);
                inner.published.activity = None;
            }),
            MeetingAssistantEvent::RunEnd { failure } => self.run_ended(failure),
            MeetingAssistantEvent::Error(message) => {
                self.update(|inner| {
                    inner.append(AssistantRole::Note, message.clone());
                    inner.not_busy();
                });
                self.event(format!("diagnostic.warning: [untype] assistant: {message}"));
            }
            MeetingAssistantEvent::Fatal(message) => self.fail(&message),
            MeetingAssistantEvent::Extract { id, path } => self.extract(id, &path),
        }
    }

    fn run_ended(&self, failure: Option<String>) {
        let line = self.update(|inner| {
            let answer = swift_compat::trim_whitespaces_and_newlines(&inner.published.streaming).to_string();
            if !answer.is_empty() {
                inner.append(AssistantRole::Assistant, answer.clone());
            }
            if let Some(failure) = &failure {
                inner.append(
                    AssistantRole::Note,
                    if failure == "aborted" {
                        "Stopped.".to_string()
                    } else {
                        format!("The assistant could not answer: {failure}")
                    },
                );
            }
            let seconds = inner.asked_at.take().map_or_else(
                || "?".to_string(),
                |asked_at| format!("{:.1}", Timestamp::now().duration_since(asked_at).as_secs_f64()),
            );
            inner.published.streaming.clear();
            inner.not_busy();
            match &failure {
                None => format!(
                    "diagnostic.info: [untype] assistant answered ({} characters, {seconds} s)",
                    swift_compat::count(&answer)
                ),
                Some(failure) => {
                    format!("diagnostic.warning: [untype] assistant did not answer after {seconds} s: {failure}")
                }
            }
        });
        self.event(line);
    }

    /// The helper asked for a document's text: only files of the meeting
    /// it looks at are read, off the main thread.
    fn extract(&self, id: String, path: &str) {
        let url = PathBuf::from(standardized(Path::new(&swift_compat::file_url_path(path))));
        let (folder, generation) = {
            let inner = lock(&self.inner);
            (inner.folder.clone(), inner.generation)
        };
        let is_inside = folder.is_some_and(|folder| {
            swift_compat::has_prefix(&swift_compat::path_string(&url), &format!("{}/", standardized(&folder)))
        });
        if !is_inside {
            self.send(json!({"type": "extracted", "id": id, "error": "the file is not in the meeting folder"}));
            return;
        }
        let kind = swift_compat::lowercased(&path_extension(&url));
        let (this, hop) = (self.this.clone(), self.hop.clone());
        in_background(move || {
            let result = MeetingDocumentText::extract(&url);
            hop(Box::new(move || {
                let Some(this) = this.upgrade().filter(|this| generation == lock(&this.inner).generation) else {
                    return;
                };
                match result {
                    Ok(text) => {
                        let count = swift_compat::count(&text);
                        this.send(json!({"type": "extracted", "id": id, "text": text}));
                        this.event(format!(
                            "diagnostic.info: [untype] assistant: a .{kind} attachment was read ({count} characters)"
                        ));
                    }
                    Err(failure) => {
                        this.send(json!({"type": "extracted", "id": id, "error": failure.message}));
                        this.event(format!(
                            "diagnostic.warning: [untype] assistant: a .{kind} attachment could not be read: {failure}"
                        ));
                    }
                }
            }));
        });
    }

    fn exited(&self, status: i32, last_error: &str, generation: i64) {
        if generation != lock(&self.inner).generation {
            return;
        }
        let has_problem = self.update(|inner| {
            inner.process = None;
            inner.is_ready = false;
            inner.opened_key = None;
            inner.not_busy();
            inner.published.problem.is_some()
        });
        if !has_problem && status != 0 {
            self.fail(&format!("The assistant stopped (status {status}). Ask again to restart it."));
        }
        if status != 0 {
            let last_line = swift_compat::split_character(last_error, "\n").last().copied().unwrap_or_default();
            self.event(format!(
                "diagnostic.warning: [untype] assistant process ended with status {status}: {last_line}"
            ));
        }
    }

    fn fail(&self, message: &str) {
        self.update(|inner| {
            inner.published.problem = Some(message.to_string());
            inner.not_busy();
            inner.pending_question = None;
        });
        self.event(format!("diagnostic.warning: [untype] assistant: {message}"));
    }

    /// Swift `activity(forTool:)`.
    #[doc(hidden)]
    pub fn activity(tool: &str) -> &'static str {
        match tool {
            "read_transcript" => "Reading the transcript…",
            "search_transcript" => "Searching the transcript…",
            "read_attachment" => "Looking at an attachment…",
            "meeting_overview" => "Looking at the meeting…",
            _ => "Working…",
        }
    }
}
