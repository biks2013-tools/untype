//! Port of Sources/UntypeCore/ResolvedConfig.swift

use crate::env_chain::EnvSource;
use crate::prompt_config::PromptConfig;
use crate::release_latency_logging_config::ReleaseLatencyLoggingConfig;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum STTProvider {
    Soniox,
    Elevenlabs,
    Google,
    /// The speech model on this Mac: no key, no address (not in the Swift app).
    Local,
}

impl STTProvider {
    /// Swift `allCases`.
    pub const ALL_CASES: [Self; 4] = [Self::Soniox, Self::Elevenlabs, Self::Google, Self::Local];

    /// Swift `rawValue`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Soniox => "soniox",
            Self::Elevenlabs => "elevenlabs",
            Self::Google => "google",
            Self::Local => "local",
        }
    }

    /// Swift `STTProvider(rawValue:)`.
    pub fn from_raw(raw_value: &str) -> Option<Self> {
        Self::ALL_CASES.into_iter().find(|case| case.as_str() == raw_value)
    }

    /// The provider's name as shown to the user.
    pub const fn title(self) -> &'static str {
        match self {
            Self::Soniox => "Soniox",
            Self::Elevenlabs => "ElevenLabs",
            Self::Google => "Google",
            Self::Local => "On this Mac",
        }
    }

    /// The provider's current realtime model, used when none is configured.
    pub const fn default_model(self) -> &'static str {
        match self {
            Self::Soniox => "stt-rt-v6",
            Self::Elevenlabs => "scribe_v3_live",
            Self::Google => "gemini-3.5-transcribe-live",
            Self::Local => Self::COHERE_TRANSCRIBE,
        }
    }

    /// The realtime models to choose from in the settings, the default first.
    /// Another name can be typed. Superseded models are not here: they would
    /// be replaced by their successor (`current_model`).
    pub const fn models(self) -> &'static [&'static str] {
        match self {
            Self::Soniox => &["stt-rt-v6"],
            Self::Elevenlabs => &["scribe_v3_live"],
            Self::Google => &["gemini-3.5-transcribe-live", "gemini-transcribe-live-1"],
            Self::Local => &[Self::COHERE_TRANSCRIBE, Self::WHISPER],
        }
    }

    /// The models that run on this Mac.
    pub const COHERE_TRANSCRIBE: &'static str = "cohere-transcribe-2";
    pub const WHISPER: &'static str = "whisper-large-v3-turbo";

    /// The languages a model on this Mac knows.
    pub fn local_languages(model: &str) -> &'static [&'static str] {
        if model == Self::WHISPER { &Self::WHISPER_LANGUAGES } else { &Self::COHERE_LANGUAGES }
    }

    const COHERE_LANGUAGES: [&'static str; 14] =
        ["el", "en", "de", "fr", "it", "es", "pt", "nl", "pl", "ar", "zh", "ja", "ko", "vi"];
    const WHISPER_LANGUAGES: [&'static str; 100] = [
        "en", "zh", "de", "es", "ru", "ko", "fr", "ja", "pt", "tr", "pl", "ca", "nl", "ar", "sv", "it", "id", "hi",
        "fi", "vi", "he", "uk", "el", "ms", "cs", "ro", "da", "hu", "ta", "no", "th", "ur", "hr", "bg", "lt", "la",
        "mi", "ml", "cy", "sk", "te", "fa", "lv", "bn", "sr", "az", "sl", "kn", "et", "mk", "br", "eu", "is", "hy",
        "ne", "mn", "bs", "kk", "sq", "sw", "gl", "mr", "pa", "si", "km", "sn", "yo", "so", "af", "oc", "ka", "be",
        "tg", "sd", "gu", "am", "yi", "lo", "uz", "fo", "ht", "ps", "tk", "nn", "mt", "sa", "lb", "my", "bo", "tl",
        "mg", "as", "tt", "haw", "ln", "ha", "ba", "jw", "su", "yue",
    ];

    /// Empty for the model on this Mac.
    pub const fn default_endpoint(self) -> &'static str {
        match self {
            Self::Soniox => "wss://stt-rt.soniox.com/transcribe-websocket",
            Self::Elevenlabs => "wss://api.elevenlabs.io/v1/speech-to-text/realtime",
            Self::Google => {
                "wss://generativelanguage.googleapis.com/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent"
            }
            Self::Local => "",
        }
    }

    /// Empty for the model on this Mac.
    pub const fn api_key_env_name(self) -> &'static str {
        match self {
            Self::Soniox => "SONIOX_API_KEY",
            Self::Elevenlabs => "ELEVENLABS_API_KEY",
            Self::Google => "GOOGLE_API_KEY",
            Self::Local => "",
        }
    }

    pub fn api_key_expiry_env_name(self) -> String {
        format!("{}_EXPIRES_AT", self.api_key_env_name())
    }

    /// Realtime models a provider has replaced, with their successor.
    const SUPERSEDED_MODELS: [(&'static str, &'static str); 4] = [
        ("stt-rt-v3", "stt-rt-v6"),
        ("stt-rt-v4", "stt-rt-v6"),
        ("stt-rt-v5", "stt-rt-v6"),
        ("scribe_v2_realtime", "scribe_v3_live"),
    ];

    /// `model`, or its successor when the provider has replaced it.
    pub fn current_model(model: &str) -> String {
        Self::SUPERSEDED_MODELS
            .iter()
            .find(|(superseded, _)| *superseded == model)
            .map(|(_, successor)| (*successor).to_string())
            .unwrap_or_else(|| model.to_string())
    }

    /// The model to use after the provider changed to `provider`: a model
    /// that belongs to another provider gives way to the new provider's
    /// default; a model the user typed themselves is kept.
    ///
    /// Swift `STTProvider.model(_:movingTo:)`.
    pub fn model_moving_to(model: &str, provider: STTProvider) -> String {
        let current = Self::current_model(model);
        let is_known = Self::ALL_CASES.iter().any(|case| case.models().contains(&current.as_str()));
        if is_known { provider.default_model().to_string() } else { model.to_string() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OutputMode {
    Overwrite,
    Append,
    FinalOnly,
}

impl OutputMode {
    /// Swift `allCases`.
    pub const ALL_CASES: [Self; 3] = [Self::Overwrite, Self::Append, Self::FinalOnly];

    /// Swift `rawValue`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Overwrite => "overwrite",
            Self::Append => "append",
            Self::FinalOnly => "final-only",
        }
    }

    /// Swift `OutputMode(rawValue:)`.
    pub fn from_raw(raw_value: &str) -> Option<Self> {
        Self::ALL_CASES.into_iter().find(|case| case.as_str() == raw_value)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InteractionMode {
    Dictation,
    AgentProtocol,
    Hybrid,
}

impl InteractionMode {
    /// Swift `allCases`.
    pub const ALL_CASES: [Self; 3] = [Self::Dictation, Self::AgentProtocol, Self::Hybrid];

    /// Swift `rawValue`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Dictation => "dictation",
            Self::AgentProtocol => "agent-protocol",
            Self::Hybrid => "hybrid",
        }
    }

    /// Swift `InteractionMode(rawValue:)`.
    pub fn from_raw(raw_value: &str) -> Option<Self> {
        Self::ALL_CASES.into_iter().find(|case| case.as_str() == raw_value)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TranslationPolicy {
    Opposite,
    ToEnglish,
    ToGreek,
}

impl TranslationPolicy {
    /// Swift `allCases`.
    pub const ALL_CASES: [Self; 3] = [Self::Opposite, Self::ToEnglish, Self::ToGreek];

    /// Swift `rawValue`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Opposite => "opposite",
            Self::ToEnglish => "to-en",
            Self::ToGreek => "to-el",
        }
    }

    /// Swift `TranslationPolicy(rawValue:)`.
    pub fn from_raw(raw_value: &str) -> Option<Self> {
        Self::ALL_CASES.into_iter().find(|case| case.as_str() == raw_value)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LLMProvider {
    AzureOpenAI,
    OpenAI,
    Anthropic,
    /// Claude on Microsoft (Azure) Foundry: the Anthropic Messages API at
    /// `https://{resource}.services.ai.azure.com/anthropic`.
    AzureAnthropic,
    Google,
    /// DeepSeek's own API (OpenAI-compatible Chat Completions at
    /// `https://api.deepseek.com`).
    Deepseek,
    AzureAIInference,
    Ollama,
    Litellm,
    OpenAICompat,
}

impl LLMProvider {
    /// Swift `allCases`.
    pub const ALL_CASES: [Self; 10] = [
        Self::AzureOpenAI,
        Self::OpenAI,
        Self::Anthropic,
        Self::AzureAnthropic,
        Self::Google,
        Self::Deepseek,
        Self::AzureAIInference,
        Self::Ollama,
        Self::Litellm,
        Self::OpenAICompat,
    ];

    /// Swift `rawValue`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AzureOpenAI => "azure-openai",
            Self::OpenAI => "openai",
            Self::Anthropic => "anthropic",
            Self::AzureAnthropic => "azure-anthropic",
            Self::Google => "google",
            Self::Deepseek => "deepseek",
            Self::AzureAIInference => "azure-ai-inference",
            Self::Ollama => "ollama",
            Self::Litellm => "litellm",
            Self::OpenAICompat => "openai-compat",
        }
    }

    /// Swift `LLMProvider(rawValue:)`.
    pub fn from_raw(raw_value: &str) -> Option<Self> {
        Self::ALL_CASES.into_iter().find(|case| case.as_str() == raw_value)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProviderConfig {
    AzureOpenAI { api_key: String, endpoint: String, deployment: String, api_version: String },
    Google { api_key: String },
    /// Anthropic Messages API (`anthropic` direct or `azure-anthropic` Foundry):
    /// `baseURL` is the API root without `/v1` (e.g.
    /// `https://example.services.ai.azure.com/anthropic`).
    Anthropic { api_key: String, base_url: String },
    /// OpenAI-compatible Chat Completions (`deepseek`): `{baseURL}/chat/completions`
    /// with a bearer key; the model goes in the request body.
    OpenAICompatible { api_key: String, base_url: String },
    Unimplemented { provider: LLMProvider },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LLMConfig {
    pub enabled: bool,
    pub provider: LLMProvider,
    pub model: String,
    pub system_prompt: String,
    pub request_timeout_ms: i64,
    pub provider_config: ProviderConfig,
    pub verbose: bool,
    /// Caps generated output (`max_completion_tokens` on Azure OpenAI,
    /// `maxOutputTokens` on Google). nil omits the parameter.
    pub max_output_tokens: Option<i64>,
    /// Reasoning effort for reasoning-capable chat models
    /// (none|minimal|low|medium|high). nil omits the parameter.
    pub reasoning_effort: Option<String>,
    /// Enables streaming of LLM response tokens (Azure OpenAI SSE / Google
    /// `streamGenerateContent`) for progressive overlay/diagnostics rendering.
    /// Optional toggle with a documented default of `false` (one-shot path);
    /// silently inert for providers other than `azure-openai` / `google`.
    pub streaming_enabled: bool,
    /// Output cap for the Ask operator, whose answers are full texts rather
    /// than a rewrite of the dictation (`--ask-max-output-tokens`).
    pub ask_max_output_tokens: i64,
    /// Request timeout for the Ask operator; long answers take far longer
    /// than a refine or translate call.
    pub ask_request_timeout_ms: i64,
}

impl LLMConfig {
    /// The Swift initializer with its defaulted parameters left out
    /// (`maxOutputTokens: nil`, `reasoningEffort: nil`,
    /// `streamingEnabled: false`, the two Ask defaults). All fields are
    /// public; set the others afterwards or with struct update syntax.
    pub fn new(
        enabled: bool,
        provider: LLMProvider,
        model: impl Into<String>,
        system_prompt: impl Into<String>,
        request_timeout_ms: i64,
        provider_config: ProviderConfig,
        verbose: bool,
    ) -> Self {
        Self {
            enabled,
            provider,
            model: model.into(),
            system_prompt: system_prompt.into(),
            request_timeout_ms,
            provider_config,
            verbose,
            max_output_tokens: None,
            reasoning_effort: None,
            streaming_enabled: false,
            ask_max_output_tokens: Self::DEFAULT_ASK_MAX_OUTPUT_TOKENS,
            ask_request_timeout_ms: Self::DEFAULT_ASK_REQUEST_TIMEOUT_MS,
        }
    }

    pub const DEFAULT_ASK_MAX_OUTPUT_TOKENS: i64 = 8_000;
    pub const DEFAULT_ASK_REQUEST_TIMEOUT_MS: i64 = 120_000;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MarkerConfig {
    pub command_phrase: String,
    pub section_end_phrase: String,
    pub section_end_aliases: Vec<String>,
    pub section_cancel_phrase: String,
    pub literal_next_phrase: String,
    /// false: no spoken marker is recognised; everything spoken is text.
    pub voice_commands_enabled: bool,
}

impl MarkerConfig {
    /// The Swift initializer with `voiceCommandsEnabled` at its default, true.
    pub fn new(
        command_phrase: impl Into<String>,
        section_end_phrase: impl Into<String>,
        section_end_aliases: Vec<String>,
        section_cancel_phrase: impl Into<String>,
        literal_next_phrase: impl Into<String>,
    ) -> Self {
        Self {
            command_phrase: command_phrase.into(),
            section_end_phrase: section_end_phrase.into(),
            section_end_aliases,
            section_cancel_phrase: section_cancel_phrase.into(),
            literal_next_phrase: literal_next_phrase.into(),
            voice_commands_enabled: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OperatorState {
    pub refine: bool,
    pub translate: bool,
    pub clipboard: bool,
    pub input: bool,
    pub ask: bool,
    pub followup: bool,
    pub selection: bool,
    pub alternative: bool,
    pub screenshot: bool,
    pub window_text: bool,
}

impl OperatorState {
    /// The Swift initializer with its defaulted parameters (`ask` to
    /// `windowText`) left out: all false.
    pub fn new(refine: bool, translate: bool, clipboard: bool, input: bool) -> Self {
        Self {
            refine,
            translate,
            clipboard,
            input,
            ask: false,
            followup: false,
            selection: false,
            alternative: false,
            screenshot: false,
            window_text: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProtocolSettingSource {
    Configured,
    Default,
}

impl ProtocolSettingSource {
    /// Swift `rawValue`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Configured => "configured",
            Self::Default => "default",
        }
    }

    /// Swift `ProtocolSettingSource(rawValue:)`.
    pub fn from_raw(raw_value: &str) -> Option<Self> {
        match raw_value {
            "configured" => Some(Self::Configured),
            "default" => Some(Self::Default),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProtocolSettingSources {
    pub refine: ProtocolSettingSource,
    pub translate: ProtocolSettingSource,
    pub clipboard: ProtocolSettingSource,
    pub input: ProtocolSettingSource,
    pub ask: ProtocolSettingSource,
    pub followup: ProtocolSettingSource,
    pub selection: ProtocolSettingSource,
    pub alternative: ProtocolSettingSource,
    pub screenshot: ProtocolSettingSource,
    pub window_text: ProtocolSettingSource,
    pub translation_policy: ProtocolSettingSource,
}

impl ProtocolSettingSources {
    /// The Swift initializer with its defaulted parameters (`ask` to
    /// `windowText`) left out: all `.default`.
    pub fn new(
        refine: ProtocolSettingSource,
        translate: ProtocolSettingSource,
        clipboard: ProtocolSettingSource,
        input: ProtocolSettingSource,
        translation_policy: ProtocolSettingSource,
    ) -> Self {
        Self {
            refine,
            translate,
            clipboard,
            input,
            ask: ProtocolSettingSource::Default,
            followup: ProtocolSettingSource::Default,
            selection: ProtocolSettingSource::Default,
            alternative: ProtocolSettingSource::Default,
            screenshot: ProtocolSettingSource::Default,
            window_text: ProtocolSettingSource::Default,
            translation_policy,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProtocolRuntimeConfig {
    pub interaction_mode: InteractionMode,
    pub markers: MarkerConfig,
    pub initial_operators: OperatorState,
    pub translation_policy: TranslationPolicy,
    pub protocol_output: Option<String>,
    pub setting_sources: ProtocolSettingSources,
}

impl ProtocolRuntimeConfig {
    pub fn new(
        interaction_mode: InteractionMode,
        markers: MarkerConfig,
        initial_operators: OperatorState,
        translation_policy: TranslationPolicy,
        protocol_output: Option<String>,
        setting_sources: ProtocolSettingSources,
    ) -> Self {
        Self { interaction_mode, markers, initial_operators, translation_policy, protocol_output, setting_sources }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedConfig {
    pub stt_provider: STTProvider,
    pub api_key: String,
    pub api_key_env_name: String,
    pub api_key_source: EnvSource,
    pub api_key_expires_at: Option<String>,
    pub model: String,
    pub endpoint: String,
    pub languages: Vec<String>,
    pub sample_rate: i64,
    pub enable_endpoint_detection: bool,
    pub quick_close: bool,
    pub output_mode: OutputMode,
    pub guard_phrase: String,
    pub protocol_config: ProtocolRuntimeConfig,
    pub llm: LLMConfig,
    /// The Alternative operator's LLM; nil when not configured.
    pub alternative_llm: Option<LLMConfig>,
    /// The second alternative LLM, offered by the Push-to-Act pop-up; nil
    /// when not configured.
    pub alternative_llm2: Option<LLMConfig>,
    pub prompts: PromptConfig,
    pub release_latency_logging: ReleaseLatencyLoggingConfig,
    pub verbose: bool,
    pub warnings: Vec<String>,
}
