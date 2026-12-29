//! Port of Tests/UntypeMacTests/UntypeCommandTests.swift
//!
//! Here are the tests of that file that run `UntypeCommand`; the others are
//! in untype-core.
#![cfg(feature = "cli")]

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use futures_util::FutureExt as _;
use untype_core::config_resolver::ConfigResolver;
use untype_core::exit_code::ExitCode;
use untype_core::protocol_state_machine::OperatorKey;
use untype_core::resolved_config::STTProvider;
use untype_core::stream_writer::MemoryOutput;
use untype_core::untype_error::UntypeError;
use untype_mac::untype_command::{ResolverFactory, UILauncher, UntypeCommand};
use untype_mac::untype_runtime_factory::UntypeRuntimeSession;

fn argv(arguments: &[&str]) -> Vec<String> {
    arguments.iter().map(|argument| argument.to_string()).collect()
}

/// For the tests that never open the UI.
fn no_ui() -> UILauncher {
    Arc::new(|| async { panic!("the UI was launched") }.boxed())
}

fn command(stdout: &Arc<MemoryOutput>, stderr: &Arc<MemoryOutput>) -> UntypeCommand {
    UntypeCommand::new(stdout.clone(), stderr.clone(), no_ui())
}

/// `ConfigResolver(cwd: temp.url, home: temp.url, shell: [:])`.
fn resolver_in(temp: &tempfile::TempDir) -> ResolverFactory {
    let folder: PathBuf = temp.path().to_path_buf();
    Arc::new(move || ConfigResolver::new(&folder, &folder, HashMap::new()))
}

fn outputs() -> (Arc<MemoryOutput>, Arc<MemoryOutput>) {
    (Arc::new(MemoryOutput::new()), Arc::new(MemoryOutput::new()))
}

#[tokio::test]
async fn help_writes_to_stdout_and_exits_zero() {
    let (stdout, stderr) = outputs();
    let code = command(&stdout, &stderr).run(&argv(&["--help"])).await;

    assert_eq!(code, ExitCode::Success.raw_value());
    let text = stdout.text();
    assert!(text.contains("Usage: untype"));
    assert!(text.contains("untype ui"));
    assert!(text.contains("--quick-close"));
    assert!(text.contains("--release-latency-log"));
    assert!(text.contains("--llm-streaming"));
    assert!(text.contains("--no-llm-streaming"));
    assert!(text.contains("~/.tool-agents/untype/prompts/"));
    assert!(stderr.text().is_empty());
}

#[tokio::test]
async fn version_writes_semantic_version_and_exits_zero() {
    let (stdout, stderr) = outputs();
    let code = command(&stdout, &stderr).run(&argv(&["--version"])).await;

    assert_eq!(code, ExitCode::Success.raw_value());
    assert_eq!(stdout.text(), format!("{}\n", UntypeCommand::VERSION));
    assert!(stderr.text().is_empty());
}

#[tokio::test]
async fn ui_command_dispatches_native_launcher() {
    let (stdout, stderr) = outputs();
    let launched = Arc::new(AtomicBool::new(false));
    let seen = launched.clone();
    let command = UntypeCommand::new(
        stdout.clone(),
        stderr.clone(),
        Arc::new(move || {
            seen.store(true, Ordering::SeqCst);
            async { Ok(ExitCode::Success.raw_value()) }.boxed()
        }),
    );

    let code = command.run(&argv(&["ui"])).await;

    assert_eq!(code, ExitCode::Success.raw_value());
    assert!(launched.load(Ordering::SeqCst));
    assert!(stdout.text().is_empty());
    assert!(stderr.text().is_empty());
}

#[tokio::test]
async fn ui_command_maps_launcher_untype_errors() {
    let (stdout, stderr) = outputs();
    let command = UntypeCommand::new(
        stdout.clone(),
        stderr.clone(),
        Arc::new(|| async { Err(UntypeError::invalid_configuration("bad ui config").into()) }.boxed()),
    );

    let code = command.run(&argv(&["ui"])).await;

    assert_eq!(code, ExitCode::Configuration.raw_value());
    assert!(stderr.text().contains("invalid_configuration: bad ui config"));
}

#[tokio::test]
async fn missing_default_provider_api_key_exits_with_configuration_error() {
    let (stdout, stderr) = outputs();
    let temp = tempfile::tempdir().unwrap();
    let command = command(&stdout, &stderr).with_resolver_factory(resolver_in(&temp));

    let code = command.run(&[]).await;

    assert_eq!(code, ExitCode::Configuration.raw_value());
    assert!(stdout.text().is_empty());
    assert!(stderr.text().contains("missing_configuration"));
    assert!(stderr.text().contains("SONIOX_API_KEY"));
}

#[tokio::test]
async fn missing_provider_api_key_still_provisions_prompt_files_at_startup() {
    let (stdout, stderr) = outputs();
    let temp = tempfile::tempdir().unwrap();
    let command = command(&stdout, &stderr).with_resolver_factory(resolver_in(&temp));

    let code = command.run(&[]).await;

    let prompt_directory = temp.path().join(".tool-agents").join("untype").join("prompts");
    assert_eq!(code, ExitCode::Configuration.raw_value());
    assert!(prompt_directory.exists());
    assert!(prompt_directory.join("001-refinement-system.txt").exists());
    assert!(stderr.text().contains("SONIOX_API_KEY"));
}

#[tokio::test]
async fn unknown_flag_exits_with_configuration_error() {
    let (stdout, stderr) = outputs();
    let temp = tempfile::tempdir().unwrap();
    let command = command(&stdout, &stderr).with_resolver_factory(resolver_in(&temp));

    let code = command.run(&argv(&["--does-not-exist"])).await;

    assert_eq!(code, ExitCode::Configuration.raw_value());
    assert!(stdout.text().is_empty());
    assert!(stderr.text().contains("invalid_configuration"));
    assert!(stderr.text().contains("Unknown option: --does-not-exist"));
}

#[tokio::test]
async fn command_starts_runtime_waits_then_stops_with_pending_submit() {
    let (stdout, stderr) = outputs();
    let temp = tempfile::tempdir().unwrap();
    let fake_runtime = Arc::new(FakeCommandRuntime::default());
    let runtime = fake_runtime.clone();
    let command = command(&stdout, &stderr)
        .with_resolver_factory(resolver_in(&temp))
        .with_runtime_factory(Arc::new(move |config, _, _, stdout_is_tty| {
            assert_eq!(config.stt_provider, STTProvider::Soniox);
            assert!(!stdout_is_tty);
            Ok(runtime.clone())
        }))
        .with_wait_for_shutdown(Arc::new(|| async { "test-shutdown".to_string() }.boxed()));

    let code = command.run(&argv(&["--api-key", "flag-key", "--no-refine"])).await;

    assert_eq!(code, ExitCode::Success.raw_value());
    assert!(fake_runtime.started.load(Ordering::SeqCst));
    assert_eq!(*fake_runtime.stopped.lock().unwrap(), Some(("test-shutdown".to_string(), true)));
}

#[tokio::test]
async fn command_returns_recorded_runtime_failure_after_shutdown() {
    let (stdout, stderr) = outputs();
    let temp = tempfile::tempdir().unwrap();
    let fake_runtime =
        Arc::new(FakeCommandRuntime { failure: Some(UntypeError::soniox_network("lost")), ..Default::default() });
    let command = command(&stdout, &stderr)
        .with_resolver_factory(resolver_in(&temp))
        .with_runtime_factory(Arc::new(move |_, _, _, _| Ok(fake_runtime.clone())))
        .with_wait_for_shutdown(Arc::new(|| async { "test-shutdown".to_string() }.boxed()));

    let code = command.run(&argv(&["--api-key", "flag-key", "--no-refine"])).await;

    assert_eq!(code, ExitCode::ProviderNetwork.raw_value());
    assert!(stderr.text().contains("soniox_network: lost"));
}

#[derive(Default)]
struct FakeCommandRuntime {
    started: AtomicBool,
    /// The reason and `submit_pending` of the stop.
    stopped: Mutex<Option<(String, bool)>>,
    failure: Option<UntypeError>,
}

#[async_trait::async_trait]
impl UntypeRuntimeSession for FakeCommandRuntime {
    async fn start(&self) -> Result<(), Arc<anyhow::Error>> {
        self.started.store(true, Ordering::SeqCst);
        Ok(())
    }

    async fn submit_pending(&self) -> anyhow::Result<()> {
        Ok(())
    }

    async fn stop(&self, reason: &str, submit_pending: bool) {
        *self.stopped.lock().unwrap() = Some((reason.to_string(), submit_pending));
    }

    fn recorded_failure(&self) -> Option<Arc<anyhow::Error>> {
        self.failure.clone().map(|failure| Arc::new(failure.into()))
    }

    async fn toggle_operator(&self, _key: OperatorKey) -> anyhow::Result<()> {
        Ok(())
    }
}
