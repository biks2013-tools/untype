//! Port of Sources/UntypeMac/FocusedInputDelivery.swift
//!
//! The result and the error of a delivery, which `release_latency_logger`
//! records, are always here; the delivery is behind the feature `text`.

use serde::Serialize;
use untype_core::swift_compat::{decode_optional, decode_required};

#[cfg(feature = "text")]
pub use text::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FocusedInputDeliveryMethod {
    #[default]
    Auto,
    AxValue,
    UnicodeEvents,
    PasteKeycode,
}

impl FocusedInputDeliveryMethod {
    /// Swift `allCases`.
    pub const ALL_CASES: [Self; 4] = [Self::Auto, Self::AxValue, Self::UnicodeEvents, Self::PasteKeycode];

    /// Swift `rawValue`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::AxValue => "ax-value",
            Self::UnicodeEvents => "unicode-events",
            Self::PasteKeycode => "paste-keycode",
        }
    }

    /// Swift `FocusedInputDeliveryMethod(rawValue:)`.
    pub fn from_raw(raw_value: &str) -> Option<Self> {
        Self::ALL_CASES.into_iter().find(|case| case.as_str() == raw_value)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct FocusedInputDeliveryResult {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_role: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_subrole: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clipboard_restored: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accessibility_trusted: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub focused_element_available: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ax_value_readable: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ax_value_settable: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ax_selected_text_range_readable: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ax_selected_text_range_settable: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ax_selected_text_settable: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pasteboard_available: Option<bool>,
    /// `keystroke-forwarding` when the text went to a virtual machine or a
    /// remote desktop; nil for any other app.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_kind: Option<String>,
}

untype_core::swift_decodable!(FocusedInputDeliveryResult {
    ok: decode_required = "ok",
    method: decode_optional = "method",
    code: decode_optional = "code",
    message: decode_optional = "message",
    target_role: decode_optional = "target_role",
    target_subrole: decode_optional = "target_subrole",
    clipboard_restored: decode_optional = "clipboard_restored",
    accessibility_trusted: decode_optional = "accessibility_trusted",
    focused_element_available: decode_optional = "focused_element_available",
    ax_value_readable: decode_optional = "ax_value_readable",
    ax_value_settable: decode_optional = "ax_value_settable",
    ax_selected_text_range_readable: decode_optional = "ax_selected_text_range_readable",
    ax_selected_text_range_settable: decode_optional = "ax_selected_text_range_settable",
    ax_selected_text_settable: decode_optional = "ax_selected_text_settable",
    pasteboard_available: decode_optional = "pasteboard_available",
    target_kind: decode_optional = "target_kind",
});

impl FocusedInputDeliveryResult {
    /// The Swift initializer with every optional at its default, nil. The
    /// fields are public; use struct update syntax for the others.
    pub fn new(ok: bool) -> Self {
        Self { ok, ..Self::default() }
    }

    /// The same result, marked with the kind of app it went to.
    pub fn with_target_kind(&self, kind: &str) -> Self {
        Self { target_kind: Some(kind.to_string()), ..self.clone() }
    }

    /// Swift `success(method:)` with the other parameters at nil.
    pub fn success(method: &str) -> Self {
        Self { method: Some(method.to_string()), ..Self::new(true) }
    }

    pub fn failure(code: &str, message: &str) -> Self {
        Self { code: Some(code.to_string()), message: Some(message.to_string()), ..Self::new(false) }
    }
}

/// `Display` is the message, which is Swift's `errorDescription`.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct FocusedInputDeliveryError {
    pub message: String,
    pub code: Option<String>,
    pub helper_exit_code: Option<i32>,
    pub diagnostics: Option<String>,
}

impl FocusedInputDeliveryError {
    /// The Swift initializer with the optionals at their default, nil.
    pub fn new(message: impl Into<String>) -> Self {
        Self { message: message.into(), code: None, helper_exit_code: None, diagnostics: None }
    }
}

#[cfg(feature = "text")]
mod text {
    use std::ffi::CString;
    use std::io::{Read, Write as _};
    use std::os::unix::ffi::OsStrExt as _;
    use std::os::unix::process::{CommandExt as _, ExitStatusExt as _};
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use futures_util::FutureExt as _;
    use futures_util::future::BoxFuture;
    use objc2_foundation::NSBundle;
    use untype_core::swift_compat::{self, CocoaError, JSONDecodable as _};

    use super::{FocusedInputDeliveryError, FocusedInputDeliveryMethod, FocusedInputDeliveryResult};
    use crate::focused_input_helper::{
        FocusedInputHelperExitCode, FocusedInputHelperMain, FocusedInputHelperRunResult,
    };
    use crate::release_latency_logger::standardized_file_path;

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct FocusedInputHelperProcessResult {
        pub exit_code: Option<i32>,
        pub stdout: String,
        pub stderr: String,
    }

    impl FocusedInputHelperProcessResult {
        /// The Swift initializer with `stderr` at its default, empty.
        pub fn new(exit_code: Option<i32>, stdout: impl Into<String>) -> Self {
            Self { exit_code, stdout: stdout.into(), stderr: String::new() }
        }
    }

    /// Runs the helper: its path, the arguments, the text for its standard
    /// input and the timeout in seconds.
    pub type FocusedInputHelperRunner = Arc<
        dyn Fn(String, Vec<String>, String, f64) -> BoxFuture<'static, anyhow::Result<FocusedInputHelperProcessResult>>
            + Send
            + Sync,
    >;

    /// Delivers in this process: the arguments and the standard input the
    /// helper would get.
    pub type FocusedInputInProcessRunner = Arc<dyn Fn(&[String], &[u8]) -> FocusedInputHelperRunResult + Send + Sync>;

    #[derive(Clone)]
    pub struct FocusedInputDelivery {
        helper_path: Option<String>,
        method: FocusedInputDeliveryMethod,
        timeout_seconds: f64,
        bundle_url: Option<PathBuf>,
        executable_path: Option<String>,
        use_in_process_for_bundled_app: bool,
        force_in_process: bool,
        runner: FocusedInputHelperRunner,
        in_process_runner: FocusedInputInProcessRunner,
    }

    impl Default for FocusedInputDelivery {
        fn default() -> Self {
            Self::new()
        }
    }

    impl FocusedInputDelivery {
        pub const DEFAULT_TIMEOUT_SECONDS: f64 = 10.0;

        /// The Swift initializer with every argument at its default.
        pub fn new() -> Self {
            Self {
                helper_path: None,
                method: FocusedInputDeliveryMethod::Auto,
                timeout_seconds: Self::DEFAULT_TIMEOUT_SECONDS,
                bundle_url: Some(main_bundle_path()),
                executable_path: main_executable_path().or_else(first_argument),
                use_in_process_for_bundled_app: true,
                force_in_process: false,
                runner: Arc::new(|path, args, text, timeout| {
                    async move { run_focused_input_helper_process(&path, &args, &text, timeout).await }.boxed()
                }),
                in_process_runner: Arc::new(FocusedInputHelperMain::run),
            }
        }

        pub fn with_helper_path(mut self, helper_path: impl Into<String>) -> Self {
            self.helper_path = Some(helper_path.into());
            self
        }

        pub fn with_method(mut self, method: FocusedInputDeliveryMethod) -> Self {
            self.method = method;
            self
        }

        pub fn with_timeout_seconds(mut self, timeout_seconds: f64) -> Self {
            self.timeout_seconds = timeout_seconds;
            self
        }

        pub fn with_bundle_url(mut self, bundle_url: Option<PathBuf>) -> Self {
            self.bundle_url = bundle_url;
            self
        }

        pub fn with_executable_path(mut self, executable_path: Option<String>) -> Self {
            self.executable_path = executable_path;
            self
        }

        pub fn with_use_in_process_for_bundled_app(mut self, value: bool) -> Self {
            self.use_in_process_for_bundled_app = value;
            self
        }

        pub fn with_force_in_process(mut self, value: bool) -> Self {
            self.force_in_process = value;
            self
        }

        pub fn with_runner(mut self, runner: FocusedInputHelperRunner) -> Self {
            self.runner = runner;
            self
        }

        pub fn with_in_process_runner(mut self, runner: FocusedInputInProcessRunner) -> Self {
            self.in_process_runner = runner;
            self
        }

        pub async fn send(&self, text: &str) -> anyhow::Result<()> {
            let result = self.deliver(text).await?;
            if !result.ok {
                let code = result.code.as_deref().unwrap_or("focused_input_failed");
                let message = result.message.as_deref().unwrap_or("Focused input delivery failed.");
                return Err(FocusedInputDeliveryError {
                    message: format!("{code}: {message}"),
                    code: result.code.clone(),
                    helper_exit_code: None,
                    diagnostics: None,
                }
                .into());
            }
            Ok(())
        }

        pub async fn deliver(&self, text: &str) -> anyhow::Result<FocusedInputDeliveryResult> {
            let args: Vec<String> = ["send", "--method", self.method.as_str()].map(str::to_string).to_vec();
            if self.helper_path.is_none()
                && (self.force_in_process
                    || (self.use_in_process_for_bundled_app
                        && Self::is_bundled_app(self.bundle_url.as_deref(), self.executable_path.as_deref())))
            {
                // PORT-NOTE: Swift runs this on the task's own thread. It
                // sleeps for up to 3 seconds, which would hold up other tasks
                // of a tokio worker, so it has a thread of its own here.
                let runner = self.in_process_runner.clone();
                let data = text.as_bytes().to_vec();
                let run = match tokio::task::spawn_blocking(move || runner(&args, &data)).await {
                    Ok(run) => run,
                    Err(error) if error.is_panic() => std::panic::resume_unwind(error.into_panic()),
                    Err(error) => return Err(error.into()),
                };
                return Ok(Self::map_in_process_result(run)?);
            }

            let path = match &self.helper_path {
                Some(path) => path.clone(),
                None => Self::resolve_helper_path(None)?,
            };
            let process = (self.runner)(path, args, text.to_string(), self.timeout_seconds).await?;
            let parsed = match Self::parse_helper_result(&process.stdout) {
                Ok(parsed) => parsed,
                Err(error) if error.is::<FocusedInputDeliveryError>() => return Err(error),
                Err(_) => {
                    return Err(FocusedInputDeliveryError {
                        message: "Focused input helper returned invalid JSON.".to_string(),
                        code: None,
                        helper_exit_code: process.exit_code,
                        diagnostics: Self::trim_for_diagnostics(&process.stderr),
                    }
                    .into());
                }
            };
            if (parsed.ok && process.exit_code == Some(0)) || (!parsed.ok && process.exit_code == Some(2)) {
                return Ok(parsed);
            }
            Err(helper_failure(parsed, process.exit_code, Self::trim_for_diagnostics(&process.stderr)).into())
        }

        pub fn is_bundled_app(bundle_url: Option<&Path>, executable_path: Option<&str>) -> bool {
            if let Some(bundle_url) = bundle_url {
                let path = standardized_file_path(&swift_compat::path_string(bundle_url));
                if bundle_url.extension().is_some_and(|extension| extension == "app") || path_contains_app_bundle(&path)
                {
                    return true;
                }
            }
            executable_path.is_some_and(path_contains_app_bundle)
        }

        fn map_in_process_result(
            run: FocusedInputHelperRunResult,
        ) -> Result<FocusedInputDeliveryResult, FocusedInputDeliveryError> {
            let expected = if run.result.ok {
                FocusedInputHelperExitCode::Success
            } else {
                FocusedInputHelperExitCode::ExpectedFailure
            };
            if run.exit_code == expected {
                return Ok(run.result);
            }
            Err(helper_failure(run.result, Some(run.exit_code.raw_value()), None))
        }

        pub fn parse_helper_result(stdout: &str) -> anyhow::Result<FocusedInputDeliveryResult> {
            let lines: Vec<&str> = swift_compat::split_character(stdout, "\n")
                .into_iter()
                .map(swift_compat::trim_whitespaces_and_newlines)
                .filter(|line| !line.is_empty())
                .collect();
            let [line] = lines[..] else {
                return Err(FocusedInputDeliveryError {
                    code: Some("invalid_helper_output".to_string()),
                    ..FocusedInputDeliveryError::new(format!(
                        "Expected one helper JSON line, received {}.",
                        lines.len()
                    ))
                }
                .into());
            };

            let result = FocusedInputDeliveryResult::decode_json(&swift_compat::decode_json(line.as_bytes())?)?;
            if let Some(method) = &result.method
                && !matches!(method.as_str(), "ax-value" | "unicode-events" | "paste-keycode")
            {
                return Err(FocusedInputDeliveryError {
                    code: Some("invalid_helper_output".to_string()),
                    ..FocusedInputDeliveryError::new(format!("Unsupported helper method in result: {method}."))
                }
                .into());
            }
            Ok(result)
        }

        /// The helper beside `executable_path`; None: beside this executable.
        pub fn resolve_helper_path(executable_path: Option<&str>) -> Result<String, FocusedInputDeliveryError> {
            let base = executable_path
                .map(str::to_string)
                .or_else(main_executable_path)
                .or_else(first_argument)
                .unwrap_or_else(|| "untype".to_string());
            let executable = if base.contains('/') {
                absolute_path(&base)
            } else {
                main_executable_path().unwrap_or_else(|| absolute_path(&base))
            };
            // As text: `Path` would drop a "." part, which Foundation keeps.
            let folder = executable.rsplit_once('/').map_or("", |(folder, _)| folder.trim_end_matches('/'));
            let helper_path = format!("{folder}/untype-input-helper");
            if !is_executable_file(Path::new(&helper_path)) {
                return Err(FocusedInputDeliveryError {
                    code: Some("helper_unavailable".to_string()),
                    ..FocusedInputDeliveryError::new(format!(
                        "Focused input helper is not installed or executable at {helper_path}. Rebuild untype so the native helper is bundled."
                    ))
                });
            }
            Ok(helper_path)
        }

        #[doc(hidden)]
        pub fn trim_for_diagnostics(stderr: &str) -> Option<String> {
            let trimmed = swift_compat::trim_whitespaces_and_newlines(stderr);
            (!trimmed.is_empty()).then(|| swift_compat::prefix(trimmed, 4_000).to_string())
        }
    }

    fn helper_failure(
        result: FocusedInputDeliveryResult,
        helper_exit_code: Option<i32>,
        diagnostics: Option<String>,
    ) -> FocusedInputDeliveryError {
        let code = result.code.as_deref().unwrap_or("focused_input_helper_failed");
        let message = result.message.as_deref().unwrap_or("Focused input helper failed.");
        FocusedInputDeliveryError {
            message: format!("{code}: {message}"),
            code: result.code,
            helper_exit_code,
            diagnostics,
        }
    }

    /// `Bundle.main.bundleURL.path`.
    pub(crate) fn main_bundle_path() -> PathBuf {
        let path = NSBundle::mainBundle().bundleURL().path();
        PathBuf::from(path.map(|path| path.to_string()).unwrap_or_default())
    }

    /// `Bundle.main.executableURL?.path`.
    pub(crate) fn main_executable_path() -> Option<String> {
        NSBundle::mainBundle().executableURL()?.path().map(|path| path.to_string())
    }

    /// `CommandLine.arguments.first`.
    pub(crate) fn first_argument() -> Option<String> {
        std::env::args_os().next().map(|argument| argument.to_string_lossy().into_owned())
    }

    /// `URL(fileURLWithPath: path).path`.
    fn absolute_path(path: &str) -> String {
        swift_compat::file_system_representation(&swift_compat::file_url_path(path))
    }

    /// `FileManager.default.isExecutableFile(atPath:)`.
    fn is_executable_file(path: &Path) -> bool {
        CString::new(path.as_os_str().as_bytes())
            // SAFETY: a C string that lives through the call.
            .is_ok_and(|path| unsafe { libc::access(path.as_ptr(), libc::X_OK) } == 0)
    }

    fn path_contains_app_bundle(path: &str) -> bool {
        swift_compat::range_of_case_insensitive(path, ".app/Contents", 0).is_some()
    }

    pub async fn run_focused_input_helper_process(
        helper_path: &str,
        args: &[String],
        stdin_text: &str,
        timeout_seconds: f64,
    ) -> anyhow::Result<FocusedInputHelperProcessResult> {
        let mut child = Command::new(helper_path)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // As Foundation's `Process`: Control-C in the terminal does not
            // reach the helper.
            .process_group(0)
            .spawn()
            .map_err(|_| FocusedInputDeliveryError::new("Could not start focused input helper."))?;
        let mut stdout = child.stdout.take();
        let mut stderr = child.stderr.take();

        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(stdin_text.as_bytes()).map_err(CocoaError::other)?;
        }

        let deadline = Instant::now() + Duration::try_from_secs_f64(timeout_seconds).unwrap_or_default();
        let mut status = child.try_wait()?;
        while status.is_none() && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(20)).await;
            status = child.try_wait()?;
        }
        let Some(status) = status else {
            // SAFETY: the child was not waited for yet, so its identifier is
            // still its own.
            unsafe { libc::kill(child.id() as libc::pid_t, libc::SIGTERM) };
            let diagnostics = read_pipe_string(&mut stderr);
            std::thread::spawn(move || child.wait());
            return Err(FocusedInputDeliveryError {
                message: "Focused input helper timed out.".to_string(),
                code: Some("delivery_timeout".to_string()),
                helper_exit_code: None,
                diagnostics,
            }
            .into());
        };

        Ok(FocusedInputHelperProcessResult {
            // `terminationStatus`: the signal, when one ended the helper.
            exit_code: status.code().or_else(|| status.signal()),
            stdout: read_pipe_string(&mut stdout).unwrap_or_default(),
            stderr: read_pipe_string(&mut stderr).unwrap_or_default(),
        })
    }

    fn read_pipe_string(pipe: &mut Option<impl Read>) -> Option<String> {
        let mut data = Vec::new();
        let _ = pipe.as_mut()?.read_to_end(&mut data);
        if data.is_empty() { None } else { swift_compat::string_from_utf8_data(&data) }
    }
}
