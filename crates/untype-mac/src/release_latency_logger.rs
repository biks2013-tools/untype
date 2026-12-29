//! Port of Sources/UntypeMac/ReleaseLatencyLogger.swift

use std::collections::HashSet;
use std::io::{Seek as _, SeekFrom, Write as _};
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex, PoisonError};

use objc2_foundation::{NSFileManager, NSString, NSURL};
use serde::Serialize;
use untype_core::swift_compat::{self, CocoaError, decode_optional, decode_required};
use untype_core::swift_json;

use crate::focused_input_delivery::{FocusedInputDeliveryError, FocusedInputDeliveryResult};

pub trait ReleaseLatencyLogWriting: Send + Sync {
    fn append(&self, record: &ReleaseLatencyLogRecord) -> anyhow::Result<()>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseLatencyReleaseMarker {
    pub release_timestamp: String,
    pub detected_nanoseconds: u64,
}

impl Default for ReleaseLatencyReleaseMarker {
    /// Swift `ReleaseLatencyReleaseMarker()`: a release detected now.
    fn default() -> Self {
        Self::new(release_latency_timestamp(jiff::Timestamp::now()), swift_compat::dispatch_uptime_nanoseconds())
    }
}

impl ReleaseLatencyReleaseMarker {
    pub fn new(release_timestamp: impl Into<String>, detected_nanoseconds: u64) -> Self {
        Self { release_timestamp: release_timestamp.into(), detected_nanoseconds }
    }
}

/// Appends one JSON line per push-to-talk release to
/// `release-latency.jsonl`.
///
/// PORT-NOTE: Swift takes the `FileManager`; every caller passes the default
/// one, so it is not a parameter here.
pub struct ReleaseLatencyJsonlLogger {
    url: PathBuf,
    lock: Mutex<()>,
}

static RESET_REGISTRY: LazyLock<ReleaseLatencyResetRegistry> = LazyLock::new(ReleaseLatencyResetRegistry::default);

impl ReleaseLatencyJsonlLogger {
    pub fn new(path: &str) -> Self {
        Self { url: PathBuf::from(swift_compat::file_url_path(path)), lock: Mutex::new(()) }
    }

    pub fn reset_on_start_if_needed(path: &str) -> anyhow::Result<()> {
        let path_key = standardized_file_path(path);
        let url = PathBuf::from(&path_key);

        if !RESET_REGISTRY.claim(&path_key) {
            return Ok(());
        }

        let reset = (|| -> anyhow::Result<()> {
            let directory = swift_compat::deleting_last_path_component(&url);
            swift_compat::create_directory(&directory, true, None)?;
            swift_compat::set_posix_permissions(&directory, 0o700)?;
            // Keep the previous run's records next to the fresh log: the
            // relaunch that works around a failure must not erase its record.
            if std::fs::symlink_metadata(&url).is_ok_and(|metadata| metadata.len() > 0) {
                let previous = format!("{path_key}.previous");
                let manager = NSFileManager::defaultManager();
                let previous_url = NSURL::fileURLWithPath(&NSString::from_str(&previous));
                let _ = manager.removeItemAtURL_error(&previous_url);
                manager
                    .copyItemAtURL_toURL_error(&NSURL::fileURLWithPath(&NSString::from_str(&path_key)), &previous_url)
                    .map_err(|error| CocoaError {
                        description: error.localizedDescription().to_string(),
                        source: None,
                    })?;
                swift_compat::set_posix_permissions(&PathBuf::from(previous), 0o600)?;
            }
            swift_compat::write_atomically(&url, b"")?;
            swift_compat::set_posix_permissions(&url, 0o600)?;
            Ok(())
        })();
        if reset.is_err() {
            RESET_REGISTRY.release(&path_key);
        }
        reset
    }
}

/// `URL(fileURLWithPath: path).standardizedFileURL.path`: `~`, `.` and `..`
/// resolved, `/private` dropped where the system does.
#[doc(hidden)]
pub fn standardized_file_path(path: &str) -> String {
    // Swift expands a leading "~/" of a path that is not absolute here;
    // `NSURL` would take it for the name of a folder.
    let given = NSString::from_str(path);
    let given = if path.starts_with("~/") { given.stringByExpandingTildeInPath() } else { given };
    let url = NSURL::fileURLWithPath(&given);
    let standardized = url.URLByStandardizingPath().unwrap_or(url);
    standardized.path().map_or_else(|| swift_compat::file_url_path(path), |path| path.to_string())
}

impl ReleaseLatencyLogWriting for ReleaseLatencyJsonlLogger {
    fn append(&self, record: &ReleaseLatencyLogRecord) -> anyhow::Result<()> {
        swift_compat::check_encodable_doubles(record.doubles())?;
        let mut data = swift_json::encode(record, swift_json::Options::SORTED_KEYS_WITHOUT_ESCAPING_SLASHES)?;
        data.push('\n');

        let _guard = self.lock.lock().unwrap_or_else(PoisonError::into_inner);

        let directory = swift_compat::deleting_last_path_component(&self.url);
        swift_compat::create_directory(&directory, true, None)?;
        swift_compat::set_posix_permissions(&directory, 0o700)?;
        if !swift_compat::file_exists(&self.url) {
            let _ = swift_compat::create_file(&self.url, b"", None);
            swift_compat::set_posix_permissions(&self.url, 0o600)?;
        }
        let mut handle = swift_compat::open_for_writing(&self.url)?;
        handle.seek(SeekFrom::End(0)).map_err(CocoaError::other)?;
        handle.write_all(data.as_bytes()).map_err(CocoaError::other)?;
        swift_compat::set_posix_permissions(&self.url, 0o600)?;
        Ok(())
    }
}

#[derive(Default)]
struct ReleaseLatencyResetRegistry {
    paths: Mutex<HashSet<String>>,
}

impl ReleaseLatencyResetRegistry {
    fn claim(&self, path: &str) -> bool {
        self.paths.lock().unwrap_or_else(PoisonError::into_inner).insert(path.to_string())
    }

    fn release(&self, path: &str) {
        self.paths.lock().unwrap_or_else(PoisonError::into_inner).remove(path);
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ReleaseLatencyLogRecord {
    /// 1 (the default of the Swift initializer).
    pub schema_version: i64,
    pub turn_id: String,
    pub release_timestamp: String,
    pub trigger: String,
    pub stt_provider: String,
    pub quick_close: bool,
    pub text_source: String,
    pub outcome: String,
    pub total_ms: f64,
    pub durations_ms: ReleaseLatencyDurations,
    pub sections_processed: i64,
    pub focused_input: ReleaseLatencyFocusedInput,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_message: Option<String>,
}

untype_core::swift_decodable!(ReleaseLatencyLogRecord {
    schema_version: decode_required = "schema_version",
    turn_id: decode_required = "turn_id",
    release_timestamp: decode_required = "release_timestamp",
    trigger: decode_required = "trigger",
    stt_provider: decode_required = "stt_provider",
    quick_close: decode_required = "quick_close",
    text_source: decode_required = "text_source",
    outcome: decode_required = "outcome",
    total_ms: decode_required = "total_ms",
    durations_ms: decode_required = "durations_ms",
    sections_processed: decode_required = "sections_processed",
    focused_input: decode_required = "focused_input",
    error_code: decode_optional = "error_code",
    error_message: decode_optional = "error_message",
});

impl ReleaseLatencyLogRecord {
    fn doubles(&self) -> impl Iterator<Item = f64> {
        let durations = &self.durations_ms;
        [
            Some(self.total_ms),
            durations.provider_commit_request_ms,
            durations.provider_final_wait_ms,
            durations.runtime_scheduling_ms,
            durations.protocol_submission_ms,
            durations.protocol_operator_processing_ms,
            durations.refine_ms,
            durations.translate_ms,
            durations.ask_ms,
            durations.clipboard_ms,
            durations.focused_input_ms,
        ]
        .into_iter()
        .flatten()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct ReleaseLatencyDurations {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider_commit_request_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider_final_wait_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runtime_scheduling_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub protocol_submission_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub protocol_operator_processing_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refine_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub translate_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ask_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clipboard_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub focused_input_ms: Option<f64>,
}

untype_core::swift_decodable!(ReleaseLatencyDurations {
    provider_commit_request_ms: decode_optional = "provider_commit_request_ms",
    provider_final_wait_ms: decode_optional = "provider_final_wait_ms",
    runtime_scheduling_ms: decode_optional = "runtime_scheduling_ms",
    protocol_submission_ms: decode_optional = "protocol_submission_ms",
    protocol_operator_processing_ms: decode_optional = "protocol_operator_processing_ms",
    refine_ms: decode_optional = "refine_ms",
    translate_ms: decode_optional = "translate_ms",
    ask_ms: decode_optional = "ask_ms",
    clipboard_ms: decode_optional = "clipboard_ms",
    focused_input_ms: decode_optional = "focused_input_ms",
});

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ReleaseLatencyFocusedInput {
    pub attempted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ok: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accessibility_trusted: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub focused_element_available: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_role: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_subrole: Option<String>,
    /// `keystroke-forwarding`: a virtual machine or remote desktop.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_kind: Option<String>,
}

untype_core::swift_decodable!(ReleaseLatencyFocusedInput {
    attempted: decode_required = "attempted",
    ok: decode_optional = "ok",
    method: decode_optional = "method",
    code: decode_optional = "code",
    accessibility_trusted: decode_optional = "accessibility_trusted",
    focused_element_available: decode_optional = "focused_element_available",
    target_role: decode_optional = "target_role",
    target_subrole: decode_optional = "target_subrole",
    target_kind: decode_optional = "target_kind",
});

impl ReleaseLatencyFocusedInput {
    pub fn not_attempted() -> Self {
        Self::default()
    }

    /// Swift `from(_:)`.
    pub fn from_result(result: &FocusedInputDeliveryResult) -> Self {
        Self {
            attempted: true,
            ok: Some(result.ok),
            method: result.method.clone(),
            code: result.code.clone(),
            accessibility_trusted: result.accessibility_trusted,
            focused_element_available: result.focused_element_available,
            target_role: result.target_role.clone(),
            target_subrole: result.target_subrole.clone(),
            target_kind: result.target_kind.clone(),
        }
    }

    /// Swift `failure(error:)`.
    pub fn failure(error: &anyhow::Error) -> Self {
        let code = error
            .downcast_ref::<FocusedInputDeliveryError>()
            .and_then(|error| error.code.clone())
            .unwrap_or_else(|| "focused_input_failed".to_string());
        Self { attempted: true, ok: Some(false), code: Some(code), ..Self::default() }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProtocolSubmissionSummary {
    pub sections_processed: i64,
    pub operator_processing_ms: Option<f64>,
    pub refine_ms: Option<f64>,
    pub translate_ms: Option<f64>,
    pub ask_ms: Option<f64>,
    pub clipboard_ms: Option<f64>,
    pub focused_input_ms: Option<f64>,
    pub focused_input: Option<ReleaseLatencyFocusedInput>,
}

impl ProtocolSubmissionSummary {
    pub fn merge(&mut self, other: &Self) {
        self.sections_processed += other.sections_processed;
        self.operator_processing_ms = sum(self.operator_processing_ms, other.operator_processing_ms);
        self.refine_ms = sum(self.refine_ms, other.refine_ms);
        self.translate_ms = sum(self.translate_ms, other.translate_ms);
        self.ask_ms = sum(self.ask_ms, other.ask_ms);
        self.clipboard_ms = sum(self.clipboard_ms, other.clipboard_ms);
        self.focused_input_ms = sum(self.focused_input_ms, other.focused_input_ms);
        if let Some(focused_input) = &other.focused_input {
            self.focused_input = Some(focused_input.clone());
        }
    }
}

fn sum(lhs: Option<f64>, rhs: Option<f64>) -> Option<f64> {
    match (lhs, rhs) {
        (Some(lhs), Some(rhs)) => Some(lhs + rhs),
        (lhs, rhs) => lhs.or(rhs),
    }
}

/// Swift `releaseLatencyMilliseconds(from:)`: up to now.
pub fn release_latency_milliseconds(start: u64) -> f64 {
    release_latency_milliseconds_between(start, swift_compat::dispatch_uptime_nanoseconds())
}

/// Swift `releaseLatencyMilliseconds(from:to:)`. As there, an end before the
/// start stops the program.
pub fn release_latency_milliseconds_between(start: u64, end: u64) -> f64 {
    end.checked_sub(start).expect("the end is not before the start") as f64 / 1_000_000.0
}

/// Swift `releaseLatencyTimestamp(_:)`; its default is the present moment.
pub fn release_latency_timestamp(date: jiff::Timestamp) -> String {
    swift_compat::iso8601_internet_date_time_fractional(date)
}
