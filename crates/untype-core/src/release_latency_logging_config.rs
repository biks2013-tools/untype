//! Port of Sources/UntypeCore/ReleaseLatencyLoggingConfig.swift

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseLatencyLoggingConfig {
    pub enabled: bool,
    pub path: String,
    pub reset_on_start: bool,
}

impl ReleaseLatencyLoggingConfig {
    pub fn new(enabled: bool, path: impl Into<String>, reset_on_start: bool) -> Self {
        Self { enabled, path: path.into(), reset_on_start }
    }
}
