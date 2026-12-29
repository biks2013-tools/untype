//! Port of Tests/UntypeMacTests/AskOperatorTests.swift
//!
//! Here are the tests of that file that only need `ConfigResolver` and the
//! state machine (feature `protocol`). Left for the modules they need (the
//! protocol controller, `UntypeUISettings`): askOperatorReplacesTheRequestWithTheModelAnswer,
//! askWithTranslateAnswersInTheTargetLanguageInOneCall,
//! askFailureKeepsTheDictatedTextAndWarns,
//! uiSettingsCarryTheAskOperatorIntoSessionArguments.

use std::collections::HashMap;

use untype_core::config_resolver::ConfigResolver;
use untype_core::prompt_config::UntypePromptDefaults;
use untype_core::prompt_file_store::PromptFileStore;
use untype_core::resolved_config::{LLMConfig, ProtocolSettingSource};

fn shell(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect()
}

fn argv(arguments: &[&str]) -> Vec<String> {
    arguments.iter().map(|argument| argument.to_string()).collect()
}

#[test]
fn ask_default_flag_and_prompt_files_resolve() {
    let temp = tempfile::tempdir().unwrap();
    let config = ConfigResolver::new(temp.path(), temp.path(), HashMap::new())
        .resolve(&argv(&["--api-key", "test-key", "--no-refine", "--ask-default", "on"]))
        .unwrap();
    assert!(config.protocol_config.initial_operators.ask);
    assert_eq!(config.protocol_config.setting_sources.ask, ProtocolSettingSource::Configured);
    assert_eq!(config.prompts.ask_system_prompt, UntypePromptDefaults::ASK_SYSTEM_PROMPT);
    assert!(config.prompts.ask_user_prompt_template.contains("{text}"));

    let prompts = PromptFileStore::user_directory(temp.path());
    std::fs::write(prompts.join("012-ask-translated-user-template.txt"), "Answer: {text}").unwrap();
    assert!(
        ConfigResolver::new(temp.path(), temp.path(), HashMap::new())
            .resolve(&argv(&["--api-key", "test-key", "--no-refine"]))
            .is_err()
    );
}

#[test]
fn ask_has_its_own_output_cap_and_timeout() {
    let temp = tempfile::tempdir().unwrap();
    let defaults = ConfigResolver::new(temp.path(), temp.path(), shell(&[("UNTYPE_LLM_MAX_OUTPUT_TOKENS", "1000")]))
        .with_validate_llm_provider_config(false)
        .resolve(&argv(&["--api-key", "test-key"]))
        .unwrap();
    assert_eq!(defaults.llm.max_output_tokens, Some(1000));
    assert_eq!(defaults.llm.ask_max_output_tokens, LLMConfig::DEFAULT_ASK_MAX_OUTPUT_TOKENS);
    assert_eq!(defaults.llm.ask_request_timeout_ms, LLMConfig::DEFAULT_ASK_REQUEST_TIMEOUT_MS);

    let custom = ConfigResolver::new(temp.path(), temp.path(), shell(&[("UNTYPE_ASK_MAX_OUTPUT_TOKENS", "12000")]))
        .with_validate_llm_provider_config(false)
        .resolve(&argv(&["--api-key", "test-key"]))
        .unwrap();
    assert_eq!(custom.llm.ask_max_output_tokens, 12000);

    assert!(
        ConfigResolver::new(temp.path(), temp.path(), HashMap::new())
            .with_validate_llm_provider_config(false)
            .resolve(&argv(&["--api-key", "test-key", "--ask-max-output-tokens", "0"]))
            .is_err()
    );
}

#[cfg(feature = "protocol")]
#[test]
fn ask_is_a_spoken_operator_and_persists_backward_compatibly() {
    use untype_core::protocol_state_machine::{OperatorKey, ProtocolAction, VoiceCommandStateMachine};
    use untype_core::resolved_config::{MarkerConfig, OperatorState, TranslationPolicy};
    use untype_core::swift_json;

    let machine = VoiceCommandStateMachine::new(
        &MarkerConfig::new("command", "command send", vec![], "command cancel", "literal phrase"),
        OperatorState::new(false, false, false, false),
        TranslationPolicy::Opposite,
    );
    let result = machine.process_final("command ask on");
    assert_eq!(
        result.actions,
        [ProtocolAction::StateChanged { key: OperatorKey::Ask, value: true, target_policy: None }]
    );
    assert!(machine.state().ask);

    let legacy = r#"{"refine":true,"translate":false,"clipboard":true,"input":true}"#;
    let decoded: OperatorState = serde_json::from_str(legacy).unwrap();
    assert_eq!(decoded, OperatorState::new(true, false, true, true));
    let encoded = swift_json::encode(&machine.state(), swift_json::Options::NONE).unwrap();
    let round_trip: OperatorState = serde_json::from_str(&encoded).unwrap();
    assert!(round_trip.ask);
}
