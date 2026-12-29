//! Port of Tests/UntypeMacTests/FollowupSelectionTests.swift
//!
//! Here is followupAndSelectionResolveFromFlagsAndPrompts. Its last lines
//! decode an `OperatorState` from JSON, which needs the feature `protocol`.
//! The other tests of the file need the protocol controller, the ask
//! conversation or `UntypeUISettings`.

use std::collections::HashMap;

use untype_core::config_resolver::ConfigResolver;
use untype_core::prompt_file_store::PromptFileStore;

fn argv(arguments: &[&str]) -> Vec<String> {
    arguments.iter().map(|argument| argument.to_string()).collect()
}

#[test]
fn followup_and_selection_resolve_from_flags_and_prompts() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let shell: HashMap<String, String> = [("UNTYPE_SELECTION_DEFAULT".to_string(), "on".to_string())].into_iter().collect();
    let config = ConfigResolver::new(home, home, shell)
        .resolve(&argv(&["--api-key", "k", "--no-refine", "--followup-default", "on"]))
        .unwrap();
    assert!(config.protocol_config.initial_operators.followup);
    assert!(config.protocol_config.initial_operators.selection);
    assert!(config.prompts.ask_conversation_template.contains("{history}"));

    std::fs::write(PromptFileStore::user_directory(home).join("013-selection-context-template.txt"), "no placeholder")
        .unwrap();
    assert!(ConfigResolver::new(home, home, HashMap::new()).resolve(&argv(&["--api-key", "k", "--no-refine"])).is_err());

    #[cfg(feature = "protocol")]
    {
        let legacy = r#"{"refine":true,"translate":false,"clipboard":false,"input":true,"ask":true}"#;
        let decoded: untype_core::resolved_config::OperatorState = serde_json::from_str(legacy).unwrap();
        assert!(decoded.ask && !decoded.followup && !decoded.selection);
    }
}
