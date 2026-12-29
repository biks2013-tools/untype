//! Port of Tests/UntypeMacTests/LiveLLMProviderTests.swift
//!
//! Live checks of the configured LLM provider against the real
//! ~/.tool-agents/untype configuration, through the protocol controller; the
//! two tests of the clients alone are in untype-core. Opt-in:
//! `UNTYPE_LIVE_LLM_TEST=1 cargo test -p untype-mac --features runtime --test live_llm_provider_tests -- --ignored --nocapture`.
//! Extra flags (e.g. `--llm-provider azure-anthropic --llm-model
//! claude-opus-5-5`) come from `UNTYPE_LIVE_LLM_ARGS`.
//!
//! liveAlternativeLLMRefinesAndTranslatesASection builds its clients with
//! `UntypeRuntimeFactory`, which comes with the feature `cli`.
#![cfg(feature = "runtime")]
#![allow(unexpected_cfgs)]

mod runtime_support;

use std::sync::Arc;
use std::time::Instant;

use objc2::AnyThread as _;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool};
use objc2_app_kit::{
    NSBitmapImageFileType, NSBitmapImageRep, NSColor, NSFont, NSFontAttributeName, NSForegroundColorAttributeName,
    NSImage, NSRectFill, NSStringDrawing as _,
};
use objc2_core_graphics::CGImage;
use objc2_foundation::{NSAttributedStringKey, NSDictionary, NSPoint, NSRect, NSSize, NSString};
use runtime_support::{all_off, no_renderer, output, processed_output, writer};
use untype_core::config_resolver::ConfigResolver;
use untype_core::llm_refiners::{LLMImageAttachment, LLMRefinerFactory};
use untype_core::resolved_config::{InteractionMode, OperatorState, ResolvedConfig, TranslationPolicy};
use untype_mac::untype_turn_context::{AskConversation, SelectionRole, UntypeTurnContext, WindowScreenshot};
use untype_mac::voice_agent_protocol_controller::VoiceAgentProtocolController;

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

/// Live check of Follow-up and Selection prompts through the controller.
#[tokio::test]
#[ignore = "calls the configured LLM provider"]
async fn live_llm_provider_follows_up_and_uses_the_selection() {
    let Some(config) = live_config(&["--ask-default", "on"]) else { return };
    let asker =
        LLMRefinerFactory::make_asker_with(&config.llm, &config.prompts.ask_system_prompt).unwrap().unwrap();
    let conversation = Arc::new(AskConversation::new());
    let turn = async |text: &str, operators: OperatorState, selection: Option<&str>| -> String {
        let output = output();
        let context =
            UntypeTurnContext::with(selection.map(str::to_string), SelectionRole::Material, None, None);
        let controller = VoiceAgentProtocolController::new(
            InteractionMode::Hybrid,
            no_renderer(),
            &config.protocol_config.markers,
            operators,
            TranslationPolicy::Opposite,
        )
        .with_writer(writer(&output))
        .with_asker(Some(asker.clone()))
        .with_ask_user_prompt_template(&config.prompts.ask_user_prompt_template)
        .with_turn_context(Some(Arc::new(context)))
        .with_ask_conversation(Some(conversation.clone()))
        .with_selection_context_template(&config.prompts.selection_context_template)
        .with_ask_selection_template(&config.prompts.ask_selection_template)
        .with_ask_conversation_template(&config.prompts.ask_conversation_template);
        controller.start_session().unwrap();
        controller.r#final(text).await.unwrap();
        controller.submit_pending().await.unwrap();
        processed_output(&output).unwrap_or_default()
    };
    let ask = OperatorState { ask: true, ..all_off() };
    let first = turn("write three short bullet points on why code review matters", ask, None).await;
    println!("[live] first:\n{first}\n---");
    let followup = OperatorState { followup: true, ..ask };
    let second = turn("now turn that into one sentence", followup, None).await;
    println!("[live] follow-up:\n{second}\n---");
    assert!(second.to_lowercase().contains("review"));
    let selected = OperatorState { selection: true, ..ask };
    let selection = "hey guys the build is broken again, pls dont merge anything";
    let third = turn("make this more formal", selected, Some(selection)).await;
    println!("[live] selection:\n{third}\n---");
    assert!(!third.is_empty());
}

/// Live check of the Alternative operator: a section with refine + translate
/// goes through the alternative LLM's clients built by the runtime factory.
/// Needs `--alt-llm-provider` / `--alt-llm-model` in `UNTYPE_LIVE_LLM_ARGS`.
#[cfg(feature = "cli")]
#[tokio::test]
#[ignore = "calls the configured LLM provider"]
async fn live_alternative_llm_refines_and_translates_a_section() {
    use untype_mac::untype_runtime_factory::UntypeRuntimeFactory;
    use untype_mac::voice_agent_protocol_controller::ProtocolControllerDiagnostics;

    let Some(config) = live_config(&["--refine-default", "on"]) else { return };
    let alternative_config =
        config.alternative_llm.as_ref().expect("set --alt-llm-provider and --alt-llm-model");
    println!(
        "[live] primary={}/{} alternative={}/{}",
        config.llm.provider.as_str(),
        config.llm.model,
        alternative_config.provider.as_str(),
        alternative_config.model
    );
    let alternative = UntypeRuntimeFactory::make_alternative_llm_clients(&config, false).unwrap().unwrap();

    let output = output();
    let controller = VoiceAgentProtocolController::new(
        InteractionMode::Hybrid,
        no_renderer(),
        &config.protocol_config.markers,
        OperatorState { refine: true, translate: true, alternative: true, ..all_off() },
        TranslationPolicy::ToGreek,
    )
    .with_writer(writer(&output))
    .with_translation_user_prompt_template(&config.prompts.translation_user_prompt_template)
    .with_alternative_llm(Some(alternative))
    .with_diagnostics(ProtocolControllerDiagnostics::new(Arc::new(|line, _| {
        println!("[live] diagnostic: {line}");
    })))
    .with_visible_operator_diagnostics(true);
    controller.start_session().unwrap();
    let start = Instant::now();
    controller.r#final("ehm so the the meeting is uh moved to tomorrow morning").await.unwrap();
    controller.submit_pending().await.unwrap();

    let text = processed_output(&output).unwrap_or_default();
    println!("[live] alternative refine+translate {} ms: {text}", start.elapsed().as_millis());
    assert!(text.chars().any(|scalar| ('\u{0370}'..='\u{03FF}').contains(&scalar)));
}

/// A rendered "window" with one line of text, as PNG, and its size.
fn invoice_window() -> (Vec<u8>, i64, i64) {
    let draw = block2::RcBlock::new(|rect: NSRect| -> Bool {
        NSColor::whiteColor().setFill();
        NSRectFill(rect);
        let font: Retained<AnyObject> = NSFont::systemFontOfSize(28.0).into();
        let color: Retained<AnyObject> = NSColor::blackColor().into();
        // SAFETY: the keys go with values of the type AppKit expects.
        unsafe {
            let keys: [&NSAttributedStringKey; 2] = [NSFontAttributeName, NSForegroundColorAttributeName];
            let attributes = NSDictionary::from_slices(&keys, &[&*font, &*color]);
            NSString::from_str("Invoice INV-58213 is overdue")
                .drawAtPoint_withAttributes(NSPoint::new(20.0, 45.0), Some(&attributes));
        }
        Bool::YES
    });
    let image = NSImage::imageWithSize_flipped_drawingHandler(NSSize::new(480.0, 120.0), false, &draw);
    // SAFETY: a null rectangle asks for the whole image.
    let cg_image =
        unsafe { image.CGImageForProposedRect_context_hints(std::ptr::null_mut(), None, None) }.unwrap();
    let bitmap = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), &cg_image);
    // SAFETY: no properties are given.
    let png = unsafe {
        bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
    }
    .unwrap();
    (png.to_vec(), CGImage::width(Some(&cg_image)) as i64, CGImage::height(Some(&cg_image)) as i64)
}

/// Not in the Swift tests: the picture of the live test below is one.
#[test]
fn the_rendered_window_is_a_png() {
    let (png, width, height) = invoice_window();
    assert!(png.starts_with(b"\x89PNG"));
    assert!(width >= 480 && height >= 120);
}

/// Live check of the Screenshot operator: the configured LLM reads a
/// rendered "window" and answers about it through the real Ask prompts.
#[tokio::test]
#[ignore = "calls the configured LLM provider"]
async fn live_llm_provider_reads_the_screenshot() {
    let Some(config) = live_config(&[]) else { return };
    println!("[live] provider={} model={}", config.llm.provider.as_str(), config.llm.model);
    let (png, width, height) = invoice_window();
    let output = output();
    let screenshot = WindowScreenshot::new(LLMImageAttachment::new(png, "image/png", width, height), "Mail");
    let controller = VoiceAgentProtocolController::new(
        InteractionMode::Hybrid,
        no_renderer(),
        &config.protocol_config.markers,
        OperatorState { ask: true, screenshot: true, ..all_off() },
        TranslationPolicy::ToEnglish,
    )
    .with_writer(writer(&output))
    .with_asker(LLMRefinerFactory::make_asker_with(&config.llm, &config.prompts.ask_system_prompt).unwrap())
    .with_ask_user_prompt_template(&config.prompts.ask_user_prompt_template)
    .with_turn_context(Some(Arc::new(UntypeTurnContext::with(
        None,
        SelectionRole::Material,
        Some(screenshot),
        None,
    ))))
    .with_ask_screenshot_template(&config.prompts.ask_screenshot_template);
    controller.start_session().unwrap();
    let start = Instant::now();
    controller.submit_without_dictation().await.unwrap();
    let answer = processed_output(&output).unwrap_or_default();
    println!("[live] screenshot ask {} ms: {answer}", start.elapsed().as_millis());
    assert!(answer.contains("58213"));
}
