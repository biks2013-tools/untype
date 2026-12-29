//! Port of Sources/UntypeMac/UntypeCommand.swift
//!
//! The whole command line. What Sources/untype/main.swift does around it
//! translates to this `main` of the app executable:
//!
//! ```no_run
//! use std::io::IsTerminal as _;
//! use std::path::PathBuf;
//! use std::sync::Arc;
//!
//! use futures_util::FutureExt as _;
//! use objc2_foundation::NSBundle;
//! use untype_core::bundled_app_launch::BundledAppLaunch;
//! use untype_core::exit_code::ExitCode;
//! use untype_core::stream_writer::{StandardStreamWriter, TextOutput as _};
//! use untype_core::swift_compat::localized_description;
//! use untype_core::untype_error::UntypeError;
//! use untype_mac::untype_command::UntypeCommand;
//!
//! # struct NativeUntypeUILauncher;
//! # impl NativeUntypeUILauncher {
//! #     fn launch_blocking_on_current_thread() -> anyhow::Result<i32> { Ok(0) }
//! # }
//! fn main() {
//!     let args: Vec<String> =
//!         std::env::args_os().skip(1).map(|argument| argument.to_string_lossy().into_owned()).collect();
//!     let bundle_url = NSBundle::mainBundle().bundleURL().path().map(|path| PathBuf::from(path.to_string()));
//!     if BundledAppLaunch::should_launch_ui(&args, bundle_url.as_deref()) {
//!         // Not inside a tokio runtime: the UI makes and enters its own.
//!         let code = match NativeUntypeUILauncher::launch_blocking_on_current_thread() {
//!             Ok(code) => code,
//!             Err(error) => match error.downcast_ref::<UntypeError>() {
//!                 Some(error) => {
//!                     StandardStreamWriter::stderr().write(&format!("{}\n", error.diagnostic_line()));
//!                     error.exit_code.raw_value()
//!                 }
//!                 None => {
//!                     StandardStreamWriter::stderr().write(&format!("unknown: {}\n", localized_description(&error)));
//!                     ExitCode::Unknown.raw_value()
//!                 }
//!             },
//!         };
//!         std::process::exit(code);
//!     }
//!
//!     let command = UntypeCommand::new(
//!         Arc::new(StandardStreamWriter::stdout()),
//!         Arc::new(StandardStreamWriter::stderr()),
//!         // Not reached from here: `should_launch_ui` takes every `ui` first.
//!         Arc::new(|| async { NativeUntypeUILauncher::launch_blocking_on_current_thread() }.boxed()),
//!     )
//!     .with_stdout_is_tty(std::io::stdout().is_terminal());
//!
//!     // `block_on` keeps `run` itself on the main thread. `exit` ends the
//!     // process at once, also while a thread still waits for a line of
//!     // standard input.
//!     let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("a tokio runtime");
//!     std::process::exit(runtime.block_on(command.run(&args)));
//! }
//! ```

use std::ffi::CString;
use std::io::{BufRead as _, Read as _, Write as _};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use futures_util::FutureExt as _;
use futures_util::future::BoxFuture;
use jiff::Timestamp;
use objc2_foundation::NSString;
use untype_core::config_resolver::ConfigResolver;
use untype_core::exit_code::ExitCode;
use untype_core::live_voice::LiveVoiceProvider;
use untype_core::llm_refiners::ProgressHandler;
use untype_core::resolved_config::{LLMConfig, ResolvedConfig};
use untype_core::signal_shutdown_waiter::SignalShutdownWaiter;
use untype_core::soniox_file_transcriber::SonioxFileTranscriber;
use untype_core::stream_writer::TextOutput;
use untype_core::swift_compat::{self, has_prefix, localized_description, path_string};
use untype_core::untype_error::UntypeError;
use untype_core::video_agent::{VideoAgent, VideoAgentOptions, VideoTranscribe};
use untype_core::video_channels::{VideoChannels, YouTubeChannels, live_video_details};
use untype_core::video_conversation::{
    LiveVoiceAudio, LiveVoiceFileAudio, LiveVoiceNoAudio, SavedVideoConversation, VideoConversation,
    VideoConversationOptions, VideoConversationRecord, VideoConversationRole, VideoConversationSettings,
    VideoConversationState, VideoConversationTurn,
};
use untype_core::video_conversation_document::VideoConversationDocuments;
use untype_core::video_digest_analyzer::VideoDigestAnalyzer;
use untype_core::video_digest_models::{SwiftDecodable as _, VideoDigestRequest};
use untype_core::video_digest_pipeline::{
    CaptionsOnlyMediaSource, VideoDigestFolder, VideoDigestPipeline, VideoMediaSource,
};
use untype_core::video_full_transcript::VideoDigestOutput;
use untype_core::web_search_tool::WebSearchTool;

use crate::live_voice_mac_audio::LiveVoiceMacAudio;
use crate::meeting_assistant::MeetingAssistantSettings;
use crate::untype_runtime_factory::{UntypeRuntimeFactory, UntypeRuntimeSession};
use crate::video_digest_mac::{VideoDigestMacSettings, YtDlpMediaSource};

/// Swift `() -> ConfigResolver`.
pub type ResolverFactory = Arc<dyn Fn() -> ConfigResolver + Send + Sync>;

/// Swift `(config, stdout, stderr, stdoutIsTTY) throws -> UntypeRuntimeSession`.
pub type RuntimeFactory = Arc<
    dyn Fn(
            &ResolvedConfig,
            Arc<dyn TextOutput>,
            Arc<dyn TextOutput>,
            bool,
        ) -> anyhow::Result<Arc<dyn UntypeRuntimeSession>>
        + Send
        + Sync,
>;

/// Swift `() async -> String`.
pub type ShutdownWaiter = Arc<dyn Fn() -> BoxFuture<'static, String> + Send + Sync>;

/// Swift `() async throws -> Int32`.
pub type UILauncher = Arc<dyn Fn() -> BoxFuture<'static, anyhow::Result<i32>> + Send + Sync>;

pub struct UntypeCommand {
    stdout: Arc<dyn TextOutput>,
    stderr: Arc<dyn TextOutput>,
    stdout_is_tty: bool,
    resolver_factory: ResolverFactory,
    runtime_factory: RuntimeFactory,
    wait_for_shutdown: ShutdownWaiter,
    ui_launcher: UILauncher,
}

impl UntypeCommand {
    pub const VERSION: &'static str = "0.1.0";

    /// The Swift initializer with its other parameters at their defaults;
    /// each has a `with_…` setter.
    ///
    /// PORT-NOTE: `ui_launcher` has a default in Swift too
    /// (`NativeUntypeUILauncher.launch`). The UI lives in the executable's
    /// crate here, so whoever makes the command must give it.
    pub fn new(stdout: Arc<dyn TextOutput>, stderr: Arc<dyn TextOutput>, ui_launcher: UILauncher) -> Self {
        Self {
            stdout,
            stderr,
            stdout_is_tty: false,
            resolver_factory: Arc::new(ConfigResolver::from_process),
            runtime_factory: Arc::new(UntypeRuntimeFactory::make),
            wait_for_shutdown: Arc::new(|| SignalShutdownWaiter::wait_for_termination_signal().boxed()),
            ui_launcher,
        }
    }

    pub fn with_stdout_is_tty(mut self, stdout_is_tty: bool) -> Self {
        self.stdout_is_tty = stdout_is_tty;
        self
    }

    pub fn with_resolver_factory(mut self, resolver_factory: ResolverFactory) -> Self {
        self.resolver_factory = resolver_factory;
        self
    }

    pub fn with_runtime_factory(mut self, runtime_factory: RuntimeFactory) -> Self {
        self.runtime_factory = runtime_factory;
        self
    }

    pub fn with_wait_for_shutdown(mut self, wait_for_shutdown: ShutdownWaiter) -> Self {
        self.wait_for_shutdown = wait_for_shutdown;
        self
    }

    /// Runs the command with the arguments after the program's name and
    /// gives its exit code. Needs a tokio runtime.
    pub async fn run(&self, argv: &[String]) -> i32 {
        let given = |argument: &str| argv.iter().any(|given| given == argument);
        if given("--help") || given("-h") {
            self.stdout.write(Self::HELP_TEXT);
            return ExitCode::Success.raw_value();
        }
        if given("--version") || given("-V") {
            self.stdout.write(&format!("{}\n", Self::VERSION));
            return ExitCode::Success.raw_value();
        }
        match argv.first().map(String::as_str) {
            Some("video-digest") => return self.video_digest(&argv[1..]).await,
            Some("video-talk") => return self.video_talk(&argv[1..]).await,
            Some("video-agent") => return self.video_agent(&argv[1..]).await,
            Some("video-channels") => return self.video_channels(&argv[1..]).await,
            Some("ui") => {
                return match (self.ui_launcher)().await {
                    Ok(code) => code,
                    Err(error) => self.fail_with(&error, "unknown"),
                };
            }
            _ => {}
        }

        match self.listen(argv).await {
            Ok(()) => ExitCode::Success.raw_value(),
            Err(error) => self.fail_with(&error, "unknown"),
        }
    }

    /// The listening tool: until the shutdown, then the error the session
    /// recorded, when there was one.
    async fn listen(&self, argv: &[String]) -> Result<(), Arc<anyhow::Error>> {
        let shared = |error: anyhow::Error| Arc::new(error);
        let config = (self.resolver_factory)().resolve(argv).map_err(|error| shared(error.into()))?;
        for warning in &config.warnings {
            self.stderr.write(&format!("{warning}\n"));
        }
        let runtime =
            (self.runtime_factory)(&config, self.stdout.clone(), self.stderr.clone(), self.stdout_is_tty)
                .map_err(shared)?;
        runtime.start().await?;
        let shutdown_reason = (self.wait_for_shutdown)().await;
        runtime.stop(&shutdown_reason, true).await;
        runtime.recorded_failure().map_or(Ok(()), Err)
    }

    fn fail(&self, error: &UntypeError) -> i32 {
        self.stderr.write(&format!("{}\n", error.diagnostic_line()));
        error.exit_code.raw_value()
    }

    /// Swift's two `catch` clauses: an `UntypeError` with its own exit code,
    /// any other error behind `label`.
    fn fail_with(&self, error: &anyhow::Error, label: &str) -> i32 {
        if let Some(error) = error.downcast_ref::<UntypeError>() {
            return self.fail(error);
        }
        self.stderr.write(&format!("{label}: {}\n", localized_description(error)));
        ExitCode::Unknown.raw_value()
    }

    fn usage(&self, text: &str) -> i32 {
        self.stderr.write(text);
        ExitCode::Configuration.raw_value()
    }

    pub const HELP_TEXT: &'static str = r#"@@helpText@@"#;
}

/// The arguments of a subcommand, read one after the other.
struct Arguments<'a> {
    argv: &'a [String],
    index: usize,
}

impl<'a> Arguments<'a> {
    fn new(argv: &'a [String]) -> Self {
        Self { argv, index: 0 }
    }

    /// The next argument: a flag, or the value of the flag before it (None
    /// when the flag was the last one).
    fn next(&mut self) -> Option<&'a str> {
        let argument = self.argv.get(self.index)?;
        self.index += 1;
        Some(argument)
    }

    fn next_owned(&mut self) -> Option<String> {
        self.next().map(str::to_string)
    }

    /// The value of `--llm-provider` or `--llm-model`, kept with its flag
    /// for the configuration.
    fn keep(&mut self, flag: &str, kept: &mut Vec<String>) {
        if let Some(given) = self.next() {
            kept.extend([flag.to_string(), given.to_string()]);
        }
    }
}

fn names_llm(arguments: &[String]) -> bool {
    ["--llm-provider", "--llm-model"].iter().all(|flag| arguments.iter().any(|given| given == flag))
}

/// `URL(fileURLWithPath: (path as NSString).expandingTildeInPath)`.
fn file_url(path: &str) -> PathBuf {
    let expanded = NSString::from_str(path).stringByExpandingTildeInPath().to_string();
    PathBuf::from(swift_compat::file_url_path(&expanded))
}

/// `FileHandle.standardError.write(…)`: past the command's `stderr`.
fn write_standard_error(text: &str) {
    let _ = std::io::stderr().write_all(text.as_bytes());
}

/// Every line to standard error behind `… `.
fn progress_to_standard_error() -> ProgressHandler {
    Arc::new(|line| write_standard_error(&format!("… {line}\n")))
}

/// Writes documents with `llm`, a Word file with each, and says where.
fn documents(llm: LLMConfig) -> VideoConversationDocuments {
    VideoConversationDocuments::new(Arc::new(move || Ok(llm.clone())), Arc::new(|| true))
        .with_written(Arc::new(|file| write_standard_error(&format!("… document: {}\n", path_string(&file)))))
}

fn resolve_llm(arguments: &[String]) -> Result<LLMConfig, UntypeError> {
    let resolver = ConfigResolver::from_process().with_require_protocol_output_for_hybrid(false);
    Ok(resolver.resolve(arguments)?.llm)
}

/// `Double(text)`: the whole text, as C's `strtod` reads it, without
/// whitespace before it.
fn double(text: &str) -> Option<f64> {
    if text.is_empty() || text.starts_with([' ', '\t', '\n', '\u{0B}', '\u{0C}', '\r']) {
        return None;
    }
    let text = CString::new(text).ok()?;
    let mut end = std::ptr::null_mut();
    // SAFETY: `text` ends with a zero byte and outlives `end`.
    unsafe {
        let value = libc::strtod(text.as_ptr(), &mut end);
        (*end == 0).then_some(value)
    }
}

/// `UInt64(seconds * 1_000_000_000)` nanoseconds.
///
/// PORT-NOTE: a number `UInt64` cannot hold (below zero, not a number, too
/// large) stops the program, as it does in Swift.
fn duration(seconds: f64) -> Duration {
    let nanoseconds = (seconds * 1_000_000_000.0).trunc();
    assert!(
        (0.0..18_446_744_073_709_551_616.0).contains(&nanoseconds),
        "Double value cannot be converted to UInt64: {seconds} s"
    );
    Duration::from_nanos(nanoseconds as u64)
}

/// `readLine()` on a thread of its own: until Return, or the end of the input.
async fn read_line() {
    let _ = tokio::task::spawn_blocking(|| {
        let mut line = Vec::new();
        let _ = std::io::stdin().lock().read_until(b'\n', &mut line);
    })
    .await;
}

/// Until the request sent at `sent` is answered (nothing in progress for
/// `quiet` seconds) or the conversation ended; at most three minutes.
async fn answered(conversation: &VideoConversation, sent: Timestamp, quiet: f64) {
    for _ in 0..360 {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let ended =
            !matches!(conversation.state(), VideoConversationState::Listening | VideoConversationState::Connecting);
        let rested = conversation
            .quiet_since()
            .is_some_and(|since| since > sent && Timestamp::now().duration_since(since).as_secs_f64() > quiet);
        if ended || rested {
            break;
        }
    }
}

impl UntypeCommand {
    #[doc(hidden)]
    pub const VIDEO_DIGEST_USAGE: &'static str = r#"@@videoDigestUsage@@"#;

    /// `untype video-digest …`: the digest from the command line.
    async fn video_digest(&self, argv: &[String]) -> i32 {
        let mut run = VideoDigestRun::default();
        let mut arguments = Arguments::new(argv);
        while let Some(argument) = arguments.next() {
            match argument {
                "--language" => run.language = arguments.next_owned(),
                "--docx" => run.docx = true,
                "--captions-only" => run.captions_only = true,
                "--output" | "--add" => {
                    let Some(given) = arguments.next().and_then(VideoDigestOutput::from_raw) else {
                        return self.usage(Self::VIDEO_DIGEST_USAGE);
                    };
                    if argument == "--output" {
                        run.output = Some(given);
                    } else {
                        run.adding = Some(given);
                    }
                }
                "--resume" => run.resume = arguments.next_owned(),
                "--llm-provider" | "--llm-model" => arguments.keep(argument, &mut run.llm_arguments),
                _ if run.url.is_none() && !has_prefix(argument, "--") => run.url = Some(argument.to_string()),
                _ => return self.usage(Self::VIDEO_DIGEST_USAGE),
            }
        }
        if (run.url.is_none() && run.resume.is_none()) || !names_llm(&run.llm_arguments) {
            return self.usage(Self::VIDEO_DIGEST_USAGE);
        }
        match self.make_video_digest(run).await {
            Ok(()) => ExitCode::Success.raw_value(),
            Err(error) => self.fail_with(&error, "video-digest"),
        }
    }

    async fn make_video_digest(&self, run: VideoDigestRun) -> anyhow::Result<()> {
        let environment = MeetingAssistantSettings::environment()?;
        let settings = VideoDigestMacSettings::load(&environment)?;
        let llm = resolve_llm(&with_refine(&run.llm_arguments))?;
        let soniox = environment
            .get("SONIOX_API_KEY")
            .filter(|key| !key.is_empty())
            .map(|key| SonioxFileTranscriber::new(key, Vec::new()));
        let media: Arc<dyn VideoMediaSource> = if run.captions_only {
            Arc::new(CaptionsOnlyMediaSource)
        } else {
            Arc::new(YtDlpMediaSource::new(settings.clone()))
        };
        let pipeline = VideoDigestPipeline::new(
            media,
            VideoDigestAnalyzer::new(llm),
            if run.captions_only { None } else { soniox },
            if run.captions_only { "iphone" } else { "mac" },
        )
        .with_on_event(Arc::new(|line| write_standard_error(&format!("{line}\n"))));
        let progress = progress_to_standard_error();
        let folder = match (&run.resume, run.adding) {
            (Some(resume), Some(adding)) => {
                let folder = VideoDigestFolder::new(&file_url(resume))?;
                pipeline.add(adding, &folder, run.docx, &progress).await?
            }
            (Some(resume), None) => {
                pipeline.resume(&VideoDigestFolder::new(&file_url(resume))?, &progress).await?
            }
            (None, _) => {
                swift_compat::create_directory(&settings.library, true, None)?;
                let output = run.output.unwrap_or(VideoDigestOutput::Digest);
                let url = run.url.expect("an address without --resume");
                let request = VideoDigestRequest::new(url, run.language, run.docx, output);
                pipeline.run(&request, &settings.library, &progress).await?
            }
        };
        for page in [folder.html(), folder.transcript_html()] {
            if swift_compat::file_exists(&page) {
                self.stdout.write(&format!("{}\n", path_string(&page)));
            }
        }
        Ok(())
    }

    #[doc(hidden)]
    pub const VIDEO_TALK_USAGE: &'static str = r#"@@videoTalkUsage@@"#;

    /// `untype video-talk …`: the spoken conversation from the command line.
    async fn video_talk(&self, argv: &[String]) -> i32 {
        let mut run = VideoTalkRun::default();
        let mut folder = None;
        let mut arguments = Arguments::new(argv);
        while let Some(argument) = arguments.next() {
            match argument {
                "--provider" => {
                    let Some(given) = arguments.next().and_then(LiveVoiceProvider::from_raw) else {
                        return self.usage(Self::VIDEO_TALK_USAGE);
                    };
                    run.provider = Some(given);
                }
                "--audio-file" => run.audio_file = arguments.next_owned(),
                "--continue" => run.continuing = arguments.next_owned(),
                "--seconds" => run.seconds = arguments.next().and_then(double),
                "--llm-provider" | "--llm-model" => arguments.keep(argument, &mut run.llm_arguments),
                _ if folder.is_none() && !has_prefix(argument, "--") => folder = Some(argument),
                _ => return self.usage(Self::VIDEO_TALK_USAGE),
            }
        }
        let Some(folder) = folder.filter(|_| run.audio_file.is_some() == run.seconds.is_some()) else {
            return self.usage(Self::VIDEO_TALK_USAGE);
        };
        self.talk_about_video(folder, run)
            .await
            .unwrap_or_else(|error| self.fail_with(&error, "video-talk"))
    }

    async fn talk_about_video(&self, folder: &str, run: VideoTalkRun) -> anyhow::Result<i32> {
        let settings = VideoConversationSettings::load(&MeetingAssistantSettings::environment()?, run.provider)?;
        let mut file_audio = None;
        let mut mac_audio = None;
        let audio: Arc<dyn LiveVoiceAudio> = match &run.audio_file {
            Some(audio_file) => {
                let recording = swift_compat::read_data(&file_url(audio_file))?;
                file_audio.insert(Arc::new(LiveVoiceFileAudio::new(&recording))).clone()
            }
            None => mac_audio.insert(Arc::new(LiveVoiceMacAudio::new())).clone(),
        };
        let documents = if run.llm_arguments.is_empty() {
            None
        } else {
            Some(documents(resolve_llm(&with_refine(&run.llm_arguments))?))
        };
        let continuing = match &run.continuing {
            Some(path) => {
                let file = file_url(path);
                let record = VideoConversationRecord::decode_data(&swift_compat::read_data(&file)?)?;
                Some(SavedVideoConversation::new(file, record))
            }
            None => None,
        };
        let conversation = VideoConversation::for_folder(
            &VideoDigestFolder::new(&file_url(folder))?,
            settings,
            audio,
            VideoConversationOptions { documents, continuing, ..VideoConversationOptions::default() },
            WebSearchTool::live(),
        )?;
        conversation.set_on_event(Some(progress_to_standard_error()));
        conversation.start().await;
        match run.seconds {
            Some(seconds) => tokio::time::sleep(duration(seconds)).await,
            None => {
                if mac_audio.is_some_and(|audio| !audio.removes_echo()) {
                    self.stderr.write("The echo canceller could not be made: use headphones.\n");
                }
                self.stderr.write("Listening after the connection is made. Press Return to end.\n");
                read_line().await;
            }
        }
        let state = conversation.state();
        conversation.end();
        let turns = conversation.turns();
        self.write_turns(&turns);
        if let Some(audio) = file_audio {
            self.stderr.write(&format!("… {:.1} s of speech received\n", audio.seconds_played()));
        }
        if let Some(code) = self.conversation_failure(conversation.notice(), state, "video-talk") {
            return Ok(code);
        }
        if !turns.is_empty() {
            self.stderr.write(&format!("… saved: {}\n", path_string(&conversation.file())));
        }
        Ok(ExitCode::Success.raw_value())
    }

    fn write_turns(&self, turns: &[VideoConversationTurn]) {
        for turn in turns.iter().filter(|turn| !turn.text.is_empty()) {
            self.stdout.write(&format!("[{}] {}\n", turn.role.as_str(), turn.text));
        }
    }

    /// What went wrong on the way, and the exit code of a conversation that
    /// ended with a reason of its own.
    fn conversation_failure(&self, notice: Option<String>, state: VideoConversationState, label: &str) -> Option<i32> {
        if let Some(notice) = notice {
            self.stderr.write(&format!("{label}: {notice}\n"));
        }
        let VideoConversationState::Ended(Some(reason)) = state else {
            return None;
        };
        self.stderr.write(&format!("{label}: {reason}\n"));
        Some(ExitCode::Unknown.raw_value())
    }

    #[doc(hidden)]
    pub const VIDEO_AGENT_USAGE: &'static str = r#"@@videoAgentUsage@@"#;

    /// `untype video-agent …`: the video agent from the command line.
    async fn video_agent(&self, argv: &[String]) -> i32 {
        let mut run = VideoAgentRun::default();
        let mut arguments = Arguments::new(argv);
        while let Some(argument) = arguments.next() {
            match argument {
                "--provider" => {
                    let Some(given) = arguments.next().and_then(LiveVoiceProvider::from_raw) else {
                        return self.usage(Self::VIDEO_AGENT_USAGE);
                    };
                    run.provider = Some(given);
                }
                "--library" => run.library = arguments.next_owned(),
                "--audio-file" => run.audio_files.extend(arguments.next_owned()),
                "--text" => run.messages.extend(arguments.next_owned()),
                "--lose-connection" => run.lose_connection = true,
                "--busy" => run.lose_busy = true,
                "--aloud" => run.aloud = true,
                "--llm-provider" | "--llm-model" => arguments.keep(argument, &mut run.llm_arguments),
                _ => return self.usage(Self::VIDEO_AGENT_USAGE),
            }
        }
        if !names_llm(&run.llm_arguments) || !(run.messages.is_empty() || run.audio_files.is_empty()) {
            return self.usage(Self::VIDEO_AGENT_USAGE);
        }
        self.talk_to_video_agent(run).await.unwrap_or_else(|error| self.fail_with(&error, "video-agent"))
    }

    async fn talk_to_video_agent(&self, run: VideoAgentRun) -> anyhow::Result<i32> {
        let environment = MeetingAssistantSettings::environment()?;
        let settings = VideoConversationSettings::load(&environment, run.provider)?;
        let digest = VideoDigestMacSettings::load(&environment)?;
        let library = run.library.as_deref().map_or_else(|| digest.library.clone(), file_url);
        swift_compat::create_directory(&library, true, None)?;
        let llm = resolve_llm(&with_refine(&run.llm_arguments))?;
        let pipeline = VideoDigestPipeline::new(
            Arc::new(YtDlpMediaSource::new(digest)),
            VideoDigestAnalyzer::new(llm.clone()),
            None,
            "mac",
        )
        .with_on_event(progress_to_standard_error());
        let recordings = run
            .audio_files
            .iter()
            .map(|file| swift_compat::read_data(&file_url(file)))
            .collect::<Result<Vec<_>, _>>()?;
        let file_audio = (!recordings.is_empty()).then(|| Arc::new(LiveVoiceFileAudio::default()));
        let typed = !run.messages.is_empty() && !run.aloud;
        let audio: Arc<dyn LiveVoiceAudio> = match &file_audio {
            _ if !run.messages.is_empty() => Arc::new(LiveVoiceNoAudio::new()),
            Some(file_audio) => file_audio.clone(),
            None => Arc::new(LiveVoiceMacAudio::new()),
        };
        let transcripts = library.clone();
        let transcribe: VideoTranscribe = Arc::new(move |url| {
            let (pipeline, library) = (pipeline.clone(), transcripts.clone());
            async move {
                let request = VideoDigestRequest::new(url, None, false, VideoDigestOutput::Digest);
                let progress: ProgressHandler = Arc::new(|_| {});
                Ok(pipeline.transcribe(&request, &library, &progress).await?.url)
            }
            .boxed()
        });
        let options = VideoAgentOptions {
            conversation: VideoConversationOptions {
                documents: Some(documents(llm)),
                typed,
                ..VideoConversationOptions::default()
            },
            ..VideoAgentOptions::default()
        };
        let conversation = VideoAgent::conversation(&library, settings, audio, options, transcribe);
        conversation.set_on_event(Some(progress_to_standard_error()));
        conversation.start().await;
        if !run.messages.is_empty() {
            let mut lose_connection = run.lose_connection;
            for message in &run.messages {
                let sent = Timestamp::now();
                conversation.send(message);
                if lose_connection && run.lose_busy {
                    lose_connection = false;
                    for _ in 0..200 {
                        tokio::time::sleep(Duration::from_millis(50)).await;
                        if conversation.turns().last().is_some_and(|turn| turn.role == VideoConversationRole::Tool) {
                            break;
                        }
                    }
                    conversation.lose_connection();
                }
                answered(&conversation, sent, 2.0).await;
                if lose_connection {
                    lose_connection = false;
                    conversation.lose_connection();
                }
            }
        } else if let Some(file_audio) = &file_audio {
            for recording in &recordings {
                let sent = Timestamp::now();
                file_audio.say(recording);
                answered(&conversation, sent, 4.0).await;
            }
        } else {
            self.stderr.write("Listening after the connection is made. Press Return to end.\n");
            read_line().await;
        }
        let state = conversation.state();
        conversation.end();
        self.write_turns(&conversation.turns());
        Ok(self
            .conversation_failure(conversation.notice(), state, "video-agent")
            .unwrap_or(ExitCode::Success.raw_value()))
    }

    #[doc(hidden)]
    pub const VIDEO_CHANNELS_USAGE: &'static str = r#"@@videoChannelsUsage@@"#;

    /// `untype video-channels …`: channels to follow from a text (FR-93).
    async fn video_channels(&self, argv: &[String]) -> i32 {
        let mut follow = false;
        let mut library = None;
        let mut source = None;
        let mut arguments = Arguments::new(argv);
        while let Some(argument) = arguments.next() {
            match argument {
                "--follow" => follow = true,
                "--library" => library = arguments.next(),
                _ if source.is_none() && !has_prefix(argument, "--") => source = Some(argument),
                _ => return self.usage(Self::VIDEO_CHANNELS_USAGE),
            }
        }
        let Some(source) = source else {
            return self.usage(Self::VIDEO_CHANNELS_USAGE);
        };
        self.find_channels(source, library, follow)
            .await
            .unwrap_or_else(|error| self.fail_with(&error, "video-channels"))
    }

    async fn find_channels(&self, source: &str, library: Option<&str>, follow: bool) -> anyhow::Result<i32> {
        let library = match library {
            Some(path) => file_url(path),
            None => VideoDigestMacSettings::load(&MeetingAssistantSettings::environment()?)?.library,
        };
        let text = if source == "-" {
            let mut input = Vec::new();
            let _ = std::io::stdin().lock().read_to_end(&mut input);
            String::from_utf8_lossy(&input).into_owned()
        } else {
            swift_compat::read_string(&file_url(source))?
        };
        if YouTubeChannels::references(&text).is_empty() {
            self.stderr.write("video-channels: the text has no YouTube address in it.\n");
            return Ok(ExitCode::Configuration.raw_value());
        }
        let found =
            YouTubeChannels::channels_mentioned_in(&text, &*WebSearchTool::live(), &live_video_details()).await;
        let before = VideoChannels::load(&library)?;
        let mut new = Vec::new();
        for item in &found.channels {
            let channel = &item.channel;
            let standing = if before.is_muted(Some(&channel.id)) {
                "muted"
            } else if before.following.iter().any(|followed| followed.id == channel.id) {
                "followed"
            } else {
                new.push(channel.clone());
                "new"
            };
            self.stdout.write(&format!(
                "{}\t{standing}\t{}\thttps://www.youtube.com/channel/{}\n",
                item.mentions, channel.name, channel.id
            ));
        }
        if found.unread > 0 {
            self.stderr.write(&format!("… {} could not be read\n", found.unread));
        }
        if found.skipped > 0 {
            self.stderr.write(&format!(
                "… {} videos beyond the first {} were not looked at\n",
                found.skipped,
                YouTubeChannels::VIDEO_LIMIT
            ));
        }
        if follow && !new.is_empty() {
            swift_compat::create_directory(&library, true, None)?;
            let count = new.len();
            let after = VideoChannels::update(&library, |channels| {
                new.into_iter().for_each(|channel| channels.follow(channel));
            })?;
            self.stderr.write(&format!(
                "… {count} followed; {} channels are followed now\n",
                after.following.len()
            ));
        }
        Ok(ExitCode::Success.raw_value())
    }
}

/// The arguments of `video-digest`.
#[derive(Default)]
struct VideoDigestRun {
    url: Option<String>,
    resume: Option<String>,
    language: Option<String>,
    docx: bool,
    captions_only: bool,
    /// None: the digest.
    output: Option<VideoDigestOutput>,
    adding: Option<VideoDigestOutput>,
    llm_arguments: Vec<String>,
}

/// The arguments of `video-talk`.
#[derive(Default)]
struct VideoTalkRun {
    provider: Option<LiveVoiceProvider>,
    continuing: Option<String>,
    audio_file: Option<String>,
    seconds: Option<f64>,
    llm_arguments: Vec<String>,
}

/// The arguments of `video-agent`.
#[derive(Default)]
struct VideoAgentRun {
    provider: Option<LiveVoiceProvider>,
    library: Option<String>,
    audio_files: Vec<String>,
    messages: Vec<String>,
    lose_connection: bool,
    lose_busy: bool,
    aloud: bool,
    llm_arguments: Vec<String>,
}

/// Swift starts every `llmArguments` with `--refine`, so that the language
/// model is configured whatever the settings say.
fn with_refine(arguments: &[String]) -> Vec<String> {
    std::iter::once("--refine".to_string()).chain(arguments.iter().cloned()).collect()
}
