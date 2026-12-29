//! Port of Sources/UntypeCore/AppleNotesHTML.swift

use crate::swift_compat;

/// A meeting transcript as the body of a note in Apple Notes (HTML): the
/// title as the first line, then every line of the transcript on a line of
/// its own.
pub enum AppleNotesHTML {}

impl AppleNotesHTML {
    pub fn escaped(text: &str) -> String {
        let text = swift_compat::replacing_occurrences(text, "&", "&amp;");
        let text = swift_compat::replacing_occurrences(&text, "<", "&lt;");
        swift_compat::replacing_occurrences(&text, ">", "&gt;")
    }

    pub fn body(title: &str, transcript: &str) -> String {
        let mut html = format!("<h1>{}</h1>", Self::escaped(title));
        let transcript = swift_compat::replacing_occurrences(transcript, "\r\n", "\n");
        // `components(separatedBy: "\n")` cuts at every line feed, also at
        // one that shares a character with what is around it.
        for line in transcript.trim_matches(swift_compat::is_newline_scalar).split('\n') {
            // An empty line is kept as one.
            if swift_compat::trim_whitespaces(line).is_empty() {
                html.push_str("<div><br></div>");
            } else {
                html.push_str(&format!("<div>{}</div>", Self::escaped(line)));
            }
        }
        html
    }
}
