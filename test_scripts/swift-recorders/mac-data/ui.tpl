//! Port of Sources/UntypeMac/UntypeUISettings.swift

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use objc2_foundation::NSString;
use serde::Serialize;
use untype_core::config_resolver::ConfigResolver;
use untype_core::env_chain::{EnvChain, EnvSource};
use untype_core::meeting_transcript::MeetingTranscriptLanguage;
use untype_core::protocol_settings_store::{
    ProtocolSettingsStoreOptions, apply_persisted_protocol_settings, load_persisted_protocol_settings,
};
use untype_core::protocol_state_machine::OperatorKey;
use untype_core::resolved_config::{InteractionMode, LLMProvider, STTProvider, TranslationPolicy};
use untype_core::soniox_balance::BalanceAlertPreferences;
use untype_core::swift_compat::{self, DecodingError, JSONDecodable as _, decode_optional, decode_required};
use untype_core::swift_json;
use untype_core::transcription_session_types::AudioActivitySnapshot;
use untype_core::untype_error::UntypeError;
use untype_core::untype_home::untype_home_directory;
use untype_core::voice_filter::VoiceFilterPreferences;

use crate::hands_free_punctuation::HandsFreePreferences;
use crate::mac_os_permission_status::UntypePermissionStatus;
use crate::meeting_audio::{MeetingAudioLayout, MeetingAudioSettings, MeetingAudioSources};
use crate::selection_hotkey::PushToActPreferences;
use crate::untype_turn_context::SelectionRole;

@@SETTINGS@@

@@SETTINGSDEC@@

impl Default for UntypeUISettings {
    /// Swift `UntypeUISettings.default`.
    fn default() -> Self {
        Self {
@@DEFAULT@@
        }
    }
}

impl UntypeUISettings {
    /// The overlay's operator letters, in chip order.
    pub const OPERATOR_LETTERS: [&'static str; 10] = ["R", "T", "A", "F", "S", "L", "W", "X", "C", "I"];

    /// Known letters only, upper case, in chip order, once each.
    #[doc(hidden)]
    pub fn normalize_pinned_operators(letters: &[String]) -> Result<Vec<String>, UntypeError> {
        let wanted: HashSet<String> = letters.iter().map(|letter| letter.to_uppercase()).collect();
        let unknown = wanted
            .iter()
            .filter(|letter| !Self::OPERATOR_LETTERS.contains(&letter.as_str()))
            .min_by(|left, right| swift_compat::compare_strings(left, right));
        if let Some(unknown) = unknown {
            return Err(UntypeError::invalid_configuration(format!(
                "Unknown operator in pinnedOperators: {unknown}. Use {}.",
                Self::OPERATOR_LETTERS.join(", ")
            )));
        }
        Ok(Self::OPERATOR_LETTERS.into_iter().filter(|letter| wanted.contains(*letter)).map(str::to_string).collect())
    }

    pub const DEFAULT_SELECTION_HOTKEY: &'static str = "Control+Option+`";

    pub fn normalized(&self) -> Result<Self, UntypeError> {
        let provider = normalize_provider(&self.provider)?;
        let languages = normalize_languages(&self.languages)?;
        let protocol_mode = normalize_protocol_mode(&self.protocol_mode)?;
        let translation_policy = normalize_translation_policy(&self.translation_policy)?;
        let llm_provider = normalize_llm_provider(&self.llm_provider)?;
        // A model its provider has replaced gives way to the successor.
        let model = STTProvider::current_model(&normalize_non_empty(&self.model, "model")?);
        let llm_model = normalize_non_empty(&self.llm_model, "llmModel")?;
        let hotkey = normalize_hotkey(&self.hotkey)?;
        let selection_hotkey = normalize_hotkey(&self.selection_hotkey)?;
        if self.selection_hotkey_enabled
            && swift_compat::strings_equal(&hotkey_identity(&selection_hotkey), &hotkey_identity(&hotkey))
        {
            return Err(UntypeError::invalid_configuration(format!(
                "selectionHotkey must differ from the push-to-talk hotkey ({hotkey})."
            )));
        }
        let selected_monitor_tab = normalize_monitor_tab(&self.selected_monitor_tab)?;
        if !(8_000..=48_000).contains(&self.sample_rate) {
            return Err(UntypeError::invalid_configuration(format!(
                "sampleRate must be an integer between 8000 and 48000. Got: {}.",
                self.sample_rate
            )));
        }
        // A NaN is refused too, as by Swift's `guard windowWidth >= 860`.
        if self.window_width.is_nan() || self.window_width < 860.0 {
            return Err(UntypeError::invalid_configuration(format!(
                "windowWidth must be at least 860. Got: {}.",
                swift_compat::double_description(self.window_width)
            )));
        }
        if self.window_height.is_nan() || self.window_height < 620.0 {
            return Err(UntypeError::invalid_configuration(format!(
                "windowHeight must be at least 620. Got: {}.",
                swift_compat::double_description(self.window_height)
            )));
        }

        let mut next = self.clone();
        next.provider = provider;
        next.model = model;
        next.languages = languages;
        next.protocol_mode = protocol_mode;
        next.translation_policy = translation_policy;
        next.llm_provider = llm_provider;
        next.llm_model = llm_model;
        next.hotkey = hotkey;
        next.selection_hotkey = selection_hotkey;
        next.selected_monitor_tab = selected_monitor_tab;
        next.selected_events_filter = normalize_events_filter(&self.selected_events_filter)?;
        next.appearance = normalize_appearance(&self.appearance)?;
        next.selection_role = normalize_selection_role(&self.selection_role)?;
        next.per_turn_operators = normalize_per_turn_operators(&self.per_turn_operators)?;
        next.pinned_operators = Self::normalize_pinned_operators(&self.pinned_operators)?;
        let alt_provider = swift_compat::trim_whitespaces_and_newlines(&self.alt_llm_provider);
        next.alt_llm_provider =
            if alt_provider.is_empty() { String::new() } else { normalize_llm_provider(alt_provider)? };
        next.alt_llm_model = swift_compat::trim_whitespaces_and_newlines(&self.alt_llm_model).to_string();
        let alt2_provider = swift_compat::trim_whitespaces_and_newlines(&self.alt2_llm_provider);
        next.alt2_llm_provider =
            if alt2_provider.is_empty() { String::new() } else { normalize_llm_provider(alt2_provider)? };
        next.alt2_llm_model = swift_compat::trim_whitespaces_and_newlines(&self.alt2_llm_model).to_string();
        next.api_key_name = stt_provider(&next.provider)?.api_key_env_name().to_string();
        next.api_key_status = non_empty_status(&self.api_key_status, "unknown");
        next.expiry_status = non_empty_status(&self.expiry_status, "not set");
        next.storage_status = non_empty_status(&self.storage_status, "resolved config");
        next.input_status = if self.focused_input { "Ready" } else { "Off" }.to_string();
        next.microphone_status = non_empty_status(&self.microphone_status, "unknown");
        next.accessibility_status = non_empty_status(&self.accessibility_status, "unknown");
        if !self.experimental_operators {
            next.followup = false;
            next.selection = false;
            next.screenshot = false;
            next.window_text = false;
        }
        Ok(next)
    }

    pub fn merged(&self, patch: &UntypeUISettingsPatch) -> Result<Self, UntypeError> {
        let mut next = self.clone();
        macro_rules! take {
            ($($field:ident),+ $(,)?) => {
                $(if let Some(value) = &patch.$field {
                    next.$field = value.clone();
                })+
            };
        }
        take!(
@@PLAIN@@
        );
        if patch.reset_overlay_position == Some(true) {
            next.overlay_position = None;
        } else if let Some(overlay_position) = patch.overlay_position {
            next.overlay_position = Some(overlay_position);
        }
        if let Some(push_to_act) = &patch.push_to_act {
            next.push_to_act = Some(push_to_act.clone());
        }
        next.normalized()
    }

    pub fn session_arguments(&self) -> Result<Vec<String>, UntypeError> {
        let normalized = self.normalized()?;
        let on_off = |value: bool| if value { "on" } else { "off" };
        let sample_rate = normalized.sample_rate.to_string();
        let mut args: Vec<&str> = vec![
            "--stt-provider",
            &normalized.provider,
            "--model",
            &normalized.model,
            "--sample-rate",
            &sample_rate,
            if normalized.quick_close { "--quick-close" } else { "--no-quick-close" },
            if normalized.endpoint_detection { "--endpoint-detection" } else { "--no-endpoint-detection" },
            "--interaction-mode",
            &normalized.protocol_mode,
            "--refine-default",
            on_off(normalized.refine),
            "--translate-default",
            on_off(normalized.translate),
            "--clipboard-default",
            on_off(normalized.clipboard),
            "--input-default",
            on_off(normalized.focused_input),
            "--ask-default",
            on_off(normalized.ask),
            "--followup-default",
            on_off(normalized.followup),
            "--selection-default",
            on_off(normalized.selection),
            "--alternative-default",
            on_off(normalized.alternative),
            "--screenshot-default",
            on_off(normalized.screenshot),
            "--windowtext-default",
            on_off(normalized.window_text),
            "--translation-policy",
            &normalized.translation_policy,
            if normalized.llm_enabled { "--refine" } else { "--no-refine" },
            if normalized.llm_streaming { "--llm-streaming" } else { "--no-llm-streaming" },
            if normalized.voice_commands { "--voice-commands" } else { "--no-voice-commands" },
            "--llm-provider",
            &normalized.llm_provider,
            "--llm-model",
            &normalized.llm_model,
        ];
        if !normalized.alt_llm_provider.is_empty() && !normalized.alt_llm_model.is_empty() {
            args.extend([
                "--alt-llm-provider",
                &normalized.alt_llm_provider,
                "--alt-llm-model",
                &normalized.alt_llm_model,
            ]);
        }
        if !normalized.alt2_llm_provider.is_empty() && !normalized.alt2_llm_model.is_empty() {
            args.extend([
                "--alt2-llm-provider",
                &normalized.alt2_llm_provider,
                "--alt2-llm-model",
                &normalized.alt2_llm_model,
            ]);
        }
        for language in &normalized.languages {
            args.extend(["--language", language]);
        }
        Ok(args.into_iter().map(str::to_string).collect())
    }

    /// Swift `refreshingCredentialStatus()` with every parameter at its
    /// default: the process's working folder, the untype home, the process
    /// environment, the permissions as they are.
    pub fn refreshing_credential_status(&self) -> Self {
        self.refreshing_credential_status_with(
            &current_directory(),
            &untype_home_directory(),
            &process_environment(),
            &UntypePermissionStatus::current,
        )
    }

    /// Swift `refreshingCredentialStatus(cwd:home:shell:permissionStatus:)`.
    pub fn refreshing_credential_status_with(
        &self,
        cwd: &Path,
        home: &Path,
        shell: &HashMap<String, String>,
        permission_status: &dyn Fn() -> UntypePermissionStatus,
    ) -> Self {
        let mut next = self.normalized().unwrap_or_else(|_| self.clone());
        let Ok(provider) = stt_provider(&next.provider) else {
            next.api_key_status = "unknown".to_string();
            return next;
        };
        let key_name = provider.api_key_env_name();
        let expiry_name = provider.api_key_expiry_env_name();
        next.api_key_name = key_name.to_string();
        match EnvChain::new(cwd, home, shell.clone()) {
            Ok(chain) => {
                if let Some(key) = chain.get(key_name) {
                    next.api_key_status = "configured".to_string();
                    next.storage_status = ui_source_label(key.source).to_string();
                } else {
                    next.api_key_status = "missing".to_string();
                    next.storage_status = "not found".to_string();
                }
                next.expiry_status =
                    chain.get(&expiry_name).map_or_else(|| "not set".to_string(), |expiry| expiry.value);
            }
            Err(error) => {
                next.api_key_status = "unknown".to_string();
                next.storage_status = error.to_string();
                next.expiry_status = "unknown".to_string();
            }
        }
        next.input_status = if next.focused_input { "Ready" } else { "Off" }.to_string();
        let permissions = permission_status();
        next.microphone_status = permissions.microphone;
        next.accessibility_status = permissions.accessibility;
        next
    }
}

/// The changes `UntypeUISettings::merged` applies; `None` leaves a setting
/// as it is. Build it with struct update syntax over `default()`.
@@PATCH@@

/// The overlay's bottom-left corner in global screen coordinates (points).
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct UntypeOverlayPosition {
    pub x: f64,
    pub y: f64,
}

untype_core::swift_decodable!(UntypeOverlayPosition { x: decode_required = "x", y: decode_required = "y" });

impl UntypeOverlayPosition {
    pub fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
}

impl UntypeUISettings {
    /// The hotkey monitor must NOT be reconfigured for unrelated settings
    /// changes: reconfiguration tears down the event tap / Carbon hotkey and
    /// resets the shared pressed state, which permanently swallows the release
    /// event of a push-to-talk key held during the change (e.g. an operator
    /// toggle while dictating).
    pub fn hotkey_monitor_configuration_changed(previous: &Self, next: &Self) -> bool {
        previous.hotkey != next.hotkey
            || previous.hotkey_enabled != next.hotkey_enabled
            || previous.selection_hotkey != next.selection_hotkey
            || previous.selection_hotkey_enabled != next.selection_hotkey_enabled
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UntypeUIControlAvailability {
    pub session_shaping_controls_enabled: bool,
    pub protocol_operator_controls_enabled: bool,
}

impl UntypeUIControlAvailability {
    pub fn new(is_session_active: bool) -> Self {
        Self { session_shaping_controls_enabled: !is_session_active, protocol_operator_controls_enabled: true }
    }
}

pub enum UntypeUIAudioStatusFormatter {}

impl UntypeUIAudioStatusFormatter {
    pub fn label(snapshot: &AudioActivitySnapshot) -> String {
        // PORT-NOTE: a peak that is not finite stops Swift; here it counts as 0.
        let percent = (snapshot.peak * 100.0).round() as i64;
        if snapshot.muted_by_gate {
            return format!("muted by push-to-talk {percent}%");
        }
        if percent <= 1 {
            return format!("silent {percent}%");
        }
        format!("active {percent}%")
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct UntypeUISettingsLoadResult {
    pub settings: UntypeUISettings,
    pub error_message: Option<String>,
}

impl UntypeUISettingsLoadResult {
    pub fn new(settings: UntypeUISettings, error_message: Option<String>) -> Self {
        Self { settings, error_message }
    }
}

/// The settings file `~/.tool-agents/untype/ui-state.json`, shared with the
/// Swift app.
pub enum UntypeUISettingsStore {}

impl UntypeUISettingsStore {
    /// Swift `path()`.
    pub fn path() -> PathBuf {
        Self::path_with(&untype_home_directory())
    }

    /// Swift `path(home:)`.
    pub fn path_with(home: &Path) -> PathBuf {
        [".tool-agents", "untype", "ui-state.json"]
            .iter()
            .fold(home.to_path_buf(), |path, component| swift_compat::appending_path_component(&path, component))
    }

    /// Swift `loadForUI()` with every parameter at its default.
    pub fn load_for_ui() -> UntypeUISettingsLoadResult {
        Self::load_for_ui_with(
            &current_directory(),
            &untype_home_directory(),
            &process_environment(),
            &UntypePermissionStatus::current,
        )
    }

    /// Swift `loadForUI(cwd:home:shell:permissionStatus:)`.
    pub fn load_for_ui_with(
        cwd: &Path,
        home: &Path,
        shell: &HashMap<String, String>,
        permission_status: &dyn Fn() -> UntypePermissionStatus,
    ) -> UntypeUISettingsLoadResult {
        let persisted = match Self::load_if_exists_with(home) {
            Ok(persisted) => persisted,
            Err(error) => {
                return UntypeUISettingsLoadResult::new(
                    UntypeUISettings::default().refreshing_credential_status_with(cwd, home, shell, permission_status),
                    Some(settings_diagnostic_line(&error)),
                );
            }
        };

        let argv = persisted.as_ref().and_then(|settings| settings.session_arguments().ok()).unwrap_or_default();
        let current = persisted.unwrap_or_default();
        let from_configuration = |validate_llm_provider_config: bool| {
            Self::settings_from_configuration(
                &argv,
                &current,
                cwd,
                home,
                shell,
                validate_llm_provider_config,
                permission_status,
            )
        };
        match from_configuration(true) {
            Ok(settings) => UntypeUISettingsLoadResult::new(settings, None),
            Err(strict_error) => {
                let settings = from_configuration(false).unwrap_or_else(|_| {
                    current.refreshing_credential_status_with(cwd, home, shell, permission_status)
                });
                UntypeUISettingsLoadResult::new(settings, Some(settings_diagnostic_line(&strict_error)))
            }
        }
    }

    /// Swift `loadIfExists()`.
    pub fn load_if_exists() -> Result<Option<UntypeUISettings>, UntypeError> {
        Self::load_if_exists_with(&untype_home_directory())
    }

    /// Swift `loadIfExists(home:)`.
    pub fn load_if_exists_with(home: &Path) -> Result<Option<UntypeUISettings>, UntypeError> {
        if !swift_compat::file_exists(&Self::path_with(home)) {
            return Ok(None);
        }
        Self::load_with(home).map(Some)
    }

    /// Swift `load()`.
    pub fn load() -> Result<UntypeUISettings, UntypeError> {
        Self::load_with(&untype_home_directory())
    }

    /// Swift `load(home:)`.
    pub fn load_with(home: &Path) -> Result<UntypeUISettings, UntypeError> {
        let url = Self::path_with(home);
        if !swift_compat::file_exists(&url) {
            return Ok(UntypeUISettings::default());
        }
        let path = swift_compat::path_string(&url);
        let failed_to_parse = |error: String| {
            UntypeError::invalid_configuration(format!("Failed to parse UI settings state at {path}: {error}"))
        };
        let data = swift_compat::read_data(&url).map_err(|error| failed_to_parse(error.to_string()))?;
        let file = swift_compat::decode_json(&data)
            .and_then(|json| PersistedUIStateFile::decode_json(&json))
            .map_err(|error| failed_to_parse(error.to_string()))?;
        if file.version != 1 {
            return Err(UntypeError::invalid_configuration(format!(
                "Invalid UI settings state at {path}: version must be 1. Delete or fix {path}."
            )));
        }
        let Some(settings) = file.settings else {
            if let Some(push_to_talk) = file.push_to_talk {
                return UntypeUISettings::default().merged(&UntypeUISettingsPatch {
                    hotkey_enabled: Some(push_to_talk.enabled),
                    hotkey: Some(push_to_talk.hotkey),
                    ..Default::default()
                });
            }
            return Err(UntypeError::invalid_configuration(format!(
                "Invalid UI settings state at {path}: settings or push_to_talk must be present. Delete or fix {path}."
            )));
        };
        settings.to_runtime_settings(&path)?.normalized()
    }

    /// Swift `save(_:)`.
    pub fn save(settings: &UntypeUISettings) -> Result<(), UntypeError> {
        Self::save_with(settings, &untype_home_directory())
    }

    /// Swift `save(_:home:)`.
    pub fn save_with(settings: &UntypeUISettings, home: &Path) -> Result<(), UntypeError> {
        let normalized = settings.normalized()?;
        let url = Self::path_with(home);
        let directory = swift_compat::deleting_last_path_component(&url);
        let written = (|| -> anyhow::Result<()> {
            swift_compat::create_directory(&directory, true, None)?;
            swift_compat::set_posix_permissions(&directory, 0o700)?;
            let file = PersistedUIStateFile {
                version: 1,
                saved_at: iso8601_now(),
                settings: Some(PersistedUISettings::new(&normalized)),
                push_to_talk: Some(PersistedPushToTalkSettings {
                    enabled: normalized.hotkey_enabled,
                    hotkey: normalized.hotkey.clone(),
                }),
            };
            swift_compat::check_encodable_doubles(
                [normalized.window_width, normalized.window_height]
                    .into_iter()
                    .chain(normalized.overlay_position.iter().flat_map(|position| [position.x, position.y]))
                    .chain(normalized.balance_alert.threshold_usd),
            )?;
            let mut data =
                swift_json::encode(&file, swift_json::Options::PRETTY_SORTED_KEYS_WITHOUT_ESCAPING_SLASHES)?;
            data.push('\n');
            swift_compat::write_atomically(&url, data.as_bytes())?;
            swift_compat::set_posix_permissions(&url, 0o600)?;
            Ok(())
        })();
        written.map_err(|error| {
            UntypeError::invalid_configuration(format!(
                "Failed to write UI settings state at {}: {}",
                swift_compat::path_string(&url),
                swift_compat::localized_description(&error)
            ))
        })
    }

    fn settings_from_configuration(
        argv: &[String],
        current: &UntypeUISettings,
        cwd: &Path,
        home: &Path,
        shell: &HashMap<String, String>,
        validate_llm_provider_config: bool,
        permission_status: &dyn Fn() -> UntypePermissionStatus,
    ) -> Result<UntypeUISettings, UntypeError> {
        let config = ConfigResolver::new(cwd, home, shell.clone())
            .with_require_protocol_output_for_hybrid(false)
            .with_validate_llm_provider_config(validate_llm_provider_config)
            .resolve(argv)?;
        let persisted_protocol = load_persisted_protocol_settings(&ProtocolSettingsStoreOptions::new("untype", home))?;
        let protocol_config =
            apply_persisted_protocol_settings(&config.protocol_config, persisted_protocol.as_ref());
        let operators = protocol_config.initial_operators;
        let slot = |configured: Option<&untype_core::resolved_config::LLMConfig>, provider: &str, model: &str| {
            configured.map_or_else(
                || (provider.to_string(), model.to_string()),
                |llm| (llm.provider.as_str().to_string(), llm.model.clone()),
            )
        };
        let (alt_llm_provider, alt_llm_model) =
            slot(config.alternative_llm.as_ref(), &current.alt_llm_provider, &current.alt_llm_model);
        let (alt2_llm_provider, alt2_llm_model) =
            slot(config.alternative_llm2.as_ref(), &current.alt2_llm_provider, &current.alt2_llm_model);
        let settings = UntypeUISettings {
            provider: config.stt_provider.as_str().to_string(),
            model: config.model,
            languages: config.languages,
            sample_rate: config.sample_rate,
            endpoint_detection: config.enable_endpoint_detection,
            quick_close: config.quick_close,
            protocol_mode: protocol_config.interaction_mode.as_str().to_string(),
            refine: operators.refine,
            translate: operators.translate,
            clipboard: operators.clipboard,
            focused_input: operators.input,
            ask: operators.ask,
            followup: operators.followup,
            selection: operators.selection,
            alternative: operators.alternative,
            screenshot: operators.screenshot,
            window_text: operators.window_text,
            translation_policy: protocol_config.translation_policy.as_str().to_string(),
            llm_enabled: config.llm.enabled,
            llm_provider: config.llm.provider.as_str().to_string(),
            llm_model: config.llm.model,
            llm_streaming: config.llm.streaming_enabled,
            voice_commands: protocol_config.markers.voice_commands_enabled,
            alt_llm_provider,
            alt_llm_model,
            alt2_llm_provider,
            alt2_llm_model,
            api_key_name: config.api_key_env_name,
            api_key_status: "configured".to_string(),
            expiry_status: config.api_key_expires_at.unwrap_or_else(|| "not set".to_string()),
            storage_status: ui_source_label(config.api_key_source).to_string(),
            input_status: if operators.input { "Ready" } else { "Off" }.to_string(),
            // Everything else stays as it is in `current`: the roles and
            // per-turn operators, permissions, hotkeys, window, overlay,
            // Push-to-Act, meeting and the other preferences.
            ..current.clone()
        };
        Ok(settings.normalized()?.refreshing_credential_status_with(cwd, home, shell, permission_status))
    }
}

/// `URL(fileURLWithPath: FileManager.default.currentDirectoryPath)`.
fn current_directory() -> PathBuf {
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"))
}

/// `ProcessInfo.processInfo.environment`.
fn process_environment() -> HashMap<String, String> {
    std::env::vars_os()
        .map(|(key, value)| (key.to_string_lossy().into_owned(), value.to_string_lossy().into_owned()))
        .collect()
}

#[derive(Serialize)]
struct PersistedUIStateFile {
    version: i64,
    saved_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    settings: Option<PersistedUISettings>,
    #[serde(skip_serializing_if = "Option::is_none")]
    push_to_talk: Option<PersistedPushToTalkSettings>,
}

untype_core::swift_decodable!(PersistedUIStateFile {
    version: decode_required = "version",
    saved_at: decode_required = "saved_at",
    settings: decode_optional = "settings",
    push_to_talk: decode_optional = "push_to_talk",
});

#[derive(Serialize)]
struct PersistedPushToTalkSettings {
    enabled: bool,
    hotkey: String,
}

untype_core::swift_decodable!(PersistedPushToTalkSettings {
    enabled: decode_required = "enabled",
    hotkey: decode_required = "hotkey",
});

type JSONObject = serde_json::Map<String, serde_json::Value>;

/// `decodeIfPresent(VoiceFilterPreferences.self, forKey: key)`.
fn decode_voice_filter(container: &JSONObject, key: &str) -> Result<Option<VoiceFilterPreferences>, DecodingError> {
    swift_compat::decode_member_if_present(container, key)
        .map(|value| Ok(VoiceFilterPreferences::new(decode_optional(swift_compat::decode_keyed_container(value)?, "enabled")?)))
        .transpose()
}

fn decode_voice_filter_required(container: &JSONObject, key: &str) -> Result<VoiceFilterPreferences, DecodingError> {
    let value = swift_compat::decode_member(container, key)?;
    Ok(VoiceFilterPreferences::new(decode_optional(swift_compat::decode_keyed_container(value)?, "enabled")?))
}

/// `decodeIfPresent(BalanceAlertPreferences.self, forKey: key)`.
fn decode_balance_alert(container: &JSONObject, key: &str) -> Result<Option<BalanceAlertPreferences>, DecodingError> {
    swift_compat::decode_member_if_present(container, key)
        .map(|value| {
            Ok(BalanceAlertPreferences::new(decode_optional(
                swift_compat::decode_keyed_container(value)?,
                "thresholdUsd",
            )?))
        })
        .transpose()
}

fn decode_balance_alert_required(container: &JSONObject, key: &str) -> Result<BalanceAlertPreferences, DecodingError> {
    let value = swift_compat::decode_member(container, key)?;
    Ok(BalanceAlertPreferences::new(decode_optional(swift_compat::decode_keyed_container(value)?, "thresholdUsd")?))
}

@@PERS@@

@@PERSDEC@@

impl PersistedUISettings {
    fn new(settings: &UntypeUISettings) -> Self {
        Self {
@@FROMSET@@
        }
    }

    fn to_runtime_settings(&self, path: &str) -> Result<UntypeUISettings, UntypeError> {
        let defaults = UntypeUISettings::default();
        let patch = UntypeUISettingsPatch {
@@TOPATCH@@
            reset_overlay_position: None,
        };
        UntypeUISettings::default().merged(&patch).map_err(|error| {
            UntypeError::invalid_configuration(format!(
                "Invalid UI settings state at {path}: {error}. Delete or fix {path}."
            ))
        })
    }
}

/// `value.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()`.
fn trimmed_lowercased(value: &str) -> String {
    swift_compat::lowercased(swift_compat::trim_whitespaces_and_newlines(value))
}

fn normalize_provider(value: &str) -> Result<String, UntypeError> {
    let normalized = trimmed_lowercased(value);
    Ok(stt_provider(&normalized)?.as_str().to_string())
}

fn stt_provider(value: &str) -> Result<STTProvider, UntypeError> {
    let normalized = trimmed_lowercased(value);
    STTProvider::from_raw(&normalized)
        .ok_or_else(|| UntypeError::invalid_configuration(format!("Unsupported STT provider: {value}.")))
}

fn normalize_protocol_mode(value: &str) -> Result<String, UntypeError> {
    let normalized = trimmed_lowercased(value);
    if InteractionMode::from_raw(&normalized).is_some() {
        return Ok(normalized);
    }
    Err(UntypeError::invalid_configuration(format!("Unsupported protocol mode: {value}.")))
}

fn normalize_translation_policy(value: &str) -> Result<String, UntypeError> {
    let normalized = trimmed_lowercased(value);
    if TranslationPolicy::from_raw(&normalized).is_some() {
        return Ok(normalized);
    }
    Err(UntypeError::invalid_configuration(format!("Unsupported translation policy: {value}.")))
}

fn normalize_llm_provider(value: &str) -> Result<String, UntypeError> {
    let normalized = trimmed_lowercased(value);
    if LLMProvider::from_raw(&normalized).is_some() {
        return Ok(normalized);
    }
    Err(UntypeError::invalid_configuration(format!("Unsupported LLM provider: {value}.")))
}

fn normalize_languages(values: &[String]) -> Result<Vec<String>, UntypeError> {
    let normalized: Vec<String> = values
        .iter()
        .map(|value| swift_compat::trim_whitespaces_and_newlines(value))
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .collect();
    if normalized.is_empty() {
        return Err(UntypeError::invalid_configuration("At least one language hint is required."));
    }
    Ok(normalized)
}

fn normalize_non_empty(value: &str, field: &str) -> Result<String, UntypeError> {
    let normalized = swift_compat::trim_whitespaces_and_newlines(value);
    if normalized.is_empty() {
        return Err(UntypeError::invalid_configuration(format!("{field} must not be empty.")));
    }
    Ok(normalized.to_string())
}

fn normalize_hotkey(value: &str) -> Result<String, UntypeError> {
    let separator = if swift_compat::contains(value, "+") { "+" } else { "-" };
    let parts: Vec<&str> = swift_compat::split_character(value, separator)
        .into_iter()
        .map(swift_compat::trim_whitespaces_and_newlines)
        .filter(|part| !part.is_empty())
        .collect();
    if parts.is_empty() {
        return Err(UntypeError::invalid_configuration("hotkey must not be empty."));
    }
    let mut modifiers: Vec<&str> = Vec::new();
    let mut key: Option<String> = None;
    for part in parts {
        let modifier = match swift_compat::lowercased(part).as_str() {
            "commandorcontrol" | "cmdorctrl" | "commandorctrl" => Some("CommandOrControl"),
            "control" | "ctrl" => Some("Control"),
            "command" | "cmd" | "meta" | "super" => Some("Command"),
            "option" | "alt" => Some("Option"),
            "shift" => Some("Shift"),
            _ => None,
        };
        if let Some(modifier) = modifier {
            if modifiers.contains(&modifier) {
                return Err(UntypeError::invalid_configuration(format!("Duplicate hotkey modifier: {part}.")));
            }
            modifiers.push(modifier);
            continue;
        }
        if key.is_some() {
            return Err(UntypeError::invalid_configuration(format!(
                "hotkey must contain exactly one non-modifier key: {value}."
            )));
        }
        key = Some(normalize_hotkey_key(part)?);
    }
    let Some(key) = key else {
        return Err(UntypeError::invalid_configuration(format!("hotkey must include a non-modifier key: {value}.")));
    };
    if modifiers.contains(&"CommandOrControl") && (modifiers.contains(&"Control") || modifiers.contains(&"Command")) {
        return Err(UntypeError::invalid_configuration(
            "CommandOrControl cannot be combined with explicit Command or Control modifiers.",
        ));
    }
    modifiers.push(&key);
    Ok(modifiers.join("+"))
}

/// Order-independent form of a normalized hotkey, for collision checks.
fn hotkey_identity(normalized: &str) -> String {
    let mut parts: Vec<&str> = normalized.split('+').collect();
    let key = parts.pop().unwrap_or_default();
    parts.sort_unstable();
    parts.push(key);
    parts.join("+")
}

fn normalize_hotkey_key(value: &str) -> Result<String, UntypeError> {
    static FUNCTION_KEY: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"^F(?:[1-9]|1[0-9]|2[0-4])$").expect("valid pattern")
    });
    let trimmed = swift_compat::trim_whitespaces_and_newlines(value);
    // Swift compares by canonical equivalence: U+1FEF is a grave accent too.
    let lower = swift_compat::lowercased(trimmed).replace('\u{1FEF}', "`");
    let named = match lower.as_str() {
        " " | "space" | "spacebar" => Some("Space"),
        "`" | "grave" | "backquote" => Some("`"),
        "'" | "apostrophe" | "quote" | "singlequote" => Some("'"),
        "esc" | "escape" => Some("Escape"),
        "return" | "enter" => Some("Enter"),
        "tab" => Some("Tab"),
        "del" | "delete" => Some("Delete"),
        "backspace" => Some("Backspace"),
        "up" | "arrowup" => Some("ArrowUp"),
        "down" | "arrowdown" => Some("ArrowDown"),
        "left" | "arrowleft" => Some("ArrowLeft"),
        "right" | "arrowright" => Some("ArrowRight"),
        "pageup" => Some("PageUp"),
        "pagedown" => Some("PageDown"),
        _ => None,
    };
    if let Some(named) = named {
        return Ok(named.to_string());
    }
    if swift_compat::count(trimmed) == 1
        && trimmed.chars().next().is_some_and(|scalar| !swift_compat::is_in_whitespaces_and_newlines(scalar))
    {
        return Ok(trimmed.to_uppercase());
    }
    let upper = trimmed.to_uppercase();
    if FUNCTION_KEY.is_match(&upper) {
        return Ok(upper);
    }
    // Swift: `trimmed.capitalized == "Home" || trimmed.capitalized == "End"`.
    if trimmed.eq_ignore_ascii_case("home") {
        return Ok("Home".to_string());
    }
    if trimmed.eq_ignore_ascii_case("end") {
        return Ok("End".to_string());
    }
    Err(UntypeError::invalid_configuration(format!("Unsupported hotkey key: {value}.")))
}

fn normalize_monitor_tab(value: &str) -> Result<String, UntypeError> {
    let normalized = trimmed_lowercased(value);
    if normalized == "history" || normalized == "events" {
        return Ok(normalized);
    }
    // The Transcript tab was removed in build 93; History shows the same
    // turns, so a file saved with it opens there.
    if normalized == "transcript" {
        return Ok("history".to_string());
    }
    Err(UntypeError::invalid_configuration(format!("selectedMonitorTab must be history or events. Got: {value}.")))
}

fn normalize_events_filter(value: &str) -> Result<String, UntypeError> {
    /// Sorted, as the message lists them.
    const ALLOWED: [&str; 6] = ["all", "audio", "hotkey", "protocol", "provider", "warnings"];
    let normalized = trimmed_lowercased(value);
    if ALLOWED.contains(&normalized.as_str()) {
        return Ok(normalized);
    }
    Err(UntypeError::invalid_configuration(format!(
        "selectedEventsFilter must be one of {}. Got: {value}.",
        ALLOWED.join(", ")
    )))
}

impl UntypeUISettings {
    /// Swift `defaultPerTurnOperators`.
    pub fn default_per_turn_operators() -> Vec<String> {
        [OperatorKey::Ask, OperatorKey::Followup, OperatorKey::Selection]
            .iter()
            .map(|key| key.as_str().to_string())
            .collect()
    }

    pub fn is_per_turn(&self, key: OperatorKey) -> bool {
        self.per_turn_operators.iter().any(|name| name == key.as_str())
    }

    pub fn selection_role_value(&self) -> SelectionRole {
        SelectionRole::from_raw(&self.selection_role).unwrap_or(SelectionRole::Material)
    }

    /// Whether the operator is offered to the user: the experimental ones
    /// only while their master switch is on.
    pub fn is_available(&self, key: OperatorKey) -> bool {
        self.experimental_operators || !key.is_experimental()
    }

    /// Swift `value(of:)`.
    pub fn value_of(&self, key: OperatorKey) -> bool {
        match key {
            OperatorKey::Refine => self.refine,
            OperatorKey::Translate => self.translate,
            OperatorKey::Clipboard => self.clipboard,
            OperatorKey::Input => self.focused_input,
            OperatorKey::Ask => self.ask,
            OperatorKey::Followup => self.followup,
            OperatorKey::Selection => self.selection,
            OperatorKey::Alternative => self.alternative,
            OperatorKey::Screenshot => self.screenshot,
            OperatorKey::WindowText => self.window_text,
        }
    }

    /// The patch that switches off every per-turn operator that is on, or nil.
    pub fn per_turn_reset_patch(&self) -> Option<UntypeUISettingsPatch> {
        let reset = |key: OperatorKey| (self.is_per_turn(key) && self.value_of(key)).then_some(false);
        if !OperatorKey::ALL_CASES.into_iter().any(|key| reset(key).is_some()) {
            return None;
        }
        Some(UntypeUISettingsPatch {
            refine: reset(OperatorKey::Refine),
            translate: reset(OperatorKey::Translate),
            clipboard: reset(OperatorKey::Clipboard),
            focused_input: reset(OperatorKey::Input),
            ask: reset(OperatorKey::Ask),
            followup: reset(OperatorKey::Followup),
            selection: reset(OperatorKey::Selection),
            alternative: reset(OperatorKey::Alternative),
            screenshot: reset(OperatorKey::Screenshot),
            window_text: reset(OperatorKey::WindowText),
            ..Default::default()
        })
    }

    pub fn operator_patch(key: OperatorKey, value: bool) -> UntypeUISettingsPatch {
        let mut patch = UntypeUISettingsPatch::default();
        let field = match key {
            OperatorKey::Refine => &mut patch.refine,
            OperatorKey::Translate => &mut patch.translate,
            OperatorKey::Clipboard => &mut patch.clipboard,
            OperatorKey::Input => &mut patch.focused_input,
            OperatorKey::Ask => &mut patch.ask,
            OperatorKey::Followup => &mut patch.followup,
            OperatorKey::Selection => &mut patch.selection,
            OperatorKey::Alternative => &mut patch.alternative,
            OperatorKey::Screenshot => &mut patch.screenshot,
            OperatorKey::WindowText => &mut patch.window_text,
        };
        *field = Some(value);
        patch
    }

    pub fn setting_per_turn(&self, key: OperatorKey, per_turn: bool) -> Vec<String> {
        OperatorKey::ALL_CASES
            .into_iter()
            .filter(|other| if *other == key { per_turn } else { self.is_per_turn(*other) })
            .map(|other| other.as_str().to_string())
            .collect()
    }
}

fn normalize_selection_role(value: &str) -> Result<String, UntypeError> {
    let normalized = trimmed_lowercased(value);
    if SelectionRole::from_raw(&normalized).is_none() {
        return Err(UntypeError::invalid_configuration(format!(
            "Unsupported selection role: {value}. Expected material or context."
        )));
    }
    Ok(normalized)
}

fn normalize_per_turn_operators(values: &[String]) -> Result<Vec<String>, UntypeError> {
    if let Some(value) = values.iter().find(|value| OperatorKey::from_raw(value).is_none()) {
        return Err(UntypeError::invalid_configuration(format!("Unknown operator in perTurnOperators: {value}.")));
    }
    Ok(OperatorKey::ALL_CASES
        .into_iter()
        .map(|key| key.as_str().to_string())
        .filter(|name| values.contains(name))
        .collect())
}

fn normalize_appearance(value: &str) -> Result<String, UntypeError> {
    let normalized = trimmed_lowercased(value);
    if normalized == "system" || normalized == "light" || normalized == "dark" {
        return Ok(normalized);
    }
    Err(UntypeError::invalid_configuration(format!("appearance must be system, light, or dark. Got: {value}.")))
}

fn non_empty_status(value: &str, fallback: &str) -> String {
    let trimmed = swift_compat::trim_whitespaces_and_newlines(value);
    if trimmed.is_empty() { fallback.to_string() } else { trimmed.to_string() }
}

fn ui_source_label(source: EnvSource) -> &'static str {
    match source {
        EnvSource::Flag => "CLI flag",
        EnvSource::LocalEnv => "local .env",
        EnvSource::UserEnv => "user .env",
        EnvSource::ShellEnv => "shell env",
    }
}

/// PORT-NOTE: Swift writes `unknown: …` for an error that is not an
/// `UntypeError`; loading throws no other error, here by its type.
fn settings_diagnostic_line(error: &UntypeError) -> String {
    error.diagnostic_line()
}

fn iso8601_now() -> String {
    swift_compat::iso8601_internet_date_time(jiff::Timestamp::now())
}

/// Meeting recording settings (Settings → Meetings).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingPreferences {
    /// `MeetingTranscriptLanguage` raw value.
    pub language: String,
    /// Auto-stop after this many minutes without speech (0: never).
    pub silence_minutes: i64,
    /// Folder of the meeting folders (nil: `~/Documents/untype Meetings`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// The calendar command (FR-87): a shell command line that prints the
    /// calendar of `{from}`…`{to}` (days, YYYY-MM-DD) as JSON — the format
    /// of `m365mail calendar export`, see `CalendarCommand`. Nil or empty:
    /// the calendar is not used — no meeting names from the calendar, no
    /// reminders.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub calendar_command: Option<String>,
    /// `MeetingAudioSources` raw value: which audio is saved next to the
    /// transcript (nil: the default, the microphone and the system audio).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_sources: Option<String>,
    /// `MeetingAudioLayout` raw value, used when both sides are saved (nil:
    /// separate files).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_layout: Option<String>,
    /// While the user dictates (a push-to-talk turn) during a recording,
    /// the meeting gets silence from the microphone instead of the
    /// dictation (nil: the default, on).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mute_while_dictating: Option<bool>,
    /// The sound of the loudspeakers is removed from the microphone of a
    /// meeting recording (`MeetingEchoCanceller`, with the system audio as
    /// the reference; the microphone itself is not changed; nil: the
    /// default, off).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub echo_cancellation: Option<bool>,
    /// The microphone's transcript of a meeting keeps only the user's
    /// words, recognised by the saved voice sample (nil: the default, off).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub only_my_voice: Option<bool>,
    /// The finished transcript of a meeting is also written as a note in
    /// Apple Notes, in the folder "untype" (nil: the default, off).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub apple_notes: Option<bool>,
}

untype_core::swift_decodable!(MeetingPreferences {
    language: decode_required = "language",
    silence_minutes: decode_required = "silenceMinutes",
    folder: decode_optional = "folder",
    calendar_command: decode_optional = "calendarCommand",
    audio_sources: decode_optional = "audioSources",
    audio_layout: decode_optional = "audioLayout",
    mute_while_dictating: decode_optional = "muteWhileDictating",
    echo_cancellation: decode_optional = "echoCancellation",
    only_my_voice: decode_optional = "onlyMyVoice",
    apple_notes: decode_optional = "appleNotes",
});

impl Default for MeetingPreferences {
    /// Swift `MeetingPreferences()`; use struct update syntax for the
    /// parameters given.
    fn default() -> Self {
        Self {
            language: MeetingTranscriptLanguage::English.as_str().to_string(),
            silence_minutes: Self::DEFAULT_SILENCE_MINUTES,
            folder: None,
            calendar_command: None,
            audio_sources: None,
            audio_layout: None,
            mute_while_dictating: None,
            echo_cancellation: None,
            only_my_voice: None,
            apple_notes: None,
        }
    }
}

impl MeetingPreferences {
    pub const DEFAULT_SILENCE_MINUTES: i64 = 3;

    /// Whether a meeting recording removes the loudspeakers' sound from
    /// the microphone.
    pub fn removes_speaker_sound(&self) -> bool {
        self.echo_cancellation.unwrap_or(false)
    }

    /// Whether the finished transcript also goes to Apple Notes.
    pub fn saves_to_apple_notes(&self) -> bool {
        self.apple_notes.unwrap_or(false)
    }

    /// Whether the microphone's transcript keeps only the user's words.
    /// Off, everyone the microphone hears is written and told apart ("You",
    /// "Person 2", …).
    pub fn keeps_only_my_voice(&self) -> bool {
        self.only_my_voice.unwrap_or(false)
    }

    /// Whether a dictation turn is kept out of the meeting being recorded.
    pub fn mutes_microphone_while_dictating(&self) -> bool {
        self.mute_while_dictating.unwrap_or(true)
    }

    /// Which audio a meeting recording saves.
    pub fn audio_settings(&self) -> Result<MeetingAudioSettings, UntypeError> {
        let sources_value = self.audio_sources.as_deref().unwrap_or(MeetingAudioSources::Both.as_str());
        let layout_value = self.audio_layout.as_deref().unwrap_or(MeetingAudioLayout::Separate.as_str());
        let Some(sources) = MeetingAudioSources::from_raw(sources_value) else {
            return Err(UntypeError::invalid_configuration(format!(
                "Unknown meeting audio sources '{sources_value}'. Use 'none', 'both', 'microphone' or 'system'."
            )));
        };
        let Some(layout) = MeetingAudioLayout::from_raw(layout_value) else {
            return Err(UntypeError::invalid_configuration(format!(
                "Unknown meeting audio layout '{layout_value}'. Use 'separate' or 'mixed'."
            )));
        };
        Ok(MeetingAudioSettings::new(sources, layout))
    }

    /// The calendar command line when the calendar is on (nil: off).
    pub fn calendar_command_line(&self) -> Option<String> {
        let line = swift_compat::trim_whitespaces_and_newlines(self.calendar_command.as_deref().unwrap_or(""));
        if line.is_empty() { None } else { Some(line.to_string()) }
    }

    pub fn transcript_language(&self) -> Result<MeetingTranscriptLanguage, UntypeError> {
        MeetingTranscriptLanguage::from_raw(&self.language).ok_or_else(|| {
            UntypeError::invalid_configuration(format!(
                "Unknown meeting transcript language '{}'. Use 'en' or 'original'.",
                self.language
            ))
        })
    }

    pub fn default_folder() -> PathBuf {
        swift_compat::appending_path_component(
            &swift_compat::appending_path_component(&untype_home_directory(), "Documents"),
            "untype Meetings",
        )
    }

    /// Swift `folderURL`.
    pub fn folder_url(&self) -> PathBuf {
        let Some(folder) = self.folder.as_deref().filter(|folder| !folder.is_empty()) else {
            return Self::default_folder();
        };
        let expanded = NSString::from_str(folder).stringByExpandingTildeInPath().to_string();
        PathBuf::from(swift_compat::file_url_path(&expanded))
    }
}
