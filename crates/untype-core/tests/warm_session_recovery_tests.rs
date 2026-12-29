//! Port of Tests/UntypeCoreTests/WarmSessionRecoveryTests.swift
//!
//! The alert tests at the end need the `llm` feature, the one about meeting
//! failures also `stt` (`isSonioxBillingMessage` is in SonioxTranscriber.swift).

use std::os::unix::fs::PermissionsExt;

use untype_core::untype_error::UntypeError;
use untype_core::untype_event_log_file::UntypeEventLogFile;
use untype_core::warm_session_recovery::WarmSessionRecovery;

/// Swift passes `URLError(.notConnectedToInternet)` / `URLError(.networkConnectionLost)`:
/// an error that is not an `UntypeError`. `std::io::Error` stands for it.
fn url_error(kind: std::io::ErrorKind) -> anyhow::Error {
    anyhow::Error::new(std::io::Error::from(kind))
}

fn error(untype_error: UntypeError) -> anyhow::Error {
    anyhow::Error::new(untype_error)
}

#[test]
fn warm_session_recovery_treats_only_runtime_stops_as_unexpected() {
    assert!(WarmSessionRecovery::is_runtime_initiated_stop(Some("transcriber-error")));
    assert!(WarmSessionRecovery::is_runtime_initiated_stop(Some("mic-end")));
    assert!(!WarmSessionRecovery::is_runtime_initiated_stop(Some("ui-hotkey-release")));
    assert!(!WarmSessionRecovery::is_runtime_initiated_stop(Some("ui-hotkey-warm-restart")));
    assert!(!WarmSessionRecovery::is_runtime_initiated_stop(Some("ui-quit")));
    assert!(!WarmSessionRecovery::is_runtime_initiated_stop(Some("startup-error")));
    assert!(!WarmSessionRecovery::is_runtime_initiated_stop(None));
}

#[test]
fn warm_session_recovery_backs_off_while_sessions_die_young() {
    let mut attempts = WarmSessionRecovery::attempts_after_unexpected_stop(0, 111.0);
    assert_eq!(attempts, 0);
    assert_eq!(WarmSessionRecovery::delay_seconds(attempts), 1);
    attempts = WarmSessionRecovery::attempts_after_unexpected_stop(attempts, 2.0);
    assert_eq!(WarmSessionRecovery::delay_seconds(attempts), 2);
    for _ in 0..10 {
        attempts = WarmSessionRecovery::attempts_after_unexpected_stop(attempts, 1.0);
    }
    assert_eq!(WarmSessionRecovery::delay_seconds(attempts), 60);
    assert_eq!(WarmSessionRecovery::attempts_after_unexpected_stop(attempts, 45.0), 0);
}

#[test]
fn warm_session_recovery_does_not_retry_configuration_or_auth_failures() {
    assert!(!WarmSessionRecovery::should_retry_startup(&error(UntypeError::invalid_configuration("x"))));
    assert!(!WarmSessionRecovery::should_retry_startup(&error(UntypeError::soniox_auth("x"))));
    assert!(WarmSessionRecovery::should_retry_startup(&error(UntypeError::soniox_network("x"))));
    assert!(WarmSessionRecovery::should_retry_startup(&url_error(std::io::ErrorKind::NotConnected)));
}

#[test]
fn event_log_persists_diagnostics_but_never_dictated_text() {
    let temp = tempfile::tempdir().unwrap();
    // As in Swift, the log's folder does not exist yet.
    let directory = temp.path().join("untype-s-tests").join("log");
    let log = UntypeEventLogFile::new(directory.join("events.log"));

    log.append("session.state: stopped (transcriber-error)");
    log.append("diagnostic.warning: [untype] push-to-talk session ended unexpectedly");
    log.append("transcript.final: my private sentence");
    log.append("protocol.event: {\"raw_text\":\"secret\"}");
    log.flush();

    let text = std::fs::read_to_string(&log.url).unwrap();
    assert!(text.contains("session.state: stopped (transcriber-error)"));
    assert!(text.contains("ended unexpectedly"));
    assert!(!text.contains("private sentence"));
    assert!(!text.contains("secret"));
    let mode = std::fs::metadata(&log.url).unwrap().permissions().mode() & 0o7777;
    assert_eq!(mode, 0o600);
}

#[test]
fn event_log_rotates_past_its_limit() {
    let temp = tempfile::tempdir().unwrap();
    let directory = temp.path().join("untype-s-tests").join("log");
    let log = UntypeEventLogFile::new(directory.join("events.log"));
    let line = format!("diagnostic.info: {}", "x".repeat(10_000));
    for _ in 0..(UntypeEventLogFile::MAX_BYTES / 10_000 + 5) {
        log.append(&line);
    }
    log.flush();
    assert!(std::path::Path::new(&format!("{}.1", log.url.display())).exists());
    let size = std::fs::metadata(&log.url).unwrap().len() as i64;
    assert!(size <= UntypeEventLogFile::MAX_BYTES);
}

#[test]
fn warm_session_recovery_does_not_rewarm_after_billing_or_auth_failure_mid_session() {
    // Soniox sends "Organization balance exhausted" on the open socket; the
    // re-warm must stop instead of looping once a minute.
    let billing = error(UntypeError::soniox_billing("Organization balance exhausted."));
    assert!(!WarmSessionRecovery::should_rewarm(Some(&billing)));
    assert!(!WarmSessionRecovery::should_rewarm(Some(&error(UntypeError::soniox_auth("x")))));
    assert!(!WarmSessionRecovery::should_rewarm(Some(&error(UntypeError::missing_configuration("x")))));
    assert!(WarmSessionRecovery::should_rewarm(None));
    assert!(WarmSessionRecovery::should_rewarm(Some(&error(UntypeError::soniox_network("x")))));
    assert!(WarmSessionRecovery::should_rewarm(Some(&error(UntypeError::soniox_protocol("x")))));
    assert!(WarmSessionRecovery::should_rewarm(Some(&url_error(std::io::ErrorKind::ConnectionAborted))));
    assert!(!WarmSessionRecovery::should_retry_startup(&billing));
}

/// Not in the Swift tests: the line format of the file, which the Swift
/// formatter (`[.withInternetDateTime, .withFractionalSeconds]`) gives for
/// the same date, and the flattening of a line break.
#[test]
fn event_log_lines_carry_the_date_swift_writes() {
    let temp = tempfile::tempdir().unwrap();
    let log = UntypeEventLogFile::new(temp.path().join("events.log"));
    log.append_at("ready: one\ntwo", jiff::Timestamp::new(1_798_300_800, 123_000_000).unwrap());
    log.append_at("prompts.reloaded", jiff::Timestamp::new(0, 0).unwrap());
    log.flush();
    assert_eq!(
        std::fs::read_to_string(&log.url).unwrap(),
        "2026-12-26T16:00:00.123Z ready: one two\n1970-01-01T00:00:00.000Z prompts.reloaded\n"
    );
    assert_eq!(
        UntypeEventLogFile::user_file(std::path::Path::new("/h")),
        std::path::PathBuf::from("/h/.tool-agents/untype/events.log")
    );
}

#[cfg(feature = "llm")]
#[test]
fn provider_account_alert_explains_billing_and_auth_but_not_transient_failures() {
    use untype_core::provider_account_alert::ProviderAccountAlert;
    let make = |untype_error| ProviderAccountAlert::make_for_error(&error(untype_error));
    let billing = make(UntypeError::soniox_billing("Organization balance exhausted.")).unwrap();
    assert_eq!(billing.title, "untype can't transcribe");
    assert!(billing.body.contains("Soniox balance is used up"));
    assert!(billing.body.contains("console.soniox.com"));
    assert_eq!(billing.key, "soniox_billing");
    assert_eq!(billing.short, "Soniox balance used up");

    let auth = make(UntypeError::eleven_labs_auth("bad key")).unwrap();
    assert!(auth.body.starts_with("ElevenLabs rejected the API key."));

    assert!(make(UntypeError::missing_configuration("SONIOX_API_KEY is not set.")).is_some());
    assert_eq!(make(UntypeError::soniox_network("x")), None);
    assert_eq!(make(UntypeError::soniox_protocol("x")), None);
    assert_eq!(ProviderAccountAlert::make_for_error(&url_error(std::io::ErrorKind::TimedOut)), None);
}

#[cfg(all(feature = "llm", feature = "stt"))]
#[test]
fn provider_account_alert_recognises_billing_in_meeting_failures() {
    use untype_core::provider_account_alert::ProviderAccountAlert;
    let alert = ProviderAccountAlert::make_for_meeting_failure(
        "Soniox (you): Organization balance exhausted. Please either add funds manually or enable autopay.",
    );
    assert_eq!(alert.unwrap().title, "Meeting recording stopped");
    assert_eq!(ProviderAccountAlert::make_for_meeting_failure("Soniox (you): connection lost"), None);
}

#[cfg(feature = "llm")]
#[test]
fn alert_throttle_shows_once_per_interval_per_key() {
    use untype_core::provider_account_alert::AlertThrottle;
    let mut throttle = AlertThrottle::new(30.0);
    let at = |seconds: i64| jiff::Timestamp::from_second(1_000 + seconds).unwrap();
    assert!(throttle.should_show_at("soniox_billing", at(0)));
    assert!(!throttle.should_show_at("soniox_billing", at(5)));
    assert!(throttle.should_show_at("soniox_auth", at(5)));
    assert!(throttle.should_show_at("soniox_billing", at(31)));
}
