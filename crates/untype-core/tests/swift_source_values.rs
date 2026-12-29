//! The constants and pure functions of the port against what the Swift
//! sources themselves give. `tests/fixtures/swift_source_values.json` was
//! written by a Swift program built from the files of `Sources/UntypeCore`
//! (EnvTemplate, PromptConfig, PromptFileStore, Dotenv, DotenvEditor) and
//! from Foundation; nothing in it was typed by hand.

use std::collections::HashMap;

use serde_json::Value;
use untype_core::dotenv::Dotenv;
use untype_core::dotenv_editor::DotenvEditor;
use untype_core::env_template::UntypeEnvTemplate;
use untype_core::prompt_config::UntypePromptDefaults;
use untype_core::prompt_file_store::PromptFileStore;
use untype_core::swift_compat;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/swift_source_values.json")).unwrap()
}

fn string_map(value: &Value) -> HashMap<String, String> {
    value.as_object().unwrap().iter().map(|(key, value)| (key.clone(), value.as_str().unwrap().to_string())).collect()
}

#[test]
fn env_template_is_the_swift_text() {
    let fixture = fixture();
    assert_eq!(UntypeEnvTemplate::CONTENT, fixture["envTemplateContent"].as_str().unwrap());
    let names: Vec<String> =
        fixture["envTemplateVariableNames"].as_array().unwrap().iter().map(|name| name.as_str().unwrap().to_string()).collect();
    assert!(names.len() > 40);
    assert_eq!(UntypeEnvTemplate::variable_names(), names);
}

#[test]
fn prompt_defaults_are_the_swift_texts() {
    let fixture = fixture();
    let expected = fixture["promptFiles"].as_array().unwrap();
    assert_eq!(UntypePromptDefaults::PROMPT_FILES.len(), expected.len());
    for (file, expected) in UntypePromptDefaults::PROMPT_FILES.iter().zip(expected) {
        assert_eq!(file.name, expected["name"].as_str().unwrap());
        assert_eq!(file.default_content, expected["defaultContent"].as_str().unwrap(), "{}", file.name);
        assert_eq!(file.required, expected["required"].as_bool().unwrap(), "{}", file.name);
    }
}

#[test]
fn prompt_file_descriptors_are_the_swift_ones() {
    let fixture = fixture();
    let expected = fixture["descriptors"].as_array().unwrap();
    assert_eq!(PromptFileStore::DESCRIPTORS.len(), expected.len());
    for (descriptor, expected) in PromptFileStore::DESCRIPTORS.iter().zip(expected) {
        let name = descriptor.name;
        assert_eq!(name, expected["name"].as_str().unwrap());
        assert_eq!(descriptor.title, expected["title"].as_str().unwrap(), "{name}");
        assert_eq!(descriptor.group.as_str(), expected["group"].as_str().unwrap(), "{name}");
        assert_eq!(descriptor.summary, expected["summary"].as_str().unwrap(), "{name}");
        assert_eq!(descriptor.default_content, expected["defaultContent"].as_str().unwrap(), "{name}");
        assert_eq!(descriptor.required, expected["required"].as_bool().unwrap(), "{name}");
        let placeholders: Vec<&str> =
            expected["placeholders"].as_array().unwrap().iter().map(|item| item.as_str().unwrap()).collect();
        assert_eq!(descriptor.placeholders, placeholders.as_slice(), "{name}");
        assert_eq!(descriptor.max_characters, expected["maxCharacters"].as_i64(), "{name}");
        assert_eq!(descriptor.max_lines, expected["maxLines"].as_i64(), "{name}");
        assert_eq!(descriptor.max_line_characters, expected["maxLineCharacters"].as_i64(), "{name}");
    }
}

#[test]
fn editable_keys_are_the_swift_ones() {
    let fixture = fixture();
    let expected: Vec<&str> = fixture["editableKeys"].as_array().unwrap().iter().map(|key| key.as_str().unwrap()).collect();
    assert_eq!(DotenvEditor::EDITABLE_KEYS.to_vec(), expected);
}

#[test]
fn dotenv_parses_as_swift_parses() {
    let fixture = fixture();
    let cases = fixture["dotenv"].as_array().unwrap();
    assert_eq!(cases.len(), 3);
    for case in cases {
        let input = case["input"].as_str().unwrap();
        assert_eq!(Dotenv::parse(input, "t").unwrap(), string_map(&case["output"]), "{input:?}");
    }
}

#[test]
fn dotenv_editor_edits_as_swift_edits() {
    let fixture = fixture();
    let cases = fixture["apply"].as_array().unwrap();
    assert_eq!(cases.len(), 11);
    for case in cases {
        let values = string_map(&case["values"]);
        let contents = case["contents"].as_str().unwrap();
        assert_eq!(DotenvEditor::apply(&values, contents), case["result"].as_str().unwrap(), "{values:?} {contents:?}");
    }
    let formats = fixture["format"].as_array().unwrap();
    assert_eq!(formats.len(), 12);
    for case in formats {
        let value = case["value"].as_str().unwrap();
        assert_eq!(DotenvEditor::format("K", value), case["result"].as_str().unwrap(), "{value:?}");
    }
}

#[test]
fn strings_sort_as_swift_sorts_them() {
    let fixture = fixture();
    let expected: Vec<&str> = fixture["sorted"].as_array().unwrap().iter().map(|item| item.as_str().unwrap()).collect();
    let mut sorted = expected.clone();
    sorted.reverse();
    sorted.sort_by(|left, right| swift_compat::compare_strings(left, right));
    // Two spellings of one text ("é" composed and decomposed) are equal to
    // Swift, so their order among themselves is not fixed; compare composed.
    use unicode_normalization::UnicodeNormalization;
    let composed = |items: &[&str]| -> Vec<String> { items.iter().map(|item| item.nfc().collect()).collect() };
    assert_eq!(composed(&sorted), composed(&expected));
}

mod more {
    use std::path::Path;

    use serde_json::Value;
    use untype_core::bundled_app_launch::BundledAppLaunch;
    use untype_core::env_chain::EnvSource;
    use untype_core::hotkey_tap_or_hold::{HotkeyTapOrHold, HotkeyTurnFinish};
    use untype_core::prompt_file_store::{PromptFileGroup, PromptFileStore};
    use untype_core::resolved_config::{
        InteractionMode, LLMConfig, LLMProvider, OutputMode, ProtocolSettingSource, STTProvider, TranslationPolicy,
    };
    use untype_core::settings_deep_links::{UntypeSettingsDeepLink, UntypeSettingsDeepLinkPane};
    use untype_core::swift_compat;
    use untype_core::untype_app_version::UntypeAppVersion;
    use untype_core::untype_error::UntypeError;
    use untype_core::untype_event_log_file::UntypeEventLogFile;
    use untype_core::warm_session_recovery::WarmSessionRecovery;

    use super::fixture;

    fn strings(value: &Value) -> Vec<String> {
        value.as_array().unwrap().iter().map(|item| item.as_str().unwrap().to_string()).collect()
    }

    #[test]
    fn error_constructors_are_the_swift_ones() {
        let fixture = fixture();
        let made: Vec<(&str, UntypeError)> = vec![
            ("missingConfiguration", UntypeError::missing_configuration("m")),
            ("invalidConfiguration", UntypeError::invalid_configuration("m")),
            ("notImplemented", UntypeError::not_implemented("m")),
            ("sonioxAuth", UntypeError::soniox_auth("m")),
            ("sonioxBilling", UntypeError::soniox_billing("m")),
            ("sonioxNetwork", UntypeError::soniox_network("m")),
            ("sonioxProtocol", UntypeError::soniox_protocol("m")),
            ("googleSpeechAuth", UntypeError::google_speech_auth("m")),
            ("googleSpeechNetwork", UntypeError::google_speech_network("m")),
            ("googleSpeechProtocol", UntypeError::google_speech_protocol("m")),
            ("elevenLabsAuth", UntypeError::eleven_labs_auth("m")),
            ("elevenLabsNetwork", UntypeError::eleven_labs_network("m")),
            ("elevenLabsProtocol", UntypeError::eleven_labs_protocol("m")),
            ("microphonePermission", UntypeError::microphone_permission("m")),
            ("microphoneCapture", UntypeError::microphone_capture("m")),
        ];
        let expected = fixture["errors"].as_array().unwrap();
        assert_eq!(made.len(), expected.len());
        for ((name, error), expected) in made.iter().zip(expected) {
            assert_eq!(*name, expected["name"].as_str().unwrap());
            assert_eq!(error.code, expected["code"].as_str().unwrap(), "{name}");
            assert_eq!(i64::from(error.exit_code.raw_value()), expected["exitCode"].as_i64().unwrap(), "{name}");
            assert_eq!(error.diagnostic_line(), expected["diagnosticLine"].as_str().unwrap(), "{name}");
            let any = anyhow::Error::new(error.clone());
            assert_eq!(swift_compat::localized_description(&any), expected["localizedDescription"].as_str().unwrap());
        }
    }

    #[test]
    fn enumerations_and_constants_are_the_swift_ones() {
        let fixture = fixture();
        let providers: Vec<Vec<String>> = STTProvider::ALL_CASES
            .iter()
            .map(|provider| {
                vec![
                    provider.as_str().to_string(),
                    provider.title().to_string(),
                    provider.default_model().to_string(),
                    provider.default_endpoint().to_string(),
                    provider.api_key_env_name().to_string(),
                    provider.api_key_expiry_env_name(),
                ]
            })
            .collect();
        let expected: Vec<Vec<String>> = fixture["sttProviders"].as_array().unwrap().iter().map(strings).collect();
        assert_eq!(providers, expected);
        for provider in STTProvider::ALL_CASES {
            assert_eq!(STTProvider::from_raw(provider.as_str()), Some(provider));
        }
        assert_eq!(STTProvider::from_raw("Soniox"), None);

        let llm: Vec<String> = LLMProvider::ALL_CASES.iter().map(|provider| provider.as_str().to_string()).collect();
        assert_eq!(llm, strings(&fixture["llmProviders"]));

        let raw = &fixture["rawValues"];
        let names = |values: &[&str]| -> Vec<String> { values.iter().map(|value| value.to_string()).collect() };
        assert_eq!(names(&OutputMode::ALL_CASES.map(OutputMode::as_str)), strings(&raw["outputMode"]));
        assert_eq!(names(&InteractionMode::ALL_CASES.map(InteractionMode::as_str)), strings(&raw["interactionMode"]));
        assert_eq!(names(&TranslationPolicy::ALL_CASES.map(TranslationPolicy::as_str)), strings(&raw["translationPolicy"]));
        assert_eq!(
            names(&[ProtocolSettingSource::Configured.as_str(), ProtocolSettingSource::Default.as_str()]),
            strings(&raw["settingSource"])
        );
        assert_eq!(
            names(&[
                EnvSource::Flag.as_str(),
                EnvSource::LocalEnv.as_str(),
                EnvSource::UserEnv.as_str(),
                EnvSource::ShellEnv.as_str()
            ]),
            strings(&raw["envSource"])
        );
        assert_eq!(names(&PromptFileGroup::ALL_CASES.map(PromptFileGroup::as_str)), strings(&raw["groups"]));
        assert_eq!(
            names(&UntypeSettingsDeepLinkPane::ALL_CASES.map(UntypeSettingsDeepLinkPane::as_str)),
            strings(&raw["panes"])
        );
        assert_eq!(
            names(&[
                HotkeyTurnFinish::TypeAndSend.as_str(),
                HotkeyTurnFinish::TypeOnly.as_str(),
                HotkeyTurnFinish::Discard.as_str()
            ]),
            strings(&raw["turnFinish"])
        );
        assert_eq!(names(&UntypeEventLogFile::PERSISTED_PREFIXES), strings(&raw["persistedPrefixes"]));

        let numbers = &fixture["numbers"];
        assert_eq!(HotkeyTapOrHold::TAP_THRESHOLD, numbers["tapThreshold"].as_f64().unwrap());
        assert_eq!(WarmSessionRecovery::HEALTHY_LIFETIME, numbers["healthyLifetime"].as_f64().unwrap());
        assert_eq!(WarmSessionRecovery::MAX_DELAY_SECONDS, numbers["maxDelaySeconds"].as_i64().unwrap());
        assert_eq!(UntypeEventLogFile::MAX_BYTES, numbers["maxBytes"].as_i64().unwrap());
        assert_eq!(LLMConfig::DEFAULT_ASK_MAX_OUTPUT_TOKENS, numbers["defaultAskMaxOutputTokens"].as_i64().unwrap());
        assert_eq!(LLMConfig::DEFAULT_ASK_REQUEST_TIMEOUT_MS, numbers["defaultAskRequestTimeoutMs"].as_i64().unwrap());
    }

    #[test]
    fn pure_functions_give_what_swift_gives() {
        let fixture = fixture();
        for row in fixture["modelMoves"].as_array().unwrap() {
            let row = strings(row);
            let mut found = vec![row[0].clone(), STTProvider::current_model(&row[0])];
            found.extend(STTProvider::ALL_CASES.iter().map(|provider| STTProvider::model_moving_to(&row[0], *provider)));
            assert_eq!(found, row);
        }
        let delays: Vec<i64> = (-2..=12).map(WarmSessionRecovery::delay_seconds).collect();
        let expected: Vec<i64> = fixture["delays"].as_array().unwrap().iter().map(|item| item.as_i64().unwrap()).collect();
        assert_eq!(delays, expected);
        let attempts: Vec<i64> = [(0, 29.999), (3, 30.0), (5, 0.0), (0, 1e9)]
            .iter()
            .map(|(previous, lived)| WarmSessionRecovery::attempts_after_unexpected_stop(*previous, *lived))
            .collect();
        let expected: Vec<i64> = fixture["attempts"].as_array().unwrap().iter().map(|item| item.as_i64().unwrap()).collect();
        assert_eq!(attempts, expected);

        let launches = fixture["launch"].as_array().unwrap();
        assert_eq!(launches.len(), 15);
        for case in launches {
            let arguments = strings(&case["arguments"]);
            let bundle = case["bundle"].as_str().map(Path::new);
            assert_eq!(
                BundledAppLaunch::should_launch_ui(&arguments, bundle),
                case["result"].as_bool().unwrap(),
                "{arguments:?} {bundle:?}"
            );
        }

        let not_strings = serde_json::json!({"CFBundleShortVersionString": 5, "CFBundleVersion": "9"});
        let labels = vec![
            UntypeAppVersion::new(Some("0.1.0".to_string()), Some("50".to_string())).label(),
            UntypeAppVersion::new(Some("1.2".to_string()), None).label(),
            UntypeAppVersion::new(None, Some("7".to_string())).label(),
            UntypeAppVersion::new(None, None).label(),
            UntypeAppVersion::from_info_dictionary(not_strings.as_object()).label(),
        ];
        assert_eq!(labels, strings(&fixture["versionLabels"]));

        let mut links: Vec<String> = Vec::new();
        for pane in UntypeSettingsDeepLinkPane::ALL_CASES {
            links.push(UntypeSettingsDeepLink::url_with(pane, false));
            links.push(UntypeSettingsDeepLink::url_with(pane, true));
        }
        for modern in [false, true] {
            links.push(UntypeSettingsDeepLink::accessibility_pane_name_with(modern));
            links.push(UntypeSettingsDeepLink::accessibility_card_title_with(modern));
            links.push(UntypeSettingsDeepLink::accessibility_pane_path_with(modern));
        }
        assert_eq!(links, strings(&fixture["deepLinks"]));

        let persisted: Vec<bool> =
            ["session.x", "diagnostic.", "prompts.changed", "ready: ok", "ready", "transcript.final: x", " session.x", "Session.x", ""]
                .iter()
                .map(|line| UntypeEventLogFile::should_persist(line))
                .collect();
        let expected: Vec<bool> =
            fixture["shouldPersist"].as_array().unwrap().iter().map(|item| item.as_bool().unwrap()).collect();
        assert_eq!(persisted, expected);
    }

    /// 22 contents against each of the 19 prompt files.
    #[test]
    fn prompt_validation_says_what_swift_says() {
        let fixture = fixture();
        let contents = strings(&fixture["validationContents"]);
        let cases = fixture["validation"].as_array().unwrap();
        assert_eq!(cases.len(), 19 * 22);
        for case in cases {
            let name = case["name"].as_str().unwrap();
            let content = &contents[case["content"].as_u64().unwrap() as usize];
            let descriptor = PromptFileStore::descriptor(name).unwrap();
            assert_eq!(
                PromptFileStore::validation_error(content, &descriptor).as_deref(),
                case["problem"].as_str(),
                "{name} {:?}",
                content.chars().take(40).collect::<String>()
            );
        }
    }
}
