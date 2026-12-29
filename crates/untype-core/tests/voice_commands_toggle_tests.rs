//! Port of Tests/UntypeMacTests/VoiceCommandsToggleTests.swift
//!
//! Here are the tests of that file that only need `ConfigResolver` and the
//! state machine (feature `protocol`). Left for `UntypeUISettings`:
//! uiSettingsVoiceCommandsDefaultOnAndReachSessionArguments,
//! uiSettingsStoreRoundTripsVoiceCommandsAndDefaultsOlderStateToOn.

use std::collections::HashMap;

use untype_core::config_resolver::ConfigResolver;

fn shell(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect()
}

fn argv(arguments: &[&str]) -> Vec<String> {
    arguments.iter().map(|argument| argument.to_string()).collect()
}

#[test]
fn voice_commands_are_enabled_by_default() {
    let temp = tempfile::tempdir().unwrap();
    let resolver = ConfigResolver::new(temp.path(), temp.path(), HashMap::new());

    let config = resolver.resolve(&argv(&["--api-key", "flag-key", "--no-refine"])).unwrap();

    assert!(config.protocol_config.markers.voice_commands_enabled);
}

#[test]
fn no_voice_commands_flag_disables_voice_commands() {
    let temp = tempfile::tempdir().unwrap();
    let resolver = ConfigResolver::new(temp.path(), temp.path(), HashMap::new());

    let config = resolver.resolve(&argv(&["--api-key", "flag-key", "--no-refine", "--no-voice-commands"])).unwrap();

    assert!(!config.protocol_config.markers.voice_commands_enabled);
}

#[test]
fn voice_commands_environment_is_honored_and_flag_overrides_it() {
    let temp = tempfile::tempdir().unwrap();
    let resolver = ConfigResolver::new(temp.path(), temp.path(), shell(&[("UNTYPE_VOICE_COMMANDS", "false")]));

    let from_env = resolver.resolve(&argv(&["--api-key", "flag-key", "--no-refine"])).unwrap();
    let from_flag = resolver.resolve(&argv(&["--api-key", "flag-key", "--no-refine", "--voice-commands"])).unwrap();

    assert!(!from_env.protocol_config.markers.voice_commands_enabled);
    assert!(from_flag.protocol_config.markers.voice_commands_enabled);
}

#[test]
fn voice_commands_reject_invalid_environment_boolean() {
    let temp = tempfile::tempdir().unwrap();
    let resolver = ConfigResolver::new(temp.path(), temp.path(), shell(&[("UNTYPE_VOICE_COMMANDS", "maybe")]));

    assert!(resolver.resolve(&argv(&["--api-key", "flag-key", "--no-refine"])).is_err());
}

#[cfg(feature = "protocol")]
mod state_machine {
    use untype_core::protocol_state_machine::*;
    use untype_core::resolved_config::{MarkerConfig, OperatorState, TranslationPolicy};

    fn machine(enabled: bool) -> VoiceCommandStateMachine {
        let mut markers = MarkerConfig::new(
            "command",
            "command send",
            vec!["τέλος εντολής".to_string()],
            "command cancel",
            "literal phrase",
        );
        markers.voice_commands_enabled = enabled;
        VoiceCommandStateMachine::new(
            &markers,
            OperatorState::new(false, false, false, false),
            TranslationPolicy::Opposite,
        )
    }

    #[test]
    fn disabled_voice_commands_treat_spoken_commands_as_text() {
        let state_machine = machine(false);

        let result = state_machine.process_final("say command translate on and command send");

        assert!(result.actions.is_empty());
        assert_eq!(result.visible_text, "say command translate on and command send");
        assert!(!state_machine.state().translate);
        assert!(state_machine.definitions().is_empty());

        let drained = state_machine.drain_for_shutdown(DrainForShutdownOptions::new(true));
        assert!(drained.contains(&ProtocolAction::SectionSubmitted {
            section_id: "sec_000001".to_string(),
            raw_text: "say command translate on and command send".to_string(),
            operators: vec![]
        }));
    }

    #[test]
    fn enabled_voice_commands_still_change_operators() {
        let state_machine = machine(true);

        state_machine.process_final("command translate on");

        assert!(state_machine.state().translate);
    }
}
