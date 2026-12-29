//! `ConfigResolver` against the Swift `ConfigResolver`, case by case.
//!
//! `tests/fixtures/config_resolver_cases.json` holds 330 cases (arguments,
//! environment, files put under the home folder beforehand) and, for each,
//! what a Swift program built from `Sources/UntypeCore/ConfigResolver.swift`
//! and the files it needs gave: the resolved configuration or the error
//! (code, message, exit code), and the files under the home folder
//! afterwards with their modes and sizes. The home folder's path is written
//! `<HOME>`, the folder the process ran in `<CWD>`; long prompt texts are compared by their SHA-256.

use std::collections::HashMap;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use untype_core::config_resolver::ConfigResolver;
use untype_core::resolved_config::{LLMConfig, ProviderConfig, ResolvedConfig};

fn sha(text: &str) -> String {
    Sha256::digest(text.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect()
}

fn provider(config: &ProviderConfig) -> Value {
    match config {
        ProviderConfig::AzureOpenAI { api_key, endpoint, deployment, api_version } => json!({
            "kind": "azureOpenAI", "apiKey": api_key, "endpoint": endpoint, "deployment": deployment, "apiVersion": api_version
        }),
        ProviderConfig::Google { api_key } => json!({"kind": "google", "apiKey": api_key}),
        ProviderConfig::Anthropic { api_key, base_url } => json!({"kind": "anthropic", "apiKey": api_key, "baseURL": base_url}),
        ProviderConfig::OpenAICompatible { api_key, base_url } => {
            json!({"kind": "openAICompatible", "apiKey": api_key, "baseURL": base_url})
        }
        ProviderConfig::Unimplemented { provider } => json!({"kind": "unimplemented", "provider": provider.as_str()}),
    }
}

fn llm(config: Option<&LLMConfig>) -> Value {
    let Some(config) = config else { return Value::Null };
    json!({
        "enabled": config.enabled, "provider": config.provider.as_str(), "model": config.model,
        "systemPrompt": sha(&config.system_prompt), "requestTimeoutMs": config.request_timeout_ms,
        "providerConfig": provider(&config.provider_config), "verbose": config.verbose,
        "maxOutputTokens": config.max_output_tokens, "reasoningEffort": config.reasoning_effort,
        "streamingEnabled": config.streaming_enabled, "askMaxOutputTokens": config.ask_max_output_tokens,
        "askRequestTimeoutMs": config.ask_request_timeout_ms,
    })
}

fn digest(config: &ResolvedConfig) -> Value {
    let protocol = &config.protocol_config;
    let operators = &protocol.initial_operators;
    let sources = &protocol.setting_sources;
    let prompts = &config.prompts;
    json!({
        "sttProvider": config.stt_provider.as_str(), "apiKey": config.api_key, "apiKeyEnvName": config.api_key_env_name,
        "apiKeySource": config.api_key_source.as_str(), "apiKeyExpiresAt": config.api_key_expires_at,
        "model": config.model, "endpoint": config.endpoint, "languages": config.languages, "sampleRate": config.sample_rate,
        "enableEndpointDetection": config.enable_endpoint_detection, "quickClose": config.quick_close,
        "outputMode": config.output_mode.as_str(), "guardPhrase": config.guard_phrase,
        "interactionMode": protocol.interaction_mode.as_str(),
        "markers": [
            protocol.markers.command_phrase, protocol.markers.section_end_phrase, protocol.markers.section_end_aliases.join("|"),
            protocol.markers.section_cancel_phrase, protocol.markers.literal_next_phrase,
            protocol.markers.voice_commands_enabled.to_string()
        ],
        "operators": [
            operators.refine, operators.translate, operators.clipboard, operators.input, operators.ask, operators.followup,
            operators.selection, operators.alternative, operators.screenshot, operators.window_text
        ],
        "translationPolicy": protocol.translation_policy.as_str(), "protocolOutput": protocol.protocol_output,
        "sources": [
            sources.refine.as_str(), sources.translate.as_str(), sources.clipboard.as_str(), sources.input.as_str(),
            sources.ask.as_str(), sources.followup.as_str(), sources.selection.as_str(), sources.alternative.as_str(),
            sources.screenshot.as_str(), sources.window_text.as_str(), sources.translation_policy.as_str()
        ],
        "llm": llm(Some(&config.llm)), "alternativeLLM": llm(config.alternative_llm.as_ref()),
        "alternativeLLM2": llm(config.alternative_llm2.as_ref()),
        "prompts": sha(&[
            prompts.refinement_system_prompt.as_str(), &prompts.translation_system_prompt,
            &prompts.translation_user_prompt_template, &prompts.composite_system_prompt,
            &prompts.composite_refinement_prompt_template, &prompts.composite_translation_prompt_template,
            &prompts.ask_system_prompt, &prompts.ask_user_prompt_template, &prompts.ask_translated_user_prompt_template,
            &prompts.selection_context_template, &prompts.ask_selection_template, &prompts.ask_conversation_template,
            &prompts.screenshot_context_template, &prompts.ask_screenshot_template,
            &prompts.window_text_context_template, &prompts.ask_window_text_template,
        ].join("\u{0}")),
        "sonioxTranscriptionContext": prompts.soniox_transcription_context,
        "elevenLabsPreviousText": prompts.eleven_labs_previous_text,
        "elevenLabsKeyterms": prompts.eleven_labs_keyterms,
        "releaseLatencyLogging": [
            config.release_latency_logging.enabled.to_string(), config.release_latency_logging.path,
            config.release_latency_logging.reset_on_start.to_string()
        ],
        "verbose": config.verbose, "warnings": config.warnings,
    })
}

fn tree(home: &Path) -> Vec<String> {
    fn walk(home: &Path, folder: &Path, result: &mut Vec<String>) {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let metadata = std::fs::symlink_metadata(&path).unwrap();
            let relative = path.strip_prefix(home).unwrap().to_str().unwrap().to_string();
            let is_directory = metadata.is_dir();
            result.push(format!(
                "{} {} {:o} {}",
                relative,
                if is_directory { "d" } else { "f" },
                metadata.mode() & 0o777,
                if is_directory { 0 } else { metadata.size() }
            ));
            if is_directory {
                walk(home, &path, result);
            }
        }
    }
    let mut result = Vec::new();
    walk(home, home, &mut result);
    result.sort_by(|left, right| left.as_bytes().cmp(right.as_bytes()));
    result
}

/// Replaces a folder's path in every string of the value.
fn scrub(value: &mut Value, path: &str, with: &str) {
    match value {
        Value::String(text) => *text = text.replace(path, with),
        Value::Array(items) => items.iter_mut().for_each(|item| scrub(item, path, with)),
        Value::Object(map) => map.values_mut().for_each(|item| scrub(item, path, with)),
        _ => {}
    }
}

#[test]
fn every_case_resolves_as_the_swift_resolver_resolves_it() {
    let cases: Vec<Value> = serde_json::from_str(include_str!("fixtures/config_resolver_cases.json")).unwrap();
    assert_eq!(cases.len(), 330);
    let mut failures: Vec<String> = Vec::new();
    for case in &cases {
        let name = case["name"].as_str().unwrap();
        let temp = tempfile::tempdir().unwrap();
        // Swift's home was a path without links in it; the same here.
        let home = temp.path().canonicalize().unwrap().join("home");
        let work = home.join("work");
        std::fs::create_dir_all(&work).unwrap();
        for (relative, content) in case["files"].as_object().unwrap() {
            let path = home.join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            let content = content.as_str().unwrap();
            let bytes: Vec<u8> = match content.strip_prefix("hex:") {
                Some(hex) => {
                    (0..hex.len()).step_by(2).map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap()).collect()
                }
                None => content.as_bytes().to_vec(),
            };
            std::fs::write(&path, bytes).unwrap();
        }
        let shell: HashMap<String, String> = case["shell"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(key, value)| (key.clone(), value.as_str().unwrap().to_string()))
            .collect();
        let argv: Vec<String> = case["argv"].as_array().unwrap().iter().map(|item| item.as_str().unwrap().to_string()).collect();
        let mut resolver = ConfigResolver::new(&work, &home, shell)
            .with_require_protocol_output_for_hybrid(case["requireProtocolOutputForHybrid"].as_bool().unwrap())
            .with_validate_llm_provider_config(case["validateLLMProviderConfig"].as_bool().unwrap());
        if let Some(now) = case["now"].as_f64() {
            resolver = resolver.with_now(jiff::Timestamp::from_second(now as i64).unwrap());
        }
        let home_text = home.to_str().unwrap();
        let (mut config, mut error) = (Value::Null, Value::Null);
        match resolver.resolve(&argv) {
            Ok(resolved) => config = digest(&resolved),
            Err(failure) => {
                error = json!({"code": failure.code, "message": failure.message, "exitCode": failure.exit_code.raw_value()})
            }
        }
        scrub(&mut config, home_text, "<HOME>");
        scrub(&mut error, home_text, "<HOME>");
        // A relative path is taken from the folder the process runs in.
        let current = std::env::current_dir().unwrap();
        scrub(&mut config, current.to_str().unwrap(), "<CWD>");
        let expected_config = case.get("config").cloned().unwrap_or(Value::Null);
        let expected_error = case.get("error").cloned().unwrap_or(Value::Null);
        if config != expected_config || error != expected_error {
            failures.push(format!(
                "{name}:\n  swift config {expected_config}\n  rust  config {config}\n  swift error {expected_error}\n  rust  error {error}"
            ));
            continue;
        }
        let expected_tree: Vec<String> =
            case["tree"].as_array().unwrap().iter().map(|item| item.as_str().unwrap().to_string()).collect();
        let found_tree = tree(&home);
        if found_tree != expected_tree {
            failures.push(format!("{name}: files differ\n  swift {expected_tree:?}\n  rust  {found_tree:?}"));
        }
    }
    assert!(failures.is_empty(), "{} of {} cases differ:\n{}", failures.len(), cases.len(), failures.join("\n"));
}
