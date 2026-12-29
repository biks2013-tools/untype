//! Port of Tests/UntypeMacTests/LiveLLMProviderTests.swift
//!
//! Live checks of the configured LLM provider against the real
//! ~/.tool-agents/untype configuration. Opt-in:
//! `UNTYPE_LIVE_LLM_TEST=1 cargo test -p untype-core --features llm --test live_llm_provider_tests -- --ignored --nocapture`.
//! Extra flags (e.g. `--llm-provider azure-anthropic --llm-model
//! claude-opus-5-5`) come from `UNTYPE_LIVE_LLM_ARGS`.
//!
//! Left for the protocol controller: liveLLMProviderFollowsUpAndUsesTheSelection,
//! liveAlternativeLLMRefinesAndTranslatesASection and
//! liveLLMProviderReadsTheScreenshot.
#![cfg(feature = "llm")]

use std::time::Instant;

use untype_core::config_resolver::ConfigResolver;
use untype_core::llm_refiners::{CompositeRefineTranslateRequest, LLMRefinerFactory};
use untype_core::resolved_config::ResolvedConfig;
use untype_core::swift_compat::replacing_occurrences;

/// The configuration, or None without the environment gate.
fn live_config(arguments: &[&str]) -> Option<ResolvedConfig> {
    if std::env::var("UNTYPE_LIVE_LLM_TEST").as_deref() != Ok("1") {
        return None;
    }
    let extra = std::env::var("UNTYPE_LIVE_LLM_ARGS").unwrap_or_default();
    let argv: Vec<String> = arguments
        .iter()
        .copied()
        .chain(extra.split(' ').filter(|argument| !argument.is_empty()))
        .map(str::to_string)
        .collect();
    Some(ConfigResolver::from_process().resolve(&argv).unwrap())
}

fn has_greek(text: &str) -> bool {
    text.chars().any(|scalar| ('\u{0370}'..='\u{03FF}').contains(&scalar))
}

#[tokio::test]
#[ignore = "calls the configured LLM provider"]
async fn live_llm_provider_refines_translates_and_combines() {
    let Some(config) = live_config(&["--refine-default", "on"]) else { return };
    println!(
        "[live] provider={} model={} streaming={}",
        config.llm.provider.as_str(),
        config.llm.model,
        config.llm.streaming_enabled
    );

    let raw = "ehm so I I wanted to uh say that the the meeting is is moved to tomorrow";
    let refiner = LLMRefinerFactory::make_refiner(&config.llm).unwrap().unwrap();
    let start = Instant::now();
    let refined = refiner.refine(raw).await.unwrap();
    println!("[live] refine {} ms: {refined}", start.elapsed().as_millis());
    assert!(refined.to_lowercase().contains("tomorrow"));

    let translator =
        LLMRefinerFactory::make_translator_with(&config.llm, &config.prompts.translation_system_prompt).unwrap().unwrap();
    let prompt = replacing_occurrences(&config.prompts.translation_user_prompt_template, "{target_language}", "Greek");
    let start = Instant::now();
    let translated =
        translator.refine(&replacing_occurrences(&prompt, "{text}", "The meeting is moved to tomorrow.")).await.unwrap();
    println!("[live] translate {} ms: {translated}", start.elapsed().as_millis());
    assert!(has_greek(&translated));

    let composite = LLMRefinerFactory::make_composite_refine_translator(&config.llm, &config.prompts).unwrap().unwrap();
    let start = Instant::now();
    let both = composite.refine_and_translate(&CompositeRefineTranslateRequest::new(raw, "Greek")).await.unwrap();
    println!(
        "[live] refine+translate {} ms: {} | {}",
        start.elapsed().as_millis(),
        both.refined_text,
        both.translated_text
    );
    assert!(!both.refined_text.is_empty() && !both.translated_text.is_empty());
}

/// Live check of the Ask operator's prompts: the reply must be the requested
/// text itself, in the request's language or the target language.
#[tokio::test]
#[ignore = "calls the configured LLM provider"]
async fn live_llm_provider_answers_dictated_requests() {
    let Some(config) = live_config(&["--ask-default", "on"]) else { return };
    let asker = LLMRefinerFactory::make_asker_with(&config.llm, &config.prompts.ask_system_prompt).unwrap().unwrap();

    for request in [
        "ehm write a a short reply to Maria thanking her for the report and uh proposing we meet on Tuesday",
        "γράψε μου σε δύο προτάσεις τι είναι το mutex",
        "Θέλω να μου προσθέσεις μερικά στοιχεία που να δείχνουν πώς τράπεζες μεγάλες τράπεζες στο εξωτερικό, εε, έχουν χρησιμοποιήσει, χρησιμοποιούν σήμερα την τεχνητή νοημοσύνη σε σενάρια εξυπηρετήσεων πελατών τους, αλλά και σε σενάρια που αφορούν την εσωτερική λειτουργία τους.",
    ] {
        let start = Instant::now();
        let prompt = replacing_occurrences(&config.prompts.ask_user_prompt_template, "{text}", request);
        let answer = asker.refine(&prompt).await.unwrap();
        println!("[live] ask {} ms:\n{answer}\n---", start.elapsed().as_millis());
        assert!(!answer.is_empty());
        assert!(!answer.to_lowercase().starts_with("sure"));
        assert!(!answer.to_lowercase().starts_with("here is"));
    }

    let prompt =
        replacing_occurrences(&config.prompts.ask_translated_user_prompt_template, "{target_language}", "English");
    let prompt = replacing_occurrences(
        &prompt,
        "{text}",
        "γράψε μια πρόταση για το γιατί είναι χρήσιμες οι δοκιμές λογισμικού",
    );
    let start = Instant::now();
    let translated = asker.refine(&prompt).await.unwrap();
    println!("[live] ask+translate {} ms:\n{translated}\n---", start.elapsed().as_millis());
    assert!(!has_greek(&translated));
}
