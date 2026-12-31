//! Port of Sources/UntypeCore/ConfigResolver.swift

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use crate::env_chain::{EnvChain, EnvSource, EnvValue};
use crate::env_template::UntypeEnvTemplate;
use crate::google_transcriber::GoogleTranscriber;
use crate::prompt_config::{PromptConfig, UntypePromptDefaults};
use crate::release_latency_logging_config::ReleaseLatencyLoggingConfig;
use crate::resolved_config::{
    InteractionMode, LLMConfig, LLMProvider, MarkerConfig, OperatorState, OutputMode, ProtocolRuntimeConfig,
    ProtocolSettingSource, ProtocolSettingSources, ProviderConfig, ResolvedConfig, STTProvider, TranslationPolicy,
};
use crate::swift_compat;
use crate::untype_error::UntypeError;
use crate::untype_home::untype_home_directory;

#[derive(Clone, Debug)]
pub struct ConfigResolver {
    cwd: PathBuf,
    home: PathBuf,
    shell: HashMap<String, String>,
    now: jiff::Timestamp,
    require_protocol_output_for_hybrid: bool,
    validate_llm_provider_config: bool,
}

impl ConfigResolver {
    const DEFAULT_SONIOX_LANGUAGES: &'static str = "el,en";
    const DEFAULT_ELEVEN_LABS_LANGUAGES: &'static str = "auto";
    const DEFAULT_GOOGLE_LANGUAGES: &'static str = "el,en";
    const DEFAULT_SAMPLE_RATE: i64 = 16_000;
    /// A `Set<Int>` in Swift; only membership and the sorted list are used.
    const ELEVEN_LABS_SAMPLE_RATES: [i64; 6] = [8_000, 16_000, 22_050, 24_000, 44_100, 48_000];
    const DEFAULT_GUARD_PHRASE: &'static str = "τέλος εντολής";
    const DEFAULT_COMMAND_PHRASE: &'static str = "command";
    const DEFAULT_SECTION_END_PHRASE: &'static str = "command send";
    const DEFAULT_SECTION_CANCEL_PHRASE: &'static str = "command cancel";
    const DEFAULT_LITERAL_NEXT_PHRASE: &'static str = "literal phrase";
    const DEFAULT_LLM_MODEL: &'static str = "gpt-5.4";
    const DEFAULT_LLM_REQUEST_TIMEOUT_MS: i64 = 15_000;
    const DEFAULT_AZURE_API_VERSION: &'static str = "2024-10-21";
    const ANTHROPIC_API_BASE_URL: &'static str = "https://api.anthropic.com";
    const DEFAULT_DEEPSEEK_API_BASE_URL: &'static str = "https://api.deepseek.com";

    /// The Swift initializer with `now`, `requireProtocolOutputForHybrid`
    /// and `validateLLMProviderConfig` at their defaults (the present
    /// moment, true, true); the `with_…` methods set them.
    pub fn new(cwd: impl Into<PathBuf>, home: impl Into<PathBuf>, shell: HashMap<String, String>) -> Self {
        Self {
            cwd: cwd.into(),
            home: home.into(),
            shell,
            now: jiff::Timestamp::now(),
            require_protocol_output_for_hybrid: true,
            validate_llm_provider_config: true,
        }
    }

    /// The Swift initializer with every parameter at its default: the
    /// process's working folder, the untype home, the process environment.
    pub fn from_process() -> Self {
        // `FileManager.default.currentDirectoryPath` is "" when the folder
        // cannot be read, and the URL made of it is the root.
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
        let shell: HashMap<String, String> = std::env::vars_os()
            .map(|(key, value)| (key.to_string_lossy().into_owned(), value.to_string_lossy().into_owned()))
            .collect();
        Self::new(cwd, untype_home_directory(), shell)
    }

    pub fn with_now(mut self, now: jiff::Timestamp) -> Self {
        self.now = now;
        self
    }

    pub fn with_require_protocol_output_for_hybrid(mut self, require_protocol_output_for_hybrid: bool) -> Self {
        self.require_protocol_output_for_hybrid = require_protocol_output_for_hybrid;
        self
    }

    pub fn with_validate_llm_provider_config(mut self, validate_llm_provider_config: bool) -> Self {
        self.validate_llm_provider_config = validate_llm_provider_config;
        self
    }

    pub fn resolve(&self, argv: &[String]) -> Result<ResolvedConfig, UntypeError> {
        let parsed = ParsedArguments::new(argv)?;
        self.validate_legacy_config_folder_migration()?;
        self.provision_default_env_file()?;
        let chain = EnvChain::new(&self.cwd, &self.home, self.shell.clone())?;

        let provider_raw = self.resolve_string(parsed.value("--stt-provider"), &chain, "UNTYPE_STT_PROVIDER", "soniox");
        let Some(provider) = STTProvider::from_raw(&provider_raw) else {
            return Err(UntypeError::invalid_configuration(
                "--stt-provider / UNTYPE_STT_PROVIDER must be one of: soniox, elevenlabs, google, local.",
            ));
        };
        let prompt_config = self.resolve_prompt_config(provider)?;

        let key_name = provider.api_key_env_name();
        let expiry_env_name = provider.api_key_expiry_env_name();
        let flags = match provider {
            STTProvider::Soniox => Some(("--api-key", "--api-key-expires-at")),
            STTProvider::Elevenlabs => Some(("--elevenlabs-api-key", "--elevenlabs-api-key-expires-at")),
            STTProvider::Google => Some(("--google-api-key", "--google-api-key-expires-at")),
            STTProvider::Local => None,
        };

        // The model on this Mac has no key.
        let mut api_key = EnvValue { value: String::new(), source: EnvSource::Flag };
        let mut api_key_expires_at = None;
        if let Some((flag_name, expiry_flag_name)) = flags {
            let key: Option<EnvValue> = match parsed.value(flag_name) {
                Some(flag_value) if !swift_compat::trim_whitespaces_and_newlines(flag_value).is_empty() => Some(EnvValue {
                    value: swift_compat::trim_whitespaces_and_newlines(flag_value).to_string(),
                    source: EnvSource::Flag,
                }),
                _ => chain.get(key_name),
            };
            let Some(key) = key else {
                return Err(UntypeError::missing_configuration(format!(
                    "{key_name} is not set. Provide via {flag_name}, <cwd>/.env, ~/.tool-agents/untype/.env, or shell environment."
                )));
            };
            api_key = key;
            api_key_expires_at = self.optional_iso_date(
                parsed
                    .value(expiry_flag_name)
                    .map(str::to_string)
                    .or_else(|| chain.get(&expiry_env_name).map(|found| found.value)),
                expiry_flag_name,
                &expiry_env_name,
            )?;
        }

        let default_model = provider.default_model();
        let default_endpoint = provider.default_endpoint();
        let default_languages_csv = match provider {
            STTProvider::Soniox => Self::DEFAULT_SONIOX_LANGUAGES,
            STTProvider::Elevenlabs => Self::DEFAULT_ELEVEN_LABS_LANGUAGES,
            STTProvider::Google => Self::DEFAULT_GOOGLE_LANGUAGES,
            STTProvider::Local => "el,en",
        };

        let model = swift_compat::trim_whitespaces_and_newlines(&self.resolve_string(
            parsed.value("--model"),
            &chain,
            "UNTYPE_MODEL",
            default_model,
        ))
        .to_string();
        if model.is_empty() {
            return Err(UntypeError::invalid_configuration("--model / UNTYPE_MODEL must not be empty."));
        }

        if provider == STTProvider::Local && !provider.models().contains(&model.as_str()) {
            return Err(UntypeError::invalid_configuration(format!(
                "--model / UNTYPE_MODEL must be one of {} when --stt-provider=local. Got: '{model}'.",
                provider.models().join(", ")
            )));
        }

        // An endpoint that is set is that of a provider on the network.
        let endpoint = if provider == STTProvider::Local {
            String::new()
        } else {
            self.parse_ws_url(
                &self.resolve_string(parsed.value("--endpoint"), &chain, "UNTYPE_ENDPOINT", default_endpoint),
                "--endpoint",
                "UNTYPE_ENDPOINT",
            )?
        };

        let mut languages: Vec<String> = if !parsed.values("--language").is_empty() {
            parsed.values("--language").to_vec()
        } else {
            self.parse_csv_non_empty(
                &chain.get("UNTYPE_LANGUAGES").map(|found| found.value).unwrap_or_else(|| default_languages_csv.to_string()),
                "--language",
                "UNTYPE_LANGUAGES",
            )?
        };
        languages = self.validate_languages(&languages)?;
        if provider == STTProvider::Elevenlabs && languages.len() > 1 {
            return Err(UntypeError::invalid_configuration(
                "--language may be 'auto' or a single language code when --stt-provider=elevenlabs.",
            ));
        }

        if provider == STTProvider::Local {
            let known = STTProvider::local_languages(&model);
            if let Some(unknown) = languages.iter().find(|language| *language != "auto" && !known.contains(&language.as_str())) {
                return Err(UntypeError::invalid_configuration(format!(
                    "The speech model {model} does not know the language '{unknown}'. It knows: {}.",
                    known.join(", ")
                )));
            }
        }

        let sample_rate = self.parse_positive_int(
            &self.resolve_string(
                parsed.value("--sample-rate"),
                &chain,
                "UNTYPE_SAMPLE_RATE",
                &Self::DEFAULT_SAMPLE_RATE.to_string(),
            ),
            "--sample-rate",
            "UNTYPE_SAMPLE_RATE",
            8_000,
            48_000,
        )?;
        if provider == STTProvider::Elevenlabs && !Self::ELEVEN_LABS_SAMPLE_RATES.contains(&sample_rate) {
            let mut sorted = Self::ELEVEN_LABS_SAMPLE_RATES;
            sorted.sort();
            let values = sorted.iter().map(i64::to_string).collect::<Vec<_>>().join(", ");
            return Err(UntypeError::invalid_configuration(format!(
                "--sample-rate / UNTYPE_SAMPLE_RATE must be one of {values} when --stt-provider=elevenlabs. Got: {sample_rate}."
            )));
        }
        if provider == STTProvider::Google && sample_rate != GoogleTranscriber::SAMPLE_RATE {
            return Err(UntypeError::invalid_configuration(format!(
                "--sample-rate / UNTYPE_SAMPLE_RATE must be {} when --stt-provider=google. Got: {}.",
                GoogleTranscriber::SAMPLE_RATE,
                sample_rate
            )));
        }

        if provider == STTProvider::Local && sample_rate != 16_000 {
            return Err(UntypeError::invalid_configuration(format!(
                "--sample-rate / UNTYPE_SAMPLE_RATE must be 16000 when --stt-provider=local. Got: {sample_rate}."
            )));
        }

        let quick_close = match parsed.switch_value("--quick-close") {
            Some(flag_value) => flag_value,
            None => self
                .parse_boolean(
                    chain.get("UNTYPE_QUICK_CLOSE").map(|found| found.value).as_deref(),
                    "--quick-close",
                    "UNTYPE_QUICK_CLOSE",
                )?
                .unwrap_or(false),
        };

        let enable_endpoint_detection = match parsed.switch_value("--endpoint-detection") {
            Some(flag_value) => flag_value,
            None => self
                .parse_boolean(
                    chain.get("UNTYPE_ENABLE_ENDPOINT_DETECTION").map(|found| found.value).as_deref(),
                    "--endpoint-detection",
                    "UNTYPE_ENABLE_ENDPOINT_DETECTION",
                )?
                .unwrap_or(true),
        };

        let output_mode_raw =
            self.resolve_string(parsed.value("--output-mode"), &chain, "UNTYPE_OUTPUT_MODE", OutputMode::Overwrite.as_str());
        let Some(output_mode) = OutputMode::from_raw(&output_mode_raw) else {
            return Err(UntypeError::invalid_configuration(
                "--output-mode / UNTYPE_OUTPUT_MODE must be one of: overwrite, append, final-only.",
            ));
        };

        let guard_phrase = self.validate_guard_phrase(&self.resolve_string(
            parsed.value("--guard-phrase"),
            &chain,
            "UNTYPE_GUARD_PHRASE",
            Self::DEFAULT_GUARD_PHRASE,
        ))?;

        let interaction_mode_raw = self.resolve_string(
            parsed.value("--interaction-mode"),
            &chain,
            "UNTYPE_INTERACTION_MODE",
            InteractionMode::Dictation.as_str(),
        );
        let Some(interaction_mode) = InteractionMode::from_raw(&interaction_mode_raw) else {
            return Err(UntypeError::invalid_configuration(
                "--interaction-mode / UNTYPE_INTERACTION_MODE must be one of: dictation, agent-protocol, hybrid.",
            ));
        };

        let command_phrase = self.validate_protocol_phrase(
            &self.resolve_string(
                parsed.value("--command-phrase"),
                &chain,
                "UNTYPE_COMMAND_PHRASE",
                Self::DEFAULT_COMMAND_PHRASE,
            ),
            "--command-phrase",
        )?;
        let section_end_phrase = self.validate_protocol_phrase(
            &self.resolve_string(
                parsed.value("--section-end-phrase"),
                &chain,
                "UNTYPE_SECTION_END_PHRASE",
                Self::DEFAULT_SECTION_END_PHRASE,
            ),
            "--section-end-phrase",
        )?;
        let section_cancel_phrase = self.validate_protocol_phrase(
            &self.resolve_string(
                parsed.value("--section-cancel-phrase"),
                &chain,
                "UNTYPE_SECTION_CANCEL_PHRASE",
                Self::DEFAULT_SECTION_CANCEL_PHRASE,
            ),
            "--section-cancel-phrase",
        )?;
        let literal_next_phrase = self.validate_protocol_phrase(
            &self.resolve_string(
                parsed.value("--literal-next-phrase"),
                &chain,
                "UNTYPE_LITERAL_NEXT_PHRASE",
                Self::DEFAULT_LITERAL_NEXT_PHRASE,
            ),
            "--literal-next-phrase",
        )?;
        // Swift writes the next ten out in full, one `parseBoolean(resolveString(…,
        // defaultValue: "off"), …) ?? false` each; `operator_default` is that call.
        let refine_default = self.operator_default(&parsed, &chain, "--refine-default", "UNTYPE_REFINE_DEFAULT")?;
        let translate_default = self.operator_default(&parsed, &chain, "--translate-default", "UNTYPE_TRANSLATE_DEFAULT")?;
        let clipboard_default = self.operator_default(&parsed, &chain, "--clipboard-default", "UNTYPE_CLIPBOARD_DEFAULT")?;
        let input_default = self.operator_default(&parsed, &chain, "--input-default", "UNTYPE_INPUT_DEFAULT")?;
        let ask_default = self.operator_default(&parsed, &chain, "--ask-default", "UNTYPE_ASK_DEFAULT")?;
        let followup_default = self.operator_default(&parsed, &chain, "--followup-default", "UNTYPE_FOLLOWUP_DEFAULT")?;
        let selection_default = self.operator_default(&parsed, &chain, "--selection-default", "UNTYPE_SELECTION_DEFAULT")?;

        let alternative_default =
            self.operator_default(&parsed, &chain, "--alternative-default", "UNTYPE_ALTERNATIVE_DEFAULT")?;

        let screenshot_default = self.operator_default(&parsed, &chain, "--screenshot-default", "UNTYPE_SCREENSHOT_DEFAULT")?;

        let window_text_default = self.operator_default(&parsed, &chain, "--windowtext-default", "UNTYPE_WINDOWTEXT_DEFAULT")?;

        let translation_policy_raw = self.resolve_string(
            parsed.value("--translation-policy"),
            &chain,
            "UNTYPE_TRANSLATION_POLICY",
            TranslationPolicy::Opposite.as_str(),
        );
        let Some(translation_policy) = TranslationPolicy::from_raw(&translation_policy_raw) else {
            return Err(UntypeError::invalid_configuration(
                "--translation-policy / UNTYPE_TRANSLATION_POLICY must be one of: opposite, to-en, to-el.",
            ));
        };
        let protocol_output_raw: Option<String> = parsed
            .value("--protocol-output")
            .map(str::to_string)
            .or_else(|| chain.get("UNTYPE_PROTOCOL_OUTPUT").map(|found| found.value));
        let protocol_output: Option<String> =
            protocol_output_raw.map(|raw| swift_compat::trim_whitespaces_and_newlines(&raw).to_string());
        if self.require_protocol_output_for_hybrid
            && interaction_mode == InteractionMode::Hybrid
            && protocol_output.as_deref().is_none_or(str::is_empty)
        {
            return Err(UntypeError::invalid_configuration(
                "--protocol-output / UNTYPE_PROTOCOL_OUTPUT is required when --interaction-mode=hybrid.",
            ));
        }
        let voice_commands_enabled = match parsed.switch_value("--voice-commands") {
            Some(flag_value) => flag_value,
            None => self
                .parse_boolean(
                    chain.get("UNTYPE_VOICE_COMMANDS").map(|found| found.value).as_deref(),
                    "--voice-commands",
                    "UNTYPE_VOICE_COMMANDS",
                )?
                .unwrap_or(true),
        };
        let protocol_config = ProtocolRuntimeConfig::new(
            interaction_mode,
            MarkerConfig {
                command_phrase,
                section_end_phrase,
                section_end_aliases: vec![guard_phrase.clone()],
                section_cancel_phrase,
                literal_next_phrase,
                voice_commands_enabled,
            },
            OperatorState {
                refine: refine_default,
                translate: translate_default,
                clipboard: clipboard_default,
                input: input_default,
                ask: ask_default,
                followup: followup_default,
                selection: selection_default,
                alternative: alternative_default,
                screenshot: screenshot_default,
                window_text: window_text_default,
            },
            translation_policy,
            protocol_output.filter(|output| !output.is_empty()),
            ProtocolSettingSources {
                refine: self.configured_source(parsed.value("--refine-default"), &chain, "UNTYPE_REFINE_DEFAULT"),
                translate: self.configured_source(parsed.value("--translate-default"), &chain, "UNTYPE_TRANSLATE_DEFAULT"),
                clipboard: self.configured_source(parsed.value("--clipboard-default"), &chain, "UNTYPE_CLIPBOARD_DEFAULT"),
                input: self.configured_source(parsed.value("--input-default"), &chain, "UNTYPE_INPUT_DEFAULT"),
                ask: self.configured_source(parsed.value("--ask-default"), &chain, "UNTYPE_ASK_DEFAULT"),
                followup: self.configured_source(parsed.value("--followup-default"), &chain, "UNTYPE_FOLLOWUP_DEFAULT"),
                selection: self.configured_source(parsed.value("--selection-default"), &chain, "UNTYPE_SELECTION_DEFAULT"),
                alternative: self.configured_source(
                    parsed.value("--alternative-default"),
                    &chain,
                    "UNTYPE_ALTERNATIVE_DEFAULT",
                ),
                screenshot: self.configured_source(parsed.value("--screenshot-default"), &chain, "UNTYPE_SCREENSHOT_DEFAULT"),
                window_text: self.configured_source(parsed.value("--windowtext-default"), &chain, "UNTYPE_WINDOWTEXT_DEFAULT"),
                translation_policy: self.configured_source(
                    parsed.value("--translation-policy"),
                    &chain,
                    "UNTYPE_TRANSLATION_POLICY",
                ),
            },
        );

        let verbose = match parsed.switch_value("--verbose") {
            Some(flag_value) => flag_value,
            None => self
                .parse_boolean(chain.get("UNTYPE_VERBOSE").map(|found| found.value).as_deref(), "--verbose", "UNTYPE_VERBOSE")?
                .unwrap_or(false),
        };

        let release_latency_log_enabled = match parsed.switch_value("--release-latency-log") {
            Some(flag_value) => flag_value,
            None => self
                .parse_boolean(
                    chain.get("UNTYPE_RELEASE_LATENCY_LOG").map(|found| found.value).as_deref(),
                    "--release-latency-log",
                    "UNTYPE_RELEASE_LATENCY_LOG",
                )?
                .unwrap_or(false),
        };
        let release_latency_log_path = self.resolve_path(
            parsed
                .value("--release-latency-log-path")
                .map(str::to_string)
                .or_else(|| chain.get("UNTYPE_RELEASE_LATENCY_LOG_PATH").map(|found| found.value))
                .as_deref(),
            &Self::default_release_latency_log_url(&self.home),
            "--release-latency-log-path",
            "UNTYPE_RELEASE_LATENCY_LOG_PATH",
        )?;
        let release_latency_log_reset_on_start = self
            .parse_boolean(
                chain.get("UNTYPE_RELEASE_LATENCY_LOG_RESET_ON_START").map(|found| found.value).as_deref(),
                "UNTYPE_RELEASE_LATENCY_LOG_RESET_ON_START",
                "UNTYPE_RELEASE_LATENCY_LOG_RESET_ON_START",
            )?
            .unwrap_or(false);

        let refine = match parsed.refine_override {
            Some(flag_value) => flag_value,
            None => self
                .parse_boolean(chain.get("UNTYPE_REFINE").map(|found| found.value).as_deref(), "--refine", "UNTYPE_REFINE")?
                .unwrap_or(true),
        };

        let llm_streaming = match parsed.switch_value("--llm-streaming") {
            Some(flag_value) => flag_value,
            None => self
                .parse_boolean(
                    chain.get("UNTYPE_LLM_STREAMING").map(|found| found.value).as_deref(),
                    "--llm-streaming",
                    "UNTYPE_LLM_STREAMING",
                )?
                .unwrap_or(false),
        };

        let llm_provider_raw = self.resolve_string(
            parsed.value("--llm-provider"),
            &chain,
            "UNTYPE_LLM_PROVIDER",
            LLMProvider::AzureOpenAI.as_str(),
        );
        let Some(llm_provider) = LLMProvider::from_raw(&llm_provider_raw) else {
            let values = LLMProvider::ALL_CASES.iter().map(|case| case.as_str()).collect::<Vec<_>>().join(", ");
            return Err(UntypeError::invalid_configuration(format!(
                "--llm-provider / UNTYPE_LLM_PROVIDER must be one of: {values}."
            )));
        };
        let llm_model = swift_compat::trim_whitespaces_and_newlines(&self.resolve_string(
            parsed.value("--llm-model"),
            &chain,
            "UNTYPE_LLM_MODEL",
            Self::DEFAULT_LLM_MODEL,
        ))
        .to_string();
        if llm_model.is_empty() {
            return Err(UntypeError::invalid_configuration("--llm-model must not be empty."));
        }
        let provider_config = self.resolve_llm_provider_config(
            refine,
            llm_provider,
            &llm_model,
            &chain,
            self.validate_llm_provider_config,
            false,
            None,
            "run with --no-refine to disable LLM refinement",
        )?;
        let llm_max_output_tokens = self.resolve_llm_max_output_tokens(&parsed, &chain)?;
        let llm_reasoning_effort = self.resolve_llm_reasoning_effort(&parsed, &chain)?;
        let ask_max_output_tokens = self.resolve_ask_max_output_tokens(&parsed, &chain)?;
        let llm = LLMConfig {
            enabled: refine,
            provider: llm_provider,
            model: llm_model,
            system_prompt: prompt_config.refinement_system_prompt.clone(),
            request_timeout_ms: Self::DEFAULT_LLM_REQUEST_TIMEOUT_MS,
            provider_config,
            verbose,
            max_output_tokens: llm_max_output_tokens,
            reasoning_effort: llm_reasoning_effort,
            streaming_enabled: llm_streaming,
            ask_max_output_tokens,
            ask_request_timeout_ms: LLMConfig::DEFAULT_ASK_REQUEST_TIMEOUT_MS,
        };
        let alternative_llm = self.resolve_alternative_llm(
            AlternativeLLMSlot::First,
            &parsed,
            &chain,
            &llm,
            self.validate_llm_provider_config,
        )?;
        let alternative_llm2 = self.resolve_alternative_llm(
            AlternativeLLMSlot::Second,
            &parsed,
            &chain,
            &llm,
            self.validate_llm_provider_config,
        )?;

        let warnings = self.expiry_warnings(key_name, api_key_expires_at.as_deref());
        Ok(ResolvedConfig {
            stt_provider: provider,
            api_key: api_key.value,
            api_key_env_name: key_name.to_string(),
            api_key_source: api_key.source,
            api_key_expires_at,
            model,
            endpoint,
            languages,
            sample_rate,
            enable_endpoint_detection,
            quick_close,
            output_mode,
            guard_phrase,
            protocol_config,
            llm,
            alternative_llm,
            alternative_llm2,
            prompts: prompt_config,
            release_latency_logging: ReleaseLatencyLoggingConfig::new(
                release_latency_log_enabled,
                release_latency_log_path,
                release_latency_log_reset_on_start,
            ),
            verbose,
            warnings,
        })
    }

    /// `try parseBoolean(resolveString(flagValue: parsed.value(for: flag), chain:,
    /// envKey:, defaultValue: "off"), flagName: flag, envName: envKey) ?? false`.
    fn operator_default(
        &self,
        parsed: &ParsedArguments,
        chain: &EnvChain,
        flag_name: &str,
        env_name: &str,
    ) -> Result<bool, UntypeError> {
        Ok(self
            .parse_boolean(Some(&self.resolve_string(parsed.value(flag_name), chain, env_name, "off")), flag_name, env_name)?
            .unwrap_or(false))
    }

    fn resolve_prompt_config(&self, provider: STTProvider) -> Result<PromptConfig, UntypeError> {
        let directory = self.prompt_directory();
        self.ensure_prompt_directory(&directory)?;

        let mut values: HashMap<String, String> = HashMap::new();
        for file in UntypePromptDefaults::PROMPT_FILES {
            let url = swift_compat::appending_path_component(&directory, file.name);
            if !swift_compat::file_exists(&url) {
                self.write_default_prompt(file.default_content, &url)?;
            }
            values.insert(file.name.to_string(), self.read_prompt_file(&url, file.required)?);
        }
        let file_path = |name: &str| swift_compat::appending_path_component(&directory, name);
        let value = |name: &str| values.get(name).map(String::as_str);

        let translation_template = self.required_prompt(
            value("003-translation-user-template.txt"),
            "003-translation-user-template.txt",
            &file_path("003-translation-user-template.txt"),
        )?;
        if !(swift_compat::contains(&translation_template, "{target_language}")
            && swift_compat::contains(&translation_template, "{text}"))
        {
            return Err(UntypeError::invalid_configuration(format!(
                "Prompt file {} must contain {{target_language}} and {{text}} placeholders.",
                self.display_path(&file_path("003-translation-user-template.txt"))
            )));
        }
        let composite_refinement_template = self.required_prompt(
            value("008-composite-refinement-template.txt"),
            "008-composite-refinement-template.txt",
            &file_path("008-composite-refinement-template.txt"),
        )?;
        if !swift_compat::contains(&composite_refinement_template, "{text}") {
            return Err(UntypeError::invalid_configuration(format!(
                "Prompt file {} must contain the {{text}} placeholder.",
                self.display_path(&file_path("008-composite-refinement-template.txt"))
            )));
        }
        let composite_translation_template = self.required_prompt(
            value("009-composite-translation-template.txt"),
            "009-composite-translation-template.txt",
            &file_path("009-composite-translation-template.txt"),
        )?;
        if !swift_compat::contains(&composite_translation_template, "{target_language}") {
            return Err(UntypeError::invalid_configuration(format!(
                "Prompt file {} must contain the {{target_language}} placeholder.",
                self.display_path(&file_path("009-composite-translation-template.txt"))
            )));
        }
        let ask_template = self.required_prompt(
            value("011-ask-user-template.txt"),
            "011-ask-user-template.txt",
            &file_path("011-ask-user-template.txt"),
        )?;
        if !swift_compat::contains(&ask_template, "{text}") {
            return Err(UntypeError::invalid_configuration(format!(
                "Prompt file {} must contain the {{text}} placeholder.",
                self.display_path(&file_path("011-ask-user-template.txt"))
            )));
        }
        let ask_translated_template = self.required_prompt(
            value("012-ask-translated-user-template.txt"),
            "012-ask-translated-user-template.txt",
            &file_path("012-ask-translated-user-template.txt"),
        )?;
        if !(swift_compat::contains(&ask_translated_template, "{target_language}")
            && swift_compat::contains(&ask_translated_template, "{text}"))
        {
            return Err(UntypeError::invalid_configuration(format!(
                "Prompt file {} must contain {{target_language}} and {{text}} placeholders.",
                self.display_path(&file_path("012-ask-translated-user-template.txt"))
            )));
        }
        let selection_context_template =
            self.placeholder_prompt(&values, "013-selection-context-template.txt", &["{selection}"], &directory)?;
        let ask_selection_template =
            self.placeholder_prompt(&values, "014-ask-selection-template.txt", &["{selection}"], &directory)?;
        let ask_conversation_template =
            self.placeholder_prompt(&values, "015-ask-conversation-template.txt", &["{history}"], &directory)?;
        let screenshot_context_template =
            self.placeholder_prompt(&values, "016-screenshot-context-template.txt", &["{app}"], &directory)?;
        let ask_screenshot_template =
            self.placeholder_prompt(&values, "017-ask-screenshot-template.txt", &["{app}"], &directory)?;
        let window_text_context_template =
            self.placeholder_prompt(&values, "018-window-text-context-template.txt", &["{app}", "{text}"], &directory)?;
        let ask_window_text_template =
            self.placeholder_prompt(&values, "019-ask-window-text-template.txt", &["{app}", "{text}"], &directory)?;

        let soniox_context = self.optional_prompt(value("004-soniox-transcription-context.txt"));
        let eleven_labs_previous_text = self.optional_prompt(value("005-elevenlabs-previous-text.txt"));
        let eleven_labs_keyterms = self.parse_prompt_lines(value("006-elevenlabs-keyterms.txt").unwrap_or(""));

        match provider {
            STTProvider::Soniox => {
                if let Some(soniox_context) = &soniox_context
                    && swift_compat::count(soniox_context) > 10_000
                {
                    return Err(UntypeError::invalid_configuration(format!(
                        "Prompt file {} must be 10000 characters or fewer for Soniox context.",
                        self.display_path(&file_path("004-soniox-transcription-context.txt"))
                    )));
                }
            }
            STTProvider::Elevenlabs => {
                if let Some(eleven_labs_previous_text) = &eleven_labs_previous_text
                    && swift_compat::count(eleven_labs_previous_text) > 50
                {
                    return Err(UntypeError::invalid_configuration(format!(
                        "Prompt file {} must be 50 characters or fewer for ElevenLabs previous_text context.",
                        self.display_path(&file_path("005-elevenlabs-previous-text.txt"))
                    )));
                }
                if eleven_labs_keyterms.len() > 50 {
                    return Err(UntypeError::invalid_configuration(format!(
                        "Prompt file {} must contain 50 or fewer ElevenLabs keyterms.",
                        self.display_path(&file_path("006-elevenlabs-keyterms.txt"))
                    )));
                }
                if let Some(invalid_keyterm) = eleven_labs_keyterms.iter().find(|keyterm| swift_compat::count(keyterm) > 20) {
                    return Err(UntypeError::invalid_configuration(format!(
                        "ElevenLabs keyterm '{}' in {} must be 20 characters or fewer.",
                        invalid_keyterm,
                        self.display_path(&file_path("006-elevenlabs-keyterms.txt"))
                    )));
                }
            }
            STTProvider::Google | STTProvider::Local => {}
        }

        Ok(PromptConfig {
            refinement_system_prompt: self.required_prompt(
                value("001-refinement-system.txt"),
                "001-refinement-system.txt",
                &file_path("001-refinement-system.txt"),
            )?,
            translation_system_prompt: self.required_prompt(
                value("002-translation-system.txt"),
                "002-translation-system.txt",
                &file_path("002-translation-system.txt"),
            )?,
            translation_user_prompt_template: translation_template,
            composite_system_prompt: self.required_prompt(
                value("007-composite-refine-translate-system.txt"),
                "007-composite-refine-translate-system.txt",
                &file_path("007-composite-refine-translate-system.txt"),
            )?,
            composite_refinement_prompt_template: composite_refinement_template,
            composite_translation_prompt_template: composite_translation_template,
            soniox_transcription_context: soniox_context,
            eleven_labs_previous_text,
            eleven_labs_keyterms,
            ask_system_prompt: self.required_prompt(
                value("010-ask-system.txt"),
                "010-ask-system.txt",
                &file_path("010-ask-system.txt"),
            )?,
            ask_user_prompt_template: ask_template,
            ask_translated_user_prompt_template: ask_translated_template,
            selection_context_template,
            ask_selection_template,
            ask_conversation_template,
            screenshot_context_template,
            ask_screenshot_template,
            window_text_context_template,
            ask_window_text_template,
        })
    }

    fn placeholder_prompt(
        &self,
        values: &HashMap<String, String>,
        name: &str,
        placeholders: &[&str],
        directory: &Path,
    ) -> Result<String, UntypeError> {
        let path = swift_compat::appending_path_component(directory, name);
        let value = self.required_prompt(values.get(name).map(String::as_str), name, &path)?;
        if let Some(placeholder) = placeholders.iter().find(|placeholder| !swift_compat::contains(&value, placeholder)) {
            return Err(UntypeError::invalid_configuration(format!(
                "Prompt file {} must contain the {} placeholder.",
                self.display_path(&path),
                placeholder
            )));
        }
        Ok(value)
    }

    fn prompt_directory(&self) -> PathBuf {
        swift_compat::appending_path_component(
            &swift_compat::appending_path_component(
                &swift_compat::appending_path_component(&self.home, ".tool-agents"),
                "untype",
            ),
            "prompts",
        )
    }

    fn ensure_prompt_directory(&self, directory: &Path) -> Result<(), UntypeError> {
        let mut urls = self.config_directories();
        urls.push(directory.to_path_buf());
        self.ensure_private_directories(&urls, "prompt configuration")
    }

    fn config_directories(&self) -> Vec<PathBuf> {
        let config_root = swift_compat::appending_path_component(&self.home, ".tool-agents");
        let untype = swift_compat::appending_path_component(&config_root, "untype");
        vec![config_root, untype]
    }

    fn ensure_private_directories(&self, urls: &[PathBuf], purpose: &str) -> Result<(), UntypeError> {
        for url in urls {
            let ensured = (|| -> Result<(), swift_compat::CocoaError> {
                if !swift_compat::file_exists(url) {
                    swift_compat::create_directory(url, false, Some(0o700))?;
                }
                swift_compat::set_posix_permissions(url, 0o700)
            })();
            if let Err(error) = ensured {
                return Err(UntypeError::invalid_configuration(format!(
                    "Unable to create {} folder at {}: {}",
                    purpose,
                    self.display_path(url),
                    error
                )));
            }
        }
        Ok(())
    }

    /// Writes the fully commented `.env` template to `~/.tool-agents/untype/.env`
    /// when no such file exists. Never overwrites an existing file and never
    /// changes resolved values: every line of the template is a comment.
    fn provision_default_env_file(&self) -> Result<(), UntypeError> {
        let directories = self.config_directories();
        let env_url = swift_compat::appending_path_component(&directories[1], UntypeEnvTemplate::FILE_NAME);
        if swift_compat::file_exists(&env_url) {
            return Ok(());
        }
        self.ensure_private_directories(&directories, "configuration")?;
        let written = swift_compat::write_string_atomically(&env_url, UntypeEnvTemplate::CONTENT)
            .and_then(|_| swift_compat::set_posix_permissions(&env_url, 0o600));
        written.map_err(|error| {
            UntypeError::invalid_configuration(format!(
                "Unable to create default .env template at {}: {}",
                self.display_path(&env_url),
                error
            ))
        })
    }

    fn write_default_prompt(&self, content: &str, url: &Path) -> Result<(), UntypeError> {
        let written = swift_compat::write_string_atomically(url, content)
            .and_then(|_| swift_compat::set_posix_permissions(url, 0o600));
        written.map_err(|error| {
            UntypeError::invalid_configuration(format!(
                "Unable to create default prompt file {}: {}",
                self.display_path(url),
                error
            ))
        })
    }

    fn read_prompt_file(&self, url: &Path, required: bool) -> Result<String, UntypeError> {
        let value = swift_compat::read_string(url).map_err(|error| {
            UntypeError::invalid_configuration(format!("Unable to read prompt file {}: {}", self.display_path(url), error))
        })?;
        if required && swift_compat::trim_whitespaces_and_newlines(&value).is_empty() {
            return Err(UntypeError::invalid_configuration(format!(
                "Prompt file {} must not be empty.",
                self.display_path(url)
            )));
        }
        Ok(value)
    }

    fn required_prompt(&self, value: Option<&str>, _name: &str, path: &Path) -> Result<String, UntypeError> {
        match value {
            Some(value) if !swift_compat::trim_whitespaces_and_newlines(value).is_empty() => Ok(value.to_string()),
            _ => Err(UntypeError::invalid_configuration(format!(
                "Prompt file {} must not be empty.",
                self.display_path(path)
            ))),
        }
    }

    fn optional_prompt(&self, value: Option<&str>) -> Option<String> {
        let trimmed = value.map(swift_compat::trim_whitespaces_and_newlines).unwrap_or("");
        if trimmed.is_empty() { None } else { value.map(str::to_string) }
    }

    fn parse_prompt_lines(&self, value: &str) -> Vec<String> {
        swift_compat::split_newlines(value)
            .into_iter()
            .map(|line| swift_compat::trim_whitespaces_and_newlines(line).to_string())
            .filter(|line| !line.is_empty())
            .collect()
    }

    fn display_path(&self, url: &Path) -> String {
        let home_path = swift_compat::path_string(&self.home);
        let path = swift_compat::path_string(url);
        if path == home_path {
            return "~".to_string();
        }
        if let Some(rest) = swift_compat::strip_prefix(&path, &format!("{home_path}/")) {
            return format!("~/{rest}");
        }
        path
    }

    fn resolve_string(&self, flag_value: Option<&str>, chain: &EnvChain, env_key: &str, default_value: &str) -> String {
        if let Some(flag_value) = flag_value {
            return flag_value.to_string();
        }
        chain.get(env_key).map(|found| found.value).unwrap_or_else(|| default_value.to_string())
    }

    const ALLOWED_LLM_REASONING_EFFORTS: [&'static str; 5] = ["none", "minimal", "low", "medium", "high"];

    fn resolve_llm_max_output_tokens(&self, parsed: &ParsedArguments, chain: &EnvChain) -> Result<Option<i64>, UntypeError> {
        let resolved = self.resolve_string(parsed.value("--llm-max-output-tokens"), chain, "UNTYPE_LLM_MAX_OUTPUT_TOKENS", "");
        let raw = swift_compat::trim_whitespaces_and_newlines(&resolved);
        if raw.is_empty() {
            return Ok(None);
        }
        match swift_int(raw) {
            Some(value) if value > 0 => Ok(Some(value)),
            _ => Err(UntypeError::invalid_configuration(format!(
                "--llm-max-output-tokens / UNTYPE_LLM_MAX_OUTPUT_TOKENS must be a positive integer. Got: '{raw}'."
            ))),
        }
    }

    fn resolve_ask_max_output_tokens(&self, parsed: &ParsedArguments, chain: &EnvChain) -> Result<i64, UntypeError> {
        let resolved = self.resolve_string(
            parsed.value("--ask-max-output-tokens"),
            chain,
            "UNTYPE_ASK_MAX_OUTPUT_TOKENS",
            &LLMConfig::DEFAULT_ASK_MAX_OUTPUT_TOKENS.to_string(),
        );
        let raw = swift_compat::trim_whitespaces_and_newlines(&resolved);
        match swift_int(raw) {
            Some(value) if value > 0 => Ok(value),
            _ => Err(UntypeError::invalid_configuration(format!(
                "--ask-max-output-tokens / UNTYPE_ASK_MAX_OUTPUT_TOKENS must be a positive integer. Got: '{raw}'."
            ))),
        }
    }

    fn resolve_llm_reasoning_effort(&self, parsed: &ParsedArguments, chain: &EnvChain) -> Result<Option<String>, UntypeError> {
        let resolved = self.resolve_string(parsed.value("--llm-reasoning-effort"), chain, "UNTYPE_LLM_REASONING_EFFORT", "");
        let raw = swift_compat::trim_whitespaces_and_newlines(&resolved).to_lowercase();
        if raw.is_empty() {
            return Ok(None);
        }
        if !Self::ALLOWED_LLM_REASONING_EFFORTS.contains(&raw.as_str()) {
            return Err(UntypeError::invalid_configuration(format!(
                "--llm-reasoning-effort / UNTYPE_LLM_REASONING_EFFORT must be one of: {}. Got: '{}'.",
                Self::ALLOWED_LLM_REASONING_EFFORTS.join(", "),
                raw
            )));
        }
        Ok(Some(raw))
    }

    fn default_release_latency_log_url(home: &Path) -> PathBuf {
        swift_compat::appending_path_component(
            &swift_compat::appending_path_component(&swift_compat::appending_path_component(home, ".tool-agents"), "untype"),
            "release-latency.jsonl",
        )
    }

    fn resolve_path(
        &self,
        raw: Option<&str>,
        default_url: &Path,
        flag_name: &str,
        env_name: &str,
    ) -> Result<String, UntypeError> {
        let Some(raw) = raw else {
            return Ok(swift_compat::path_string(default_url));
        };
        let value = swift_compat::trim_whitespaces_and_newlines(raw);
        if value.is_empty() {
            return Err(UntypeError::invalid_configuration(format!("{flag_name} / {env_name} must not be empty.")));
        }
        if value == "~" {
            return Ok(swift_compat::path_string(&self.home));
        }
        if swift_compat::has_prefix(value, "~/") {
            return Ok(swift_compat::path_string(&swift_compat::appending_path_component(
                &self.home,
                swift_compat::drop_first(value, 2),
            )));
        }
        // A relative path is taken from the process's working folder, not
        // from `cwd`, as `URL(fileURLWithPath:)` does.
        Ok(swift_compat::file_url_path(value))
    }

    fn validate_legacy_config_folder_migration(&self) -> Result<(), UntypeError> {
        let config_root = swift_compat::appending_path_component(&self.home, ".tool-agents");
        let current_config_directory = swift_compat::appending_path_component(&config_root, "untype");
        let legacy_config_directory = swift_compat::appending_path_component(&config_root, "mic-tool-ts");
        if !swift_compat::file_exists(&current_config_directory) && swift_compat::file_exists(&legacy_config_directory) {
            return Err(UntypeError::missing_configuration(
                "Config folder not found at ~/.tool-agents/untype/. Detected legacy folder at ~/.tool-agents/mic-tool-ts/. Migrate with: mv ~/.tool-agents/mic-tool-ts ~/.tool-agents/untype",
            ));
        }
        Ok(())
    }

    fn parse_boolean(&self, raw: Option<&str>, flag_name: &str, env_name: &str) -> Result<Option<bool>, UntypeError> {
        let Some(raw) = raw else {
            return Ok(None);
        };
        match raw.to_lowercase().as_str() {
            "true" | "yes" | "on" | "1" => Ok(Some(true)),
            "false" | "no" | "off" | "0" => Ok(Some(false)),
            _ => Err(UntypeError::invalid_configuration(format!(
                "{flag_name} / {env_name} must be one of: true, false, yes, no, on, off, 1, 0. Got: '{raw}'."
            ))),
        }
    }

    fn parse_positive_int(&self, raw: &str, flag_name: &str, env_name: &str, min: i64, max: i64) -> Result<i64, UntypeError> {
        let value = swift_compat::trim_whitespaces_and_newlines(raw);
        let parsed = match swift_int(value) {
            Some(parsed) if parsed.to_string() == value && parsed > 0 => parsed,
            _ => {
                return Err(UntypeError::invalid_configuration(format!(
                    "{flag_name} / {env_name} must be a positive integer. Got: '{raw}'."
                )));
            }
        };
        if parsed < min {
            return Err(UntypeError::invalid_configuration(format!("{flag_name} / {env_name} must be >= {min}. Got: {parsed}.")));
        }
        if parsed > max {
            return Err(UntypeError::invalid_configuration(format!("{flag_name} / {env_name} must be <= {max}. Got: {parsed}.")));
        }
        Ok(parsed)
    }

    fn parse_csv_non_empty(&self, raw: &str, flag_name: &str, env_name: &str) -> Result<Vec<String>, UntypeError> {
        let values: Vec<String> = swift_compat::split_character(raw, ",")
            .into_iter()
            .map(|value| swift_compat::trim_whitespaces_and_newlines(value).to_string())
            .filter(|value| !value.is_empty())
            .collect();
        if values.is_empty() {
            return Err(UntypeError::invalid_configuration(format!(
                "{flag_name} / {env_name} must contain at least one non-empty value."
            )));
        }
        Ok(values)
    }

    fn parse_ws_url(&self, raw: &str, flag_name: &str, env_name: &str) -> Result<String, UntypeError> {
        let value = swift_compat::trim_whitespaces_and_newlines(raw);
        let lowercased = value.to_lowercase();
        let has_valid_scheme = swift_compat::has_prefix(&lowercased, "wss://") || swift_compat::has_prefix(&lowercased, "ws://");
        // `value.drop(while: { $0 != "/" })`
        let url_remainder = match swift_compat::first_index_of(value, "/") {
            Some(index) => &value[index..],
            None => "",
        };
        if !has_valid_scheme || swift_compat::contains_whitespace_or_newline(value) || swift_compat::count(url_remainder) <= 2 {
            return Err(UntypeError::invalid_configuration(format!(
                "{flag_name} / {env_name} must be a wss:// or ws:// URL. Got: '{raw}'."
            )));
        }
        Ok(value.to_string())
    }

    fn optional_iso_date(&self, raw: Option<String>, flag_name: &str, env_name: &str) -> Result<Option<String>, UntypeError> {
        let Some(raw) = raw else {
            return Ok(None);
        };
        let value = swift_compat::trim_whitespaces_and_newlines(&raw);
        if iso_date_unix_days(value).is_none() {
            return Err(UntypeError::invalid_configuration(format!(
                "{flag_name} / {env_name} must be YYYY-MM-DD. Got: '{raw}'."
            )));
        }
        Ok(Some(value.to_string()))
    }

    fn validate_languages(&self, raw_values: &[String]) -> Result<Vec<String>, UntypeError> {
        static LANGUAGE: LazyLock<regex::Regex> =
            LazyLock::new(|| regex::Regex::new(r"^[a-z]{2,3}(-[A-Z]{2})?$").expect("valid pattern"));
        let mut values: Vec<String> = Vec::new();
        for raw in raw_values {
            let value = swift_compat::trim_whitespaces_and_newlines(raw);
            if value == "auto" {
                values.push(value.to_string());
                continue;
            }
            if !LANGUAGE.is_match(value) {
                return Err(UntypeError::invalid_configuration(format!(
                    "--language must be 'auto' or an ISO 639-1/2 code (e.g. 'en', 'es', 'pt-BR'). Got: '{raw}'."
                )));
            }
            values.push(value.to_string());
        }
        if values.iter().any(|value| value == "auto") && values.len() > 1 {
            return Err(UntypeError::invalid_configuration(
                "--language 'auto' cannot be combined with other language hints.",
            ));
        }
        Ok(values)
    }

    fn validate_guard_phrase(&self, raw: &str) -> Result<String, UntypeError> {
        let value = swift_compat::trim_whitespaces_and_newlines(raw);
        if value.is_empty() {
            return Err(UntypeError::invalid_configuration("--guard-phrase must not be empty."));
        }
        // PORT-NOTE: Swift folds with `locale: .current`; the fold here is
        // the one of a locale without special casing rules (every locale
        // but Turkish, Azerbaijani and Lithuanian). Whether any letter or
        // digit is left does not depend on it.
        let folded = swift_compat::folding_diacritics_and_case(value);
        let joined = folded
            .split(|scalar: char| !swift_compat::is_in_alphanumerics(scalar))
            .collect::<Vec<_>>()
            .join(" ");
        let normalized = swift_compat::trim_whitespaces_and_newlines(&joined);
        if normalized.is_empty() {
            return Err(UntypeError::invalid_configuration(format!(
                "--guard-phrase must contain at least one letter or digit after normalization. Got: '{raw}'."
            )));
        }
        Ok(value.to_string())
    }

    fn validate_protocol_phrase(&self, raw: &str, flag_name: &str) -> Result<String, UntypeError> {
        let value = swift_compat::trim_whitespaces_and_newlines(raw);
        if value.is_empty() {
            return Err(UntypeError::invalid_configuration(format!("{flag_name} must not be empty.")));
        }
        Ok(value.to_string())
    }

    fn configured_source(&self, flag_value: Option<&str>, chain: &EnvChain, env_key: &str) -> ProtocolSettingSource {
        if flag_value.is_some() || chain.get(env_key).is_some() {
            ProtocolSettingSource::Configured
        } else {
            ProtocolSettingSource::Default
        }
    }

    /// Swift defaults: `deploymentFromModel: false`, `enabledBy: nil`,
    /// `disableHint: "run with --no-refine to disable LLM refinement"`.
    #[allow(clippy::too_many_arguments)]
    fn resolve_llm_provider_config(
        &self,
        enabled: bool,
        provider: LLMProvider,
        model: &str,
        chain: &EnvChain,
        validate_required_settings: bool,
        deployment_from_model: bool,
        enabled_by: Option<&str>,
        disable_hint: &str,
    ) -> Result<ProviderConfig, UntypeError> {
        let enabled_by = match enabled_by {
            Some(enabled_by) => enabled_by.to_string(),
            None => format!("--refine on, --llm-provider={}", provider.as_str()),
        };
        let get = |key: &str| chain.get(key).map(|found| found.value);
        match provider {
            LLMProvider::AzureOpenAI => {
                // The alternative LLM names its deployment with its model;
                // AZURE_OPENAI_DEPLOYMENT belongs to the primary LLM.
                let deployment = if deployment_from_model {
                    model.to_string()
                } else {
                    get("AZURE_OPENAI_DEPLOYMENT").unwrap_or_else(|| model.to_string())
                };
                let api_version =
                    get("AZURE_OPENAI_API_VERSION").unwrap_or_else(|| Self::DEFAULT_AZURE_API_VERSION.to_string());
                if !(enabled && validate_required_settings) {
                    return Ok(ProviderConfig::AzureOpenAI {
                        api_key: String::new(),
                        endpoint: String::new(),
                        deployment,
                        api_version,
                    });
                }
                let api_key = get("AZURE_OPENAI_API_KEY");
                let endpoint = get("AZURE_OPENAI_ENDPOINT");
                let mut missing: Vec<&str> = Vec::new();
                if api_key.is_none() {
                    missing.push("AZURE_OPENAI_API_KEY");
                }
                if endpoint.is_none() {
                    missing.push("AZURE_OPENAI_ENDPOINT");
                }
                match (api_key, endpoint) {
                    (Some(api_key), Some(endpoint)) => {
                        Ok(ProviderConfig::AzureOpenAI { api_key, endpoint, deployment, api_version })
                    }
                    _ => Err(UntypeError::invalid_configuration(format!(
                        "Azure OpenAI is enabled ({}) but the following env vars are not set in any of: CLI flag, ./.env, ~/.tool-agents/untype/.env, shell env - {}. Set them or {}.",
                        enabled_by,
                        missing.join(", "),
                        disable_hint
                    ))),
                }
            }
            LLMProvider::Google => {
                if !(enabled && validate_required_settings) {
                    return Ok(ProviderConfig::Google { api_key: String::new() });
                }
                let Some(api_key) = get("GOOGLE_API_KEY") else {
                    return Err(UntypeError::invalid_configuration(format!(
                        "Google Gemini is enabled ({enabled_by}) but GOOGLE_API_KEY is not set in any of: CLI flag, ./.env, ~/.tool-agents/untype/.env, shell env. Set it or {disable_hint}."
                    )));
                };
                Ok(ProviderConfig::Google { api_key })
            }
            LLMProvider::Anthropic => {
                if !(enabled && validate_required_settings) {
                    return Ok(ProviderConfig::Anthropic {
                        api_key: String::new(),
                        base_url: Self::ANTHROPIC_API_BASE_URL.to_string(),
                    });
                }
                let Some(api_key) = get("ANTHROPIC_API_KEY") else {
                    return Err(UntypeError::invalid_configuration(format!(
                        "Anthropic is enabled ({enabled_by}) but ANTHROPIC_API_KEY is not set in any of: CLI flag, ./.env, ~/.tool-agents/untype/.env, shell env. Set it or {disable_hint}."
                    )));
                };
                Ok(ProviderConfig::Anthropic { api_key, base_url: Self::ANTHROPIC_API_BASE_URL.to_string() })
            }
            LLMProvider::AzureAnthropic => {
                if !(enabled && validate_required_settings) {
                    return Ok(ProviderConfig::Anthropic { api_key: String::new(), base_url: String::new() });
                }
                let api_key = get("ANTHROPIC_FOUNDRY_API_KEY");
                let base_url = get("ANTHROPIC_FOUNDRY_BASE_URL");
                let resource = get("ANTHROPIC_FOUNDRY_RESOURCE");
                let mut missing: Vec<&str> = Vec::new();
                if api_key.is_none() {
                    missing.push("ANTHROPIC_FOUNDRY_API_KEY");
                }
                if base_url.is_none() && resource.is_none() {
                    missing.push("ANTHROPIC_FOUNDRY_RESOURCE (or ANTHROPIC_FOUNDRY_BASE_URL)");
                }
                let api_key = match api_key {
                    Some(api_key) if missing.is_empty() => api_key,
                    _ => {
                        return Err(UntypeError::invalid_configuration(format!(
                            "Claude on Azure Foundry is enabled ({}) but the following env vars are not set in any of: CLI flag, ./.env, ~/.tool-agents/untype/.env, shell env - {}. Set them or {}.",
                            enabled_by,
                            missing.join(", "),
                            disable_hint
                        )));
                    }
                };
                let root = match (base_url, resource) {
                    (Some(_), Some(_)) => {
                        return Err(UntypeError::invalid_configuration(
                            "Set only one of ANTHROPIC_FOUNDRY_RESOURCE and ANTHROPIC_FOUNDRY_BASE_URL.",
                        ));
                    }
                    (Some(base_url), None) => base_url,
                    (None, Some(resource)) => format!("https://{resource}.services.ai.azure.com/anthropic"),
                    // Not reached: `missing` holds the pair when both are absent.
                    (None, None) => String::new(),
                };
                Ok(ProviderConfig::Anthropic { api_key, base_url: root })
            }
            LLMProvider::Deepseek => {
                let base_url = get("DEEPSEEK_API_BASE").unwrap_or_else(|| Self::DEFAULT_DEEPSEEK_API_BASE_URL.to_string());
                if !(enabled && validate_required_settings) {
                    return Ok(ProviderConfig::OpenAICompatible { api_key: String::new(), base_url });
                }
                let Some(api_key) = get("DEEPSEEK_API_KEY") else {
                    return Err(UntypeError::invalid_configuration(format!(
                        "DeepSeek is enabled ({enabled_by}) but DEEPSEEK_API_KEY is not set in any of: CLI flag, ./.env, ~/.tool-agents/untype/.env, shell env. Set it or {disable_hint}."
                    )));
                };
                Ok(ProviderConfig::OpenAICompatible { api_key, base_url })
            }
            LLMProvider::OpenAI
            | LLMProvider::AzureAIInference
            | LLMProvider::Ollama
            | LLMProvider::Litellm
            | LLMProvider::OpenAICompat => Ok(ProviderConfig::Unimplemented { provider }),
        }
    }

    /// An alternative LLM: its own provider and model, the primary's
    /// prompts, limits and streaming. Not configured (nil) when no provider
    /// is set; a provider without a model is an error.
    fn resolve_alternative_llm(
        &self,
        slot: AlternativeLLMSlot,
        parsed: &ParsedArguments,
        chain: &EnvChain,
        primary: &LLMConfig,
        validate_required_settings: bool,
    ) -> Result<Option<LLMConfig>, UntypeError> {
        let provider_flag = format!("{}-provider", slot.flag_prefix());
        let model_flag = format!("{}-model", slot.flag_prefix());
        let provider_env = format!("{}_PROVIDER", slot.env_prefix());
        let model_env = format!("{}_MODEL", slot.env_prefix());
        let provider_raw: Option<String> = parsed
            .value(&provider_flag)
            .map(str::to_string)
            .or_else(|| chain.get(&provider_env).map(|found| found.value))
            .map(|raw| swift_compat::trim_whitespaces_and_newlines(&raw).to_string());
        let model: Option<String> = parsed
            .value(&model_flag)
            .map(str::to_string)
            .or_else(|| chain.get(&model_env).map(|found| found.value))
            .map(|raw| swift_compat::trim_whitespaces_and_newlines(&raw).to_string());
        let provider_raw = match provider_raw {
            Some(provider_raw) if !provider_raw.is_empty() => provider_raw,
            _ => {
                if model.as_deref().is_some_and(|model| !model.is_empty()) {
                    return Err(UntypeError::invalid_configuration(format!(
                        "{} / {} is set but {} / {} is not. Set both to configure the {}.",
                        model_flag,
                        model_env,
                        provider_flag,
                        provider_env,
                        slot.label()
                    )));
                }
                return Ok(None);
            }
        };
        let Some(provider) = LLMProvider::from_raw(&provider_raw) else {
            let values = LLMProvider::ALL_CASES.iter().map(|case| case.as_str()).collect::<Vec<_>>().join(", ");
            return Err(UntypeError::invalid_configuration(format!(
                "{provider_flag} / {provider_env} must be one of: {values}."
            )));
        };
        let model = match model {
            Some(model) if !model.is_empty() => model,
            _ => {
                return Err(UntypeError::invalid_configuration(format!(
                    "{} / {} is set but {} / {} is not. Set the {}'s model (for azure-openai, its deployment name).",
                    provider_flag,
                    provider_env,
                    model_flag,
                    model_env,
                    slot.label()
                )));
            }
        };
        let provider_config = self.resolve_llm_provider_config(
            true,
            provider,
            &model,
            chain,
            validate_required_settings,
            true,
            Some(&format!("{}={}", provider_flag, provider.as_str())),
            &format!("unset {} to remove the {}", provider_env, slot.label()),
        )?;
        Ok(Some(LLMConfig {
            enabled: true,
            provider,
            model,
            system_prompt: primary.system_prompt.clone(),
            request_timeout_ms: primary.request_timeout_ms,
            provider_config,
            verbose: primary.verbose,
            max_output_tokens: primary.max_output_tokens,
            reasoning_effort: primary.reasoning_effort.clone(),
            streaming_enabled: primary.streaming_enabled,
            ask_max_output_tokens: primary.ask_max_output_tokens,
            ask_request_timeout_ms: primary.ask_request_timeout_ms,
        }))
    }

    fn expiry_warnings(&self, env_name: &str, iso_date: Option<&str>) -> Vec<String> {
        let Some(iso_date) = iso_date else {
            return Vec::new();
        };
        let Some(expiry) = iso_date_unix_days(iso_date)
            .and_then(|days| jiff::Timestamp::from_second(days * 86_400).ok())
        else {
            return Vec::new();
        };
        // `Calendar(identifier: .gregorian)` works in the system's time zone:
        // whole days from the start of today there to the expiry date's
        // midnight in UTC.
        let zone = jiff::tz::TimeZone::system();
        let days: i64 = self
            .now
            .to_zoned_datetime(zone.clone())
            .start_of_day()
            .and_then(|start| start.until((jiff::Unit::Day, &expiry.to_zoned_datetime(zone))))
            .map(|span| i64::from(span.get_days()))
            .unwrap_or(0);
        if days < 0 {
            return vec![format!(
                "[untype] WARNING: {} expired {} day{} ago ({}). Renew the credential.",
                env_name,
                days.abs(),
                if days.abs() == 1 { "" } else { "s" },
                iso_date
            )];
        }
        if days <= 14 {
            return vec![format!(
                "[untype] WARNING: {} expires in {} day{} ({}). Plan a renewal.",
                env_name,
                days,
                if days == 1 { "" } else { "s" },
                iso_date
            )];
        }
        Vec::new()
    }
}

/// Swift: `ConfigResolver.AlternativeLLMSlot` (internal).
///
/// The two alternative LLM slots: `--alt-llm-*` / `UNTYPE_ALT_LLM_*`
/// (the Alternative operator) and `--alt2-llm-*` / `UNTYPE_ALT2_LLM_*`
/// (a second choice in the Push-to-Act pop-up).
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlternativeLLMSlot {
    First,
    Second,
}

impl AlternativeLLMSlot {
    pub fn flag_prefix(self) -> &'static str {
        if self == Self::First { "--alt-llm" } else { "--alt2-llm" }
    }

    pub fn env_prefix(self) -> &'static str {
        if self == Self::First { "UNTYPE_ALT_LLM" } else { "UNTYPE_ALT2_LLM" }
    }

    pub fn label(self) -> &'static str {
        if self == Self::First { "alternative LLM" } else { "second alternative LLM" }
    }
}

/// Swift `Int(text)`: an optional sign and ASCII digits, nothing else,
/// within 64 bits.
fn swift_int(text: &str) -> Option<i64> {
    text.parse::<i64>().ok()
}

/// The day a `yyyy-MM-dd` text stands for, as days since 1970-01-01, when
/// Swift's check accepts it:
/// `value.count == 10`, `formatter.date(from: value)` is not nil and
/// `formatter.string(from: date) == value`, with a Gregorian `DateFormatter`
/// (`en_US_POSIX`, UTC).
///
/// Run against Foundation, that check passes exactly for four ASCII digits,
/// `-`, two digits, `-`, two digits that name a real day of the years 0001
/// to 9999. Foundation's Gregorian calendar is the Julian one before
/// 15 October 1582: 1500-02-29 is a day, 1582-10-05 to 1582-10-14 are not.
fn iso_date_unix_days(value: &str) -> Option<i64> {
    let bytes = value.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    let number = |range: std::ops::Range<usize>| -> Option<i64> {
        let digits = &bytes[range];
        if !digits.iter().all(u8::is_ascii_digit) {
            return None;
        }
        Some(digits.iter().fold(0i64, |sum, digit| sum * 10 + i64::from(digit - b'0')))
    };
    let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
    if !(1..=9999).contains(&year) || !(1..=12).contains(&month) || day < 1 {
        return None;
    }
    let gregorian = (year, month, day) >= (1582, 10, 15);
    if !gregorian && (year, month, day) >= (1582, 10, 5) {
        return None;
    }
    let leap = if gregorian { (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 } else { year % 4 == 0 };
    let days_in_month = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if leap => 29,
        _ => 28,
    };
    if day > days_in_month {
        return None;
    }
    let a = (14 - month) / 12;
    let y = year + 4800 - a;
    let m = month + 12 * a - 3;
    let julian_day_number = if gregorian {
        day + (153 * m + 2) / 5 + 365 * y + y / 4 - y / 100 + y / 400 - 32045
    } else {
        day + (153 * m + 2) / 5 + 365 * y + y / 4 - 32083
    };
    Some(julian_day_number - 2_440_588)
}

/// Swift: `struct ParsedArguments` (internal).
#[doc(hidden)]
#[derive(Clone, Debug)]
pub struct ParsedArguments {
    values: HashMap<String, Vec<String>>,
    switches: HashMap<String, bool>,
    pub refine_override: Option<bool>,
}

impl ParsedArguments {
    pub fn new(argv: &[String]) -> Result<Self, UntypeError> {
        let mut values: HashMap<String, Vec<String>> = HashMap::new();
        let mut switches: HashMap<String, bool> = HashMap::new();
        let mut refine_override: Option<bool> = None;
        let mut index = 0;
        while index < argv.len() {
            let original = &argv[index];
            let (arg, inline_value) = Self::split_equals(original);
            match arg {
                "--no-refine" => {
                    refine_override = Some(false);
                    index += 1;
                }
                "--refine" => {
                    refine_override = Some(true);
                    index += 1;
                }
                "-v" | "--verbose" => {
                    switches.insert("--verbose".to_string(), true);
                    index += 1;
                }
                "--endpoint-detection" => {
                    switches.insert("--endpoint-detection".to_string(), true);
                    index += 1;
                }
                "--no-endpoint-detection" => {
                    switches.insert("--endpoint-detection".to_string(), false);
                    index += 1;
                }
                "--quick-close" => {
                    switches.insert("--quick-close".to_string(), true);
                    index += 1;
                }
                "--no-quick-close" => {
                    switches.insert("--quick-close".to_string(), false);
                    index += 1;
                }
                "--voice-commands" => {
                    switches.insert("--voice-commands".to_string(), true);
                    index += 1;
                }
                "--no-voice-commands" => {
                    switches.insert("--voice-commands".to_string(), false);
                    index += 1;
                }
                "--llm-streaming" => {
                    switches.insert("--llm-streaming".to_string(), true);
                    index += 1;
                }
                "--no-llm-streaming" => {
                    switches.insert("--llm-streaming".to_string(), false);
                    index += 1;
                }
                "--release-latency-log" => {
                    switches.insert("--release-latency-log".to_string(), true);
                    index += 1;
                }
                "--no-release-latency-log" => {
                    switches.insert("--release-latency-log".to_string(), false);
                    index += 1;
                }
                "--api-key"
                | "--api-key-expires-at"
                | "--elevenlabs-api-key"
                | "--elevenlabs-api-key-expires-at"
                | "--google-api-key"
                | "--google-api-key-expires-at"
                | "--stt-provider"
                | "--model"
                | "--endpoint"
                | "--language"
                | "--sample-rate"
                | "--output-mode"
                | "--guard-phrase"
                | "--interaction-mode"
                | "--command-phrase"
                | "--section-end-phrase"
                | "--section-cancel-phrase"
                | "--literal-next-phrase"
                | "--refine-default"
                | "--translate-default"
                | "--translation-policy"
                | "--clipboard-default"
                | "--input-default"
                | "--ask-default"
                | "--followup-default"
                | "--selection-default"
                | "--alternative-default"
                | "--screenshot-default"
                | "--windowtext-default"
                | "--protocol-output"
                | "--llm-provider"
                | "--llm-model"
                | "--alt-llm-provider"
                | "--alt-llm-model"
                | "--alt2-llm-provider"
                | "--alt2-llm-model"
                | "--llm-max-output-tokens"
                | "--ask-max-output-tokens"
                | "--llm-reasoning-effort"
                | "--release-latency-log-path" => {
                    let value: String = match inline_value {
                        Some(inline) => inline.to_string(),
                        None => {
                            if index + 1 >= argv.len() {
                                return Err(UntypeError::invalid_configuration(format!("{arg} requires a value.")));
                            }
                            index += 1;
                            argv[index].clone()
                        }
                    };
                    values.entry(arg.to_string()).or_default().push(value);
                    index += 1;
                }
                _ => {
                    if swift_compat::has_prefix(arg, "--") {
                        return Err(UntypeError::invalid_configuration(format!("Unknown option: {arg}.")));
                    }
                    if swift_compat::has_prefix(arg, "-") {
                        return Err(UntypeError::invalid_configuration(format!("Unknown option: {arg}.")));
                    }
                    return Err(UntypeError::invalid_configuration(format!("Unknown argument: {arg}.")));
                }
            }
        }

        Ok(Self { values, switches, refine_override })
    }

    /// Swift `value(for:)`.
    pub fn value(&self, flag: &str) -> Option<&str> {
        self.values.get(flag).and_then(|values| values.last()).map(String::as_str)
    }

    /// Swift `values(for:)`.
    pub fn values(&self, flag: &str) -> &[String] {
        self.values.get(flag).map(Vec::as_slice).unwrap_or(&[])
    }

    /// Swift `switchValue(for:)`.
    pub fn switch_value(&self, flag: &str) -> Option<bool> {
        self.switches.get(flag).copied()
    }

    fn split_equals(arg: &str) -> (&str, Option<&str>) {
        if !swift_compat::has_prefix(arg, "--") {
            return (arg, None);
        }
        let Some(equals) = swift_compat::first_index_of(arg, "=") else {
            return (arg, None);
        };
        (&arg[..equals], Some(&arg[equals + 1..]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every case of `isoDates` in the fixture is what the Swift check in
    /// `optionalIsoDate` gave: null when it refuses the text, else the day.
    #[test]
    fn iso_dates_are_accepted_as_foundation_accepts_them() {
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../tests/fixtures/swift_source_values.json")).unwrap();
        let cases = fixture["isoDates"].as_array().unwrap();
        assert_eq!(cases.len(), 36);
        for case in cases {
            let value = case["value"].as_str().unwrap();
            assert_eq!(iso_date_unix_days(value), case["days"].as_i64(), "{value:?}");
        }
    }

    #[test]
    fn arguments_split_at_the_first_equals_sign() {
        let argv: Vec<String> =
            ["--model=a=b", "--language", "el", "--language=en", "-v", "--no-refine"].iter().map(|arg| arg.to_string()).collect();
        let parsed = ParsedArguments::new(&argv).unwrap();
        assert_eq!(parsed.value("--model"), Some("a=b"));
        assert_eq!(parsed.values("--language"), ["el".to_string(), "en".to_string()]);
        assert_eq!(parsed.switch_value("--verbose"), Some(true));
        assert_eq!(parsed.switch_value("--quick-close"), None);
        assert_eq!(parsed.refine_override, Some(false));
        let error = ParsedArguments::new(&["--model".to_string()]).unwrap_err();
        assert_eq!(error.message, "--model requires a value.");
        assert_eq!(ParsedArguments::new(&["-x".to_string()]).unwrap_err().message, "Unknown option: -x.");
        assert_eq!(ParsedArguments::new(&["x".to_string()]).unwrap_err().message, "Unknown argument: x.");
        assert_eq!(ParsedArguments::new(&["--verbose=1".to_string()]).unwrap().switch_value("--verbose"), Some(true));
    }
}
