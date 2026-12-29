//! Port of Sources/UntypeCore/UntypeError.swift

use crate::exit_code::ExitCode;

/// The shared error of the port. `Display` is `diagnosticLine`, which is
/// also what Swift's `localizedDescription` gives (`LocalizedError`).
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{code}: {message}")]
pub struct UntypeError {
    pub code: String,
    pub message: String,
    pub exit_code: ExitCode,
}

impl UntypeError {
    pub fn new(code: impl Into<String>, message: impl Into<String>, exit_code: ExitCode) -> Self {
        Self { code: code.into(), message: message.into(), exit_code }
    }

    pub fn diagnostic_line(&self) -> String {
        format!("{}: {}", self.code, self.message)
    }

    pub fn missing_configuration(message: impl Into<String>) -> Self {
        Self::new("missing_configuration", message, ExitCode::Configuration)
    }

    pub fn invalid_configuration(message: impl Into<String>) -> Self {
        Self::new("invalid_configuration", message, ExitCode::Configuration)
    }

    pub fn not_implemented(message: impl Into<String>) -> Self {
        Self::new("not_implemented", message, ExitCode::Unknown)
    }

    pub fn soniox_auth(message: impl Into<String>) -> Self {
        Self::new("soniox_auth", message, ExitCode::ProviderAuth)
    }

    /// The Soniox account cannot pay for the session (e.g. "Organization
    /// balance exhausted"). Like an auth failure it needs the user, so it
    /// shares the `.providerAuth` exit code and is never retried.
    pub fn soniox_billing(message: impl Into<String>) -> Self {
        Self::new("soniox_billing", message, ExitCode::ProviderAuth)
    }

    pub fn soniox_network(message: impl Into<String>) -> Self {
        Self::new("soniox_network", message, ExitCode::ProviderNetwork)
    }

    pub fn soniox_protocol(message: impl Into<String>) -> Self {
        Self::new("soniox_protocol", message, ExitCode::ProviderProtocol)
    }

    pub fn google_speech_auth(message: impl Into<String>) -> Self {
        Self::new("google_speech_auth", message, ExitCode::ProviderAuth)
    }

    pub fn google_speech_network(message: impl Into<String>) -> Self {
        Self::new("google_speech_network", message, ExitCode::ProviderNetwork)
    }

    pub fn google_speech_protocol(message: impl Into<String>) -> Self {
        Self::new("google_speech_protocol", message, ExitCode::ProviderProtocol)
    }

    pub fn eleven_labs_auth(message: impl Into<String>) -> Self {
        Self::new("elevenlabs_auth", message, ExitCode::ProviderAuth)
    }

    pub fn eleven_labs_network(message: impl Into<String>) -> Self {
        Self::new("elevenlabs_network", message, ExitCode::ProviderNetwork)
    }

    pub fn eleven_labs_protocol(message: impl Into<String>) -> Self {
        Self::new("elevenlabs_protocol", message, ExitCode::ProviderProtocol)
    }

    pub fn microphone_permission(message: impl Into<String>) -> Self {
        Self::new("microphone_permission", message, ExitCode::Microphone)
    }

    pub fn microphone_capture(message: impl Into<String>) -> Self {
        Self::new("microphone_capture", message, ExitCode::Microphone)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_is_the_diagnostic_line() {
        let error = UntypeError::invalid_configuration("bad ui config");
        assert_eq!(error.diagnostic_line(), "invalid_configuration: bad ui config");
        assert_eq!(error.to_string(), error.diagnostic_line());
        assert_eq!(error.exit_code, ExitCode::Configuration);
        let wrapped = anyhow::Error::new(UntypeError::soniox_network("lost"));
        assert_eq!(crate::swift_compat::localized_description(&wrapped), "soniox_network: lost");
        assert_eq!(wrapped.downcast_ref::<UntypeError>().map(|e| e.exit_code), Some(ExitCode::ProviderNetwork));
    }
}
