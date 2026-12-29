//! Port of Sources/UntypeCore/Dotenv.swift

use std::collections::HashMap;
use std::path::Path;

use crate::swift_compat;
use crate::untype_error::UntypeError;

/// Swift: internal `enum Dotenv`; public here for the tests that reach it
/// through `@testable import`.
#[doc(hidden)]
pub enum Dotenv {}

impl Dotenv {
    pub fn parse(contents: &str, _path: &str) -> Result<HashMap<String, String>, UntypeError> {
        let mut result: HashMap<String, String> = HashMap::new();

        for raw_line in swift_compat::split_newlines(contents) {
            let mut line = swift_compat::trim_whitespaces(raw_line);
            if line.is_empty() || swift_compat::has_prefix(line, "#") {
                continue;
            }
            if let Some(rest) = swift_compat::strip_prefix(line, "export ") {
                line = rest;
            }
            let Some(equals) = swift_compat::first_index_of(line, "=").filter(|index| *index != 0) else {
                continue;
            };

            let key = swift_compat::trim_whitespaces(&line[..equals]);
            let mut value = swift_compat::trim_whitespaces(&line[equals + 1..]).to_string();
            if key.is_empty() {
                continue;
            }

            if (swift_compat::has_prefix(&value, "\"") && swift_compat::has_suffix(&value, "\""))
                || (swift_compat::has_prefix(&value, "'") && swift_compat::has_suffix(&value, "'"))
            {
                // Swift: removeFirst() then removeLast(). A value that is a
                // single quote character has nothing left for removeLast()
                // and traps there; the port leaves it empty.
                // PORT-NOTE: `KEY="` (a lone quote) crashes the Swift app.
                let without_first = swift_compat::drop_first(&value, 1);
                value = swift_compat::drop_last(without_first, 1).to_string();
            } else if let Some(comment_range) = swift_compat::range_of(&value, " #") {
                value = swift_compat::trim_whitespaces(&value[..comment_range.start]).to_string();
            }

            result.insert(key.to_string(), value);
        }

        Ok(result)
    }

    pub fn read_if_exists(url: &Path) -> Result<HashMap<String, String>, UntypeError> {
        if !swift_compat::file_exists(url) {
            return Ok(HashMap::new());
        }
        let path = swift_compat::path_string(url);
        match swift_compat::read_string(url) {
            Ok(contents) => Self::parse(&contents, &path),
            Err(error) => Err(UntypeError::invalid_configuration(format!(
                "Failed to read .env file at {path}: {error}"
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(contents: &str) -> HashMap<String, String> {
        Dotenv::parse(contents, "test").unwrap()
    }

    // The same input is in `tests/swift_source_values.rs`, with the output
    // of the Swift `Dotenv.parse`.
    #[test]
    fn parsing_edge_cases_match_swift() {
        let parsed = parse(
            "# comment\n  export A=1  \nB = two words # note\nC=\"quoted # kept\"\nD='single'\n=novalue\nNOEQUALS\nE=\nF=a=b\n\r\nG=x#y\nH=\"open\nexport  I=2\n J\t=\t3\t\nK= # only comment\nL='mixed\"\nM=\"\"\nexport N\n#O=1\nP=\u{200B}v\u{200B}\n",
        );
        let expected: HashMap<String, String> = [
            ("A", "1"),
            ("B", "two words"),
            ("C", "quoted # kept"),
            ("D", "single"),
            ("E", ""),
            ("F", "a=b"),
            ("G", "x#y"),
            ("H", "\"open"),
            ("I", "2"),
            ("J", "3"),
            ("K", "# only comment"),
            ("L", "'mixed\""),
            ("M", ""),
            ("P", "v"),
        ]
        .into_iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect();
        assert_eq!(parsed, expected);
    }

    #[test]
    fn a_later_line_wins_and_crlf_is_one_newline() {
        let parsed = parse("A=1\r\nA=2\r\nB=3\u{2028}C=4");
        assert_eq!(parsed.get("A").map(String::as_str), Some("2"));
        assert_eq!(parsed.get("B").map(String::as_str), Some("3"));
        assert_eq!(parsed.get("C").map(String::as_str), Some("4"));
    }

    #[test]
    fn reading_a_missing_file_gives_nothing() {
        let temp = tempfile::tempdir().unwrap();
        assert!(Dotenv::read_if_exists(&temp.path().join(".env")).unwrap().is_empty());
        std::fs::write(temp.path().join(".env"), [0xFF, 0xFE]).unwrap();
        let error = Dotenv::read_if_exists(&temp.path().join(".env")).unwrap_err();
        assert_eq!(
            error.message,
            format!(
                "Failed to read .env file at {}: The file couldn’t be opened because it isn’t in the correct format.",
                temp.path().join(".env").display()
            )
        );
    }
}
