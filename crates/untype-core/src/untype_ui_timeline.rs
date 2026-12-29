//! Port of Sources/UntypeCore/UntypeUITimeline.swift

use serde::{Deserialize, Serialize};

use crate::swift_compat;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UntypeUITimelineBubbleKind {
    Raw,
    Processed,
    Error,
}

impl UntypeUITimelineBubbleKind {
    /// Swift `rawValue`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Raw => "raw",
            Self::Processed => "processed",
            Self::Error => "error",
        }
    }

    /// Swift `UntypeUITimelineBubbleKind(rawValue:)`.
    pub fn from_raw(raw_value: &str) -> Option<Self> {
        [Self::Raw, Self::Processed, Self::Error].into_iter().find(|case| case.as_str() == raw_value)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UntypeUITimelineBubble {
    pub id: i64,
    pub kind: UntypeUITimelineBubbleKind,
    pub label: String,
    pub status: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UntypeUITimelineTurn {
    pub id: i64,
    pub time: String,
    pub sealed: bool,
    pub bubbles: Vec<UntypeUITimelineBubble>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UntypeUILivePartial {
    pub id: i64,
    pub time: String,
    pub label: String,
    pub status: String,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UntypeUIConversationHistoryRecordKind {
    Output,
    Issue,
}

impl UntypeUIConversationHistoryRecordKind {
    /// Swift `rawValue`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Output => "output",
            Self::Issue => "issue",
        }
    }

    /// Swift `UntypeUIConversationHistoryRecordKind(rawValue:)`.
    pub fn from_raw(raw_value: &str) -> Option<Self> {
        [Self::Output, Self::Issue].into_iter().find(|case| case.as_str() == raw_value)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UntypeUIConversationHistoryRecord {
    pub id: i64,
    pub kind: UntypeUIConversationHistoryRecordKind,
    pub label: String,
    pub status: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UntypeUIConversationHistoryTurn {
    pub id: i64,
    pub title: String,
    pub time: String,
    pub status: String,
    pub user_text: Option<String>,
    pub records: Vec<UntypeUIConversationHistoryRecord>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UntypeUITimelineState {
    turns: Vec<UntypeUITimelineTurn>,
    partial: Option<UntypeUILivePartial>,
    cleared_since_raw: bool,
    next_id: i64,
}

impl Default for UntypeUITimelineState {
    /// The defaults of the Swift initializer.
    fn default() -> Self {
        Self::new(Vec::new(), None, false, 1)
    }
}

impl UntypeUITimelineState {
    pub fn new(
        turns: Vec<UntypeUITimelineTurn>,
        partial: Option<UntypeUILivePartial>,
        cleared_since_raw: bool,
        next_id: i64,
    ) -> Self {
        Self { turns, partial, cleared_since_raw, next_id }
    }

    pub fn turns(&self) -> &[UntypeUITimelineTurn] {
        &self.turns
    }

    pub fn partial(&self) -> Option<&UntypeUILivePartial> {
        self.partial.as_ref()
    }

    pub fn cleared_since_raw(&self) -> bool {
        self.cleared_since_raw
    }

    pub fn visible_item_count(&self) -> i64 {
        let bubbles: usize = self.turns.iter().map(|turn| turn.bubbles.len()).sum();
        bubbles as i64 + i64::from(self.partial.is_some())
    }

    pub fn conversation_history(&self) -> Vec<UntypeUIConversationHistoryTurn> {
        let mut history = Vec::new();
        for (index, turn) in self.turns.iter().enumerate() {
            let raw_text = joined_text(
                turn.bubbles
                    .iter()
                    .filter(|bubble| bubble.kind == UntypeUITimelineBubbleKind::Raw)
                    .map(|bubble| bubble.text.as_str()),
            );
            let records: Vec<_> = turn
                .bubbles
                .iter()
                .filter(|bubble| bubble.kind != UntypeUITimelineBubbleKind::Raw)
                .map(|bubble| UntypeUIConversationHistoryRecord {
                    id: bubble.id,
                    kind: if bubble.kind == UntypeUITimelineBubbleKind::Error {
                        UntypeUIConversationHistoryRecordKind::Issue
                    } else {
                        UntypeUIConversationHistoryRecordKind::Output
                    },
                    label: conversation_record_label(bubble),
                    status: bubble.status.clone(),
                    text: bubble.text.clone(),
                })
                .collect();
            if raw_text.is_none() && records.is_empty() {
                continue;
            }
            history.push(UntypeUIConversationHistoryTurn {
                id: turn.id,
                title: format!("Conversation {}", index + 1),
                time: turn.time.clone(),
                status: if turn.sealed { "closed" } else { "open" }.to_string(),
                user_text: raw_text,
                records,
            });
        }
        if let Some(partial) = &self.partial
            && !swift_compat::trim_whitespaces_and_newlines(&partial.text).is_empty()
        {
            history.push(UntypeUIConversationHistoryTurn {
                id: partial.id,
                title: "Live conversation".to_string(),
                time: partial.time.clone(),
                status: partial.status.clone(),
                user_text: Some(partial.text.clone()),
                records: Vec::new(),
            });
        }
        history
    }

    pub fn conversation_history_item_count(&self) -> i64 {
        self.conversation_history()
            .iter()
            .map(|turn| i64::from(turn.user_text.is_some()) + turn.records.len() as i64)
            .sum()
    }

    pub fn export_plain_text(&self) -> String {
        let mut sections: Vec<String> = Vec::new();
        for (index, turn) in self.turns.iter().enumerate() {
            let exported_bubbles: Vec<String> = turn
                .bubbles
                .iter()
                .filter_map(|bubble| {
                    let text = swift_compat::trim_whitespaces_and_newlines(&bubble.text);
                    (!text.is_empty()).then(|| format!("[{} | {}]\n{text}", bubble.label, bubble.status))
                })
                .collect();
            if exported_bubbles.is_empty() {
                continue;
            }
            let turn_state = if turn.sealed { "closed" } else { "open" };
            let heading = format!("Turn {} | {} | {turn_state}", index + 1, turn.time);
            sections.push(format!("{heading}\n{}", exported_bubbles.join("\n")));
        }
        if let Some(partial) = &self.partial {
            let text = swift_compat::trim_whitespaces_and_newlines(&partial.text);
            if !text.is_empty() {
                sections.push(format!(
                    "Live partial | {}\n[{} | {}]\n{text}",
                    partial.time, partial.label, partial.status
                ));
            }
        }
        sections.join("\n\n")
    }

    /// Swift `updatePartial(_:)`, with the status `streaming`.
    pub fn update_partial(&mut self, text: &str) {
        self.update_partial_with(text, "streaming");
    }

    /// Swift `updatePartial(_:status:)`.
    pub fn update_partial_with(&mut self, text: &str, status: &str) {
        if let Some(partial) = &mut self.partial {
            partial.text = text.to_string();
            partial.status = status.to_string();
            partial.time = "Live".to_string();
            return;
        }
        self.partial = Some(UntypeUILivePartial {
            id: self.allocate_id(),
            time: "Live".to_string(),
            label: "Partial transcript".to_string(),
            status: status.to_string(),
            text: text.to_string(),
        });
    }

    /// Swift `commitFinal(_:)`, with the status `committed` and the time now.
    pub fn commit_final(&mut self, text: &str) {
        self.commit_final_with(text, "committed", None);
    }

    /// Swift `commitFinal(_:status:time:)`; `None` is the time now.
    pub fn commit_final_with(&mut self, text: &str, status: &str, time: Option<&str>) {
        self.partial = None;
        self.append_raw_transcript(text, status, time_or_now(time));
    }

    /// Swift `commitProcessed(_:)`, with the status `processed` and the time
    /// now.
    pub fn commit_processed(&mut self, text: &str) {
        self.commit_processed_with(text, "processed", None);
    }

    /// Swift `commitProcessed(_:status:time:)`; `None` is the time now.
    pub fn commit_processed_with(&mut self, text: &str, status: &str, time: Option<&str>) {
        self.partial = None;
        if self.cleared_since_raw && self.turns.is_empty() {
            return;
        }
        let turn_index = self.latest_turn(time_or_now(time));
        let id = self.allocate_id();
        self.turns[turn_index].bubbles.push(UntypeUITimelineBubble {
            id,
            kind: UntypeUITimelineBubbleKind::Processed,
            label: "Processed output".to_string(),
            status: status.to_string(),
            text: text.to_string(),
        });
    }

    /// Swift `commitError(_:)`, with the status `error` and the time now.
    pub fn commit_error(&mut self, text: &str) {
        self.commit_error_with(text, "error", None);
    }

    /// Swift `commitError(_:status:time:)`; `None` is the time now.
    pub fn commit_error_with(&mut self, text: &str, status: &str, time: Option<&str>) {
        self.partial = None;
        let turn_index = self.latest_turn(time_or_now(time));
        self.turns[turn_index].sealed = true;
        let id = self.allocate_id();
        self.turns[turn_index].bubbles.push(UntypeUITimelineBubble {
            id,
            kind: UntypeUITimelineBubbleKind::Error,
            label: "Session issue".to_string(),
            status: status.to_string(),
            text: text.to_string(),
        });
    }

    pub fn seal_current_turn(&mut self) {
        self.partial = None;
        if let Some(last) = self.turns.last_mut() {
            last.sealed = true;
        }
    }

    pub fn clear_partial(&mut self) {
        self.partial = None;
    }

    pub fn clear(&mut self) {
        self.turns.clear();
        self.partial = None;
        self.cleared_since_raw = true;
    }

    fn append_raw_transcript(&mut self, text: &str, status: &str, time: String) {
        let turn_index = self.open_turn(time);
        self.cleared_since_raw = false;
        if let Some(raw) =
            self.turns[turn_index].bubbles.iter_mut().find(|bubble| bubble.kind == UntypeUITimelineBubbleKind::Raw)
        {
            raw.text = append_transcript_text(&raw.text, text);
            raw.status = status.to_string();
            return;
        }
        let id = self.allocate_id();
        self.turns[turn_index].bubbles.push(UntypeUITimelineBubble {
            id,
            kind: UntypeUITimelineBubbleKind::Raw,
            label: "Dictated text".to_string(),
            status: status.to_string(),
            text: text.to_string(),
        });
    }

    fn open_turn(&mut self, time: String) -> usize {
        match self.turns.last() {
            Some(last) if !last.sealed => self.turns.len() - 1,
            _ => self.create_turn(false, time),
        }
    }

    fn latest_turn(&mut self, time: String) -> usize {
        if self.turns.is_empty() { self.create_turn(true, time) } else { self.turns.len() - 1 }
    }

    fn create_turn(&mut self, sealed: bool, time: String) -> usize {
        let id = self.allocate_id();
        self.turns.push(UntypeUITimelineTurn { id, time, sealed, bubbles: Vec::new() });
        self.turns.len() - 1
    }

    fn allocate_id(&mut self) -> i64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }
}

fn append_transcript_text(current: &str, next: &str) -> String {
    let normalized_current = swift_compat::trim_whitespaces_and_newlines(current);
    let normalized_next = swift_compat::trim_whitespaces_and_newlines(next);
    if normalized_current.is_empty() {
        return normalized_next.to_string();
    }
    if normalized_next.is_empty() || swift_compat::has_suffix(normalized_current, normalized_next) {
        return normalized_current.to_string();
    }
    format!("{normalized_current} {normalized_next}")
}

fn joined_text<'a>(values: impl Iterator<Item = &'a str>) -> Option<String> {
    let text = values
        .map(swift_compat::trim_whitespaces_and_newlines)
        .filter(|value| !value.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n");
    (!text.is_empty()).then_some(text)
}

fn conversation_record_label(bubble: &UntypeUITimelineBubble) -> String {
    match bubble.kind {
        UntypeUITimelineBubbleKind::Processed => "Refine / Translate record".to_string(),
        UntypeUITimelineBubbleKind::Error => "Session record".to_string(),
        UntypeUITimelineBubbleKind::Raw => bubble.label.clone(),
    }
}

/// Swift `time ?? Self.shortTime()`.
fn time_or_now(time: Option<&str>) -> String {
    time.map_or_else(short_time, str::to_string)
}

/// PORT-NOTE: Swift's `DateFormatter` here takes the user's locale, which
/// can change the digits (Arabic, Persian); this always writes `0`–`9`.
fn short_time() -> String {
    jiff::ZonedDateTime::now().strftime("%H:%M:%S").to_string()
}
