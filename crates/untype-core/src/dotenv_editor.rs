//! Port of Sources/UntypeCore/DotenvEditor.swift

use std::cmp::Ordering;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::dotenv::Dotenv;
use crate::env_template::UntypeEnvTemplate;
use crate::swift_compat;
use crate::untype_error::UntypeError;
use crate::untype_home::untype_home_directory;

/// Read-modify-write access to the user-level `~/.tool-agents/untype/.env`.
/// Edits are line-based and preserve everything else in the file: comments,
/// ordering, blank lines, and variables that are not being changed. A
/// missing file is created from `UntypeEnvTemplate.content`, so an activated
/// key replaces its own commented `# KEY=` line and keeps the description
/// above it.
pub enum DotenvEditor {}

impl DotenvEditor {
    /// The variables the native UI credentials editor manages.
    pub const EDITABLE_KEYS: [&'static str; 12] = [
        "SONIOX_API_KEY",
        "SONIOX_ORGANIZATION_API_KEY",
        "ELEVENLABS_API_KEY",
        "AZURE_OPENAI_API_KEY",
        "AZURE_OPENAI_ENDPOINT",
        "AZURE_OPENAI_DEPLOYMENT",
        "AZURE_OPENAI_API_VERSION",
        "GOOGLE_API_KEY",
        "ANTHROPIC_API_KEY",
        "ANTHROPIC_FOUNDRY_API_KEY",
        "ANTHROPIC_FOUNDRY_RESOURCE",
        "DEEPSEEK_API_KEY",
    ];

    /// Swift `userEnvURL(home:)`; the default `home` is
    /// `untype_home_directory()`.
    pub fn user_env_url(home: &Path) -> PathBuf {
        swift_compat::appending_path_component(
            &swift_compat::appending_path_component(&swift_compat::appending_path_component(home, ".tool-agents"), "untype"),
            UntypeEnvTemplate::FILE_NAME,
        )
    }

    /// Parsed active values of the file (empty when the file does not exist).
    pub fn read(url: &Path) -> Result<HashMap<String, String>, UntypeError> {
        Dotenv::read_if_exists(url)
    }

    /// Sets every key in `values` in the file at `url`. An empty (or
    /// whitespace-only) value unsets the key by turning its line back into
    /// `# KEY=`. Creates the parent folders (0700) and the file (0600) when
    /// missing, starting from `UntypeEnvTemplate::CONTENT`.
    pub fn upsert(values: &HashMap<String, String>, into: &Path) -> Result<(), UntypeError> {
        Self::upsert_with_template(values, into, UntypeEnvTemplate::CONTENT)
    }

    /// Swift `upsert(_:into:template:)` with the template given.
    pub fn upsert_with_template(values: &HashMap<String, String>, into: &Path, template: &str) -> Result<(), UntypeError> {
        let url = into;
        let existing: Option<String> = if swift_compat::file_exists(url) {
            match swift_compat::read_string(url) {
                Ok(contents) => Some(contents),
                Err(error) => {
                    return Err(UntypeError::invalid_configuration(format!(
                        "Unable to read {}: {}",
                        Self::display_path(url),
                        error
                    )));
                }
            }
        } else {
            None
        };

        let updated = Self::apply(values, existing.as_deref().unwrap_or(template));

        let written = (|| -> Result<(), swift_compat::CocoaError> {
            let directory = swift_compat::deleting_last_path_component(url);
            let mut ancestors: Vec<PathBuf> = Vec::new();
            let mut cursor = directory;
            while !swift_compat::file_exists(&cursor) && cursor.as_os_str() != "/" {
                ancestors.insert(0, cursor.clone());
                cursor = swift_compat::deleting_last_path_component(&cursor);
            }
            for folder in &ancestors {
                swift_compat::create_directory(folder, false, Some(0o700))?;
            }
            swift_compat::write_string_atomically(url, &updated)?;
            swift_compat::set_posix_permissions(url, 0o600)?;
            Ok(())
        })();
        written.map_err(|error| {
            UntypeError::invalid_configuration(format!("Unable to write {}: {}", Self::display_path(url), error))
        })
    }

    /// Pure text transformation behind `upsert`, exposed for tests.
    #[doc(hidden)]
    pub fn apply(values: &HashMap<String, String>, contents: &str) -> String {
        let had_trailing_newline = swift_compat::has_suffix(contents, "\n");
        // `components(separatedBy: "\n")` also cuts inside "\r\n".
        let mut lines: Vec<String> = contents.split('\n').map(str::to_string).collect();
        if had_trailing_newline {
            lines.pop();
        }

        let mut keys: Vec<&String> = values.keys().collect();
        keys.sort_by(|left, right| swift_compat::compare_strings(left, right));
        for key in keys {
            let value = swift_compat::trim_whitespaces_and_newlines(&values[key]);
            let active_indexes: Vec<usize> =
                (0..lines.len()).filter(|index| Self::is_active_assignment(&lines[*index], key)).collect();
            let commented_index = lines.iter().position(|line| Self::is_commented_assignment(line, key));

            if value.is_empty() {
                // Unset: turn the first active line into a commented placeholder,
                // drop any duplicates, leave the file untouched otherwise.
                let Some(first) = active_indexes.first().copied() else { continue };
                lines[first] = format!("# {key}=");
                for index in active_indexes.iter().skip(1).rev() {
                    lines.remove(*index);
                }
                continue;
            }

            let assignment = Self::format(key, value);
            if let Some(first) = active_indexes.first().copied() {
                lines[first] = assignment;
                // Remove later duplicates so a stale last-wins entry cannot shadow the new value.
                for index in active_indexes.iter().skip(1).rev() {
                    lines.remove(*index);
                }
            } else if let Some(commented_index) = commented_index {
                lines[commented_index] = assignment;
            } else {
                if let Some(last) = lines.last()
                    && !swift_compat::trim_whitespaces(last).is_empty()
                {
                    lines.push(String::new());
                }
                lines.push(assignment);
            }
        }

        let mut result = lines.join("\n");
        if had_trailing_newline || contents.is_empty() {
            result.push('\n');
        }
        result
    }

    #[doc(hidden)]
    pub fn format(key: &str, value: &str) -> String {
        let needs_quotes = swift_compat::contains(value, "#")
            || swift_compat::first(value).is_some_and(swift_compat::is_whitespace_character)
            || swift_compat::last(value).is_some_and(swift_compat::is_whitespace_character)
            || swift_compat::has_prefix(value, "\"")
            || swift_compat::has_prefix(value, "'");
        if !needs_quotes {
            return format!("{key}={value}");
        }
        if !swift_compat::contains(value, "\"") {
            return format!("{key}=\"{value}\"");
        }
        format!("{key}='{value}'")
    }

    fn is_active_assignment(line: &str, key: &str) -> bool {
        let mut text = swift_compat::trim_whitespaces(line);
        if swift_compat::has_prefix(text, "#") {
            return false;
        }
        if let Some(rest) = swift_compat::strip_prefix(text, "export ") {
            text = swift_compat::trim_whitespaces(rest);
        }
        Self::assignment_key_is(text, key)
    }

    fn is_commented_assignment(line: &str, key: &str) -> bool {
        let mut text = swift_compat::trim_whitespaces(line);
        if !swift_compat::has_prefix(text, "#") {
            return false;
        }
        text = swift_compat::drop_first(text, 1);
        text = swift_compat::trim_whitespaces(text);
        if let Some(rest) = swift_compat::strip_prefix(text, "export ") {
            text = swift_compat::trim_whitespaces(rest);
        }
        Self::assignment_key_is(text, key)
    }

    /// Swift `assignmentKey(of: text) == key`.
    fn assignment_key_is(text: &str, key: &str) -> bool {
        match Self::assignment_key(text) {
            Some(found) => swift_compat::compare_strings(found, key) == Ordering::Equal,
            None => false,
        }
    }

    fn assignment_key(text: &str) -> Option<&str> {
        let equals = swift_compat::first_index_of(text, "=").filter(|index| *index != 0)?;
        Some(swift_compat::trim_whitespaces(&text[..equals]))
    }

    fn display_path(url: &Path) -> String {
        let home = swift_compat::path_string(&untype_home_directory());
        let path = swift_compat::path_string(url);
        match swift_compat::strip_prefix(&path, &home) {
            Some(rest) => format!("~{rest}"),
            None => path,
        }
    }
}
