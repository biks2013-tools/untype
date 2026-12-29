//! Port of Sources/UntypeCore/ProtocolSettingsStore.swift

use std::path::PathBuf;

use serde::Serialize;
use serde_json::Value;

use crate::protocol_state_machine::ProtocolSettingsSnapshot;
use crate::resolved_config::{OperatorState, ProtocolRuntimeConfig, ProtocolSettingSource, TranslationPolicy};
use crate::swift_compat::{self, DecodingError};
use crate::swift_json;
use crate::untype_error::UntypeError;
use crate::untype_home::untype_home_directory;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProtocolSettingsStoreOptions {
    pub tool_name: String,
    pub home: PathBuf,
}

impl Default for ProtocolSettingsStoreOptions {
    /// The defaults of the Swift initializer: the tool `untype`, the user's
    /// home folder.
    fn default() -> Self {
        Self { tool_name: "untype".to_string(), home: untype_home_directory() }
    }
}

impl ProtocolSettingsStoreOptions {
    pub fn new(tool_name: impl Into<String>, home: impl Into<PathBuf>) -> Self {
        Self { tool_name: tool_name.into(), home: home.into() }
    }
}

pub fn protocol_settings_path(options: &ProtocolSettingsStoreOptions) -> PathBuf {
    let path = swift_compat::appending_path_component(&options.home, ".tool-agents");
    let path = swift_compat::appending_path_component(&path, &options.tool_name);
    swift_compat::appending_path_component(&path, "state.json")
}

pub fn load_persisted_protocol_settings(
    options: &ProtocolSettingsStoreOptions,
) -> Result<Option<ProtocolSettingsSnapshot>, UntypeError> {
    let path = protocol_settings_path(options);
    if !swift_compat::file_exists(&path) {
        return Ok(None);
    }

    let path_text = swift_compat::path_string(&path);
    let data = swift_compat::read_data(&path).map_err(|error| {
        UntypeError::invalid_configuration(format!("Failed to read protocol settings state at {path_text}: {error}"))
    })?;
    swift_compat::decode_json(&data).and_then(|json| decode_state_file(&json)).map(Some).map_err(|error| {
        UntypeError::invalid_configuration(format!(
            "Invalid protocol settings state at {path_text}: {}. Delete or fix {path_text}.",
            error.debug_description()
        ))
    })
}

pub fn save_persisted_protocol_settings(
    settings: &ProtocolSettingsSnapshot,
    options: &ProtocolSettingsStoreOptions,
) -> Result<(), UntypeError> {
    let path = protocol_settings_path(options);
    let directory = swift_compat::deleting_last_path_component(&path);
    let written = (|| -> anyhow::Result<()> {
        swift_compat::create_directory(&directory, true, Some(0o700))?;
        swift_compat::set_posix_permissions(&directory, 0o700)?;

        let file = PersistedProtocolStateFile {
            version: 1,
            saved_at: swift_compat::iso8601_internet_date_time(jiff::Timestamp::now()),
            protocol: settings,
        };
        let mut output = swift_json::encode(&file, swift_json::Options::PRETTY_SORTED_KEYS)?;
        output.push('\n');
        swift_compat::write_string_atomically(&path, &output)?;
        swift_compat::set_posix_permissions(&path, 0o600)?;
        Ok(())
    })();
    written.map_err(|error| {
        UntypeError::invalid_configuration(format!(
            "Failed to write protocol settings state at {}: {}",
            swift_compat::path_string(&path),
            swift_compat::localized_description(&error)
        ))
    })
}

pub fn apply_persisted_protocol_settings(
    protocol_config: &ProtocolRuntimeConfig,
    persisted: Option<&ProtocolSettingsSnapshot>,
) -> ProtocolRuntimeConfig {
    let Some(persisted) = persisted else {
        return protocol_config.clone();
    };

    let sources = &protocol_config.setting_sources;
    let initial = &protocol_config.initial_operators;
    let saved = &persisted.operators;
    let pick = |source: ProtocolSettingSource, saved: bool, initial: bool| {
        if source == ProtocolSettingSource::Default { saved } else { initial }
    };
    let operators = OperatorState {
        refine: pick(sources.refine, saved.refine, initial.refine),
        translate: pick(sources.translate, saved.translate, initial.translate),
        clipboard: pick(sources.clipboard, saved.clipboard, initial.clipboard),
        input: pick(sources.input, saved.input, initial.input),
        ask: pick(sources.ask, saved.ask, initial.ask),
        followup: pick(sources.followup, saved.followup, initial.followup),
        selection: pick(sources.selection, saved.selection, initial.selection),
        alternative: pick(sources.alternative, saved.alternative, initial.alternative),
        screenshot: pick(sources.screenshot, saved.screenshot, initial.screenshot),
        window_text: pick(sources.window_text, saved.window_text, initial.window_text),
    };

    let translation_policy = if sources.translation_policy == ProtocolSettingSource::Default {
        persisted.translation_policy
    } else {
        protocol_config.translation_policy
    };

    ProtocolRuntimeConfig { initial_operators: operators, translation_policy, ..protocol_config.clone() }
}

#[derive(Serialize)]
struct PersistedProtocolStateFile<'a> {
    version: i64,
    saved_at: String,
    protocol: &'a ProtocolSettingsSnapshot,
}

/// Swift `PersistedProtocolStateFile.init(from:)`, down to the snapshot: the
/// checks in Swift's order, with `JSONDecoder`'s words.
fn decode_state_file(json: &Value) -> Result<ProtocolSettingsSnapshot, DecodingError> {
    let container = swift_compat::decode_keyed_container(json)?;
    let version = swift_compat::decode_int(swift_compat::decode_member(container, "version")?)?;
    if version != 1 {
        return Err(DecodingError::DataCorrupted("version must be 1".to_string()));
    }
    let saved_at = swift_compat::decode_string(swift_compat::decode_member(container, "saved_at")?)?;
    if swift_compat::trim_whitespaces_and_newlines(saved_at).is_empty() {
        return Err(DecodingError::DataCorrupted("saved_at must be a non-empty string".to_string()));
    }
    let snapshot = swift_compat::decode_keyed_container(swift_compat::decode_member(container, "protocol")?)?;
    let operators = decode_operators(swift_compat::decode_member(snapshot, "operators")?)?;
    let raw_policy = swift_compat::decode_string(swift_compat::decode_member(snapshot, "translation_policy")?)?;
    let translation_policy = TranslationPolicy::from_raw(raw_policy).ok_or_else(|| {
        DecodingError::DataCorrupted(format!("Cannot initialize TranslationPolicy from invalid String value {raw_policy}"))
    })?;
    Ok(ProtocolSettingsSnapshot::new(operators, translation_policy))
}

/// Swift `OperatorState.init(from:)`.
fn decode_operators(json: &Value) -> Result<OperatorState, DecodingError> {
    let container = swift_compat::decode_keyed_container(json)?;
    let required = |key: &str| swift_compat::decode_bool(swift_compat::decode_member(container, key)?);
    let optional = |key: &str| {
        swift_compat::decode_member_if_present(container, key).map_or(Ok(false), swift_compat::decode_bool)
    };
    Ok(OperatorState {
        refine: required("refine")?,
        translate: required("translate")?,
        clipboard: required("clipboard")?,
        input: optional("input")?,
        ask: optional("ask")?,
        followup: optional("followup")?,
        selection: optional("selection")?,
        alternative: optional("alternative")?,
        screenshot: optional("screenshot")?,
        window_text: optional("windowText")?,
    })
}
