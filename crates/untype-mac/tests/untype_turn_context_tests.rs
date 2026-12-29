//! `untype_turn_context` on its own. The Swift tests reach it through the
//! protocol controller only; these check what that controller relies on.
#![cfg(feature = "data")]

use std::sync::Arc;
use std::time::Duration;

use untype_core::llm_refiners::LLMImageAttachment;
use untype_mac::sentence_context::SentenceSpan;
use untype_mac::untype_turn_context::{SelectionRole, UntypeTurnContext, WindowScreenshot};
use untype_mac::window_text_capture::WindowText;

fn shot() -> WindowScreenshot {
    WindowScreenshot::new(LLMImageAttachment::new(vec![1, 2, 3], "image/png", 3, 1), "Mail")
}

#[tokio::test]
async fn a_capture_in_progress_is_awaited_by_every_reader() {
    let context = Arc::new(UntypeTurnContext::default());
    assert!(!context.has_screenshot() && !context.has_window_text());
    assert_eq!(context.screenshot().await, None);
    context.set_screenshot_capture(tokio::spawn(async {
        tokio::time::sleep(Duration::from_millis(30)).await;
        Some(shot())
    }));
    context.set_window_text_capture(tokio::spawn(async { None }));
    assert!(context.has_screenshot() && context.has_window_text());
    assert_eq!(tokio::join!(context.screenshot(), context.screenshot()), (Some(shot()), Some(shot())));
    assert_eq!(context.screenshot().await, Some(shot()));
    assert_eq!(context.window_text().await, None);

    context.begin(SelectionRole::Context);
    assert!(!context.has_screenshot() && !context.has_window_text());
    assert_eq!(context.selection_role(), SelectionRole::Context);
}

#[tokio::test]
async fn a_new_capture_replaces_the_stored_one() {
    let text = WindowText::new("the whole email", "Mail");
    let context = UntypeTurnContext::with(None, SelectionRole::Material, Some(shot()), Some(text.clone()));
    assert_eq!(context.window_text().await, Some(text));
    context.set_screenshot_capture(tokio::spawn(async { None }));
    assert!(context.has_screenshot());
    assert_eq!(context.screenshot().await, None);
}

#[tokio::test]
async fn selection_sentence_and_field_text_are_kept_as_in_swift() {
    let context = UntypeTurnContext::default();
    context.set_selection(Some("  text \n"));
    assert_eq!(context.selected_text().as_deref(), Some("  text \n"));
    context.set_selection(Some(" \n\u{200B}"));
    assert_eq!(context.selected_text(), None);

    let span = SentenceSpan::new(3, "αβ", "👍");
    assert_eq!(span.length(), 4);
    context.set_sentence(Some(span.clone()));
    assert_eq!(context.take_sentence_delivery(), None);
    assert_eq!(context.take_sentence("dictated"), Some(span));
    assert_eq!(context.take_sentence("again"), None);
    assert_eq!(context.take_sentence_delivery().as_deref(), Some("dictated"));
    assert_eq!(context.take_sentence_delivery(), None);

    assert_eq!(context.edited_field_text().await, None);
    context.set_field_text_reader(Some(Arc::new(|| Box::pin(async { Some("edited".to_string()) }))));
    // The reader stays across turns.
    context.begin(SelectionRole::Material);
    assert_eq!(context.edited_field_text().await.as_deref(), Some("edited"));
}
