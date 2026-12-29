//! Port of Sources/UntypeCore/ProtocolJsonlWriter.swift

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use crate::protocol_state_machine::{OperatorKey, ProtocolStatusReport, SectionCancelReason};
use crate::resolved_config::{OperatorState, TranslationPolicy};
use crate::stream_writer::TextOutput;
use crate::swift_json;
use crate::untype_error::UntypeError;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProtocolLanguage {
    Greek,
    English,
}

impl ProtocolLanguage {
    /// Swift `rawValue`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Greek => "el",
            Self::English => "en",
        }
    }

    /// Swift `ProtocolLanguage(rawValue:)`.
    pub fn from_raw(raw_value: &str) -> Option<Self> {
        [Self::Greek, Self::English].into_iter().find(|case| case.as_str() == raw_value)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProtocolEvent {
    SessionStarted,
    SessionEnded { reason: String },
    StateChanged { key: OperatorKey, value: bool, target_policy: Option<TranslationPolicy> },
    StatusReported(ProtocolStatusReport),
    SectionSubmitted { section_id: String, raw_text: String },
    SectionProcessed {
        section_id: String,
        operators: Vec<OperatorKey>,
        raw_text: String,
        refined_text: Option<String>,
        source_language: Option<ProtocolLanguage>,
        target_language: Option<ProtocolLanguage>,
        output_text: String,
    },
    StreamingProgress { section_id: String, accumulated_text: String },
    ClipboardCopied { section_id: String },
    InputSent { section_id: String },
    SectionCancelled { section_id: String, reason: SectionCancelReason },
    Warning { message: String },
}

pub struct JsonlProtocolWriter {
    output: Arc<dyn TextOutput>,
    state: Mutex<WriterState>,
}

struct WriterState {
    seq: i64,
    ended: bool,
}

impl JsonlProtocolWriter {
    pub fn new(output: Arc<dyn TextOutput>) -> Self {
        Self { output, state: Mutex::new(WriterState { seq: 0, ended: false }) }
    }

    /// PORT-NOTE: Swift declares `throws`; an event holds only text, numbers
    /// and flags, which always encode, so no error is ever returned.
    pub fn write(&self, event: &ProtocolEvent) -> Result<(), UntypeError> {
        // The lock is held while writing, so lines come out in `seq` order.
        let mut state = self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if state.ended {
            return Ok(());
        }
        state.seq += 1;
        let mut object = event.json_object();
        object["seq"] = json!(state.seq);
        let line = swift_json::serialize(&object, swift_json::Options::SORTED_KEYS_WITHOUT_ESCAPING_SLASHES);
        self.output.write(&(line + "\n"));
        Ok(())
    }

    pub fn end(&self) {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).ended = true;
    }
}

impl ProtocolEvent {
    fn json_object(&self) -> Value {
        match self {
            Self::SessionStarted => json!({
                "type": "session.started",
                "protocol": "untype.voice-agent.v1"
            }),
            Self::SessionEnded { reason } => json!({
                "type": "session.ended",
                "reason": reason
            }),
            Self::StateChanged { key, value, target_policy } => {
                let mut object = json!({
                    "type": "state.changed",
                    "key": key.as_str(),
                    "value": value
                });
                if let Some(target_policy) = target_policy {
                    object["target_policy"] = json!(target_policy.as_str());
                }
                object
            }
            Self::StatusReported(report) => json!({
                "type": "status.reported",
                "operators": operators_json_object(&report.operators),
                "translation_policy": report.translation_policy.as_str(),
                "pending_section": report.pending_section
            }),
            Self::SectionSubmitted { section_id, raw_text } => json!({
                "type": "section.submitted",
                "section_id": section_id,
                "raw_text": raw_text
            }),
            Self::SectionProcessed {
                section_id,
                operators,
                raw_text,
                refined_text,
                source_language,
                target_language,
                output_text,
            } => {
                let mut object = json!({
                    "type": "section.processed",
                    "section_id": section_id,
                    "operators": operators.iter().map(|key| key.as_str()).collect::<Vec<_>>(),
                    "raw_text": raw_text,
                    "output_text": output_text
                });
                if let Some(refined_text) = refined_text {
                    object["refined_text"] = json!(refined_text);
                }
                if let Some(source_language) = source_language {
                    object["source_language"] = json!(source_language.as_str());
                }
                if let Some(target_language) = target_language {
                    object["target_language"] = json!(target_language.as_str());
                }
                object
            }
            Self::StreamingProgress { section_id, accumulated_text } => json!({
                "type": "streaming.progress",
                "section_id": section_id,
                "accumulated_text": accumulated_text
            }),
            Self::ClipboardCopied { section_id } => json!({
                "type": "clipboard.copied",
                "section_id": section_id
            }),
            Self::InputSent { section_id } => json!({
                "type": "input.sent",
                "section_id": section_id
            }),
            Self::SectionCancelled { section_id, reason } => json!({
                "type": "section.cancelled",
                "section_id": section_id,
                "reason": reason.as_str()
            }),
            Self::Warning { message } => json!({
                "type": "protocol.warning",
                "message": message
            }),
        }
    }
}

/// Swift: `private extension OperatorState { var jsonObject }`. The last key
/// is `windowtext` here and `windowText` in the settings file.
fn operators_json_object(operators: &OperatorState) -> Value {
    json!({
        "refine": operators.refine,
        "translate": operators.translate,
        "clipboard": operators.clipboard,
        "input": operators.input,
        "ask": operators.ask,
        "followup": operators.followup,
        "selection": operators.selection,
        "alternative": operators.alternative,
        "screenshot": operators.screenshot,
        "windowtext": operators.window_text
    })
}
