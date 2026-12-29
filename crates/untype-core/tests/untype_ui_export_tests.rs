//! Port of Tests/UntypeCoreTests/UntypeUIExportTests.swift
#![cfg(feature = "protocol")]

use std::sync::{Arc, Mutex};

use untype_core::untype_ui_export::*;

#[test]
fn ui_export_builds_events_document_in_chronological_order() {
    let document = UntypeUIExportDocument::events(
        &["session.state: starting", "transcript.final: Hello.", "session.state: stopped"],
        jiff::Timestamp::UNIX_EPOCH,
    )
    .unwrap();

    assert_eq!(document.kind, UntypeUIExportKind::Events);
    assert_eq!(document.text, "session.state: starting\ntranscript.final: Hello.\nsession.state: stopped");
    assert!(document.suggested_file_name.starts_with("untype-events-"));
    assert!(document.suggested_file_name.ends_with(".txt"));
    // Not in the Swift test: the form of the date between them.
    let name = regex::Regex::new(r"^untype-events-(19691231|19700101)-\d{6}\.txt$").unwrap();
    assert!(name.is_match(&document.suggested_file_name), "{}", document.suggested_file_name);
}

#[test]
fn ui_export_does_not_build_empty_events_document() {
    let now = jiff::Timestamp::now();
    assert_eq!(UntypeUIExportDocument::events::<&str>(&[], now), None);
    assert_eq!(UntypeUIExportDocument::events(&["  ", "\n"], now), None);
}

#[test]
fn ui_export_action_router_copies_and_saves_selected_document() {
    let document = UntypeUIExportDocument::new(
        UntypeUIExportKind::Transcript,
        "Turn 1 | 10:00:00 | closed\n[Dictated text | en]\nHello.",
        jiff::Timestamp::now(),
    );
    let copied_text = Arc::new(Mutex::new(None));
    let saved_document = Arc::new(Mutex::new(None));
    let router = UntypeUIExportActionRouter::new(
        {
            let copied_text = copied_text.clone();
            move |text| {
                *copied_text.lock().unwrap() = Some(text.to_string());
                Ok(())
            }
        },
        {
            let saved_document = saved_document.clone();
            move |document| {
                *saved_document.lock().unwrap() = Some(document.clone());
                Ok(())
            }
        },
    );

    let copied = router.copy(Some(&document)).unwrap();
    let saved = router.save(Some(&document)).unwrap();

    assert_eq!(copied.kind, UntypeUIExportKind::Transcript);
    assert_eq!(saved.kind, UntypeUIExportKind::Transcript);
    assert_eq!(copied_text.lock().unwrap().as_deref(), Some(document.text.as_str()));
    assert_eq!(saved_document.lock().unwrap().as_ref(), Some(&document));
}

#[test]
fn ui_transcript_section_copy_payload_preserves_exact_non_empty_text() {
    let raw = UntypeUITranscriptSectionCopyPayload::new(
        UntypeUITranscriptSectionCopyKind::Raw,
        "  dictated words\n",
    )
    .unwrap();
    let processed =
        UntypeUITranscriptSectionCopyPayload::new(UntypeUITranscriptSectionCopyKind::Processed, "Refined words.")
            .unwrap();

    assert_eq!(raw.kind, UntypeUITranscriptSectionCopyKind::Raw);
    assert_eq!(raw.text, "  dictated words\n");
    assert_eq!(raw.kind.display_name(), "raw");
    assert_eq!(processed.kind, UntypeUITranscriptSectionCopyKind::Processed);
    assert_eq!(processed.text, "Refined words.");
    assert_eq!(processed.kind.event_name(), "processed");
}

#[test]
fn ui_transcript_section_copy_payload_rejects_empty_text() {
    let payload = UntypeUITranscriptSectionCopyPayload::new;
    assert_eq!(payload(UntypeUITranscriptSectionCopyKind::Raw, " \n"), None);
    assert_eq!(payload(UntypeUITranscriptSectionCopyKind::Processed, ""), None);
}

#[test]
fn ui_export_action_router_rejects_empty_content() {
    let router = UntypeUIExportActionRouter::new(
        |_| panic!("copy should not run for empty content"),
        |_| panic!("save should not run for empty content"),
    );
    let empty = UntypeUIExportDocument::new(UntypeUIExportKind::Events, " \n", jiff::Timestamp::now());

    for result in [router.copy(Some(&empty)), router.save(Some(&empty)), router.copy(None), router.save(None)] {
        let error = result.unwrap_err();
        assert_eq!(error.downcast_ref(), Some(&UntypeUIExportActionError::EmptyContent));
        // Not in the Swift test: its `localizedDescription`.
        assert_eq!(
            error.to_string(),
            "The operation couldn’t be completed. (UntypeCore.UntypeUIExportActionError error 0.)"
        );
    }
}
