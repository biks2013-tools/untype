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

use std::sync::Arc;

use futures_util::FutureExt as _;
use futures_util::future::BoxFuture;
use untype_core::config_resolver::ConfigResolver;
use untype_core::exit_code::ExitCode;
use untype_core::resolved_config::ResolvedConfig;
use untype_core::signal_shutdown_waiter::SignalShutdownWaiter;
use untype_core::stream_writer::TextOutput;
use untype_core::swift_compat::localized_description;
use untype_core::untype_error::UntypeError;

use crate::untype_runtime_factory::{UntypeRuntimeFactory, UntypeRuntimeSession};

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

    pub const HELP_TEXT: &'static str = r#"Usage: untype [options]
       untype ui

Stream microphone audio to a realtime STT provider and print transcripts to stdout.

Commands:
  ui                                      Open the native macOS monitoring UI.

Options:
  -h, --help                              Show this help message and exit.
  -V, --version                           Print the untype version and exit.
  --api-key <value>                       Soniox API key. Env: SONIOX_API_KEY.
  --api-key-expires-at <YYYY-MM-DD>       Reminder date for SONIOX_API_KEY renewal. Env: SONIOX_API_KEY_EXPIRES_AT.
  --stt-provider <soniox|elevenlabs|google|local>
                                          Realtime transcription provider. Env: UNTYPE_STT_PROVIDER.
  --elevenlabs-api-key <value>            ElevenLabs API key. Env: ELEVENLABS_API_KEY.
  --elevenlabs-api-key-expires-at <date>  Reminder date for ELEVENLABS_API_KEY renewal. Env: ELEVENLABS_API_KEY_EXPIRES_AT.
  --google-api-key <value>                Google Gemini API key for speech-to-text. Env: GOOGLE_API_KEY.
  --google-api-key-expires-at <date>      Reminder date for GOOGLE_API_KEY renewal. Env: GOOGLE_API_KEY_EXPIRES_AT.
  --model <name>                          STT provider realtime model. Env: UNTYPE_MODEL.
  --endpoint <wss-url>                    STT provider WebSocket endpoint. Env: UNTYPE_ENDPOINT.
  --language <code>                       Language hint or 'auto'. Env: UNTYPE_LANGUAGES.
  --sample-rate <hz>                      PCM sample rate. Env: UNTYPE_SAMPLE_RATE.
  --quick-close                           Submit latest push-to-talk partial immediately on release. Env: UNTYPE_QUICK_CLOSE.
  --no-quick-close                        Disable Quick Close and wait for provider finalization.
  --release-latency-log                   Append push-to-talk release timing JSONL records. Env: UNTYPE_RELEASE_LATENCY_LOG.
  --no-release-latency-log                Disable push-to-talk release timing logging.
  --release-latency-log-path <path>       JSONL latency log path. Env: UNTYPE_RELEASE_LATENCY_LOG_PATH.
  --endpoint-detection                    Enable provider endpoint/VAD detection. Env: UNTYPE_ENABLE_ENDPOINT_DETECTION.
  --no-endpoint-detection                 Disable provider endpoint/VAD detection.
  --output-mode <mode>                    overwrite, append, or final-only. Env: UNTYPE_OUTPUT_MODE.
  --guard-phrase <phrase>                 Phrase that closes the current turn. Env: UNTYPE_GUARD_PHRASE.
  --interaction-mode <mode>               dictation, agent-protocol, or hybrid. Env: UNTYPE_INTERACTION_MODE.
  --voice-commands                        Recognise spoken commands and markers. Default: on. Env: UNTYPE_VOICE_COMMANDS.
  --no-voice-commands                     Ignore spoken commands: everything spoken is dictated text.
  --command-phrase <phrase>               Spoken marker for state commands. Env: UNTYPE_COMMAND_PHRASE.
  --section-end-phrase <phrase>           Spoken marker that submits the current section. Env: UNTYPE_SECTION_END_PHRASE.
  --section-cancel-phrase <phrase>        Spoken marker that cancels the current section. Env: UNTYPE_SECTION_CANCEL_PHRASE.
  --literal-next-phrase <phrase>          Treat the next marker as literal dictation. Env: UNTYPE_LITERAL_NEXT_PHRASE.
  --refine-default <on|off>               Initial protocol refine operator state. Env: UNTYPE_REFINE_DEFAULT.
  --translate-default <on|off>            Initial protocol translate operator state. Env: UNTYPE_TRANSLATE_DEFAULT.
  --translation-policy <policy>           opposite, to-en, or to-el. Env: UNTYPE_TRANSLATION_POLICY.
  --clipboard-default <on|off>            Initial protocol clipboard operator state. Env: UNTYPE_CLIPBOARD_DEFAULT.
  --input-default <on|off>                Initial protocol focused-input operator state. Env: UNTYPE_INPUT_DEFAULT.
  --followup-default <on|off>             Initial follow-up operator state: Ask also sends the conversation so far. Env: UNTYPE_FOLLOWUP_DEFAULT.
  --selection-default <on|off>            Initial selection operator state: include the text selected in the active app (native UI). Env: UNTYPE_SELECTION_DEFAULT.
  --alternative-default <on|off>          Initial alternative operator state: refine, translate and Ask use the alternative LLM. Env: UNTYPE_ALTERNATIVE_DEFAULT.
  --screenshot-default <on|off>           Initial screenshot operator state: a screenshot of the active app's window goes with the request and is copied to the clipboard (native UI; needs a vision model and Screen Recording permission). Env: UNTYPE_SCREENSHOT_DEFAULT.
  --windowtext-default <on|off>           Initial window text operator state: the text of the active app's window, also what is scrolled out of view, goes with the request as reference (native UI; needs Accessibility permission). Env: UNTYPE_WINDOWTEXT_DEFAULT.
  --ask-max-output-tokens <n>             Output cap for Ask answers (separate from --llm-max-output-tokens). Default: 8000. Env: UNTYPE_ASK_MAX_OUTPUT_TOKENS.
  --ask-default <on|off>                  Initial protocol ask operator state: the dictated text is a request to the LLM and its answer is the output. Env: UNTYPE_ASK_DEFAULT.
  --protocol-output <path>                JSONL path required for hybrid mode. Env: UNTYPE_PROTOCOL_OUTPUT.
  --refine, --no-refine                   Enable or disable LLM refinement. Env: UNTYPE_REFINE.
  --llm-streaming                         Stream LLM response tokens for progressive rendering (azure-openai/google only; inert otherwise). Default: off. Env: UNTYPE_LLM_STREAMING.
  --no-llm-streaming                      Disable LLM response-token streaming (one-shot path).
  --llm-provider <name>                   azure-openai, openai, anthropic, google, azure-ai-inference, ollama, litellm, or openai-compat. Env: UNTYPE_LLM_PROVIDER.
  --llm-model <name>                      LLM model/deployment name. Env: UNTYPE_LLM_MODEL.
  --alt-llm-provider <provider>           Alternative LLM provider (Alternative operator). Env: UNTYPE_ALT_LLM_PROVIDER.
  --alt-llm-model <name>                  Alternative LLM model (azure-openai: deployment name); required with --alt-llm-provider. Env: UNTYPE_ALT_LLM_MODEL.
  --alt2-llm-provider <provider>          Second alternative LLM provider (offered by the Push-to-Act pop-up). Env: UNTYPE_ALT2_LLM_PROVIDER.
  --alt2-llm-model <name>                 Second alternative LLM model; required with --alt2-llm-provider. Env: UNTYPE_ALT2_LLM_MODEL.
  --llm-max-output-tokens <n>             Cap LLM output tokens (max_completion_tokens / maxOutputTokens). Omitted when unset. Env: UNTYPE_LLM_MAX_OUTPUT_TOKENS.
  --llm-reasoning-effort <level>          none, minimal, low, medium, or high for reasoning-capable models. Omitted when unset; non-none levels drop the temperature parameter. Env: UNTYPE_LLM_REASONING_EFFORT.
  -v, --verbose                           Emit diagnostic logs to stderr. Env: UNTYPE_VERBOSE.

Configuration sources, highest priority first:
  1. CLI flag
  2. <cwd>/.env
  3. ~/.tool-agents/untype/.env
  4. shell environment

Prompt files are provisioned and read at startup from:
  ~/.tool-agents/untype/prompts/

Examples:
  $ untype --api-key sk_... --language el --language en
  $ SONIOX_API_KEY=sk_... untype --output-mode append
  $ untype --stt-provider elevenlabs --elevenlabs-api-key xi_...
  $ untype --no-refine
  $ untype ui
"#;
}
