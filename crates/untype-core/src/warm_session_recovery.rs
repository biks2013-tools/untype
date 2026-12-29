//! Port of Sources/UntypeCore/WarmSessionRecovery.swift

use crate::exit_code::ExitCode;
use crate::untype_error::UntypeError;

/// Decisions for re-warming the push-to-talk session after its runtime ended
/// on its own (the provider closed the socket, a network or microphone
/// error). Pure, so the policy is testable apart from the UI model.
pub enum WarmSessionRecovery {}

impl WarmSessionRecovery {
    /// A session that lived this long counts as healthy and resets the backoff.
    pub const HEALTHY_LIFETIME: f64 = 30.0;
    pub const MAX_DELAY_SECONDS: i64 = 60;

    /// UI stops use `ui-*` reasons and startup failures `startup-*` (reported
    /// by the start call); any other stop reason means the runtime stopped itself.
    pub fn is_runtime_initiated_stop(reason: Option<&str>) -> bool {
        let Some(reason) = reason else {
            return false;
        };
        !crate::swift_compat::has_prefix(reason, "ui-") && !crate::swift_compat::has_prefix(reason, "startup-")
    }

    pub fn attempts_after_unexpected_stop(previous: i64, lived: f64) -> i64 {
        if lived >= Self::HEALTHY_LIFETIME { 0 } else { previous + 1 }
    }

    /// 1 s for the first retry, then 2, 4, … capped at 60 s.
    pub fn delay_seconds(attempts: i64) -> i64 {
        if attempts <= 0 { 1 } else { Self::MAX_DELAY_SECONDS.min(1 << attempts.min(6)) }
    }

    /// Configuration and authentication errors need the user; retrying them
    /// would only repeat the failure.
    pub fn should_retry_startup(after: &anyhow::Error) -> bool {
        !Self::needs_user(after)
    }

    /// The same rule for a session that was already running: a provider that
    /// rejects the key or the account's balance mid-session (Soniox sends the
    /// error on the open socket) would reject every re-warm as well, which
    /// used to loop once a minute for as long as the app ran.
    pub fn should_rewarm(after_failure: Option<&anyhow::Error>) -> bool {
        let Some(failure) = after_failure else {
            return true;
        };
        !Self::needs_user(failure)
    }

    fn needs_user(error: &anyhow::Error) -> bool {
        let Some(untype_error) = error.downcast_ref::<UntypeError>() else {
            return false;
        };
        untype_error.exit_code == ExitCode::Configuration || untype_error.exit_code == ExitCode::ProviderAuth
    }
}
