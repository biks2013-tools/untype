//! Port of Tests/UntypeCoreTests/LLMRefinersTests.swift
//!
//! The first test needs only `ConfigResolver`; the others are in the module
//! behind the `llm` feature.

use std::collections::HashMap;

use untype_core::config_resolver::ConfigResolver;
use untype_core::resolved_config::ProviderConfig;

fn shell(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect()
}

#[test]
fn deepseek_provider_needs_its_key_and_defaults_the_base_url() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let argv: Vec<String> = ["--api-key", "k", "--no-refine", "--alt-llm-provider", "deepseek", "--alt-llm-model", "deepseek-flash"]
        .iter()
        .map(|argument| argument.to_string())
        .collect();

    assert!(ConfigResolver::new(home, home, HashMap::new()).resolve(&argv).is_err());
    let config = ConfigResolver::new(home, home, shell(&[("DEEPSEEK_API_KEY", "ds-key")])).resolve(&argv).unwrap();
    assert_eq!(
        config.alternative_llm.map(|llm| llm.provider_config),
        Some(ProviderConfig::OpenAICompatible {
            api_key: "ds-key".to_string(),
            base_url: "https://api.deepseek.com".to_string(),
        })
    );
    let custom = ConfigResolver::new(
        home,
        home,
        shell(&[("DEEPSEEK_API_KEY", "ds-key"), ("DEEPSEEK_API_BASE", "https://proxy.example/v1")]),
    )
    .resolve(&argv)
    .unwrap();
    assert_eq!(
        custom.alternative_llm.map(|llm| llm.provider_config),
        Some(ProviderConfig::OpenAICompatible {
            api_key: "ds-key".to_string(),
            base_url: "https://proxy.example/v1".to_string(),
        })
    );
}

#[cfg(feature = "llm")]
mod llm {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use base64::Engine as _;
    use futures_util::StreamExt as _;
    use futures_util::stream::BoxStream;
    use serde_json::{Value, json};
    use untype_core::llm_refiners::{
        AnthropicMessagesRefiner, AzureOpenAIRefiner, CompositeRefineTranslateRequest, CompositeRefineTranslateResult,
        CompositeRefineTranslating, GoogleRefiner, ImageInputRefining, LLMCompositeRefineTranslator, LLMHTTPClient,
        LLMHTTPRequest, LLMHTTPResponse, LLMImageAttachment, LLMRefinementError, LLMRefinementFailureKind,
        LLMRefinerFactory, LLMTextRefining, ProgressHandler, StreamingTextRefining, URLSessionLLMHTTPClient,
        partial_string_value,
    };
    use untype_core::resolved_config::{LLMConfig, LLMProvider, ProviderConfig};
    use untype_core::swift_compat::URLError;
    use untype_core::text_refining::TextRefining;

    /// Makes the error a mock throws; `anyhow::Error` cannot be cloned.
    type ErrorMaker = fn() -> anyhow::Error;

    #[derive(Default)]
    struct MockLLMHTTPClient {
        responses: Vec<LLMHTTPResponse>,
        error: Option<ErrorMaker>,
        index: AtomicUsize,
        requests: Mutex<Vec<LLMHTTPRequest>>,
        cancel_count: AtomicUsize,
        // Streaming support: each yielded String is one already-stripped SSE `data:` payload,
        // exactly as `URLSessionLLMHTTPClient.stream` would yield (prefix removed, [DONE] excluded).
        stream_payloads: Vec<String>,
        stream_error: Option<ErrorMaker>,
        stream_requests: Mutex<Vec<LLMHTTPRequest>>,
    }

    impl MockLLMHTTPClient {
        fn responses(responses: Vec<LLMHTTPResponse>) -> Arc<Self> {
            Arc::new(Self { responses, ..Self::default() })
        }

        fn reply(body: Value) -> Arc<Self> {
            Self::responses(vec![ok(body)])
        }

        fn status(status: i64, body: &str) -> Arc<Self> {
            Self::responses(vec![LLMHTTPResponse::new(status, body.as_bytes().to_vec())])
        }

        fn error(error: ErrorMaker) -> Arc<Self> {
            Arc::new(Self { error: Some(error), ..Self::default() })
        }

        fn stream<S: Into<String>>(payloads: impl IntoIterator<Item = S>) -> Arc<Self> {
            Arc::new(Self { stream_payloads: payloads.into_iter().map(Into::into).collect(), ..Self::default() })
        }

        fn stream_error<S: Into<String>>(payloads: impl IntoIterator<Item = S>, error: ErrorMaker) -> Arc<Self> {
            Arc::new(Self {
                stream_payloads: payloads.into_iter().map(Into::into).collect(),
                stream_error: Some(error),
                ..Self::default()
            })
        }

        fn request_count(&self) -> usize {
            self.requests.lock().unwrap().len()
        }

        fn stream_request_count(&self) -> usize {
            self.stream_requests.lock().unwrap().len()
        }

        fn first_request(&self) -> LLMHTTPRequest {
            self.requests.lock().unwrap().first().cloned().expect("a request")
        }

        fn first_stream_request(&self) -> LLMHTTPRequest {
            self.stream_requests.lock().unwrap().first().cloned().expect("a stream request")
        }
    }

    #[async_trait::async_trait]
    impl LLMHTTPClient for MockLLMHTTPClient {
        async fn perform(&self, request: LLMHTTPRequest, _timeout_ms: i64) -> anyhow::Result<LLMHTTPResponse> {
            self.requests.lock().unwrap().push(request);
            if let Some(error) = self.error {
                return Err(error());
            }
            Ok(self.responses[self.index.fetch_add(1, Ordering::SeqCst)].clone())
        }

        fn stream(&self, request: LLMHTTPRequest, _timeout_ms: i64) -> BoxStream<'static, anyhow::Result<String>> {
            self.stream_requests.lock().unwrap().push(request);
            let mut items: Vec<anyhow::Result<String>> = self.stream_payloads.iter().cloned().map(Ok).collect();
            items.extend(self.stream_error.map(|error| Err(error())));
            futures_util::stream::iter(items).boxed()
        }

        fn cancel_all(&self) {
            self.cancel_count.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn ok(body: Value) -> LLMHTTPResponse {
        LLMHTTPResponse::new(200, body.to_string())
    }

    fn azure_config() -> LLMConfig {
        azure_config_at("https://example.openai.azure.com", "gpt-5.4")
    }

    fn azure_config_at(endpoint: &str, deployment: &str) -> LLMConfig {
        LLMConfig::new(
            true,
            LLMProvider::AzureOpenAI,
            "gpt-5.4",
            "Clean this transcript.",
            1_000,
            ProviderConfig::AzureOpenAI {
                api_key: "azure-key".into(),
                endpoint: endpoint.into(),
                deployment: deployment.into(),
                api_version: "2024-10-21".into(),
            },
            false,
        )
    }

    fn google_config() -> LLMConfig {
        LLMConfig::new(
            true,
            LLMProvider::Google,
            "gemini-3.5-flash",
            "Clean this transcript.",
            1_000,
            ProviderConfig::Google { api_key: "google-key".into() },
            false,
        )
    }

    fn deepseek_config(base_url: &str) -> LLMConfig {
        LLMConfig::new(
            true,
            LLMProvider::Deepseek,
            "deepseek-flash",
            "Clean this transcript.",
            15_000,
            ProviderConfig::OpenAICompatible { api_key: "ds-key".into(), base_url: base_url.into() },
            false,
        )
    }

    fn foundry_claude_config() -> LLMConfig {
        LLMConfig::new(
            true,
            LLMProvider::AzureAnthropic,
            "claude-opus-5-5",
            "Clean this transcript.",
            1_000,
            ProviderConfig::Anthropic {
                api_key: "foundry-key".into(),
                base_url: "https://example.services.ai.azure.com/anthropic/".into(),
            },
            false,
        )
    }

    fn streaming(config: LLMConfig) -> LLMConfig {
        LLMConfig { streaming_enabled: true, ..config }
    }

    fn with_system_prompt(config: LLMConfig, system_prompt: &str) -> LLMConfig {
        LLMConfig { system_prompt: system_prompt.into(), ..config }
    }

    fn azure(config: LLMConfig, http: &Arc<MockLLMHTTPClient>) -> AzureOpenAIRefiner {
        AzureOpenAIRefiner::new(&config).unwrap().with_http_client(http.clone())
    }

    fn google(config: LLMConfig, http: &Arc<MockLLMHTTPClient>) -> GoogleRefiner {
        GoogleRefiner::new(&config).unwrap().with_http_client(http.clone())
    }

    fn claude(config: LLMConfig, http: &Arc<MockLLMHTTPClient>) -> AnthropicMessagesRefiner {
        AnthropicMessagesRefiner::new(&config).unwrap().with_http_client(http.clone())
    }

    /// A progress sink and what it received.
    fn recorder() -> (Arc<Mutex<Vec<String>>>, Option<ProgressHandler>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = seen.clone();
        (seen, Some(Arc::new(move |text| sink.lock().unwrap().push(text))))
    }

    fn ignore() -> Option<ProgressHandler> {
        Some(Arc::new(|_| {}))
    }

    /// JSON string for one Azure `chat.completion.chunk` carrying a content delta.
    fn azure_chunk(content: &str) -> String {
        format!(r#"{{"choices":[{{"delta":{{"content":"{content}"}},"index":0,"finish_reason":null}}]}}"#)
    }

    /// JSON string for one Gemini stream chunk carrying a single text part.
    fn gemini_chunk(text: &str) -> String {
        format!(r#"{{"candidates":[{{"content":{{"parts":[{{"text":"{text}"}}],"role":"model"}}}}]}}"#)
    }

    fn body_of(request: &LLMHTTPRequest) -> Value {
        serde_json::from_slice(request.http_body.as_ref().expect("a body")).unwrap()
    }

    #[track_caller]
    fn expect_llm_error<T: std::fmt::Debug>(kind: LLMRefinementFailureKind, result: anyhow::Result<T>) -> LLMRefinementError {
        let error = result.expect_err("expected an LLMRefinementError");
        let error = error.downcast::<LLMRefinementError>().expect("an LLMRefinementError");
        assert_eq!(error.kind, kind);
        error
    }

    use LLMRefinementFailureKind::{Auth, Network, Server, Shape, Timeout};

    #[tokio::test]
    async fn azure_open_ai_refiner_posts_chat_completion_and_returns_trimmed_content() {
        let http = MockLLMHTTPClient::reply(json!({"choices": [{"message": {"content": "  Polished text.  "}}]}));
        let output = azure(azure_config(), &http).refine("raw text").await.unwrap();

        assert_eq!(output, "Polished text.");
        assert_eq!(http.request_count(), 1);
        let request = http.first_request();
        assert_eq!(request.url, "https://example.openai.azure.com/openai/deployments/gpt-5.4/chat/completions?api-version=2024-10-21");
        assert_eq!(request.http_method, "POST");
        assert_eq!(request.value_for_header("api-key"), Some("azure-key"));
        assert_eq!(request.value_for_header("Content-Type"), Some("application/json"));
        let body = body_of(&request);
        assert_eq!(body["messages"][0], json!({"role": "system", "content": "Clean this transcript."}));
        assert_eq!(body["messages"][1], json!({"role": "user", "content": "raw text"}));
        assert_eq!(body["temperature"], json!(0.2));
    }

    #[tokio::test]
    async fn azure_open_ai_refiner_maps_http_auth_and_shape_errors() {
        let http = MockLLMHTTPClient::status(401, "nope");
        expect_llm_error(Auth, azure(azure_config(), &http).refine("raw").await);
        let http = MockLLMHTTPClient::reply(json!({"choices": [{"message": {"role": "assistant"}}]}));
        expect_llm_error(Shape, azure(azure_config(), &http).refine("raw").await);
    }

    #[tokio::test]
    async fn azure_open_ai_refiner_encodes_deployment_and_trims_endpoint_slash() {
        let http = MockLLMHTTPClient::reply(json!({"choices": [{"message": {"content": "ok"}}]}));
        azure(azure_config_at("https://example.openai.azure.com/", "weird name"), &http).refine("raw").await.unwrap();
        assert_eq!(
            http.first_request().url,
            "https://example.openai.azure.com/openai/deployments/weird%20name/chat/completions?api-version=2024-10-21"
        );
    }

    #[tokio::test]
    async fn google_refiner_posts_generate_content_and_joins_candidate_text() {
        let http = MockLLMHTTPClient::reply(
            json!({"candidates": [{"content": {"parts": [{"text": " Polished "}, {"text": "text. "}]}}]}),
        );
        let output = google(google_config(), &http).refine("raw text").await.unwrap();

        assert_eq!(output, "Polished text.");
        let request = http.first_request();
        assert_eq!(request.url, "https://generativelanguage.googleapis.com/v1beta/models/gemini-3.5-flash:generateContent?key=google-key");
        assert_eq!(request.http_method, "POST");
        assert_eq!(request.value_for_header("Content-Type"), Some("application/json"));
        let body = body_of(&request);
        assert_eq!(body["systemInstruction"]["parts"][0]["text"], "Clean this transcript.");
        assert_eq!(body["contents"][0]["parts"][0]["text"], "raw text");
    }

    #[tokio::test]
    async fn azure_composite_refiner_uses_composite_prompt_and_parses_structured_result() {
        let http = MockLLMHTTPClient::reply(json!({"choices": [{"message": {
            "content": r#"{"refined_text":"Clean text.","translated_text":"Καθαρό κείμενο."}"#
        }}]}));
        let composite = LLMCompositeRefineTranslator::new(
            Arc::new(azure(with_system_prompt(azure_config(), "Composite system."), &http)),
            "REFINE {text}",
            "TRANSLATE {target_language}: {text}",
        );

        let output =
            composite.refine_and_translate(&CompositeRefineTranslateRequest::new("raw words", "Greek")).await.unwrap();

        assert_eq!(output, CompositeRefineTranslateResult::new("Clean text.", "Καθαρό κείμενο."));
        assert_eq!(http.request_count(), 1);
        let body = body_of(&http.first_request());
        assert_eq!(body["messages"][0], json!({"role": "system", "content": "Composite system."}));
        let content = body["messages"][1]["content"].as_str().unwrap();
        assert!(content.contains("Source transcript:\nraw words"));
        assert!(content.contains("REFINE raw words"));
        assert!(content.contains("TRANSLATE Greek: raw words"));
    }

    #[tokio::test]
    async fn google_composite_refiner_uses_composite_prompt_and_accepts_json_inside_markdown_fence() {
        let http = MockLLMHTTPClient::reply(json!({"candidates": [{"content": {"parts": [{
            "text": "```json\n{\"refined_text\":\"Clean text.\",\"translated_text\":\"Καθαρό κείμενο.\"}\n```"
        }]}}]}));
        let composite = LLMCompositeRefineTranslator::new(
            Arc::new(google(with_system_prompt(google_config(), "Composite system."), &http)),
            "REFINE {text}",
            "TRANSLATE {target_language}",
        );

        let output =
            composite.refine_and_translate(&CompositeRefineTranslateRequest::new("raw words", "Greek")).await.unwrap();

        assert_eq!(output.translated_text, "Καθαρό κείμενο.");
        assert_eq!(http.request_count(), 1);
        let body = body_of(&http.first_request());
        assert_eq!(body["systemInstruction"]["parts"][0]["text"], "Composite system.");
        let content = body["contents"][0]["parts"][0]["text"].as_str().unwrap();
        assert!(content.contains("REFINE raw words"));
        assert!(content.contains("TRANSLATE Greek"));
    }

    #[tokio::test]
    async fn google_refiner_maps_server_shape_and_network_errors() {
        let http = MockLLMHTTPClient::status(500, "oops");
        expect_llm_error(Server, google(google_config(), &http).refine("raw").await);
        let http = MockLLMHTTPClient::reply(json!({"candidates": [{"content": {"parts": [{"not_text": "x"}]}}]}));
        expect_llm_error(Shape, google(google_config(), &http).refine("raw").await);
        let http = MockLLMHTTPClient::error(|| URLError::new(URLError::TIMED_OUT).into());
        expect_llm_error(Timeout, google(google_config(), &http).refine("raw").await);
    }

    #[test]
    fn llm_factory_returns_nil_when_disabled_and_throws_for_unimplemented_providers() {
        let mut disabled = azure_config();
        disabled.enabled = false;
        disabled.provider_config = ProviderConfig::AzureOpenAI {
            api_key: String::new(),
            endpoint: String::new(),
            deployment: "gpt-5.4".into(),
            api_version: "2024-10-21".into(),
        };
        assert!(LLMRefinerFactory::make_refiner(&disabled).unwrap().is_none());

        let unimplemented = LLMConfig::new(
            true,
            LLMProvider::Anthropic,
            "claude-test",
            "Clean this transcript.",
            15_000,
            ProviderConfig::Unimplemented { provider: LLMProvider::Anthropic },
            false,
        );
        assert!(LLMRefinerFactory::make_refiner(&unimplemented).is_err());
    }

    #[tokio::test]
    async fn disposed_refiner_cancels_client_and_fails_future_requests() {
        let http = MockLLMHTTPClient::responses(vec![]);
        let refiner = google(google_config(), &http);
        refiner.dispose();
        refiner.dispose();
        assert_eq!(http.cancel_count.load(Ordering::SeqCst), 1);
        expect_llm_error(Network, refiner.refine("raw").await);
    }

    #[tokio::test]
    async fn azure_open_ai_refiner_sends_tuning_parameters_and_omits_temperature_for_reasoning_efforts() {
        let http = MockLLMHTTPClient::reply(json!({"choices": [{"message": {"content": "ok"}}]}));
        let mut config = azure_config();
        config.max_output_tokens = Some(600);
        config.reasoning_effort = Some("minimal".into());
        azure(config, &http).refine("raw").await.unwrap();

        let body = body_of(&http.first_request());
        assert_eq!(body["max_completion_tokens"], json!(600));
        assert_eq!(body["reasoning_effort"], "minimal");
        assert!(body.get("temperature").is_none());
    }

    #[tokio::test]
    async fn azure_open_ai_refiner_keeps_temperature_for_none_effort_and_for_defaults() {
        let http = MockLLMHTTPClient::reply(json!({"choices": [{"message": {"content": "ok"}}]}));
        let mut config = azure_config();
        config.reasoning_effort = Some("none".into());
        azure(config, &http).refine("raw").await.unwrap();
        let body = body_of(&http.first_request());
        assert_eq!(body["reasoning_effort"], "none");
        assert_eq!(body["temperature"], json!(0.2));

        let http = MockLLMHTTPClient::reply(json!({"choices": [{"message": {"content": "ok"}}]}));
        azure(azure_config(), &http).refine("raw").await.unwrap();
        let body = body_of(&http.first_request());
        assert!(body.get("reasoning_effort").is_none());
        assert!(body.get("max_completion_tokens").is_none());
        assert_eq!(body["temperature"], json!(0.2));
    }

    #[tokio::test]
    async fn google_refiner_sends_max_output_tokens_when_configured() {
        let http = MockLLMHTTPClient::reply(json!({"candidates": [{"content": {"parts": [{"text": "ok"}]}}]}));
        let config = LLMConfig { max_output_tokens: Some(450), ..google_config() };
        google(config, &http).refine("raw").await.unwrap();
        assert_eq!(body_of(&http.first_request())["generationConfig"]["maxOutputTokens"], json!(450));
    }

    // MARK: - Streaming: Azure

    #[tokio::test]
    async fn azure_streaming_accumulates_deltas_and_reports_growing_progress() {
        let http = MockLLMHTTPClient::stream([azure_chunk("Hel"), azure_chunk("lo "), azure_chunk("world")]);
        let (progress, sink) = recorder();
        let output = azure(streaming(azure_config()), &http).refine_streaming("raw", sink).await.unwrap();

        assert_eq!(output, "Hello world");
        // The sink receives the ACCUMULATED (monotonically growing) text after each delta.
        assert_eq!(*progress.lock().unwrap(), ["Hel", "Hello ", "Hello world"]);
        // The streaming endpoint was hit with "stream": true; the one-shot perform was not used.
        assert_eq!(http.request_count(), 0);
        let request = http.first_stream_request();
        assert_eq!(body_of(&request)["stream"], json!(true));
        assert_eq!(request.url, "https://example.openai.azure.com/openai/deployments/gpt-5.4/chat/completions?api-version=2024-10-21");
    }

    #[tokio::test]
    async fn azure_streaming_delegates_to_one_shot_and_never_calls_progress_when_disabled() {
        let http = MockLLMHTTPClient::reply(json!({"choices": [{"message": {"content": "  Polished.  "}}]}));
        let (progress, sink) = recorder();
        let output = azure(azure_config(), &http).refine_streaming("raw", sink).await.unwrap();

        assert_eq!(output, "Polished.");
        assert!(progress.lock().unwrap().is_empty());
        // Delegated to the one-shot perform path; the streaming endpoint was never used.
        assert_eq!(http.request_count(), 1);
        assert_eq!(http.stream_request_count(), 0);
    }

    #[tokio::test]
    async fn azure_streaming_maps_transport_error_mid_stream() {
        let http = MockLLMHTTPClient::stream_error([azure_chunk("partial")], || {
            URLError::new(URLError::NETWORK_CONNECTION_LOST).into()
        });
        expect_llm_error(Network, azure(streaming(azure_config()), &http).refine_streaming("raw", ignore()).await);
    }

    // MARK: - Streaming: Google

    #[tokio::test]
    async fn google_streaming_accumulates_parts_and_completes_on_eof() {
        let http = MockLLMHTTPClient::stream([gemini_chunk("Hel"), gemini_chunk("lo "), gemini_chunk("world")]);
        let (progress, sink) = recorder();
        let output = google(streaming(google_config()), &http).refine_streaming("raw", sink).await.unwrap();

        assert_eq!(output, "Hello world");
        assert_eq!(*progress.lock().unwrap(), ["Hel", "Hello ", "Hello world"]);
        assert_eq!(http.request_count(), 0);
        let request = http.first_stream_request();
        assert_eq!(request.url, "https://generativelanguage.googleapis.com/v1beta/models/gemini-3.5-flash:streamGenerateContent?alt=sse&key=google-key");
        // Body is identical to the non-streaming request (no streaming-only fields).
        let body = body_of(&request);
        assert!(body.get("stream").is_none());
        assert!(body.get("contents").is_some());
    }

    #[tokio::test]
    async fn google_streaming_filters_thought_parts_and_treats_empty_output_as_shape() {
        // Only a thought part arrives -> no answer text -> EOF with empty output -> shape error.
        let http = MockLLMHTTPClient::stream([
            r#"{"candidates":[{"content":{"parts":[{"text":"reasoning...","thought":true}],"role":"model"}}]}"#,
        ]);
        expect_llm_error(Shape, google(streaming(google_config()), &http).refine_streaming("raw", ignore()).await);
    }

    #[tokio::test]
    async fn google_streaming_delegates_to_one_shot_when_disabled() {
        let http = MockLLMHTTPClient::reply(json!({"candidates": [{"content": {"parts": [{"text": "ok"}]}}]}));
        let (progress, sink) = recorder();
        let output = google(google_config(), &http).refine_streaming("raw", sink).await.unwrap();
        assert_eq!(output, "ok");
        assert!(progress.lock().unwrap().is_empty());
        assert_eq!(http.request_count(), 1);
        assert_eq!(http.stream_request_count(), 0);
    }

    // MARK: - Streaming: error classification on non-2xx

    #[tokio::test]
    async fn streaming_non2xx_from_real_client_maps_auth_and_server_kinds() {
        // The refiner's own error propagation when the transport ends with an error,
        // mirroring URLSessionLLMHTTPClient's [401,403] -> auth classification.
        let http = MockLLMHTTPClient::stream_error([""; 0], || LLMRefinementError::new("LLM HTTP 401", Auth).into());
        expect_llm_error(Auth, azure(streaming(azure_config()), &http).refine_streaming("raw", ignore()).await);
        let http = MockLLMHTTPClient::stream_error([""; 0], || LLMRefinementError::new("LLM HTTP 500", Server).into());
        expect_llm_error(Server, google(streaming(google_config()), &http).refine_streaming("raw", ignore()).await);
    }

    // MARK: - Streaming: composite (partial JSON must never reach final fields)

    #[tokio::test]
    async fn composite_streaming_drives_partial_display_but_commits_strict_parse() {
        // Scripted SSE deltas assemble to a complete {refined_text, translated_text} JSON object.
        // Mid-stream the buffer is partial JSON; the final fields must come ONLY from the strict
        // parse of the complete assembled response.
        let http = MockLLMHTTPClient::stream([
            azure_chunk(r#"{\"refined_text\":\"Clean te"#),
            azure_chunk(r#"xt.\",\"translated_text\":\"Kath"#),
            azure_chunk(r#"aro keimeno.\"}"#),
        ]);
        let composite = LLMCompositeRefineTranslator::new(
            Arc::new(azure(streaming(with_system_prompt(azure_config(), "Composite system.")), &http)),
            "REFINE {text}",
            "TRANSLATE {target_language}: {text}",
        );
        let (progress, sink) = recorder();
        let output = composite
            .refine_and_translate_with(&CompositeRefineTranslateRequest::new("raw words", "Greek"), sink)
            .await
            .unwrap();

        assert_eq!(output, CompositeRefineTranslateResult::new("Clean text.", "Katharo keimeno."));
        // Progress was driven by best-effort partial extraction, which never
        // contaminated the committed final fields.
        assert!(progress.lock().unwrap().contains(&"Clean te".to_string()));
        assert_eq!(http.stream_request_count(), 1);
        assert_eq!(http.request_count(), 0);
    }

    #[tokio::test]
    async fn composite_streaming_off_delegates_to_one_shot_parse() {
        let http = MockLLMHTTPClient::reply(
            json!({"choices": [{"message": {"content": r#"{"refined_text":"Clean.","translated_text":"Katharo."}"#}}]}),
        );
        let composite = LLMCompositeRefineTranslator::new(
            Arc::new(azure(with_system_prompt(azure_config(), "Composite system."), &http)),
            "REFINE {text}",
            "TRANSLATE {target_language}: {text}",
        );
        let (progress, sink) = recorder();
        let output = composite
            .refine_and_translate_with(&CompositeRefineTranslateRequest::new("raw words", "Greek"), sink)
            .await
            .unwrap();

        assert_eq!(output, CompositeRefineTranslateResult::new("Clean.", "Katharo."));
        // Streaming is off -> the streaming call delegates to one-shot, never streams.
        assert!(progress.lock().unwrap().is_empty());
        assert_eq!(http.request_count(), 1);
        assert_eq!(http.stream_request_count(), 0);
    }

    // MARK: - Transport: cancellation finishes silently + cancelAll aborts streams

    #[tokio::test]
    async fn url_session_stream_cancellation_finishes_silently() {
        let client = URLSessionLLMHTTPClient::new();
        // Swift cancels the task that reads the stream; here the client's own
        // cancellation ends it, which must be as silent.
        let stream = client.stream(LLMHTTPRequest::new("https://10.255.255.1/never"), 5_000);
        client.cancel_all();
        assert_eq!(stream.count().await, 0);
        // And a reader that is dropped takes the request with it.
        let stream = client.stream(LLMHTTPRequest::new("https://10.255.255.1/never"), 5_000);
        let reader = tokio::spawn(stream.count());
        reader.abort();
        assert!(reader.await.unwrap_err().is_cancelled());
        client.cancel_all();
    }

    // MARK: - partialStringValue (display-only extractor) unit tests

    #[test]
    fn partial_string_value_extracts_complete_and_partial_values() {
        let value = |key, json| partial_string_value(key, json);
        assert_eq!(value("refined_text", r#"{"refined_text":"Hello"}"#).as_deref(), Some("Hello"));
        // Unterminated string -> returns decoded-so-far.
        assert_eq!(value("refined_text", r#"{"refined_text":"Hello wor"#).as_deref(), Some("Hello wor"));
        // Key not started yet -> None.
        assert_eq!(value("refined_text", r#"{"trans"#), None);
        // Whitespace around the colon is tolerated.
        assert_eq!(value("k", "{ \"k\" : \"v\"").as_deref(), Some("v"));
    }

    #[test]
    fn partial_string_value_handles_escapes_and_unicode() {
        let value = |json| partial_string_value("k", json);
        // Escaped quote inside the value must not terminate it early.
        assert_eq!(value(r#"{"k":"a\"b"#).as_deref(), Some("a\"b"));
        assert_eq!(value(r#"{"k":"a\\b"#).as_deref(), Some("a\\b"));
        assert_eq!(value(r#"{"k":"a\nb\tc"#).as_deref(), Some("a\nb\tc"));
        // Complete \uXXXX escape decodes to the real scalar.
        assert_eq!(value("{\"k\":\"X\\u0041Y").as_deref(), Some("XAY"));
        // Incomplete \uXXXX at the buffer tail is deferred (decoded-so-far, no broken char).
        assert_eq!(value("{\"k\":\"AB\\u00").as_deref(), Some("AB"));
        // Dangling backslash at the tail is deferred.
        assert_eq!(value(r#"{"k":"AB\"#).as_deref(), Some("AB"));
    }

    // MARK: - Anthropic Messages (anthropic / azure-anthropic)

    #[tokio::test]
    async fn anthropic_refiner_posts_messages_with_x_api_key_and_low_effort() {
        let http = MockLLMHTTPClient::reply(json!({
            "stop_reason": "end_turn",
            "content": [{"type": "thinking", "thinking": ""}, {"type": "text", "text": "  Clean text.  "}],
        }));
        let from_factory = LLMRefinerFactory::make_refiner(&foundry_claude_config()).unwrap().unwrap();
        assert_eq!(from_factory.concrete_type_name(), std::any::type_name::<AnthropicMessagesRefiner>());
        let output = claude(foundry_claude_config(), &http).refine("raw words").await.unwrap();

        assert_eq!(output, "Clean text.");
        let request = http.first_request();
        assert_eq!(request.url, "https://example.services.ai.azure.com/anthropic/v1/messages");
        assert_eq!(request.value_for_header("x-api-key"), Some("foundry-key"));
        assert_eq!(request.value_for_header("api-key"), None);
        assert_eq!(request.value_for_header("anthropic-version"), Some("2023-06-01"));
        let body = body_of(&request);
        assert_eq!(body["model"], "claude-opus-5-5");
        assert_eq!(body["max_tokens"], json!(4096));
        assert_eq!(body["system"], "Clean this transcript.");
        assert!(body.get("temperature").is_none());
        assert_eq!(body["output_config"]["effort"], "low");
        assert_eq!(body["messages"].as_array().unwrap().len(), 1);
        assert_eq!(body["messages"][0]["content"], "raw words");
    }

    #[tokio::test]
    async fn anthropic_refiner_maps_effort_and_max_tokens() {
        assert_eq!(AnthropicMessagesRefiner::claude_effort(None), "low");
        assert_eq!(AnthropicMessagesRefiner::claude_effort(Some("minimal")), "low");
        assert_eq!(AnthropicMessagesRefiner::claude_effort(Some("none")), "low");
        assert_eq!(AnthropicMessagesRefiner::claude_effort(Some("high")), "high");

        let http = MockLLMHTTPClient::reply(json!({"stop_reason": "end_turn", "content": [{"type": "text", "text": "ok"}]}));
        let mut config = foundry_claude_config();
        config.reasoning_effort = Some("medium".into());
        config.max_output_tokens = Some(800);
        claude(config, &http).refine("raw").await.unwrap();
        let body = body_of(&http.first_request());
        assert_eq!(body["max_tokens"], json!(800));
        assert_eq!(body["output_config"]["effort"], "medium");
    }

    #[tokio::test]
    async fn anthropic_refiner_rejects_refusal_truncation_and_http_errors() {
        let refine = async |http: Arc<MockLLMHTTPClient>| claude(foundry_claude_config(), &http).refine("raw").await;
        let refusal = MockLLMHTTPClient::reply(json!({"stop_reason": "refusal", "content": []}));
        expect_llm_error(Server, refine(refusal).await);
        let truncated =
            MockLLMHTTPClient::reply(json!({"stop_reason": "max_tokens", "content": [{"type": "text", "text": "half"}]}));
        expect_llm_error(Server, refine(truncated).await);
        let unauthorized = MockLLMHTTPClient::status(401, r#"{"error":{"code":"401"}}"#);
        expect_llm_error(Auth, refine(unauthorized).await);
        let empty =
            MockLLMHTTPClient::reply(json!({"stop_reason": "end_turn", "content": [{"type": "thinking", "thinking": ""}]}));
        expect_llm_error(Shape, refine(empty).await);
    }

    #[tokio::test]
    async fn anthropic_streaming_accumulates_text_deltas_and_honours_stop_reason() {
        let http = MockLLMHTTPClient::stream([
            r#"{"type":"message_start","message":{"id":"m","content":[]}}"#,
            r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#,
            r#"{"type":"ping"}"#,
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Hel"}}"#,
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"lo"}}"#,
            r#"{"type":"content_block_stop","index":0}"#,
            r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":2}}"#,
            r#"{"type":"message_stop"}"#,
        ]);
        let config = streaming(foundry_claude_config());
        let (progress, sink) = recorder();
        let output = claude(config.clone(), &http).refine_streaming("raw", sink).await.unwrap();
        assert_eq!(output, "Hello");
        assert_eq!(*progress.lock().unwrap(), ["Hel", "Hello"]);
        assert_eq!(body_of(&http.first_stream_request())["stream"], json!(true));

        let refused = MockLLMHTTPClient::stream([
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"I can"}}"#,
            r#"{"type":"message_delta","delta":{"stop_reason":"refusal"}}"#,
        ]);
        expect_llm_error(Server, claude(config.clone(), &refused).refine_streaming("raw", ignore()).await);
        let errored = MockLLMHTTPClient::stream([
            r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#,
        ]);
        expect_llm_error(Server, claude(config, &errored).refine_streaming("raw", ignore()).await);
    }

    #[tokio::test]
    async fn deepseek_refiner_posts_open_ai_compatible_chat_completion() {
        let http = MockLLMHTTPClient::reply(
            json!({"choices": [{"message": {"content": " Clean text. ", "reasoning_content": "thinking"}}]}),
        );
        let mut config = deepseek_config("https://api.deepseek.com/");
        config.max_output_tokens = Some(900);
        config.reasoning_effort = Some("low".into());

        assert_eq!(azure(config, &http).refine("raw text").await.unwrap(), "Clean text.");
        let request = http.first_request();
        assert_eq!(request.url, "https://api.deepseek.com/chat/completions");
        assert_eq!(request.value_for_header("Authorization"), Some("Bearer ds-key"));
        assert_eq!(request.value_for_header("api-key"), None);
        let body = body_of(&request);
        assert_eq!(body["model"], "deepseek-flash");
        assert_eq!(body["max_tokens"], json!(900));
        assert!(body.get("max_completion_tokens").is_none());
        assert!(body.get("reasoning_effort").is_none());
    }

    #[tokio::test]
    async fn deepseek_rewrites_turn_thinking_off_and_report_truncation() {
        let config = LLMConfig { max_output_tokens: Some(1000), ..deepseek_config("https://api.deepseek.com") };
        let http = MockLLMHTTPClient::reply(json!({"choices": [{"message": {"content": "Clean."}}]}));
        azure(config.clone(), &http).with_thinking(false).refine("raw").await.unwrap();
        assert_eq!(body_of(&http.first_request())["thinking"], json!({"type": "disabled"}));

        let http = MockLLMHTTPClient::reply(json!({"choices": [{"message": {"content": "Answer."}}]}));
        azure(config.clone(), &http).refine("raw").await.unwrap();
        assert!(body_of(&http.first_request()).get("thinking").is_none());

        let http = MockLLMHTTPClient::reply(
            json!({"choices": [{"message": {"content": "", "reasoning_content": "long"}, "finish_reason": "length"}]}),
        );
        let error = expect_llm_error(Server, azure(config, &http).refine("raw").await);
        assert!(error.message.contains("truncated"));
    }

    #[tokio::test]
    async fn gemini_rewrites_use_low_thinking_and_report_truncation() {
        let reply = json!({"candidates": [{"content": {"parts": [{"text": "Clean."}]}, "finishReason": "STOP"}]});
        let http = MockLLMHTTPClient::reply(reply.clone());
        let config = LLMConfig { max_output_tokens: Some(400), ..google_config() };
        google(config, &http).with_thinking(false).refine("raw").await.unwrap();
        assert_eq!(
            body_of(&http.first_request())["generationConfig"]["thinkingConfig"],
            json!({"thinkingLevel": "low"})
        );

        let http = MockLLMHTTPClient::reply(reply);
        google(google_config(), &http).refine("raw").await.unwrap();
        assert!(body_of(&http.first_request())["generationConfig"].get("thinkingConfig").is_none());

        // A cut-off answer is an error, never half a sentence.
        let http = MockLLMHTTPClient::reply(json!({"candidates": [{
            "content": {"parts": [{"text": "Η συνάντηση μεταφέρεται για την Πέμπτη το από"}]},
            "finishReason": "MAX_TOKENS",
        }]}));
        let error = expect_llm_error(Server, google(google_config(), &http).refine("raw").await);
        assert!(error.message.contains("truncated"));

        // Thought parts are never part of the answer.
        let http = MockLLMHTTPClient::reply(json!({"candidates": [{
            "content": {"parts": [{"text": "thinking…", "thought": true}, {"text": "Answer."}]},
            "finishReason": "STOP",
        }]}));
        assert_eq!(google(google_config(), &http).refine("raw").await.unwrap(), "Answer.");

        let http = MockLLMHTTPClient::stream([
            gemini_chunk("Half"),
            r#"{"candidates":[{"content":{"parts":[{"text":" a sen"}],"role":"model"},"finishReason":"MAX_TOKENS"}]}"#
                .to_string(),
        ]);
        let error =
            expect_llm_error(Server, google(streaming(google_config()), &http).refine_streaming("raw", ignore()).await);
        assert!(error.message.contains("truncated"));
    }

    // MARK: - Screenshot operator (image input)

    fn screenshot_image() -> LLMImageAttachment {
        LLMImageAttachment::new(vec![0x89, 0x50, 0x4E, 0x47], "image/png", 2, 1)
    }

    #[tokio::test]
    async fn every_vision_provider_sends_the_screenshot_with_the_text() {
        let image = screenshot_image();
        let base64 = base64::engine::general_purpose::STANDARD.encode(&image.data);

        let http = MockLLMHTTPClient::reply(
            json!({"candidates": [{"content": {"parts": [{"text": "Clean."}]}, "finishReason": "STOP"}]}),
        );
        google(google_config(), &http).refine_image("raw", &image, None).await.unwrap();
        let body = body_of(&http.first_request());
        let parts = body["contents"][0]["parts"].as_array().unwrap();
        assert_eq!(parts.first().unwrap()["text"], "raw");
        assert_eq!(parts.last().unwrap()["inlineData"], json!({"mimeType": "image/png", "data": base64}));

        let http =
            MockLLMHTTPClient::reply(json!({"stop_reason": "end_turn", "content": [{"type": "text", "text": "Clean."}]}));
        claude(foundry_claude_config(), &http).refine_image("raw", &image, None).await.unwrap();
        let body = body_of(&http.first_request());
        let content = body["messages"][0]["content"].as_array().unwrap();
        assert_eq!(
            content.first().unwrap()["source"],
            json!({"type": "base64", "media_type": "image/png", "data": base64})
        );
        assert_eq!(content.last().unwrap()["text"], "raw");

        let http = MockLLMHTTPClient::reply(json!({"choices": [{"message": {"content": "Clean."}}]}));
        azure(azure_config(), &http).refine_image("raw", &image, None).await.unwrap();
        let body = body_of(&http.first_request());
        let content = body["messages"].as_array().unwrap().last().unwrap()["content"].as_array().unwrap();
        assert_eq!(content.first().unwrap()["text"], "raw");
        assert_eq!(content.last().unwrap()["image_url"]["url"], format!("data:image/png;base64,{base64}"));

        // Without an image the request stays plain text.
        let http = MockLLMHTTPClient::reply(json!({"choices": [{"message": {"content": "Clean."}}]}));
        azure(azure_config(), &http).refine("raw").await.unwrap();
        let body = body_of(&http.first_request());
        assert_eq!(body["messages"].as_array().unwrap().last().unwrap()["content"], "raw");
    }

    #[tokio::test]
    async fn deepseek_sends_the_screenshot_as_an_image_part() {
        let http = MockLLMHTTPClient::reply(json!({"choices": [{"message": {"content": "Clean."}}]}));
        azure(deepseek_config("https://api.deepseek.com/"), &http)
            .with_thinking(false)
            .refine_image("raw", &screenshot_image(), None)
            .await
            .unwrap();
        let body = body_of(&http.first_request());
        let content = body["messages"].as_array().unwrap().last().unwrap()["content"].as_array().unwrap();
        assert_eq!(content.last().unwrap()["type"], "image_url");
    }

    #[tokio::test]
    async fn combined_refine_translate_sends_the_screenshot() {
        let http = MockLLMHTTPClient::reply(json!({"candidates": [{
            "content": {"parts": [{"text": r#"{"refined_text":"Hi.","translated_text":"Γεια."}"#}]},
            "finishReason": "STOP",
        }]}));
        let composite = LLMCompositeRefineTranslator::new(
            Arc::new(google(google_config(), &http)),
            "{text}",
            "{target_language} {text}",
        );
        let result = composite
            .refine_and_translate(
                &CompositeRefineTranslateRequest::new("hi", "Greek").with_image(Some(screenshot_image())),
            )
            .await
            .unwrap();
        assert_eq!(result.translated_text, "Γεια.");
        let body = body_of(&http.first_request());
        let parts = body["contents"][0]["parts"].as_array().unwrap();
        assert_eq!(parts.len(), 2);
        assert!(parts.last().unwrap().get("inlineData").is_some());
    }

    /// Not in the Swift tests: what `as?` answers there.
    #[tokio::test]
    async fn a_refiner_without_image_input_refuses_the_screenshot() {
        struct Plain;
        #[async_trait::async_trait]
        impl TextRefining for Plain {
            async fn refine(&self, _text: &str) -> anyhow::Result<String> {
                Ok(r#"{"refined_text":"a","translated_text":"b"}"#.to_string())
            }
        }
        impl LLMTextRefining for Plain {}
        let composite = LLMCompositeRefineTranslator::new(Arc::new(Plain), "{text}", "{text}");
        let request = CompositeRefineTranslateRequest::new("hi", "Greek");
        assert!(composite.refine_and_translate_with(&request, ignore()).await.is_ok());
        let error =
            expect_llm_error(Shape, composite.refine_and_translate(&request.with_image(Some(screenshot_image()))).await);
        assert_eq!(error.message, "This LLM client cannot send images, so the screenshot cannot be sent.");
    }
}
