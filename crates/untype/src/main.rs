//! Port of Sources/untype/main.swift: the `untype` executable, the app and the command line.

use std::io::IsTerminal as _;
use std::path::PathBuf;
use std::sync::Arc;

use futures_util::FutureExt as _;
use objc2_foundation::NSBundle;
use untype_core::bundled_app_launch::BundledAppLaunch;
use untype_core::exit_code::ExitCode;
use untype_core::stream_writer::{StandardStreamWriter, TextOutput as _};
use untype_core::swift_compat::localized_description;
use untype_core::untype_error::UntypeError;
use untype_mac::meeting_agent;
use untype_mac::untype_command::UntypeCommand;

#[cfg(feature = "ui-app")]
use untype::app::NativeUntypeUILauncher;

/// Stands for the UI in a build without it (the features of crates/untype/Cargo.toml).
#[cfg(not(feature = "ui-app"))]
struct NativeUntypeUILauncher;

#[cfg(not(feature = "ui-app"))]
impl NativeUntypeUILauncher {
    fn launch_blocking_on_current_thread() -> anyhow::Result<i32> {
        Err(UntypeError::invalid_configuration("This build of untype has no UI (cargo feature `ui-app`).").into())
    }
}

fn main() {
    let args: Vec<String> =
        std::env::args_os().skip(1).map(|argument| argument.to_string_lossy().into_owned()).collect();
    // Before anything of the app: this process is its helper, without a window.
    if args.first().map(String::as_str) == Some(meeting_agent::COMMAND) {
        std::process::exit(meeting_agent::main(&args[1..]));
    }
    let bundle_url = NSBundle::mainBundle().bundleURL().path().map(|path| PathBuf::from(path.to_string()));
    if BundledAppLaunch::should_launch_ui(&args, bundle_url.as_deref()) {
        // Not inside a tokio runtime: the UI makes and enters its own.
        let code = match NativeUntypeUILauncher::launch_blocking_on_current_thread() {
            Ok(code) => code,
            Err(error) => match error.downcast_ref::<UntypeError>() {
                Some(error) => {
                    StandardStreamWriter::stderr().write(&format!("{}\n", error.diagnostic_line()));
                    error.exit_code.raw_value()
                }
                None => {
                    StandardStreamWriter::stderr().write(&format!("unknown: {}\n", localized_description(&error)));
                    ExitCode::Unknown.raw_value()
                }
            },
        };
        std::process::exit(code);
    }

    let command = UntypeCommand::new(
        Arc::new(StandardStreamWriter::stdout()),
        Arc::new(StandardStreamWriter::stderr()),
        // Not reached from here: `should_launch_ui` takes every `ui` first.
        Arc::new(|| async { NativeUntypeUILauncher::launch_blocking_on_current_thread() }.boxed()),
    )
    .with_stdout_is_tty(std::io::stdout().is_terminal());

    // `block_on` keeps `run` itself on the main thread. `exit` ends the process at once, also while a
    // thread still waits for a line of standard input.
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("a tokio runtime");
    std::process::exit(runtime.block_on(command.run(&args)));
}
