//! Port of Tests/UntypeCoreTests/TranscriptRendererTests.swift
#![cfg(feature = "protocol")]

use std::sync::Arc;

use untype_core::resolved_config::OutputMode;
use untype_core::stream_writer::MemoryOutput;
use untype_core::transcript_renderer::{TranscriptRenderer, TranscriptRendering as _};

fn renderer(mode: OutputMode, is_tty: bool) -> (Arc<MemoryOutput>, TranscriptRenderer) {
    let output = Arc::new(MemoryOutput::new());
    (output.clone(), TranscriptRenderer::new(output, mode, is_tty))
}

#[test]
fn overwrite_partial_uses_carriage_return_without_newline() {
    let (output, renderer) = renderer(OutputMode::Overwrite, true);

    renderer.partial("hello");

    assert_eq!(renderer.effective_mode(), OutputMode::Overwrite);
    assert_eq!(output.text(), "\rhello");
}

#[test]
fn overwrite_shorter_partial_pads_previous_text() {
    let (output, renderer) = renderer(OutputMode::Overwrite, true);

    renderer.partial("hello");
    renderer.partial("hi");

    assert_eq!(output.text(), "\rhello\rhi   ");
}

#[test]
fn overwrite_clears_wrapped_rows_before_next_paint() {
    let (output, renderer) = renderer(OutputMode::Overwrite, true);
    let renderer = renderer.with_terminal_columns(10);

    renderer.partial("abcdefghijklmnop");
    renderer.partial("short");

    assert_eq!(
        output.text(),
        "\rabcdefghijklmnop\u{1B}[1A\r\u{1B}[2K\u{1B}[1B\r\u{1B}[2K\u{1B}[1A\rshort"
    );
}

#[test]
fn overwrite_final_clears_partial_and_terminates_line() {
    let (output, renderer) = renderer(OutputMode::Overwrite, true);

    renderer.partial("hello");
    renderer.r#final("hi");

    assert_eq!(output.text(), "\rhello\rhi   \n");
}

#[test]
fn overwrite_duplicate_partials_are_suppressed() {
    let (output, renderer) = renderer(OutputMode::Overwrite, true);

    renderer.partial("same partial");
    renderer.partial("same partial");
    renderer.partial("same partial");

    assert_eq!(output.text(), "\rsame partial");
}

#[test]
fn overwrite_sanitizes_embedded_newlines() {
    let (output, renderer) = renderer(OutputMode::Overwrite, true);

    renderer.partial("line1\nline2");

    assert_eq!(output.text(), "\rline1 line2");
}

#[test]
fn overwrite_downgrades_to_append_when_not_tty() {
    let (output, renderer) = renderer(OutputMode::Overwrite, false);

    renderer.partial("hello");
    renderer.partial("hi");
    renderer.r#final("hi there");

    assert_eq!(renderer.effective_mode(), OutputMode::Append);
    assert_eq!(output.text(), "hello\nhi\nhi there\n");
}

#[test]
fn append_writes_each_non_duplicate_partial_and_final_as_line() {
    let (output, renderer) = renderer(OutputMode::Append, true);

    renderer.partial("hello");
    renderer.partial("hello");
    renderer.partial("hi");
    renderer.r#final("hi there");

    assert_eq!(output.text(), "hello\nhi\nhi there\n");
}

#[test]
fn final_only_suppresses_partials() {
    let (output, renderer) = renderer(OutputMode::FinalOnly, true);

    renderer.partial("hello");
    renderer.partial("hi");
    renderer.r#final("hi there");

    assert_eq!(renderer.effective_mode(), OutputMode::FinalOnly);
    assert_eq!(output.text(), "hi there\n");
}

#[test]
fn marker_tokens_are_filtered_before_rendering() {
    let (output, renderer) = renderer(OutputMode::Append, true);

    renderer.partial("hello <end>");
    renderer.r#final("done <fin>");

    assert_eq!(output.text(), "hello\ndone\n");
}

#[test]
fn refined_commits_dangling_overwrite_partial_first() {
    let (output, renderer) = renderer(OutputMode::Overwrite, true);

    renderer.partial("next utt");
    renderer.refined("clean output");

    assert_eq!(output.text(), "\rnext utt\nclean output\n\n");
}

#[test]
fn dispose_after_dangling_overwrite_partial_terminates_and_clears_line() {
    let (output, renderer) = renderer(OutputMode::Overwrite, true);

    renderer.partial("hello");
    renderer.dispose();
    renderer.partial("ignored");

    assert_eq!(output.text(), "\rhello\n\u{1B}[2K\r");
}
