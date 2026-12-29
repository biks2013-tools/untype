//! Not in the Swift app: the shortcuts that follow a tap of the push-to-talk hotkey (the user's wishes of 2026-12-29).
//!
//! Control+` tapped starts a hands-free turn; while it runs Control+R, Control+T, Control+A… switch the operator of that
//! letter, as the letter alone does while the hotkey is held, and Command+, opens the settings. The user can
//! choose other keys for each, or none.

use std::collections::BTreeMap;

use serde::Serialize;
use untype_core::protocol_state_machine::OperatorKey;
use untype_core::swift_compat::{DecodingError, JSONDecodable};

/// What a shortcut does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnShortcut {
    Operator(OperatorKey),
    Settings,
}

impl TurnShortcut {
    /// In the order of the overlay's chips.
    pub const ALL: [Self; 11] = [
        Self::Operator(OperatorKey::Refine),
        Self::Operator(OperatorKey::Translate),
        Self::Operator(OperatorKey::Ask),
        Self::Operator(OperatorKey::Followup),
        Self::Operator(OperatorKey::Selection),
        Self::Operator(OperatorKey::Alternative),
        Self::Operator(OperatorKey::Screenshot),
        Self::Operator(OperatorKey::WindowText),
        Self::Operator(OperatorKey::Clipboard),
        Self::Operator(OperatorKey::Input),
        Self::Settings,
    ];

    /// The shortcut of the settings when none is chosen.
    pub const SETTINGS_DEFAULT: &'static str = "Command+,";

    /// Its name in the settings file.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Operator(key) => key.as_str(),
            Self::Settings => "settings",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|shortcut| shortcut.name() == name)
    }

    /// What the settings window calls it.
    pub const fn title(self) -> &'static str {
        match self {
            Self::Operator(OperatorKey::Refine) => "Refine",
            Self::Operator(OperatorKey::Translate) => "Translate",
            Self::Operator(OperatorKey::Ask) => "Ask",
            Self::Operator(OperatorKey::Followup) => "Follow-up",
            Self::Operator(OperatorKey::Selection) => "Selection",
            Self::Operator(OperatorKey::Alternative) => "Alternative LLM",
            Self::Operator(OperatorKey::Screenshot) => "Screenshot",
            Self::Operator(OperatorKey::WindowText) => "Window text",
            Self::Operator(OperatorKey::Clipboard) => "Clipboard",
            Self::Operator(OperatorKey::Input) => "Focused input",
            Self::Settings => "Open Settings",
        }
    }

    /// The letter of its chip (`operator_key_for_hotkey_key`).
    pub const fn letter(self) -> Option<&'static str> {
        Some(match self {
            Self::Operator(OperatorKey::Refine) => "R",
            Self::Operator(OperatorKey::Translate) => "T",
            Self::Operator(OperatorKey::Ask) => "A",
            Self::Operator(OperatorKey::Followup) => "F",
            Self::Operator(OperatorKey::Selection) => "S",
            Self::Operator(OperatorKey::Alternative) => "L",
            Self::Operator(OperatorKey::Screenshot) => "W",
            Self::Operator(OperatorKey::WindowText) => "X",
            Self::Operator(OperatorKey::Clipboard) => "C",
            Self::Operator(OperatorKey::Input) => "I",
            Self::Settings => return None,
        })
    }
}

/// The shortcuts the user has chosen, by [`TurnShortcut::name`]; an empty one is switched off. What is not here has its
/// usual keys. In the settings file: `"turnShortcuts": {"refine": "Control+E", "clipboard": ""}`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct TurnShortcutChoices(pub BTreeMap<String, String>);

impl JSONDecodable for TurnShortcutChoices {
    fn decode_json(value: &serde_json::Value) -> Result<Self, DecodingError> {
        untype_core::swift_compat::decode_keyed_container(value)?
            .iter()
            .map(|(name, keys)| Ok((name.clone(), String::decode_json(keys)?)))
            .collect::<Result<_, DecodingError>>()
            .map(Self)
    }
}
