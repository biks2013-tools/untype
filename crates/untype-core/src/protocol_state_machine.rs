//! Port of Sources/UntypeCore/ProtocolStateMachine.swift

use std::sync::{Mutex, MutexGuard};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::protocol_marker_matcher::{
    MarkerDefinition, MarkerKind, consume_command_args, find_first_marker_from, marker_definitions,
    normalize_payload_whitespace, strip_markers_for_display,
};
use crate::resolved_config::{MarkerConfig, OperatorState, TranslationPolicy};
use crate::swift_compat;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OperatorKey {
    Refine,
    Translate,
    Clipboard,
    Input,
    /// The dictated text is a request to the model; its answer replaces the
    /// text (refine is skipped; translate sets the answer's language).
    Ask,
    /// Ask also sends the conversation so far (Ask only).
    Followup,
    /// The text selected in the active app is included in the request.
    Selection,
    /// Refine, translate and Ask use the alternative LLM instead of the
    /// primary one.
    Alternative,
    /// A screenshot of the active app's window is sent with the request
    /// (refine, translate and Ask) and copied to the clipboard.
    Screenshot,
    /// The text of the active app's window (also the part scrolled out of
    /// view) is sent with the request as reference.
    WindowText,
}

impl OperatorKey {
    /// Swift `allCases`.
    pub const ALL_CASES: [Self; 10] = [
        Self::Refine,
        Self::Translate,
        Self::Clipboard,
        Self::Input,
        Self::Ask,
        Self::Followup,
        Self::Selection,
        Self::Alternative,
        Self::Screenshot,
        Self::WindowText,
    ];

    /// The experimental operators: offered only while the user has switched
    /// experimental operators on.
    pub const EXPERIMENTAL: [Self; 4] = [Self::Followup, Self::Selection, Self::Screenshot, Self::WindowText];

    /// Swift `rawValue`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Refine => "refine",
            Self::Translate => "translate",
            Self::Clipboard => "clipboard",
            Self::Input => "input",
            Self::Ask => "ask",
            Self::Followup => "followup",
            Self::Selection => "selection",
            Self::Alternative => "alternative",
            Self::Screenshot => "screenshot",
            Self::WindowText => "windowtext",
        }
    }

    /// Swift `OperatorKey(rawValue:)`.
    pub fn from_raw(raw_value: &str) -> Option<Self> {
        Self::ALL_CASES.into_iter().find(|case| case.as_str() == raw_value)
    }

    pub fn is_experimental(self) -> bool {
        Self::EXPERIMENTAL.contains(&self)
    }
}

/// Swift `Codable` of an enum with raw values: the raw value.
macro_rules! codable_raw_value {
    ($name:ident) => {
        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(self.as_str())
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let raw_value = String::deserialize(deserializer)?;
                Self::from_raw(&raw_value).ok_or_else(|| {
                    serde::de::Error::custom(format!(
                        "Cannot initialize {} from invalid String value {raw_value}",
                        stringify!($name)
                    ))
                })
            }
        }
    };
}

codable_raw_value!(OperatorKey);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtocolSettingsSnapshot {
    pub operators: OperatorState,
    pub translation_policy: TranslationPolicy,
}

impl ProtocolSettingsSnapshot {
    pub fn new(operators: OperatorState, translation_policy: TranslationPolicy) -> Self {
        Self { operators, translation_policy }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProtocolStatusReport {
    pub operators: OperatorState,
    pub translation_policy: TranslationPolicy,
    pub pending_section: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProtocolAction {
    StateChanged { key: OperatorKey, value: bool, target_policy: Option<TranslationPolicy> },
    StatusReported(ProtocolStatusReport),
    SectionSubmitted { section_id: String, raw_text: String, operators: Vec<OperatorKey> },
    SectionCancelled { section_id: String, reason: SectionCancelReason },
    Warning { message: String },
    SectionEmpty,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SectionCancelReason {
    SpokenCancel,
    Shutdown,
}

impl SectionCancelReason {
    /// Swift `rawValue`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SpokenCancel => "spoken_cancel",
            Self::Shutdown => "shutdown",
        }
    }

    /// Swift `SectionCancelReason(rawValue:)`.
    pub fn from_raw(raw_value: &str) -> Option<Self> {
        [Self::SpokenCancel, Self::Shutdown].into_iter().find(|case| case.as_str() == raw_value)
    }
}

codable_raw_value!(SectionCancelReason);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StateMachineResult {
    pub visible_text: String,
    pub actions: Vec<ProtocolAction>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DrainForShutdownOptions {
    pub submit_pending: bool,
}

impl DrainForShutdownOptions {
    pub fn new(submit_pending: bool) -> Self {
        Self { submit_pending }
    }
}

pub struct VoiceCommandStateMachine {
    marker_definitions_list: Vec<MarkerDefinition>,
    translation_policy: TranslationPolicy,
    state: Mutex<MachineState>,
}

/// The `private var`s of the Swift class.
struct MachineState {
    operator_state: OperatorState,
    buffer: String,
    literal_next_pending: bool,
    section_counter: i64,
    current_section_id: Option<String>,
}

impl VoiceCommandStateMachine {
    pub fn new(markers: &MarkerConfig, initial_operators: OperatorState, translation_policy: TranslationPolicy) -> Self {
        Self {
            marker_definitions_list: marker_definitions(markers),
            translation_policy,
            state: Mutex::new(MachineState {
                operator_state: initial_operators,
                buffer: String::new(),
                literal_next_pending: false,
                section_counter: 0,
                current_section_id: None,
            }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, MachineState> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn state(&self) -> OperatorState {
        self.lock().operator_state
    }

    pub fn settings_snapshot(&self) -> ProtocolSettingsSnapshot {
        ProtocolSettingsSnapshot::new(self.state(), self.translation_policy)
    }

    pub fn status_report(&self) -> ProtocolStatusReport {
        let state = self.lock();
        state.status_report(&state.buffer, self.translation_policy)
    }

    pub fn definitions(&self) -> &[MarkerDefinition] {
        &self.marker_definitions_list
    }

    pub fn toggle_operator(&self, operator_key: OperatorKey) -> ProtocolAction {
        let mut state = self.lock();
        let enabled = !state.operator_state.value(operator_key);
        state.set_operator(operator_key, enabled, self.translation_policy)
    }

    pub fn set_operator(&self, operator_key: OperatorKey, enabled: bool) -> ProtocolAction {
        self.lock().set_operator(operator_key, enabled, self.translation_policy)
    }

    pub fn process_final(&self, text: &str) -> StateMachineResult {
        let definitions = &self.marker_definitions_list;
        let mut state = self.lock();
        let state = &mut *state;
        let visible_text = strip_markers_for_display(text, definitions);
        state.append_to_buffer(text);

        let mut actions: Vec<ProtocolAction> = Vec::new();
        let mut search_start = 0;

        while search_start <= state.buffer.len() {
            let Some(found) = find_first_marker_from(&state.buffer, definitions, search_start) else {
                break;
            };

            if state.literal_next_pending && found.kind != MarkerKind::LiteralNext {
                state.literal_next_pending = false;
                search_start = found.end;
                continue;
            }

            match found.kind {
                MarkerKind::LiteralNext => {
                    state.buffer.replace_range(found.start..found.end, " ");
                    state.literal_next_pending = true;
                    search_start = found.start;
                }
                MarkerKind::StateCommand => {
                    let consumed = consume_command_args(&state.buffer, found.end);
                    let mut next_buffer = state.buffer.clone();
                    next_buffer.replace_range(found.start..consumed.end, " ");
                    let action = state.apply_command(
                        consumed.operator_name.as_deref(),
                        consumed.value.as_deref(),
                        &next_buffer,
                        self.translation_policy,
                    );
                    actions.push(action);
                    state.buffer = next_buffer;
                    search_start = found.start;
                }
                MarkerKind::SectionEnd => {
                    let raw_text = normalize_payload_whitespace(&state.buffer[..found.start]);
                    let after = normalize_payload_whitespace(&state.buffer[found.end..]);
                    if raw_text.is_empty() {
                        actions.push(ProtocolAction::SectionEmpty);
                        state.current_section_id = None;
                    } else {
                        actions.push(ProtocolAction::SectionSubmitted {
                            section_id: state.take_section_id(),
                            raw_text,
                            operators: state.active_operators(),
                        });
                    }
                    state.buffer = after;
                    if !state.buffer.is_empty() {
                        state.ensure_section_id();
                    }
                    search_start = 0;
                }
                MarkerKind::SectionCancel => {
                    let raw_text = normalize_payload_whitespace(&state.buffer[..found.start]);
                    let after = normalize_payload_whitespace(&state.buffer[found.end..]);
                    if !raw_text.is_empty() {
                        actions.push(ProtocolAction::SectionCancelled {
                            section_id: state.take_section_id(),
                            reason: SectionCancelReason::SpokenCancel,
                        });
                    }
                    state.current_section_id = None;
                    state.buffer = after;
                    if !state.buffer.is_empty() {
                        state.ensure_section_id();
                    }
                    search_start = 0;
                }
            }
        }

        StateMachineResult { visible_text, actions }
    }

    /// Swift `drainForShutdown(options:)`; its default is
    /// `DrainForShutdownOptions::default()`.
    pub fn drain_for_shutdown(&self, options: DrainForShutdownOptions) -> Vec<ProtocolAction> {
        let mut state = self.lock();
        let raw_text = normalize_payload_whitespace(&state.buffer);
        if raw_text.is_empty() {
            return Vec::new();
        }
        let section_id = state.take_section_id();
        state.buffer.clear();
        if options.submit_pending {
            return vec![ProtocolAction::SectionSubmitted { section_id, raw_text, operators: state.active_operators() }];
        }
        vec![ProtocolAction::SectionCancelled { section_id, reason: SectionCancelReason::Shutdown }]
    }

    pub fn active_operator_keys(&self) -> Vec<OperatorKey> {
        self.lock().active_operators()
    }

    /// A section id for a section that does not come from the buffer.
    pub fn make_section_id(&self) -> String {
        self.lock().next_section_id()
    }
}

/// The private methods of the Swift class.
impl MachineState {
    fn set_operator(
        &mut self,
        operator_key: OperatorKey,
        enabled: bool,
        translation_policy: TranslationPolicy,
    ) -> ProtocolAction {
        self.operator_state = self.operator_state.setting(operator_key, enabled);
        ProtocolAction::StateChanged {
            key: operator_key,
            value: enabled,
            target_policy: (operator_key == OperatorKey::Translate).then_some(translation_policy),
        }
    }

    fn append_to_buffer(&mut self, text: &str) {
        if swift_compat::trim_whitespaces_and_newlines(text).is_empty() {
            return;
        }
        self.buffer = if self.buffer.is_empty() {
            normalize_payload_whitespace(text)
        } else {
            normalize_payload_whitespace(&format!("{} {text}", self.buffer))
        };
        self.ensure_section_id();
    }

    fn ensure_section_id(&mut self) {
        if self.current_section_id.is_none() {
            self.current_section_id = Some(self.next_section_id());
        }
    }

    /// Swift `currentSectionId ?? nextSectionId()`, after which the section
    /// is over (`currentSectionId = nil`).
    fn take_section_id(&mut self) -> String {
        match self.current_section_id.take() {
            Some(section_id) => section_id,
            None => self.next_section_id(),
        }
    }

    fn next_section_id(&mut self) -> String {
        self.section_counter += 1;
        format!("sec_{:06}", self.section_counter)
    }

    fn apply_command(
        &mut self,
        operator_raw: Option<&str>,
        value_raw: Option<&str>,
        next_buffer: &str,
        translation_policy: TranslationPolicy,
    ) -> ProtocolAction {
        let operator_name = operator_raw.map(swift_compat::lowercased);
        let value = value_raw.map(swift_compat::lowercased);

        if operator_name.as_deref() == Some("status") {
            if let Some(value_raw) = value_raw {
                return ProtocolAction::Warning {
                    message: format!("Unknown protocol value for status: {value_raw}. Expected no value."),
                };
            }
            return ProtocolAction::StatusReported(self.status_report(next_buffer, translation_policy));
        }

        let known = operator_name.and_then(|name| OperatorKey::from_raw(&name).map(|key| (name, key)));
        let Some((operator_name, operator_key)) = known else {
            return ProtocolAction::Warning {
                message: format!("Unknown protocol operator: {}.", operator_raw.unwrap_or("<missing>")),
            };
        };

        if let Some(value) = &value
            && value != "on"
            && value != "off"
        {
            return ProtocolAction::Warning {
                message: format!(
                    "Unknown protocol value for {operator_name}: {}. Expected on or off.",
                    value_raw.unwrap_or("<missing>")
                ),
            };
        }

        self.set_operator(operator_key, value.is_none_or(|value| value == "on"), translation_policy)
    }

    fn active_operators(&self) -> Vec<OperatorKey> {
        OperatorKey::ALL_CASES.into_iter().filter(|key| self.operator_state.value(*key)).collect()
    }

    fn status_report(&self, report_buffer: &str, translation_policy: TranslationPolicy) -> ProtocolStatusReport {
        ProtocolStatusReport {
            operators: self.operator_state,
            translation_policy,
            pending_section: !normalize_payload_whitespace(report_buffer).is_empty(),
        }
    }
}

/// The keys of Swift's `extension OperatorState: Codable`: the three first
/// ones are required, the others are off when missing.
#[derive(Serialize, Deserialize)]
struct OperatorStateCoding {
    refine: bool,
    translate: bool,
    clipboard: bool,
    input: Option<bool>,
    ask: Option<bool>,
    followup: Option<bool>,
    selection: Option<bool>,
    alternative: Option<bool>,
    screenshot: Option<bool>,
    #[serde(rename = "windowText")]
    window_text: Option<bool>,
}

impl Serialize for OperatorState {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        OperatorStateCoding {
            refine: self.refine,
            translate: self.translate,
            clipboard: self.clipboard,
            input: Some(self.input),
            ask: Some(self.ask),
            followup: Some(self.followup),
            selection: Some(self.selection),
            alternative: Some(self.alternative),
            screenshot: Some(self.screenshot),
            window_text: Some(self.window_text),
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for OperatorState {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let coded = OperatorStateCoding::deserialize(deserializer)?;
        Ok(Self {
            refine: coded.refine,
            translate: coded.translate,
            clipboard: coded.clipboard,
            input: coded.input.unwrap_or(false),
            ask: coded.ask.unwrap_or(false),
            followup: coded.followup.unwrap_or(false),
            selection: coded.selection.unwrap_or(false),
            alternative: coded.alternative.unwrap_or(false),
            screenshot: coded.screenshot.unwrap_or(false),
            window_text: coded.window_text.unwrap_or(false),
        })
    }
}

impl OperatorState {
    /// Swift `value(for:)`.
    pub fn value(&self, key: OperatorKey) -> bool {
        match key {
            OperatorKey::Refine => self.refine,
            OperatorKey::Translate => self.translate,
            OperatorKey::Clipboard => self.clipboard,
            OperatorKey::Input => self.input,
            OperatorKey::Ask => self.ask,
            OperatorKey::Followup => self.followup,
            OperatorKey::Selection => self.selection,
            OperatorKey::Alternative => self.alternative,
            OperatorKey::Screenshot => self.screenshot,
            OperatorKey::WindowText => self.window_text,
        }
    }

    /// Swift `setting(_:to:)`.
    pub fn setting(&self, key: OperatorKey, value: bool) -> Self {
        let mut changed = *self;
        match key {
            OperatorKey::Refine => changed.refine = value,
            OperatorKey::Translate => changed.translate = value,
            OperatorKey::Clipboard => changed.clipboard = value,
            OperatorKey::Input => changed.input = value,
            OperatorKey::Ask => changed.ask = value,
            OperatorKey::Followup => changed.followup = value,
            OperatorKey::Selection => changed.selection = value,
            OperatorKey::Alternative => changed.alternative = value,
            OperatorKey::Screenshot => changed.screenshot = value,
            OperatorKey::WindowText => changed.window_text = value,
        }
        changed
    }
}

codable_raw_value!(TranslationPolicy);
