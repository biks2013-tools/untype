//! Port of Tests/UntypeMacTests/AlternativeLLMTests.swift
//!
//! Here are the tests of that file that only need `ConfigResolver`. Left for
//! the modules they need (the protocol controller, `UntypeUISettings`):
//! alternativeOperatorSendsRefineToTheAlternativeLLM,
//! withoutTheAlternativeOperatorThePrimaryLLMIsUsed,
//! alternativeOperatorSendsAskAndTranslateToTheAlternativeLLM,
//! unconfiguredAlternativeLLMNeverFallsBackToThePrimary,
//! uiSettingsPassTheAlternativeLLMOnlyWhenComplete,
//! uiSettingsStoreRoundTripsTheAlternativeLLM,
//! secondAlternativeLLMSettingsRoundTrip, and the last part of
//! secondAlternativeLLMIsResolvedIndependentlyAndReachesTheSessionArguments
//! (from `UntypeUISettings.default.merged` on).

use std::collections::HashMap;

use untype_core::config_resolver::ConfigResolver;
use untype_core::resolved_config::{LLMProvider, ProviderConfig, ResolvedConfig};
use untype_core::untype_error::UntypeError;

fn shell(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect()
}

fn argv(arguments: &[&str]) -> Vec<String> {
    arguments.iter().map(|argument| argument.to_string()).collect()
}

#[test]
fn alternative_llm_is_resolved_from_its_own_provider_and_model() {
    let temp = tempfile::tempdir().unwrap();
    let shell = shell(&[
        ("AZURE_OPENAI_API_KEY", "azure-key"),
        ("AZURE_OPENAI_ENDPOINT", "https://example.openai.azure.com"),
        ("AZURE_OPENAI_DEPLOYMENT", "primary-deployment"),
        ("UNTYPE_ALT_LLM_PROVIDER", "azure-openai"),
        ("UNTYPE_ALT_LLM_MODEL", "gpt-5-mini"),
    ]);
    let config = ConfigResolver::new(temp.path(), temp.path(), shell)
        .resolve(&argv(&["--api-key", "k", "--no-refine", "--alternative-default", "on"]))
        .unwrap();

    let alternative = config.alternative_llm.clone().unwrap();
    assert!(alternative.enabled);
    assert_eq!(alternative.provider, LLMProvider::AzureOpenAI);
    assert_eq!(alternative.model, "gpt-5-mini");
    assert_eq!(
        alternative.provider_config,
        ProviderConfig::AzureOpenAI {
            api_key: "azure-key".to_string(),
            endpoint: "https://example.openai.azure.com".to_string(),
            deployment: "gpt-5-mini".to_string(),
            api_version: "2024-10-21".to_string(),
        }
    );
    assert_eq!(alternative.system_prompt, config.llm.system_prompt);
    assert!(config.protocol_config.initial_operators.alternative);
}

#[test]
fn alternative_llm_is_absent_when_no_provider_is_set() {
    let temp = tempfile::tempdir().unwrap();
    let config = ConfigResolver::new(temp.path(), temp.path(), HashMap::new())
        .resolve(&argv(&["--api-key", "k", "--no-refine"]))
        .unwrap();

    assert_eq!(config.alternative_llm, None);
    assert!(!config.protocol_config.initial_operators.alternative);
}

#[test]
fn alternative_llm_requires_both_provider_and_model_and_its_credentials() {
    let temp = tempfile::tempdir().unwrap();
    let resolve = |shell: HashMap<String, String>, extra: &[&str]| -> Result<ResolvedConfig, UntypeError> {
        let mut arguments = argv(&["--api-key", "k", "--no-refine"]);
        arguments.extend(argv(extra));
        ConfigResolver::new(temp.path(), temp.path(), shell).resolve(&arguments)
    };

    assert!(resolve(HashMap::new(), &["--alt-llm-provider", "google"]).is_err());
    assert!(resolve(HashMap::new(), &["--alt-llm-model", "gemini-3"]).is_err());
    assert!(resolve(HashMap::new(), &["--alt-llm-provider", "nope", "--alt-llm-model", "m"]).is_err());
    assert!(resolve(HashMap::new(), &["--alt-llm-provider", "google", "--alt-llm-model", "gemini-3"]).is_err());
    assert!(resolve(shell(&[("GOOGLE_API_KEY", "g")]), &["--alt-llm-provider", "google", "--alt-llm-model", "gemini-3"]).is_ok());
}

/// The part of the Swift test before `UntypeUISettings` comes in.
#[test]
fn second_alternative_llm_is_resolved_independently_and_reaches_the_session_arguments() {
    let temp = tempfile::tempdir().unwrap();
    let shell = shell(&[("DEEPSEEK_API_KEY", "ds-key"), ("GOOGLE_API_KEY", "g-key")]);
    let config = ConfigResolver::new(temp.path(), temp.path(), shell)
        .resolve(&argv(&[
            "--api-key", "k", "--no-refine",
            "--alt-llm-provider", "deepseek", "--alt-llm-model", "deepseek-flash",
            "--alt2-llm-provider", "google", "--alt2-llm-model", "gemini-3.8-flash",
        ]))
        .unwrap();
    assert_eq!(config.alternative_llm.as_ref().map(|llm| llm.model.as_str()), Some("deepseek-flash"));
    let second = config.alternative_llm2.clone().unwrap();
    assert_eq!(second.provider, LLMProvider::Google);
    assert_eq!(second.model, "gemini-3.8-flash");
    assert_eq!(second.provider_config, ProviderConfig::Google { api_key: "g-key".to_string() });
    assert_eq!(second.system_prompt, config.llm.system_prompt);

    // Same rules as the first slot: both values, and the provider's key.
    assert!(
        ConfigResolver::new(temp.path(), temp.path(), HashMap::new())
            .resolve(&argv(&["--api-key", "k", "--no-refine", "--alt2-llm-model", "gemini-3.8-flash"]))
            .is_err()
    );
    assert!(
        ConfigResolver::new(temp.path(), temp.path(), HashMap::new())
            .resolve(&argv(&[
                "--api-key", "k", "--no-refine", "--alt2-llm-provider", "google", "--alt2-llm-model", "gemini-3.8-flash",
            ]))
            .is_err()
    );
}
