//! Port of Tests/UntypeMacTests/UntypeCommandTests.swift
//!
//! Here are the tests of that file that exercise `ConfigResolver`,
//! `UntypeEnvTemplate`, `Dotenv` and `BundledAppLaunch`. The tests that run
//! `UntypeCommand` are left for its port: helpWritesToStdoutAndExitsZero,
//! versionWritesSemanticVersionAndExitsZero, uiCommandDispatchesNativeLauncher,
//! uiCommandMapsLauncherUntypeErrors,
//! missingDefaultProviderApiKeyExitsWithConfigurationError,
//! missingProviderApiKeyStillProvisionsPromptFilesAtStartup,
//! unknownFlagExitsWithConfigurationError,
//! commandStartsRuntimeWaitsThenStopsWithPendingSubmit,
//! commandReturnsRecordedRuntimeFailureAfterShutdown.
//!
//! `#expect(throws: UntypeError.self)` is `is_err()` here: `resolve` returns
//! `Result<_, UntypeError>`, so the type of the error is fixed.

use std::collections::{HashMap, HashSet};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use untype_core::bundled_app_launch::BundledAppLaunch;
use untype_core::config_resolver::ConfigResolver;
use untype_core::dotenv::Dotenv;
use untype_core::env_chain::EnvSource;
use untype_core::env_template::UntypeEnvTemplate;
use untype_core::prompt_config::UntypePromptDefaults;
use untype_core::resolved_config::{
    InteractionMode, LLMProvider, OutputMode, ProviderConfig, STTProvider, TranslationPolicy,
};
use untype_core::swift_compat;
use untype_core::untype_error::UntypeError;

fn shell(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect()
}

fn argv(arguments: &[&str]) -> Vec<String> {
    arguments.iter().map(|argument| argument.to_string()).collect()
}

fn resolver(temp: &tempfile::TempDir, pairs: &[(&str, &str)]) -> ConfigResolver {
    ConfigResolver::new(temp.path(), temp.path(), shell(pairs))
}

fn config_directory(temp: &tempfile::TempDir) -> PathBuf {
    temp.path().join(".tool-agents").join("untype")
}

fn make_prompt_directory(temp: &tempfile::TempDir) -> PathBuf {
    let prompt_directory = config_directory(temp).join("prompts");
    std::fs::create_dir_all(&prompt_directory).unwrap();
    prompt_directory
}

fn path_string(path: &Path) -> String {
    swift_compat::path_string(path)
}

#[test]
fn bundled_app_launch_without_arguments_dispatches_ui() {
    let app_url = Path::new("/Applications/untype.app");

    assert!(BundledAppLaunch::should_launch_ui(&argv(&[]), Some(app_url)));
    assert!(BundledAppLaunch::should_launch_ui(&argv(&["-psn_0_12345"]), Some(app_url)));
    assert!(BundledAppLaunch::should_launch_ui(&argv(&["ui"]), Some(Path::new("/tmp/untype"))));
    assert!(!BundledAppLaunch::should_launch_ui(&argv(&["--help"]), Some(app_url)));
    assert!(!BundledAppLaunch::should_launch_ui(&argv(&[]), Some(Path::new("/tmp/untype"))));
}

#[test]
fn local_env_beats_shell_environment() {
    let temp = tempfile::tempdir().unwrap();
    std::fs::write(temp.path().join(".env"), "SONIOX_API_KEY=local-key\n").unwrap();
    let resolver = resolver(&temp, &[("SONIOX_API_KEY", "shell-key")]);

    let config = resolver.resolve(&argv(&["--no-refine"])).unwrap();

    assert_eq!(config.api_key, "local-key");
    assert_eq!(config.api_key_source, EnvSource::LocalEnv);
}

#[test]
fn flag_beats_local_env() {
    let temp = tempfile::tempdir().unwrap();
    std::fs::write(temp.path().join(".env"), "SONIOX_API_KEY=local-key\n").unwrap();
    let resolver = resolver(&temp, &[]);

    let config = resolver.resolve(&argv(&["--api-key", "flag-key", "--no-refine"])).unwrap();

    assert_eq!(config.api_key, "flag-key");
    assert_eq!(config.api_key_source, EnvSource::Flag);
}

#[test]
fn release_latency_logging_is_disabled_by_default_with_documented_user_path() {
    let temp = tempfile::tempdir().unwrap();
    let resolver = resolver(&temp, &[]);

    let config = resolver.resolve(&argv(&["--api-key", "test-key", "--no-refine"])).unwrap();

    assert!(!config.release_latency_logging.enabled);
    assert_eq!(config.release_latency_logging.path, path_string(&config_directory(&temp).join("release-latency.jsonl")));
    assert!(!config.release_latency_logging.reset_on_start);
}

#[test]
fn release_latency_logging_can_be_enabled_by_env_and_path_overridden_by_flag() {
    let temp = tempfile::tempdir().unwrap();
    let env_path = path_string(&temp.path().join("env.jsonl"));
    let resolver = resolver(
        &temp,
        &[
            ("SONIOX_API_KEY", "test-key"),
            ("UNTYPE_RELEASE_LATENCY_LOG", "on"),
            ("UNTYPE_RELEASE_LATENCY_LOG_RESET_ON_START", "on"),
            ("UNTYPE_RELEASE_LATENCY_LOG_PATH", &env_path),
        ],
    );
    let flag_path = path_string(&temp.path().join("flag.jsonl"));

    let config = resolver.resolve(&argv(&["--no-refine", "--release-latency-log-path", &flag_path])).unwrap();

    assert!(config.release_latency_logging.enabled);
    assert_eq!(config.release_latency_logging.path, flag_path);
    assert!(config.release_latency_logging.reset_on_start);
}

#[test]
fn release_latency_log_reset_on_start_can_be_disabled_by_environment() {
    let temp = tempfile::tempdir().unwrap();
    let resolver = resolver(
        &temp,
        &[
            ("SONIOX_API_KEY", "test-key"),
            ("UNTYPE_RELEASE_LATENCY_LOG", "on"),
            ("UNTYPE_RELEASE_LATENCY_LOG_RESET_ON_START", "off"),
        ],
    );

    let config = resolver.resolve(&argv(&["--no-refine"])).unwrap();

    assert!(config.release_latency_logging.enabled);
    assert!(!config.release_latency_logging.reset_on_start);
}

#[test]
fn release_latency_log_reset_on_start_rejects_invalid_boolean() {
    let temp = tempfile::tempdir().unwrap();
    let resolver =
        resolver(&temp, &[("SONIOX_API_KEY", "test-key"), ("UNTYPE_RELEASE_LATENCY_LOG_RESET_ON_START", "maybe")]);

    assert!(resolver.resolve(&argv(&["--no-refine"])).is_err());
}

#[test]
fn prompt_files_are_provisioned_and_loaded_from_user_config_folder() {
    let temp = tempfile::tempdir().unwrap();
    let resolver = resolver(&temp, &[]);

    let config = resolver.resolve(&argv(&["--api-key", "test-key", "--no-refine"])).unwrap();

    let prompt_directory = config_directory(&temp).join("prompts");
    for file in UntypePromptDefaults::PROMPT_FILES {
        assert!(prompt_directory.join(file.name).exists());
    }
    assert_eq!(config.prompts.refinement_system_prompt, UntypePromptDefaults::REFINEMENT_SYSTEM_PROMPT);
    assert_eq!(config.prompts.translation_system_prompt, UntypePromptDefaults::TRANSLATION_SYSTEM_PROMPT);
    assert_eq!(config.prompts.translation_user_prompt_template, UntypePromptDefaults::TRANSLATION_USER_PROMPT_TEMPLATE);
    assert_eq!(config.prompts.composite_system_prompt, UntypePromptDefaults::COMPOSITE_SYSTEM_PROMPT);
    assert_eq!(
        config.prompts.composite_refinement_prompt_template,
        UntypePromptDefaults::COMPOSITE_REFINEMENT_PROMPT_TEMPLATE
    );
    assert_eq!(
        config.prompts.composite_translation_prompt_template,
        UntypePromptDefaults::COMPOSITE_TRANSLATION_PROMPT_TEMPLATE
    );
    assert_eq!(config.prompts.soniox_transcription_context, None);
    assert_eq!(config.prompts.eleven_labs_previous_text, None);
    assert!(config.prompts.eleven_labs_keyterms.is_empty());
}

#[test]
fn default_env_template_is_provisioned_when_missing_and_changes_no_value() {
    let temp = tempfile::tempdir().unwrap();
    let resolver = resolver(&temp, &[]);
    let env_url = config_directory(&temp).join(".env");
    assert!(!env_url.exists());

    // Provisioning must not supply the missing API key: the no-fallback error still fires.
    assert!(resolver.resolve(&argv(&["--no-refine"])).is_err());

    assert!(env_url.exists());
    let attributes = std::fs::metadata(&env_url).unwrap();
    assert_eq!(attributes.permissions().mode() & 0o7777, 0o600);

    let written = std::fs::read_to_string(&env_url).unwrap();
    assert_eq!(written, UntypeEnvTemplate::CONTENT);
    for line in written.split('\n') {
        let trimmed = swift_compat::trim_whitespaces(line);
        assert!(trimmed.is_empty() || trimmed.starts_with('#'), "template line must be blank or a comment: {line}");
    }
    assert!(Dotenv::read_if_exists(&env_url).unwrap().is_empty());

    // A later resolve with the key on the CLI succeeds and leaves the template in place.
    let config = resolver.resolve(&argv(&["--api-key", "test-key", "--no-refine"])).unwrap();
    assert_eq!(config.api_key, "test-key");
    assert_eq!(std::fs::read_to_string(&env_url).unwrap(), UntypeEnvTemplate::CONTENT);
}

#[test]
fn default_env_template_never_overwrites_existing_file() {
    let temp = tempfile::tempdir().unwrap();
    let directory = config_directory(&temp);
    std::fs::create_dir_all(&directory).unwrap();
    let env_url = directory.join(".env");
    std::fs::write(&env_url, "SONIOX_API_KEY=from-file\n").unwrap();

    let resolver = resolver(&temp, &[]);
    let config = resolver.resolve(&argv(&["--no-refine"])).unwrap();

    assert_eq!(config.api_key, "from-file");
    assert_eq!(std::fs::read_to_string(&env_url).unwrap(), "SONIOX_API_KEY=from-file\n");
}

#[test]
fn default_env_template_documents_every_configuration_variable() {
    let expected: HashSet<String> = [
        "SONIOX_API_KEY", "SONIOX_API_KEY_EXPIRES_AT", "SONIOX_ORGANIZATION_API_KEY", "ELEVENLABS_API_KEY", "ELEVENLABS_API_KEY_EXPIRES_AT",
        "UNTYPE_STT_PROVIDER", "UNTYPE_MODEL", "UNTYPE_ENDPOINT", "UNTYPE_LANGUAGES", "UNTYPE_SAMPLE_RATE",
        "UNTYPE_ENABLE_ENDPOINT_DETECTION", "UNTYPE_QUICK_CLOSE",
        "UNTYPE_REFINE", "UNTYPE_LLM_PROVIDER", "UNTYPE_LLM_MODEL",
        "AZURE_OPENAI_API_KEY", "AZURE_OPENAI_ENDPOINT", "AZURE_OPENAI_DEPLOYMENT", "AZURE_OPENAI_API_VERSION",
        "GOOGLE_API_KEY", "ANTHROPIC_API_KEY", "ANTHROPIC_FOUNDRY_API_KEY", "ANTHROPIC_FOUNDRY_RESOURCE", "ANTHROPIC_FOUNDRY_BASE_URL", "DEEPSEEK_API_KEY", "DEEPSEEK_API_BASE",
        "UNTYPE_LLM_MAX_OUTPUT_TOKENS", "UNTYPE_LLM_REASONING_EFFORT", "UNTYPE_LLM_STREAMING",
        "UNTYPE_INTERACTION_MODE", "UNTYPE_OUTPUT_MODE", "UNTYPE_GUARD_PHRASE", "UNTYPE_VOICE_COMMANDS", "UNTYPE_COMMAND_PHRASE",
        "UNTYPE_SECTION_END_PHRASE", "UNTYPE_SECTION_CANCEL_PHRASE", "UNTYPE_LITERAL_NEXT_PHRASE",
        "UNTYPE_REFINE_DEFAULT", "UNTYPE_TRANSLATE_DEFAULT", "UNTYPE_CLIPBOARD_DEFAULT", "UNTYPE_INPUT_DEFAULT", "UNTYPE_ASK_DEFAULT", "UNTYPE_FOLLOWUP_DEFAULT", "UNTYPE_SELECTION_DEFAULT", "UNTYPE_ALTERNATIVE_DEFAULT", "UNTYPE_SCREENSHOT_DEFAULT", "UNTYPE_WINDOWTEXT_DEFAULT", "UNTYPE_ALT_LLM_PROVIDER", "UNTYPE_ALT_LLM_MODEL", "UNTYPE_ALT2_LLM_PROVIDER", "UNTYPE_ALT2_LLM_MODEL", "UNTYPE_ASK_MAX_OUTPUT_TOKENS",
        "UNTYPE_TRANSLATION_POLICY", "UNTYPE_PROTOCOL_OUTPUT",
        "UNTYPE_VERBOSE", "UNTYPE_RELEASE_LATENCY_LOG", "UNTYPE_RELEASE_LATENCY_LOG_PATH",
        "UNTYPE_RELEASE_LATENCY_LOG_RESET_ON_START",
    ]
    .into_iter()
    .map(str::to_string)
    .collect();
    let documented: HashSet<String> = UntypeEnvTemplate::variable_names().into_iter().collect();
    let mut missing: Vec<&String> = expected.difference(&documented).collect();
    missing.sort();
    let mut extra: Vec<&String> = documented.difference(&expected).collect();
    extra.sort();
    assert_eq!(documented, expected, "missing: {missing:?}; extra: {extra:?}");
    assert_eq!(UntypeEnvTemplate::variable_names().len(), expected.len(), "duplicate variable lines in template");
}

#[test]
fn custom_prompt_files_are_loaded_from_user_config_folder() {
    let temp = tempfile::tempdir().unwrap();
    let prompt_directory = make_prompt_directory(&temp);
    let write = |name: &str, content: &str| std::fs::write(prompt_directory.join(name), content).unwrap();
    write("001-refinement-system.txt", "Refine as terse technical prose.");
    write("002-translation-system.txt", "Translate with identifier preservation.");
    write("003-translation-user-template.txt", "Target={target_language}\n{text}");
    write("004-soniox-transcription-context.txt", "This dictation is about Swift package maintenance.");
    write("007-composite-refine-translate-system.txt", "Do both steps and return JSON.");
    write("008-composite-refinement-template.txt", "Clean {text}");
    write("009-composite-translation-template.txt", "Translate to {target_language}");
    let resolver = resolver(&temp, &[]);

    let config = resolver.resolve(&argv(&["--api-key", "test-key", "--no-refine"])).unwrap();

    assert_eq!(config.prompts.refinement_system_prompt, "Refine as terse technical prose.");
    assert_eq!(config.prompts.translation_system_prompt, "Translate with identifier preservation.");
    assert_eq!(config.prompts.translation_user_prompt_template, "Target={target_language}\n{text}");
    assert_eq!(config.prompts.composite_system_prompt, "Do both steps and return JSON.");
    assert_eq!(config.prompts.composite_refinement_prompt_template, "Clean {text}");
    assert_eq!(config.prompts.composite_translation_prompt_template, "Translate to {target_language}");
    assert_eq!(
        config.prompts.soniox_transcription_context.as_deref(),
        Some("This dictation is about Swift package maintenance.")
    );
}

#[test]
fn empty_required_prompt_file_raises_configuration_error() {
    let temp = tempfile::tempdir().unwrap();
    let prompt_directory = make_prompt_directory(&temp);
    std::fs::write(prompt_directory.join("001-refinement-system.txt"), "").unwrap();
    let resolver = resolver(&temp, &[]);

    assert!(resolver.resolve(&argv(&["--api-key", "test-key", "--no-refine"])).is_err());
}

#[test]
fn translation_prompt_template_must_contain_required_placeholders() {
    let temp = tempfile::tempdir().unwrap();
    let prompt_directory = make_prompt_directory(&temp);
    std::fs::write(prompt_directory.join("003-translation-user-template.txt"), "Translate now.").unwrap();
    let resolver = resolver(&temp, &[]);

    assert!(resolver.resolve(&argv(&["--api-key", "test-key", "--no-refine"])).is_err());
}

#[test]
fn composite_prompt_templates_must_contain_required_placeholders() {
    let temp = tempfile::tempdir().unwrap();
    let prompt_directory = make_prompt_directory(&temp);
    std::fs::write(prompt_directory.join("008-composite-refinement-template.txt"), "Clean without source placeholder.")
        .unwrap();
    let first_resolver = resolver(&temp, &[]);

    assert!(first_resolver.resolve(&argv(&["--api-key", "test-key", "--no-refine"])).is_err());

    let second_temp = tempfile::tempdir().unwrap();
    let second_prompt_directory = make_prompt_directory(&second_temp);
    std::fs::write(
        second_prompt_directory.join("009-composite-translation-template.txt"),
        "Translate without target placeholder.",
    )
    .unwrap();
    let second_resolver = resolver(&second_temp, &[]);

    assert!(second_resolver.resolve(&argv(&["--api-key", "test-key", "--no-refine"])).is_err());
}

#[test]
fn eleven_labs_prompt_constraints_are_validated_at_startup() {
    let temp = tempfile::tempdir().unwrap();
    let prompt_directory = make_prompt_directory(&temp);
    std::fs::write(
        prompt_directory.join("005-elevenlabs-previous-text.txt"),
        "This previous text prompt is intentionally far longer than fifty chars.",
    )
    .unwrap();
    let resolver = resolver(&temp, &[]);

    assert!(
        resolver
            .resolve(&argv(&["--stt-provider", "elevenlabs", "--elevenlabs-api-key", "xi-key", "--no-refine"]))
            .is_err()
    );
}

#[test]
fn user_env_beats_shell_environment() {
    let temp = tempfile::tempdir().unwrap();
    let user_config = config_directory(&temp);
    std::fs::create_dir_all(&user_config).unwrap();
    std::fs::write(user_config.join(".env"), "SONIOX_API_KEY=user-key\n").unwrap();
    let resolver = resolver(&temp, &[("SONIOX_API_KEY", "shell-key")]);

    let config = resolver.resolve(&argv(&["--no-refine"])).unwrap();

    assert_eq!(config.api_key, "user-key");
    assert_eq!(config.api_key_source, EnvSource::UserEnv);
}

#[test]
fn local_dotenv_parsing_edge_cases_match_source_contract() {
    let temp = tempfile::tempdir().unwrap();
    std::fs::write(
        temp.path().join(".env"),
        "# comment-only line\nexport SONIOX_API_KEY=\"quoted-local-key\"\nUNTYPE_MODEL='quoted-model'\nUNTYPE_LANGUAGES=el,en # inline comment\n",
    )
    .unwrap();
    let resolver = resolver(&temp, &[]);

    let config = resolver.resolve(&argv(&["--no-refine"])).unwrap();

    assert_eq!(config.api_key, "quoted-local-key");
    assert_eq!(config.api_key_source, EnvSource::LocalEnv);
    assert_eq!(config.model, "quoted-model");
    assert_eq!(config.languages, ["el", "en"]);
}

#[test]
fn empty_and_whitespace_only_dotenv_values_fall_through_to_lower_priority_sources() {
    let temp = tempfile::tempdir().unwrap();
    std::fs::write(temp.path().join(".env"), "SONIOX_API_KEY=    \nUNTYPE_MODEL=").unwrap();
    let resolver = resolver(&temp, &[("SONIOX_API_KEY", "shell-key"), ("UNTYPE_MODEL", "shell-model")]);

    let config = resolver.resolve(&argv(&["--no-refine"])).unwrap();

    assert_eq!(config.api_key, "shell-key");
    assert_eq!(config.api_key_source, EnvSource::ShellEnv);
    assert_eq!(config.model, "shell-model");
}

#[test]
fn legacy_config_folder_without_current_folder_raises_migration_hint() {
    let temp = tempfile::tempdir().unwrap();
    let legacy_config = temp.path().join(".tool-agents").join("mic-tool-ts");
    std::fs::create_dir_all(&legacy_config).unwrap();
    let resolver = resolver(&temp, &[("SONIOX_API_KEY", "shell-key")]);

    assert_eq!(
        resolver.resolve(&argv(&["--no-refine"])).unwrap_err(),
        UntypeError::missing_configuration(
            "Config folder not found at ~/.tool-agents/untype/. Detected legacy folder at ~/.tool-agents/mic-tool-ts/. Migrate with: mv ~/.tool-agents/mic-tool-ts ~/.tool-agents/untype"
        )
    );
}

#[test]
fn legacy_config_folder_does_not_block_when_current_folder_exists() {
    let temp = tempfile::tempdir().unwrap();
    let config_root = temp.path().join(".tool-agents");
    std::fs::create_dir_all(config_root.join("mic-tool-ts")).unwrap();
    std::fs::create_dir_all(config_root.join("untype")).unwrap();
    let resolver = resolver(&temp, &[("SONIOX_API_KEY", "shell-key")]);

    let config = resolver.resolve(&argv(&["--no-refine"])).unwrap();

    assert_eq!(config.api_key, "shell-key");
}

#[test]
fn resolves_documented_provider_defaults_with_refine_disabled() {
    let temp = tempfile::tempdir().unwrap();
    let resolver = resolver(&temp, &[]);

    let config = resolver.resolve(&argv(&["--api-key", "flag-key", "--no-refine"])).unwrap();

    assert_eq!(config.stt_provider, STTProvider::Soniox);
    assert_eq!(config.model, "stt-rt-v6");
    assert_eq!(config.endpoint, "wss://stt-rt.soniox.com/transcribe-websocket");
    assert_eq!(config.languages, ["el", "en"]);
    assert_eq!(config.sample_rate, 16_000);
    assert!(config.enable_endpoint_detection);
    assert!(!config.quick_close);
    assert_eq!(config.output_mode, OutputMode::Overwrite);
    assert_eq!(config.protocol_config.interaction_mode, InteractionMode::Dictation);
    assert_eq!(config.protocol_config.translation_policy, TranslationPolicy::Opposite);
    assert!(!config.llm.enabled);
}

#[test]
fn eleven_labs_provider_requires_its_own_api_key_only() {
    let temp = tempfile::tempdir().unwrap();
    let resolver = resolver(&temp, &[("SONIOX_API_KEY", "soniox-key")]);

    assert!(resolver.resolve(&argv(&["--stt-provider", "elevenlabs", "--no-refine"])).is_err());
}

#[test]
fn google_provider_uses_google_api_key_and_its_defaults() {
    let temp = tempfile::tempdir().unwrap();
    let resolver = resolver(&temp, &[("GOOGLE_API_KEY", "google-key")]);

    let config = resolver.resolve(&argv(&["--stt-provider", "google", "--no-refine"])).unwrap();

    assert_eq!(config.stt_provider, STTProvider::Google);
    assert_eq!(config.api_key, "google-key");
    assert_eq!(config.api_key_env_name, "GOOGLE_API_KEY");
    assert_eq!(config.model, "gemini-3.5-transcribe-live");
    assert_eq!(
        config.endpoint,
        "wss://generativelanguage.googleapis.com/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent"
    );
    assert_eq!(config.languages, ["el", "en"]);
}

#[test]
fn google_provider_requires_its_own_api_key() {
    let temp = tempfile::tempdir().unwrap();
    let resolver = resolver(&temp, &[("SONIOX_API_KEY", "soniox-key")]);

    assert!(resolver.resolve(&argv(&["--stt-provider", "google", "--no-refine"])).is_err());
}

#[test]
fn google_provider_accepts_only_sixteen_kilohertz() {
    let temp = tempfile::tempdir().unwrap();
    let resolver = resolver(&temp, &[]);

    assert!(
        resolver
            .resolve(&argv(&[
                "--stt-provider", "google", "--google-api-key", "google-key", "--sample-rate", "24000", "--no-refine"
            ]))
            .is_err()
    );
}

#[test]
fn eleven_labs_provider_uses_provider_specific_defaults() {
    let temp = tempfile::tempdir().unwrap();
    let resolver = resolver(&temp, &[]);

    let config = resolver
        .resolve(&argv(&["--stt-provider", "elevenlabs", "--elevenlabs-api-key", "xi-key", "--no-refine"]))
        .unwrap();

    assert_eq!(config.stt_provider, STTProvider::Elevenlabs);
    assert_eq!(config.api_key, "xi-key");
    assert_eq!(config.api_key_env_name, "ELEVENLABS_API_KEY");
    assert_eq!(config.model, "scribe_v3_live");
    assert_eq!(config.endpoint, "wss://api.elevenlabs.io/v1/speech-to-text/realtime");
    assert_eq!(config.languages, ["auto"]);
}

#[test]
fn validates_language_auto_cannot_be_combined() {
    let temp = tempfile::tempdir().unwrap();
    let resolver = resolver(&temp, &[]);

    assert!(
        resolver
            .resolve(&argv(&["--api-key", "flag-key", "--language", "auto", "--language", "en", "--no-refine"]))
            .is_err()
    );
}

#[test]
fn hybrid_mode_requires_protocol_output() {
    let temp = tempfile::tempdir().unwrap();
    let resolver = resolver(&temp, &[]);

    assert!(
        resolver.resolve(&argv(&["--api-key", "flag-key", "--interaction-mode", "hybrid", "--no-refine"])).is_err()
    );
}

#[test]
fn endpoint_detection_flag_overrides_environment() {
    let temp = tempfile::tempdir().unwrap();
    let resolver = resolver(&temp, &[("SONIOX_API_KEY", "shell-key"), ("UNTYPE_ENABLE_ENDPOINT_DETECTION", "true")]);

    let config = resolver.resolve(&argv(&["--no-endpoint-detection", "--no-refine"])).unwrap();

    assert!(!config.enable_endpoint_detection);
}

#[test]
fn quick_close_flag_overrides_environment() {
    let temp = tempfile::tempdir().unwrap();
    let resolver = resolver(&temp, &[("SONIOX_API_KEY", "shell-key"), ("UNTYPE_QUICK_CLOSE", "true")]);

    let config = resolver.resolve(&argv(&["--no-quick-close", "--no-refine"])).unwrap();

    assert!(!config.quick_close);
}

#[test]
fn quick_close_can_be_enabled_from_environment() {
    let temp = tempfile::tempdir().unwrap();
    let resolver = resolver(&temp, &[("SONIOX_API_KEY", "shell-key"), ("UNTYPE_QUICK_CLOSE", "on")]);

    let config = resolver.resolve(&argv(&["--no-refine"])).unwrap();

    assert!(config.quick_close);
}

#[test]
fn default_llm_startup_validation_is_fatal_when_refine_enabled() {
    let temp = tempfile::tempdir().unwrap();
    let resolver = resolver(&temp, &[("SONIOX_API_KEY", "shell-key")]);

    assert!(resolver.resolve(&argv(&[])).is_err());
}

#[test]
fn azure_llm_config_resolves_when_required_environment_exists() {
    let temp = tempfile::tempdir().unwrap();
    let resolver = resolver(
        &temp,
        &[
            ("SONIOX_API_KEY", "shell-key"),
            ("AZURE_OPENAI_API_KEY", "azure-key"),
            ("AZURE_OPENAI_ENDPOINT", "https://example.openai.azure.com"),
            ("AZURE_OPENAI_DEPLOYMENT", "deployment-name"),
        ],
    );

    let config = resolver.resolve(&argv(&["--llm-model", "gpt-test"])).unwrap();

    assert!(config.llm.enabled);
    assert_eq!(config.llm.provider, LLMProvider::AzureOpenAI);
    assert_eq!(config.llm.model, "gpt-test");
    assert_eq!(
        config.llm.provider_config,
        ProviderConfig::AzureOpenAI {
            api_key: "azure-key".to_string(),
            endpoint: "https://example.openai.azure.com".to_string(),
            deployment: "deployment-name".to_string(),
            api_version: "2024-10-21".to_string(),
        }
    );
}

#[test]
fn expiry_warning_is_emitted_for_soon_credential() {
    let temp = tempfile::tempdir().unwrap();
    // The Swift formatter (Gregorian, en_US_POSIX, UTC) gives midnight UTC.
    let now: jiff::Timestamp = "2026-05-23T00:00:00Z".parse().unwrap();
    let resolver = resolver(&temp, &[]).with_now(now);

    let config = resolver
        .resolve(&argv(&["--api-key", "flag-key", "--api-key-expires-at", "2026-05-30", "--no-refine"]))
        .unwrap();

    assert_eq!(config.api_key_expires_at.as_deref(), Some("2026-05-30"));
    assert!(
        config
            .warnings
            .contains(&"[untype] WARNING: SONIOX_API_KEY expires in 7 days (2026-05-30). Plan a renewal.".to_string())
    );
}

#[test]
fn llm_tuning_options_resolve_from_flags_and_env_and_default_to_nil() {
    let temp = tempfile::tempdir().unwrap();
    let resolver = resolver(&temp, &[]);
    let defaults = resolver.resolve(&argv(&["--api-key", "k", "--no-refine"])).unwrap();
    assert_eq!(defaults.llm.max_output_tokens, None);
    assert_eq!(defaults.llm.reasoning_effort, None);

    let flagged = resolver
        .resolve(&argv(&[
            "--api-key", "k", "--no-refine", "--llm-max-output-tokens", "600", "--llm-reasoning-effort", "Minimal",
        ]))
        .unwrap();
    assert_eq!(flagged.llm.max_output_tokens, Some(600));
    assert_eq!(flagged.llm.reasoning_effort.as_deref(), Some("minimal"));

    let env_resolver = ConfigResolver::new(
        temp.path(),
        temp.path(),
        shell(&[("UNTYPE_LLM_MAX_OUTPUT_TOKENS", "300"), ("UNTYPE_LLM_REASONING_EFFORT", "high")]),
    );
    let from_env = env_resolver.resolve(&argv(&["--api-key", "k", "--no-refine"])).unwrap();
    assert_eq!(from_env.llm.max_output_tokens, Some(300));
    assert_eq!(from_env.llm.reasoning_effort.as_deref(), Some("high"));
}

#[test]
fn llm_streaming_defaults_to_off_when_unset() {
    let temp = tempfile::tempdir().unwrap();
    let resolver = resolver(&temp, &[]);

    let config = resolver.resolve(&argv(&["--api-key", "flag-key", "--no-refine"])).unwrap();

    assert!(!config.llm.streaming_enabled);
}

#[test]
fn llm_streaming_flag_enables_streaming() {
    let temp = tempfile::tempdir().unwrap();
    let resolver = resolver(&temp, &[]);

    let config = resolver.resolve(&argv(&["--api-key", "flag-key", "--no-refine", "--llm-streaming"])).unwrap();

    assert!(config.llm.streaming_enabled);
}

#[test]
fn no_llm_streaming_flag_disables_streaming() {
    let temp = tempfile::tempdir().unwrap();
    let resolver = resolver(&temp, &[]);

    let config = resolver.resolve(&argv(&["--api-key", "flag-key", "--no-refine", "--no-llm-streaming"])).unwrap();

    assert!(!config.llm.streaming_enabled);
}

#[test]
fn llm_streaming_can_be_enabled_from_environment() {
    let temp = tempfile::tempdir().unwrap();
    let resolver = resolver(&temp, &[("SONIOX_API_KEY", "shell-key"), ("UNTYPE_LLM_STREAMING", "on")]);

    let config = resolver.resolve(&argv(&["--no-refine"])).unwrap();

    assert!(config.llm.streaming_enabled);
}

#[test]
fn llm_streaming_env_off_is_honored() {
    let temp = tempfile::tempdir().unwrap();
    let resolver = resolver(&temp, &[("SONIOX_API_KEY", "shell-key"), ("UNTYPE_LLM_STREAMING", "off")]);

    let config = resolver.resolve(&argv(&["--no-refine"])).unwrap();

    assert!(!config.llm.streaming_enabled);
}

#[test]
fn llm_streaming_flag_overrides_environment() {
    let temp = tempfile::tempdir().unwrap();
    let resolver = resolver(&temp, &[("SONIOX_API_KEY", "shell-key"), ("UNTYPE_LLM_STREAMING", "on")]);

    let config = resolver.resolve(&argv(&["--no-refine", "--no-llm-streaming"])).unwrap();

    assert!(!config.llm.streaming_enabled);
}

#[test]
fn llm_streaming_rejects_invalid_environment_boolean() {
    let temp = tempfile::tempdir().unwrap();
    let resolver = resolver(&temp, &[("SONIOX_API_KEY", "shell-key"), ("UNTYPE_LLM_STREAMING", "maybe")]);

    assert!(resolver.resolve(&argv(&["--no-refine"])).is_err());
}

#[test]
fn llm_tuning_options_reject_invalid_values() {
    let temp = tempfile::tempdir().unwrap();
    let resolver = resolver(&temp, &[]);

    assert!(resolver.resolve(&argv(&["--api-key", "k", "--no-refine", "--llm-max-output-tokens", "zero"])).is_err());
    assert!(resolver.resolve(&argv(&["--api-key", "k", "--no-refine", "--llm-max-output-tokens", "0"])).is_err());
    assert!(resolver.resolve(&argv(&["--api-key", "k", "--no-refine", "--llm-reasoning-effort", "extreme"])).is_err());
}

#[test]
fn azure_anthropic_resolves_foundry_base_url_from_resource_or_base_url() {
    let temp = tempfile::tempdir().unwrap();
    let base =
        shell(&[("SONIOX_API_KEY", "stt"), ("UNTYPE_LLM_PROVIDER", "azure-anthropic"), ("UNTYPE_LLM_MODEL", "claude-opus-5-5")]);

    let mut shell = base.clone();
    shell.insert("ANTHROPIC_FOUNDRY_API_KEY".to_string(), "foundry-key".to_string());
    shell.insert("ANTHROPIC_FOUNDRY_RESOURCE".to_string(), "my-resource".to_string());
    let from_resource = ConfigResolver::new(temp.path(), temp.path(), shell.clone()).resolve(&argv(&[])).unwrap();
    assert_eq!(from_resource.llm.provider, LLMProvider::AzureAnthropic);
    assert_eq!(from_resource.llm.model, "claude-opus-5-5");
    assert_eq!(
        from_resource.llm.provider_config,
        ProviderConfig::Anthropic {
            api_key: "foundry-key".to_string(),
            base_url: "https://my-resource.services.ai.azure.com/anthropic".to_string(),
        }
    );

    shell.remove("ANTHROPIC_FOUNDRY_RESOURCE");
    shell.insert("ANTHROPIC_FOUNDRY_BASE_URL".to_string(), "https://custom.example/anthropic".to_string());
    let from_base_url = ConfigResolver::new(temp.path(), temp.path(), shell).resolve(&argv(&[])).unwrap();
    assert_eq!(
        from_base_url.llm.provider_config,
        ProviderConfig::Anthropic {
            api_key: "foundry-key".to_string(),
            base_url: "https://custom.example/anthropic".to_string(),
        }
    );
}

#[test]
fn azure_anthropic_requires_key_and_exactly_one_endpoint_setting() {
    let temp = tempfile::tempdir().unwrap();
    let base =
        shell(&[("SONIOX_API_KEY", "stt"), ("UNTYPE_LLM_PROVIDER", "azure-anthropic"), ("UNTYPE_LLM_MODEL", "claude-opus-5-5")]);

    assert!(ConfigResolver::new(temp.path(), temp.path(), base.clone()).resolve(&argv(&[])).is_err());
    let mut no_endpoint = base.clone();
    no_endpoint.insert("ANTHROPIC_FOUNDRY_API_KEY".to_string(), "foundry-key".to_string());
    assert!(ConfigResolver::new(temp.path(), temp.path(), no_endpoint.clone()).resolve(&argv(&[])).is_err());
    let mut both = no_endpoint.clone();
    both.insert("ANTHROPIC_FOUNDRY_RESOURCE".to_string(), "my-resource".to_string());
    both.insert(
        "ANTHROPIC_FOUNDRY_BASE_URL".to_string(),
        "https://my-resource.services.ai.azure.com/anthropic".to_string(),
    );
    assert!(ConfigResolver::new(temp.path(), temp.path(), both).resolve(&argv(&[])).is_err());
    // Refinement off: no Foundry settings needed.
    ConfigResolver::new(temp.path(), temp.path(), base).resolve(&argv(&["--no-refine"])).unwrap();
}
