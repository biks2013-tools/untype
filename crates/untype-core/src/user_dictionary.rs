//! Port of Sources/UntypeCore/UserDictionary.swift

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use serde::{Deserialize, Deserializer, Serialize};
use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;

use crate::swift_compat::{self, DecodingError};
use crate::swift_json;
use crate::untype_error::UntypeError;
use crate::untype_home::untype_home_directory;

/// A word of the user's dictionary (plan-073): a name, an abbreviation or a
/// term, written the way it must be written, and the ways speech
/// recognition has been heard to write it instead.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DictionaryEntry {
    pub term: String,
    #[serde(rename = "heardAs", default, deserialize_with = "null_as_empty")]
    pub heard_as: Vec<String>,
}

/// Swift `decodeIfPresent(…) ?? []`.
fn null_as_empty<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<String>, D::Error> {
    Ok(Option::deserialize(deserializer)?.unwrap_or_default())
}

impl DictionaryEntry {
    /// The Swift initializer with `heardAs` at its default, empty.
    pub fn new(term: impl Into<String>) -> Self {
        Self { term: term.into(), heard_as: Vec::new() }
    }

    pub fn with_heard_as<S: Into<String>>(mut self, heard_as: impl IntoIterator<Item = S>) -> Self {
        self.heard_as = heard_as.into_iter().map(Into::into).collect();
        self
    }

    pub fn id(&self) -> &str {
        &self.term
    }
}

/// The user's dictionary: the words speech recognition is told to expect,
/// and what is written in place of what it wrote wrongly.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserDictionary {
    entries: Vec<DictionaryEntry>,
}

/// Swift `UserDictionary.HeardResult`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HeardResult {
    /// Speech recognition wrote the word itself (whatever the capitals).
    Correct,
    /// A new way it is heard; it is stored.
    Added(String),
    /// Already stored for this word.
    Known(String),
    /// Stored for another word, which it keeps.
    TakenBy(String),
}

impl UserDictionary {
    /// Swift `UserDictionary.empty`.
    pub const EMPTY: Self = Self { entries: Vec::new() };
    /// Soniox takes about 10 000 characters of context in all.
    pub const MAX_ENTRIES: usize = 300;
    pub const MAX_TERM_LENGTH: usize = 60;

    pub fn new(entries: Vec<DictionaryEntry>) -> Self {
        Self { entries }
    }

    pub fn entries(&self) -> &[DictionaryEntry] {
        &self.entries
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The words as they must be written, for the speech provider.
    pub fn terms(&self) -> Vec<String> {
        self.entries.iter().map(|entry| entry.term.clone()).collect()
    }

    /// A word as typed by the user, ready to be stored: without surrounding
    /// spaces, inner runs of spaces as one.
    ///
    /// PORT-NOTE: `unicode-segmentation` joins an Indic virama and the
    /// consonant after it even when no consonant stands before them (a space,
    /// U+094D, `क`); Swift does not, and keeps the `क` here. That holds for
    /// every count of characters in the port.
    pub fn cleaned(raw: &str) -> String {
        let mut words: Vec<String> = Vec::new();
        let mut in_word = false;
        for character in raw.graphemes(true) {
            if swift_compat::is_whitespace_character(character) {
                in_word = false;
                continue;
            }
            match words.last_mut() {
                Some(word) if in_word => word.push_str(character),
                _ => words.push(character.to_string()),
            }
            in_word = true;
        }
        words.join(" ")
    }

    /// What was heard, ready to be stored: as `cleaned`, without the
    /// punctuation and quotes speech recognition puts around a lone word.
    pub fn cleaned_heard(raw: &str) -> String {
        Self::cleaned(raw.trim_matches(|scalar| {
            ".,;:!?…·\"'“”«»()[]".contains(scalar) || swift_compat::is_in_whitespaces_and_newlines(scalar)
        }))
    }

    /// Adds a word. Fails when it is empty, too long, already there, or
    /// the dictionary is full.
    pub fn add(&mut self, raw: &str) -> Result<(), UntypeError> {
        let term = Self::cleaned(raw);
        if term.is_empty() {
            return Err(UntypeError::invalid_configuration("Type the word first."));
        }
        if swift_compat::count(&term) > Self::MAX_TERM_LENGTH {
            return Err(UntypeError::invalid_configuration(format!(
                "A dictionary word can have up to {} characters.",
                Self::MAX_TERM_LENGTH
            )));
        }
        if self.entries.iter().any(|entry| same(&entry.term, &term)) {
            return Err(UntypeError::invalid_configuration(format!("“{term}” is already in the dictionary.")));
        }
        if self.entries.len() >= Self::MAX_ENTRIES {
            return Err(UntypeError::invalid_configuration(format!(
                "The dictionary is full ({} words).",
                Self::MAX_ENTRIES
            )));
        }
        self.entries.push(DictionaryEntry::new(term));
        Ok(())
    }

    pub fn remove(&mut self, term: &str) {
        self.entries.retain(|entry| !swift_compat::strings_equal(&entry.term, term));
    }

    /// Records what speech recognition wrote when the user said `term`.
    ///
    /// Swift `noteHeard(_:for:)`.
    pub fn note_heard(&mut self, raw: &str, term: &str) -> HeardResult {
        let heard = Self::cleaned_heard(raw);
        let Some(index) = self.index_of(term) else {
            return HeardResult::Correct;
        };
        if heard.is_empty() || same(&heard, term) {
            return HeardResult::Correct;
        }
        let is_heard_as = |entry: &DictionaryEntry| entry.heard_as.iter().any(|known| same(known, &heard));
        if is_heard_as(&self.entries[index]) {
            return HeardResult::Known(heard);
        }
        if let Some(other) = self.entries.iter().find(|entry| same(&entry.term, &heard) || is_heard_as(entry)) {
            return HeardResult::TakenBy(other.term.clone());
        }
        self.entries[index].heard_as.push(heard.clone());
        HeardResult::Added(heard)
    }

    /// Swift `removeHeard(_:for:)`.
    pub fn remove_heard(&mut self, heard: &str, term: &str) {
        if let Some(index) = self.index_of(term) {
            self.entries[index].heard_as.retain(|known| !swift_compat::strings_equal(known, heard));
        }
    }

    fn index_of(&self, term: &str) -> Option<usize> {
        self.entries.iter().position(|entry| swift_compat::strings_equal(&entry.term, term))
    }
}

fn same(a: &str, b: &str) -> bool {
    swift_compat::equal_case_insensitive(a, b)
}

/// `~/.tool-agents/untype/dictionary.json`, readable by the user only.
pub enum UserDictionaryStore {}

impl UserDictionaryStore {
    /// Swift `path()`, under the user's home folder.
    pub fn path() -> PathBuf {
        Self::path_in(&untype_home_directory())
    }

    /// Swift `path(home:)`.
    pub fn path_in(home: &Path) -> PathBuf {
        let path = swift_compat::appending_path_component(home, ".tool-agents");
        let path = swift_compat::appending_path_component(&path, "untype");
        swift_compat::appending_path_component(&path, "dictionary.json")
    }

    /// Empty when there is no file yet. Fails on a file that is not a
    /// dictionary, so it is never overwritten by mistake.
    pub fn load(url: &Path) -> Result<UserDictionary, UntypeError> {
        if !swift_compat::file_exists(url) {
            return Ok(UserDictionary::EMPTY);
        }
        let read = (|| -> anyhow::Result<UserDictionary> {
            Ok(decode_dictionary(&swift_compat::read_data(url)?)?)
        })();
        read.map_err(|error| {
            UntypeError::invalid_configuration(format!(
                "The dictionary file ({}) cannot be read: {}. Correct or delete it.",
                swift_compat::path_string(url),
                swift_compat::localized_description(&error)
            ))
        })
    }

    /// Swift `save(_:to:)`; the errors are Foundation's own.
    pub fn save(dictionary: &UserDictionary, url: &Path) -> anyhow::Result<()> {
        let data = swift_json::encode(dictionary, swift_json::Options::PRETTY_SORTED_KEYS_WITHOUT_ESCAPING_SLASHES)?;
        swift_compat::create_directory(&swift_compat::deleting_last_path_component(url), true, Some(0o700))?;
        swift_compat::write_atomically(url, data.as_bytes())?;
        swift_compat::set_posix_permissions(url, 0o600)?;
        Ok(())
    }
}

fn decode_dictionary(data: &[u8]) -> Result<UserDictionary, DecodingError> {
    let json = swift_compat::decode_json(data)?;
    let container = swift_compat::decode_keyed_container(&json)?;
    let entries = swift_compat::decode_array(swift_compat::decode_member(container, "entries")?)?
        .iter()
        .map(|entry| {
            let container = swift_compat::decode_keyed_container(entry)?;
            let term = swift_compat::decode_string(swift_compat::decode_member(container, "term")?)?.to_string();
            let heard_as = match swift_compat::decode_member_if_present(container, "heardAs") {
                Some(heard_as) => swift_compat::decode_array(heard_as)?
                    .iter()
                    .map(|heard| swift_compat::decode_string(heard).map(str::to_string))
                    .collect::<Result<_, _>>()?,
                None => Vec::new(),
            };
            Ok(DictionaryEntry { term, heard_as })
        })
        .collect::<Result<_, DecodingError>>()?;
    Ok(UserDictionary { entries })
}

/// Rewrites recognised text with the dictionary: what a word was heard as
/// becomes the word, and the word itself gets its own capitals. Whole words
/// only, whatever the capitals of the recognised text.
///
/// PORT-NOTE: Swift builds the `NSRegularExpression`
/// `(?<![\p{L}\p{N}])(?:…|…)(?![\p{L}\p{N}])` (case-insensitive) from the
/// dictionary. ICU compares with full case folding there (`ß` and `ss`),
/// which neither `regex` nor `fancy-regex` does, so the same search is
/// written out here: the alternatives in the same order, at each position
/// the first one that fits.
#[derive(Clone, Debug)]
pub struct DictionaryCorrector {
    /// Each alternative as its words, case-folded.
    alternatives: Vec<Vec<String>>,
    /// By the canonical (NFC) form of the key, as Swift compares strings.
    replacements: HashMap<String, String>,
}

impl DictionaryCorrector {
    pub fn new(dictionary: &UserDictionary) -> Self {
        let mut replacements: HashMap<String, String> = HashMap::new();
        // The keys as first written: Swift's dictionary keeps that spelling.
        let mut keys: Vec<String> = Vec::new();
        for entry in dictionary.entries() {
            // A word comes before what another word was heard as.
            let key = Self::key(&entry.term);
            if replacements.insert(canonical(&key), entry.term.clone()).is_none() {
                keys.push(key);
            }
        }
        for entry in dictionary.entries() {
            for heard in &entry.heard_as {
                let key = Self::key(heard);
                if !replacements.contains_key(&canonical(&key)) {
                    replacements.insert(canonical(&key), entry.term.clone());
                    keys.push(key);
                }
            }
        }
        keys.sort_by(|left, right| {
            swift_compat::count(right)
                .cmp(&swift_compat::count(left))
                .then_with(|| swift_compat::compare_strings(left, right))
        });
        let alternatives = keys
            .iter()
            .map(|key| {
                swift_compat::split_character(key, " ")
                    .into_iter()
                    .map(|word| word.chars().map(swift_compat::case_folded_scalar).collect())
                    .collect()
            })
            .collect();
        Self { alternatives, replacements }
    }

    pub fn is_empty(&self) -> bool {
        self.alternatives.is_empty()
    }

    fn key(text: &str) -> String {
        swift_compat::lowercased(&UserDictionary::cleaned(text))
    }

    pub fn apply(&self, text: &str) -> String {
        if self.is_empty() {
            return text.to_string();
        }
        let mut result = String::new();
        let mut position = 0;
        let mut search = 0;
        while search <= text.len() {
            let Some(end) = self.match_at(text, search) else {
                search = next_scalar(text, search);
                continue;
            };
            if let Some(replacement) = self.replacements.get(&canonical(&Self::key(&text[search..end]))) {
                result.push_str(&text[position..search]);
                result.push_str(replacement);
                position = end;
            }
            search = if end == search { next_scalar(text, search) } else { end };
        }
        result.push_str(&text[position..]);
        result
    }

    /// Where the match that starts at `start` ends, if there is one.
    fn match_at(&self, text: &str, start: usize) -> Option<usize> {
        if text[..start].chars().next_back().is_some_and(is_letter_or_digit) {
            return None;
        }
        self.alternatives.iter().find_map(|words| {
            let mut position = start;
            for (index, word) in words.iter().enumerate() {
                if index > 0 {
                    let rest = text[position..].trim_start();
                    let after_space = text.len() - rest.len();
                    if after_space == position {
                        return None;
                    }
                    position = after_space;
                }
                position = match_folded(text, position, word)?;
            }
            (!text[position..].chars().next().is_some_and(is_letter_or_digit)).then_some(position)
        })
    }
}

/// The end of `folded_word` at `start`, comparing the full case folding of
/// the text's scalars; the word may not end inside the folding of one.
fn match_folded(text: &str, start: usize, folded_word: &str) -> Option<usize> {
    let mut rest = folded_word;
    let mut position = start;
    let mut scalars = text[start..].chars();
    while !rest.is_empty() {
        let scalar = scalars.next()?;
        rest = rest.strip_prefix(swift_compat::case_folded_scalar(scalar).as_str())?;
        position += scalar.len_utf8();
    }
    Some(position)
}

fn next_scalar(text: &str, position: usize) -> usize {
    position + text[position..].chars().next().map_or(1, char::len_utf8)
}

fn canonical(text: &str) -> String {
    text.nfc().collect()
}

/// `[\p{L}\p{N}]`, case-insensitive: ICU then adds the iota subscript
/// (U+0345), which folds to a letter.
fn is_letter_or_digit(scalar: char) -> bool {
    static LETTER_OR_DIGIT: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"^[\p{L}\p{N}]$").expect("valid pattern"));
    if scalar == '\u{345}' {
        return true;
    }
    if scalar.is_ascii() {
        return scalar.is_ascii_alphanumeric();
    }
    LETTER_OR_DIGIT.is_match(scalar.encode_utf8(&mut [0u8; 4]))
}
