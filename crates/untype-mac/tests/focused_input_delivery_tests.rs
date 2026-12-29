//! Port of Tests/UntypeMacTests/FocusedInputDeliveryTests.swift, and tests of
//! the helper process and of the pasteboard snapshot, which Swift has none
//! for. Nothing here delivers into an app or touches the user's pasteboard.
#![cfg(feature = "text")]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use futures_util::FutureExt as _;
use objc2_app_kit::NSPasteboard;
use objc2_foundation::{NSData, NSString};
use untype_core::swift_json::{self, Options};
use untype_mac::focused_input_delivery::{
    FocusedInputDelivery, FocusedInputDeliveryError, FocusedInputDeliveryMethod, FocusedInputDeliveryResult,
    FocusedInputHelperProcessResult, FocusedInputHelperRunner, FocusedInputInProcessRunner,
    run_focused_input_helper_process,
};
use untype_mac::focused_input_helper::{
    FocusedInputHelperCommand, FocusedInputHelperExitCode, FocusedInputHelperMain, FocusedInputHelperRunResult,
    PasteboardSnapshot,
};
use untype_mac::keystroke_forwarding_apps::KeystrokeForwardingApps;
use untype_mac::mac_os_clipboard_writer::MacOSClipboardWriter;
use untype_mac::release_latency_logger::ReleaseLatencyFocusedInput;

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| value.to_string()).collect()
}

/// What a runner was called with: the helper's path (None in process), the
/// arguments and the text.
type Calls = Arc<Mutex<Vec<(Option<String>, Vec<String>, String)>>>;

/// A helper that answers `stdout` and exits with `exit_code`.
fn helper(calls: &Calls, exit_code: i32, stdout: &'static str) -> FocusedInputHelperRunner {
    let calls = calls.clone();
    Arc::new(move |path, args, text, _| {
        calls.lock().unwrap().push((Some(path), args, text));
        async move { Ok(FocusedInputHelperProcessResult::new(Some(exit_code), stdout)) }.boxed()
    })
}

fn refusing_helper(message: &'static str) -> FocusedInputHelperRunner {
    Arc::new(move |_, _, _, _| async move { Err(FocusedInputDeliveryError::new(message).into()) }.boxed())
}

fn in_process(calls: &Calls, method: &'static str) -> FocusedInputInProcessRunner {
    let calls = calls.clone();
    Arc::new(move |args, data| {
        calls.lock().unwrap().push((None, args.to_vec(), String::from_utf8(data.to_vec()).unwrap()));
        FocusedInputHelperRunResult::new(
            FocusedInputDeliveryResult::success(method),
            FocusedInputHelperExitCode::Success,
        )
    })
}

fn is_delivery_error<T>(result: anyhow::Result<T>) -> bool {
    result.is_err_and(|error| error.is::<FocusedInputDeliveryError>())
}

#[test]
fn focused_input_delivery_parses_helper_success_result() {
    let result = FocusedInputDelivery::parse_helper_result(
        "{\"ok\":true,\"method\":\"paste-keycode\",\"clipboard_restored\":true}\n",
    )
    .unwrap();
    assert_eq!(
        result,
        FocusedInputDeliveryResult {
            method: Some("paste-keycode".to_string()),
            clipboard_restored: Some(true),
            ..FocusedInputDeliveryResult::new(true)
        }
    );
}

#[test]
fn focused_input_delivery_rejects_malformed_helper_output() {
    assert!(is_delivery_error(FocusedInputDelivery::parse_helper_result(
        "{\"ok\":true,\"method\":\"argv-leak\"}\n"
    )));
    assert!(is_delivery_error(FocusedInputDelivery::parse_helper_result("{\"ok\":true}\n{\"ok\":true}\n")));
}

#[tokio::test]
async fn focused_input_delivery_sends_text_over_stdin_not_arguments() {
    let calls = Calls::default();
    let delivery = FocusedInputDelivery::new()
        .with_helper_path("/tmp/untype-input-helper")
        .with_method(FocusedInputDeliveryMethod::Auto)
        .with_runner(helper(&calls, 0, "{\"ok\":true,\"method\":\"ax-value\"}\n"));

    delivery.send("secret focused text").await.unwrap();

    assert_eq!(
        *calls.lock().unwrap(),
        [(
            Some("/tmp/untype-input-helper".to_string()),
            strings(&["send", "--method", "auto"]),
            "secret focused text".to_string()
        )]
    );
}

#[test]
fn focused_input_delivery_resolves_bundled_helper_beside_executable() {
    use std::os::unix::fs::PermissionsExt as _;

    let root = tempfile::tempdir().unwrap();
    let mac_os = root.path().join("untype.app/Contents/MacOS");
    std::fs::create_dir_all(&mac_os).unwrap();
    let helper = mac_os.join("untype-input-helper");
    std::fs::write(&helper, "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o755)).unwrap();

    let resolved = FocusedInputDelivery::resolve_helper_path(mac_os.join("untype").to_str()).unwrap();

    assert_eq!(Path::new(&resolved), helper);
}

#[tokio::test]
async fn focused_input_delivery_runs_in_process_when_bundled_app_uses_app_identity() {
    let calls = Calls::default();
    let delivery = FocusedInputDelivery::new()
        .with_method(FocusedInputDeliveryMethod::Auto)
        .with_bundle_url(Some(PathBuf::from("/Applications/untype.app")))
        .with_runner(refusing_helper("Bundled app delivery should not spawn the helper process."))
        .with_in_process_runner(in_process(&calls, "ax-value"));

    let result = delivery.deliver("processed bundled text").await.unwrap();

    assert!(result.ok);
    assert_eq!(result.method.as_deref(), Some("ax-value"));
    assert_eq!(
        *calls.lock().unwrap(),
        [(None, strings(&["send", "--method", "auto"]), "processed bundled text".to_string())]
    );
}

#[tokio::test]
async fn focused_input_delivery_detects_bundled_app_from_executable_path() {
    let calls = Calls::default();
    let bundle = PathBuf::from("/Applications/untype.app/Contents/MacOS");
    let executable = "/Applications/untype.app/Contents/MacOS/untype";
    let delivery = FocusedInputDelivery::new()
        .with_method(FocusedInputDeliveryMethod::Auto)
        .with_bundle_url(Some(bundle.clone()))
        .with_executable_path(Some(executable.to_string()))
        .with_runner(refusing_helper("Bundled app executable path should force in-process delivery."))
        .with_in_process_runner(in_process(&calls, "ax-value"));

    let result = delivery.deliver("processed app text").await.unwrap();

    assert!(result.ok);
    assert_eq!(calls.lock().unwrap()[0].2, "processed app text");
    assert!(FocusedInputDelivery::is_bundled_app(Some(&bundle), Some(executable)));
}

#[tokio::test]
async fn focused_input_delivery_can_force_in_process_for_ui_runs() {
    let calls = Calls::default();
    let delivery = FocusedInputDelivery::new()
        .with_method(FocusedInputDeliveryMethod::Auto)
        .with_bundle_url(Some(PathBuf::from("/tmp/untype")))
        .with_executable_path(Some("/tmp/untype".to_string()))
        .with_force_in_process(true)
        .with_runner(helper(&calls, 0, "{\"ok\":true,\"method\":\"paste-keycode\"}\n"))
        .with_in_process_runner(in_process(&calls, "paste-keycode"));

    let result = delivery.deliver("processed ui text").await.unwrap();

    assert!(result.ok);
    assert_eq!(result.method.as_deref(), Some("paste-keycode"));
    let calls = calls.lock().unwrap();
    assert_eq!(calls.len(), 1);
    assert_eq!((calls[0].0.as_deref(), calls[0].2.as_str()), (None, "processed ui text"));
}

#[tokio::test]
async fn focused_input_delivery_keeps_helper_process_for_unbundled_runs() {
    let calls = Calls::default();
    let delivery = FocusedInputDelivery::new()
        .with_helper_path("/tmp/untype-input-helper")
        .with_method(FocusedInputDeliveryMethod::PasteKeycode)
        .with_bundle_url(Some(PathBuf::from("/tmp/untype")))
        .with_runner(helper(&calls, 0, "{\"ok\":true,\"method\":\"paste-keycode\"}\n"))
        .with_in_process_runner(Arc::new(|_, _| panic!("Unexpected in-process delivery.")));

    let result = delivery.deliver("unbundled text").await.unwrap();

    assert!(result.ok);
    assert_eq!(result.method.as_deref(), Some("paste-keycode"));
    assert_eq!(
        *calls.lock().unwrap(),
        [(
            Some("/tmp/untype-input-helper".to_string()),
            strings(&["send", "--method", "paste-keycode"]),
            "unbundled text".to_string()
        )]
    );
}

#[tokio::test]
async fn focused_input_delivery_returns_expected_helper_failures_and_send_throws() {
    let calls = Calls::default();
    let delivery = FocusedInputDelivery::new().with_helper_path("/tmp/untype-input-helper").with_runner(helper(
        &calls,
        2,
        "{\"ok\":false,\"code\":\"accessibility_not_trusted\",\"message\":\"Grant Accessibility permission to untype-input-helper.\"}\n",
    ));

    let result = delivery.deliver("text").await.unwrap();
    assert!(!result.ok);
    assert_eq!(result.code.as_deref(), Some("accessibility_not_trusted"));

    assert!(is_delivery_error(delivery.send("text").await));
}

#[test]
fn focused_input_helper_parses_commands_and_returns_expected_failures() {
    let parsed = FocusedInputHelperMain::parse_command(&strings(&["send", "--method", "paste-keycode"])).unwrap();
    assert_eq!(parsed, FocusedInputHelperCommand::new("send", FocusedInputDeliveryMethod::PasteKeycode));

    let failure = FocusedInputHelperMain::run(&strings(&["send", "--method", "bogus"]), b"should stay on stdin");
    assert_eq!(failure.exit_code, FocusedInputHelperExitCode::ExpectedFailure);
    assert!(!failure.result.ok);
    assert_eq!(failure.result.code.as_deref(), Some("invalid_method"));
}

#[test]
fn focused_input_helper_detects_browser_bundle_identifiers() {
    for browser in ["com.google.Chrome", "com.apple.Safari", "org.mozilla.firefox", "company.thebrowser.Browser"] {
        assert!(FocusedInputHelperMain::is_browser_bundle_identifier(browser), "{browser}");
    }
    assert!(!FocusedInputHelperMain::is_browser_bundle_identifier("com.apple.Terminal"));
    assert!(!FocusedInputHelperMain::is_browser_bundle_identifier("com.apple.TextEdit"));
}

#[test]
fn virtual_machines_and_remote_desktops_are_keystroke_forwarding() {
    for app in [
        // Parallels' VM window, and a Windows app in Coherence mode.
        "com.parallels.desktop.console",
        "com.parallels.winapp.0a1b2c3d",
        "com.vmware.fusion",
        "com.utmapp.UTM",
        "org.virtualbox.app.VirtualBoxVM",
        "com.microsoft.rdc.macos",
        "com.apple.ScreenSharing",
    ] {
        assert!(KeystrokeForwardingApps::contains(Some(app)), "{app}");
    }
    assert!(!KeystrokeForwardingApps::contains(Some("com.apple.TextEdit")));
    assert!(!KeystrokeForwardingApps::contains(Some("com.google.Chrome")));
    assert!(!KeystrokeForwardingApps::contains(None));
}

#[test]
fn a_paste_into_a_virtual_machine_is_logged_with_its_kind() {
    let result = FocusedInputDelivery::parse_helper_result(
        "{\"ok\":true,\"method\":\"paste-keycode\",\"clipboard_restored\":true,\"target_kind\":\"keystroke-forwarding\"}\n",
    )
    .unwrap();
    assert_eq!(result.target_kind.as_deref(), Some(KeystrokeForwardingApps::TARGET_KIND));
    let encoded = |result: &FocusedInputDeliveryResult| {
        swift_json::encode(&ReleaseLatencyFocusedInput::from_result(result), Options::SORTED_KEYS).unwrap()
    };
    let json = encoded(&result);
    assert!(json.contains(r#""target_kind":"keystroke-forwarding""#));
    assert!(json.contains(r#""method":"paste-keycode""#));
    // Any other app: no kind is written.
    assert!(!encoded(&FocusedInputDeliveryResult::success("ax-value")).contains("target_kind"));
}

#[tokio::test]
async fn mac_os_clipboard_writer_uses_injected_writer_without_reading_arguments() {
    let captured = Arc::new(Mutex::new(None));
    let seen = captured.clone();
    let writer = MacOSClipboardWriter::new(Arc::new(move |text| {
        *seen.lock().unwrap() = Some(text.to_string());
        Ok(())
    }));

    writer.copy("copy me").await.unwrap();

    assert_eq!(captured.lock().unwrap().as_deref(), Some("copy me"));
}

// --- Not in the Swift tests ---

/// `/bin/sh -c script` in place of the helper.
async fn shell(script: &str, stdin: &str, timeout: f64) -> anyhow::Result<FocusedInputHelperProcessResult> {
    run_focused_input_helper_process("/bin/sh", &strings(&["-c", script]), stdin, timeout).await
}

fn delivery_error<T: std::fmt::Debug>(result: anyhow::Result<T>) -> FocusedInputDeliveryError {
    result.unwrap_err().downcast().unwrap()
}

#[tokio::test]
async fn the_helper_process_gets_the_text_and_gives_its_output_and_exit_code() {
    let result = shell("cat; echo warning >&2; exit 2", "Καλημέρα 👍🏽\n", 10.0).await.unwrap();
    assert_eq!(
        result,
        FocusedInputHelperProcessResult {
            exit_code: Some(2),
            stdout: "Καλημέρα 👍🏽\n".to_string(),
            stderr: "warning\n".to_string(),
        }
    );
    // Swift's `terminationStatus` of a process ended by a signal is the signal.
    assert_eq!(shell("cat >/dev/null; kill -TERM $$", "", 10.0).await.unwrap().exit_code, Some(15));
}

#[tokio::test]
async fn a_helper_that_does_not_end_is_stopped() {
    let error = delivery_error(shell("echo started >&2; exec sleep 30", "", 0.5).await);
    assert_eq!(
        error,
        FocusedInputDeliveryError {
            code: Some("delivery_timeout".to_string()),
            diagnostics: Some("started\n".to_string()),
            ..FocusedInputDeliveryError::new("Focused input helper timed out.")
        }
    );
}

#[tokio::test]
async fn a_helper_that_cannot_start_is_reported() {
    let result = run_focused_input_helper_process("/nowhere/untype-input-helper", &[], "text", 1.0).await;
    assert_eq!(delivery_error(result), FocusedInputDeliveryError::new("Could not start focused input helper."));
}

#[tokio::test]
async fn helper_output_that_does_not_fit_its_exit_code_is_an_error() {
    let deliver = async |exit_code, stdout| {
        let runner: FocusedInputHelperRunner = Arc::new(move |_, _, _, _| {
            async move {
                Ok(FocusedInputHelperProcessResult {
                    exit_code: Some(exit_code),
                    stdout: String::from(stdout),
                    stderr: " why \n".to_string(),
                })
            }
            .boxed()
        });
        delivery_error(FocusedInputDelivery::new().with_helper_path("/tmp/x").with_runner(runner).deliver("text").await)
    };
    let error = |message: &str, code: Option<&str>, exit_code| FocusedInputDeliveryError {
        message: message.to_string(),
        code: code.map(str::to_string),
        helper_exit_code: Some(exit_code),
        diagnostics: Some("why".to_string()),
    };
    assert_eq!(
        deliver(1, "{\"ok\":true}").await,
        error("focused_input_helper_failed: Focused input helper failed.", None, 1)
    );
    assert_eq!(deliver(0, r#"{"ok":false,"code":"c","message":"m"}"#).await, error("c: m", Some("c"), 0));
    assert_eq!(deliver(0, "nonsense").await, error("Focused input helper returned invalid JSON.", None, 0));
    assert_eq!(
        deliver(0, "").await,
        FocusedInputDeliveryError {
            code: Some("invalid_helper_output".to_string()),
            ..FocusedInputDeliveryError::new("Expected one helper JSON line, received 0.")
        }
    );
}

/// On a pasteboard of its own, not the user's.
#[test]
fn a_pasteboard_snapshot_gives_back_every_item_and_type() {
    let pasteboard = NSPasteboard::pasteboardWithUniqueName();
    let text = NSString::from_str("public.utf8-plain-text");
    let custom = NSString::from_str("com.local.untype.test");
    pasteboard.clearContents();
    assert!(pasteboard.setData_forType(Some(&NSData::with_bytes("πριν".as_bytes())), &text));
    assert!(pasteboard.setData_forType(Some(&NSData::with_bytes(&[0, 1, 255])), &custom));

    let snapshot = PasteboardSnapshot::new(&pasteboard);
    pasteboard.clearContents();
    assert!(pasteboard.setString_forType(&NSString::from_str("dictated"), &text));
    assert!(snapshot.restore(&pasteboard));

    assert_eq!(pasteboard.stringForType(&text).unwrap().to_string(), "πριν");
    assert_eq!(pasteboard.dataForType(&custom).unwrap().to_vec(), [0, 1, 255]);
    assert_eq!(pasteboard.pasteboardItems().unwrap().len(), 1);

    // An empty pasteboard is empty again.
    pasteboard.clearContents();
    let empty = PasteboardSnapshot::new(&pasteboard);
    pasteboard.setString_forType(&NSString::from_str("dictated"), &text);
    assert!(empty.restore(&pasteboard));
    assert!(pasteboard.stringForType(&text).is_none());
    // SAFETY: a method without arguments; the pasteboard is not used after it.
    let () = unsafe { objc2::msg_send![&*pasteboard, releaseGlobally] };
}
