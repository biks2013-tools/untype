//! Port of Sources/UntypeCore/HotkeyTapOrHold.swift

/// One hotkey for both ways of dictating. A press held and released records
/// for as long as it is held (push-to-talk). A quick tap keeps recording
/// hands-free until the turn is finished with one of `HotkeyTurnFinish`.
pub enum HotkeyTapOrHold {}

impl HotkeyTapOrHold {
    /// A press released sooner than this is a tap. Nobody says anything
    /// useful in less, so a short hold is never mistaken for a dictation.
    pub const TAP_THRESHOLD: f64 = 0.4;

    #[allow(clippy::manual_range_contains)]
    pub fn is_tap(held_for: f64) -> bool {
        held_for >= 0.0 && held_for < Self::TAP_THRESHOLD
    }
}

/// How a hands-free turn (started with a tap) ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HotkeyTurnFinish {
    /// Enter: the text is typed into the field, then Return is pressed there,
    /// so a chat message or a Claude Code prompt is sent.
    TypeAndSend,
    /// The hotkey again: the text is typed into the field only.
    TypeOnly,
    /// Esc: nothing is delivered and the text typed live is removed.
    Discard,
}

impl HotkeyTurnFinish {
    /// Swift `rawValue`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TypeAndSend => "type-and-send",
            Self::TypeOnly => "type-only",
            Self::Discard => "discard",
        }
    }

    /// Swift `HotkeyTurnFinish(rawValue:)`.
    pub fn from_raw(raw_value: &str) -> Option<Self> {
        match raw_value {
            "type-and-send" => Some(Self::TypeAndSend),
            "type-only" => Some(Self::TypeOnly),
            "discard" => Some(Self::Discard),
            _ => None,
        }
    }
}

// Port of Tests/UntypeCoreTests/HotkeyTapOrHoldTests.swift
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quick_press_is_a_tap_that_keeps_recording() {
        assert!(HotkeyTapOrHold::is_tap(0.0));
        assert!(HotkeyTapOrHold::is_tap(0.12));
        assert!(HotkeyTapOrHold::is_tap(HotkeyTapOrHold::TAP_THRESHOLD - 0.001));
    }

    #[test]
    fn a_press_held_past_the_threshold_is_push_to_talk() {
        assert!(!HotkeyTapOrHold::is_tap(HotkeyTapOrHold::TAP_THRESHOLD));
        assert!(!HotkeyTapOrHold::is_tap(2.5));
    }

    #[test]
    fn a_negative_duration_is_never_a_tap() {
        assert!(!HotkeyTapOrHold::is_tap(-0.1));
    }

    #[test]
    fn hands_free_finishes_have_stable_log_names() {
        assert_eq!(HotkeyTurnFinish::TypeAndSend.as_str(), "type-and-send");
        assert_eq!(HotkeyTurnFinish::TypeOnly.as_str(), "type-only");
        assert_eq!(HotkeyTurnFinish::Discard.as_str(), "discard");
    }
}
