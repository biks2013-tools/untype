//! Port of Sources/UntypeCore/ProtocolMarkerMatcher.swift
//!
//! PORT-NOTE: a Swift `String.Index` is a UTF-8 byte offset here. The
//! offsets the functions return always stand between characters (grapheme
//! clusters).

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use crate::resolved_config::MarkerConfig;
use crate::swift_compat;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MarkerKind {
    StateCommand,
    SectionEnd,
    SectionCancel,
    LiteralNext,
}

impl MarkerKind {
    /// Swift `rawValue`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::StateCommand => "state_command",
            Self::SectionEnd => "section_end",
            Self::SectionCancel => "section_cancel",
            Self::LiteralNext => "literal_next",
        }
    }

    /// Swift `MarkerKind(rawValue:)`.
    pub fn from_raw(raw_value: &str) -> Option<Self> {
        [Self::StateCommand, Self::SectionEnd, Self::SectionCancel, Self::LiteralNext]
            .into_iter()
            .find(|case| case.as_str() == raw_value)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MarkerDefinition {
    pub kind: MarkerKind,
    pub phrases: Vec<String>,
}

impl MarkerDefinition {
    pub fn new(kind: MarkerKind, phrases: Vec<String>) -> Self {
        Self { kind, phrases }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MarkerMatch {
    pub kind: MarkerKind,
    pub phrase: String,
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsumedCommandArguments {
    pub operator_name: Option<String>,
    pub value: Option<String>,
    pub end: usize,
}

struct NormalizedText {
    normalized: String,
    /// For each character of `normalized`, the character of the original.
    map: Vec<Range<usize>>,
}

pub fn normalize_ordinary_marker(text: &str) -> String {
    let mut output = String::new();
    let mut last_was_space = true;

    for scalar in folded(text).chars() {
        if swift_compat::is_in_alphanumerics(scalar) {
            output.push(scalar);
            last_was_space = false;
        } else if !last_was_space {
            output.push(' ');
            last_was_space = true;
        }
    }

    swift_compat::trim_whitespaces_and_newlines(&output).to_string()
}

/// Swift `findFirstMarker(in:definitions:)`, from the start of the text.
pub fn find_first_marker(text: &str, definitions: &[MarkerDefinition]) -> Option<MarkerMatch> {
    find_first_marker_from(text, definitions, 0)
}

/// Swift `findFirstMarker(in:definitions:startAt:)`.
pub fn find_first_marker_from(text: &str, definitions: &[MarkerDefinition], start_at: usize) -> Option<MarkerMatch> {
    let mut best: Option<MarkerMatch> = None;

    for definition in definitions {
        for phrase in &definition.phrases {
            let found =
                if swift_compat::has_prefix(swift_compat::trim_whitespaces_and_newlines(phrase), "/") {
                    find_slash_phrase(text, phrase, definition.kind, start_at)
                } else {
                    find_ordinary_phrase(text, phrase, definition.kind, start_at)
                };
            let Some(found) = found else {
                continue;
            };
            if best
                .as_ref()
                .is_none_or(|best| found.start < best.start || (found.start == best.start && found.end > best.end))
            {
                best = Some(found);
            }
        }
    }

    best
}

pub fn strip_markers_for_display(text: &str, definitions: &[MarkerDefinition]) -> String {
    let mut output = text.to_string();
    let mut search_start = 0;

    while search_start < output.len() {
        let Some(found) = find_first_marker_from(&output, definitions, search_start) else {
            break;
        };
        let command_end = if found.kind == MarkerKind::StateCommand {
            consume_command_args(&output, found.end).end
        } else {
            found.end
        };
        output.replace_range(found.start..command_end, " ");
        search_start = found.start;
    }

    normalize_payload_whitespace(&output)
}

pub fn normalize_payload_whitespace(text: &str) -> String {
    text.split(swift_compat::is_in_whitespaces_and_newlines)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn consume_command_args(text: &str, start: usize) -> ConsumedCommandArguments {
    let operator_start = skip_whitespace(text, start);
    let index = skip_to_delimiter(text, operator_start);

    let operator_name = (operator_start != index).then(|| text[operator_start..index].to_string());
    let after_operator_whitespace = skip_whitespace(text, index);
    let mut end = index;
    let mut value = None;

    if after_operator_whitespace > index {
        let value_end = skip_to_delimiter(text, after_operator_whitespace);
        let candidate = swift_compat::lowercased(&text[after_operator_whitespace..value_end]);
        if candidate == "on" || candidate == "off" {
            value = Some(candidate);
            end = value_end;
        }
    }

    ConsumedCommandArguments { operator_name, value, end }
}

/// Swift `markerDefinitions(for:)`, internal to the module.
#[doc(hidden)]
pub fn marker_definitions(markers: &MarkerConfig) -> Vec<MarkerDefinition> {
    if !markers.voice_commands_enabled {
        return Vec::new();
    }
    let mut section_end = vec![markers.section_end_phrase.clone()];
    section_end.extend(markers.section_end_aliases.iter().cloned());
    vec![
        MarkerDefinition::new(MarkerKind::StateCommand, vec![markers.command_phrase.clone()]),
        MarkerDefinition::new(MarkerKind::SectionEnd, unique_trimmed(&section_end)),
        MarkerDefinition::new(MarkerKind::SectionCancel, vec![markers.section_cancel_phrase.clone()]),
        MarkerDefinition::new(MarkerKind::LiteralNext, vec![markers.literal_next_phrase.clone()]),
    ]
}

fn find_slash_phrase(text: &str, phrase: &str, kind: MarkerKind, start_at: usize) -> Option<MarkerMatch> {
    let needle = swift_compat::lowercased(swift_compat::trim_whitespaces_and_newlines(phrase));
    if needle.is_empty() {
        return None;
    }
    let mut from = start_at;

    while let Some(found) = swift_compat::range_of_case_insensitive(text, &needle, from) {
        let before = swift_compat::last(&text[..found.start]);
        let after = swift_compat::first(&text[found.end..]);
        if !is_letter_or_number(before) && !is_letter_or_number(after) {
            return Some(MarkerMatch { kind, phrase: phrase.to_string(), start: found.start, end: found.end });
        }
        from = index_after(text, found.start);
    }

    None
}

fn find_ordinary_phrase(text: &str, phrase: &str, kind: MarkerKind, start_at: usize) -> Option<MarkerMatch> {
    let phrase_norm = normalize_ordinary_marker(phrase);
    if phrase_norm.is_empty() {
        return None;
    }
    let NormalizedText { normalized, map } = normalize_with_map(text);
    // Swift counts the characters of `normalized` (`distance`, `index`);
    // `starts[n]` is the byte offset of its n-th character.
    let mut starts: Vec<usize> = normalized.grapheme_indices(true).map(|(offset, _)| offset).collect();
    starts.push(normalized.len());
    let offset_of = |index: usize| starts.partition_point(|start| *start < index);

    // Swift `normalizedIndex(forOriginalIndex:in:)`.
    // PORT-NOTE: Swift would trap if `map` were longer than `normalized`
    // (a lone combining letter after a line break joins the space before
    // it); here the search then starts at the end.
    let mut search_index = map
        .iter()
        .position(|original| original.start >= start_at)
        .and_then(|offset| starts.get(offset).copied())
        .unwrap_or(normalized.len());

    while search_index <= normalized.len() {
        let found = swift_compat::range_of_canonical(&normalized, &phrase_norm, search_index)?;
        let before = swift_compat::last(&normalized[..found.start]).unwrap_or(" ");
        let after = swift_compat::first(&normalized[found.end..]).unwrap_or(" ");
        if before == " " && after == " " {
            let lower_offset = offset_of(found.start);
            let upper_offset = offset_of(found.end);
            if lower_offset < map.len() && upper_offset > 0 && upper_offset - 1 < map.len() {
                return Some(MarkerMatch {
                    kind,
                    phrase: phrase.to_string(),
                    start: map[lower_offset].start,
                    end: map[upper_offset - 1].end,
                });
            }
        }
        search_index = index_after(&normalized, found.start);
    }

    None
}

fn normalize_with_map(text: &str) -> NormalizedText {
    let mut normalized = String::new();
    let mut map: Vec<Range<usize>> = Vec::new();
    let mut last_was_space = true;

    for (offset, character) in text.grapheme_indices(true) {
        let original = offset..offset + character.len();
        let folded = folded(character);
        let mut scalars = folded.chars();

        if let (Some(scalar), None) = (scalars.next(), scalars.next())
            && swift_compat::is_in_alphanumerics(scalar)
        {
            normalized.push(scalar);
            map.push(original);
            last_was_space = false;
        } else if !last_was_space {
            normalized.push(' ');
            map.push(original);
            last_was_space = true;
        }
    }

    while swift_compat::last(&normalized) == Some(" ") {
        normalized.pop();
        map.pop();
    }

    NormalizedText { normalized, map }
}

/// Swift `normalizedScalars(_:)`, and the folding `normalizeWithMap` does
/// for each character: case and accents dropped, final sigma as sigma.
fn folded(text: &str) -> String {
    swift_compat::folding_diacritics_and_case(text).replace('ς', "σ")
}

/// `text.index(after:)`.
fn index_after(text: &str, index: usize) -> usize {
    index + swift_compat::first(&text[index..]).map_or(1, str::len)
}

fn skip_whitespace(text: &str, start: usize) -> usize {
    text[start..]
        .grapheme_indices(true)
        .find(|(_, character)| !swift_compat::is_whitespace_character(character))
        .map_or(text.len(), |(offset, _)| start + offset)
}

/// The two Swift loops `while index < endIndex, !isCommandDelimiter(text[index])`.
fn skip_to_delimiter(text: &str, start: usize) -> usize {
    text[start..]
        .grapheme_indices(true)
        .find(|(_, character)| is_command_delimiter(character))
        .map_or(text.len(), |(offset, _)| start + offset)
}

/// The Greek question mark (U+037E) is canonically equal to `;`, so it is a
/// delimiter too, as in Swift.
fn is_command_delimiter(character: &str) -> bool {
    swift_compat::is_whitespace_character(character)
        || [".", ",", ";", ":", "!", "?"].iter().any(|delimiter| swift_compat::strings_equal(delimiter, character))
}

fn is_letter_or_number(character: Option<&str>) -> bool {
    character.is_some_and(|character| character.chars().all(swift_compat::is_in_alphanumerics))
}

fn unique_trimmed(values: &[String]) -> Vec<String> {
    let mut output: Vec<String> = Vec::new();
    for value in values {
        let trimmed = swift_compat::trim_whitespaces_and_newlines(value);
        if !trimmed.is_empty() && !output.iter().any(|known| swift_compat::strings_equal(known, trimmed)) {
            output.push(trimmed.to_string());
        }
    }
    output
}
