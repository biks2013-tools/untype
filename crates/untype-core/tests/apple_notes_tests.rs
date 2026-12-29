//! Port of Tests/UntypeMacTests/AppleNotesTests.swift
//!
//! Left for the modules they need: `aHandlerOfAScriptGetsItsTextParametersInOrder`
//! and `aScriptErrorIsReportedWithItsMessage` (AppleNotesWriter),
//! `theAppleNotesSwitchIsOffUntilTheUserSetsIt` (MeetingPreferences).
#![cfg(feature = "meeting")]

use untype_core::apple_notes_html::AppleNotesHTML;

// plan-076: the finished transcript of a meeting as a note in Apple Notes.

#[test]
fn the_note_has_the_title_first_and_every_transcript_line_on_its_own_line() {
    let html = AppleNotesHTML::body("Budget review · Today 10:00", "[00:01] You: hello\n\n[00:04] Speaker 1: hi there\n");
    assert_eq!(
        html,
        "<h1>Budget review · Today 10:00</h1><div>[00:01] You: hello</div><div><br></div><div>[00:04] Speaker 1: hi there</div>"
    );
}

#[test]
fn text_that_looks_like_markup_is_written_as_text() {
    let html = AppleNotesHTML::body("a < b & c", "use <div> & </div>\r\nnext");
    assert_eq!(html, "<h1>a &lt; b &amp; c</h1><div>use &lt;div&gt; &amp; &lt;/div&gt;</div><div>next</div>");
}
