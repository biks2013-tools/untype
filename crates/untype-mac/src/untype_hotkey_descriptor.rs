//! Port of Sources/UntypeMac/NativeUntypeUILauncher.swift — OperatorKey.hotkeyKey, UntypeHotkeyDescriptor, uiDiagnosticLine (lines 7422–7773)

use std::sync::LazyLock;

use objc2_app_kit::NSEventModifierFlags;
use objc2_core_graphics::{CGEvent, CGEventField, CGEventFlags, CGKeyCode};
use regex::Regex;
use untype_core::protocol_state_machine::OperatorKey;
use untype_core::swift_compat;
use untype_core::untype_error::UntypeError;

/// Swift `OperatorKey.hotkeyKey(_:)`: the operator a letter switches while
/// push-to-talk is held (also the letters of the overlay's chips).
pub fn operator_key_for_hotkey_key(key: &str) -> Option<OperatorKey> {
    match key.to_uppercase().as_str() {
        "R" => Some(OperatorKey::Refine),
        "T" => Some(OperatorKey::Translate),
        "C" => Some(OperatorKey::Clipboard),
        "I" => Some(OperatorKey::Input),
        "A" => Some(OperatorKey::Ask),
        "F" => Some(OperatorKey::Followup),
        "S" => Some(OperatorKey::Selection),
        "L" => Some(OperatorKey::Alternative),
        "W" => Some(OperatorKey::Screenshot),
        "X" => Some(OperatorKey::WindowText),
        _ => None,
    }
}

/// The modifiers of an event that count for a hotkey. Caps Lock, Fn and the
/// rest are ignored, as in Swift. (Swift passes the four values separately; it has no `left_shift`.)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HotkeyModifiers {
    pub control: bool,
    pub command: bool,
    pub option: bool,
    pub shift: bool,
    /// Shift is held, and it is (also) the left one.
    pub left_shift: bool,
}

/// `NX_DEVICELSHIFTKEYMASK` (IOKit/hidsystem/IOLLEvent.h): the side of the key, in the flags of both
/// kinds of event.
const LEFT_SHIFT_MASK: u64 = 0x2;

impl From<CGEventFlags> for HotkeyModifiers {
    fn from(flags: CGEventFlags) -> Self {
        Self {
            control: flags.contains(CGEventFlags::MaskControl),
            command: flags.contains(CGEventFlags::MaskCommand),
            option: flags.contains(CGEventFlags::MaskAlternate),
            shift: flags.contains(CGEventFlags::MaskShift),
            left_shift: flags.contains(CGEventFlags::MaskShift) && flags.0 & LEFT_SHIFT_MASK != 0,
        }
    }
}

impl From<NSEventModifierFlags> for HotkeyModifiers {
    fn from(flags: NSEventModifierFlags) -> Self {
        let normalized = flags.intersection(NSEventModifierFlags::DeviceIndependentFlagsMask);
        Self {
            control: normalized.contains(NSEventModifierFlags::Control),
            command: normalized.contains(NSEventModifierFlags::Command),
            option: normalized.contains(NSEventModifierFlags::Option),
            shift: normalized.contains(NSEventModifierFlags::Shift),
            left_shift: normalized.contains(NSEventModifierFlags::Shift) && flags.0 as u64 & LEFT_SHIFT_MASK != 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UntypeHotkeyDescriptor {
    pub key: String,
    pub key_code: Option<CGKeyCode>,
    pub command_or_control: bool,
    pub control: bool,
    pub command: bool,
    pub option: bool,
    pub shift: bool,
    /// Only the left Shift counts (`LeftShift`; `shift` is set too). Not in the Swift app: the user's
    /// wish of 2026-12-27, for the hotkeys of push-to-ask and Push-to-Act. Carbon cannot tell the
    /// sides apart, so the settings refuse it for push-to-talk.
    pub left_shift: bool,
}

impl UntypeHotkeyDescriptor {
    pub fn new(raw: &str) -> Result<Self, UntypeError> {
        let separator = if swift_compat::contains(raw, "+") { "+" } else { "-" };
        let parts: Vec<&str> = swift_compat::split_character(raw, separator)
            .into_iter()
            .map(swift_compat::trim_whitespaces_and_newlines)
            .filter(|part| !part.is_empty())
            .collect();
        if parts.is_empty() {
            return Err(UntypeError::invalid_configuration("hotkey must not be empty."));
        }
        let mut command_or_control = false;
        let mut control = false;
        let mut command = false;
        let mut option = false;
        let mut shift = false;
        let mut left_shift = false;
        let mut key: Option<String> = None;
        for part in parts {
            let modifier = match normalized_modifier(part) {
                Some(Modifier::CommandOrControl) => &mut command_or_control,
                Some(Modifier::Control) => &mut control,
                Some(Modifier::Command) => &mut command,
                Some(Modifier::Option) => &mut option,
                Some(Modifier::Shift) => &mut shift,
                Some(Modifier::LeftShift) => {
                    left_shift = true;
                    &mut shift
                }
                None => {
                    if key.is_some() {
                        return Err(UntypeError::invalid_configuration(format!(
                            "hotkey must contain exactly one non-modifier key: {raw}."
                        )));
                    }
                    key = Some(normalized_key(part)?);
                    continue;
                }
            };
            if *modifier {
                return Err(UntypeError::invalid_configuration(format!("Duplicate hotkey modifier: {part}.")));
            }
            *modifier = true;
        }
        let Some(key) = key else {
            return Err(UntypeError::invalid_configuration(format!("hotkey must include a non-modifier key: {raw}.")));
        };
        if command_or_control && (control || command) {
            return Err(UntypeError::invalid_configuration(
                "CommandOrControl cannot be combined with explicit Command or Control modifiers.",
            ));
        }
        // Swift looks the key up by canonical equivalence: U+037E is ";".
        let key_code = KEY_CODES.iter().find(|(name, _)| swift_compat::strings_equal(name, &key)).map(|(_, code)| *code);
        Ok(Self { key, key_code, command_or_control, control, command, option, shift, left_shift })
    }

    /// Swift `eventKey(event) == key`.
    pub fn is_key(&self, event_key: Option<&str>) -> bool {
        event_key.is_some_and(|event_key| swift_compat::strings_equal(event_key, &self.key))
    }

    /// Swift `eventKey(_: NSEvent)`. `characters` is
    /// `charactersIgnoringModifiers ?? characters ?? ""`; it matters only for
    /// a key code that is not in the table.
    pub fn event_key_from(key_code: CGKeyCode, characters: &str) -> Option<String> {
        if let Some(code_key) = Self::key_for_code(key_code) {
            return Some(code_key.to_string());
        }
        normalized_key(characters).ok()
    }

    /// Swift `keyCodesByCode[code]`.
    pub fn key_for_code(key_code: CGKeyCode) -> Option<&'static str> {
        KEY_CODES.iter().find(|(_, code)| *code == key_code).map(|(name, _)| *name)
    }

    /// Swift `matches(_: CGEvent)`.
    pub fn matches(&self, event: &CGEvent) -> bool {
        self.is_key(Self::event_key(event)) && self.modifiers_match(CGEvent::flags(Some(event)).into())
    }

    /// Swift `releases(_: CGEvent)`.
    pub fn releases(&self, event: &CGEvent) -> bool {
        self.is_key(Self::event_key(event)) || self.required_modifier_was_released(CGEvent::flags(Some(event)).into())
    }

    /// Swift `eventKey(_: CGEvent)`.
    ///
    /// PORT-NOTE: `CGKeyCode(Int64)` ends the Swift app when the value does
    /// not fit in 16 bits (macOS never sends one); here such a key is unknown.
    pub fn event_key(event: &CGEvent) -> Option<&'static str> {
        let code = CGEvent::integer_value_field(Some(event), CGEventField::KeyboardEventKeycode);
        CGKeyCode::try_from(code).ok().and_then(Self::key_for_code)
    }

    pub fn carbon_key_code(&self) -> Option<CGKeyCode> {
        self.key_code
    }

    pub fn carbon_modifier_combinations(&self) -> Vec<u32> {
        let own = HotkeyModifiers {
            control: self.control,
            command: self.command,
            option: self.option,
            shift: self.shift,
            left_shift: self.left_shift,
        };
        if self.command_or_control {
            return vec![
                carbon_modifier_mask(HotkeyModifiers { control: true, command: false, ..own }),
                carbon_modifier_mask(HotkeyModifiers { control: false, command: true, ..own }),
            ];
        }
        vec![carbon_modifier_mask(own)]
    }

    pub fn modifiers_match(&self, has: HotkeyModifiers) -> bool {
        if has.option != self.option || has.shift != self.shift || (self.left_shift && !has.left_shift) {
            return false;
        }
        if self.command_or_control {
            return has.control != has.command;
        }
        has.control == self.control && has.command == self.command
    }

    pub fn required_modifier_was_released(&self, has: HotkeyModifiers) -> bool {
        // PORT-NOTE: as in Swift, with CommandOrControl the release of
        // Option or Shift alone does not count.
        if self.command_or_control {
            return !has.control && !has.command;
        }
        (self.control && !has.control)
            || (self.command && !has.command)
            || (self.option && !has.option)
            || (self.shift && !has.shift)
    }
}

// HIToolbox/Events.h
const CMD_KEY: u32 = 1 << 8;
const SHIFT_KEY: u32 = 1 << 9;
const OPTION_KEY: u32 = 1 << 11;
const CONTROL_KEY: u32 = 1 << 12;

fn carbon_modifier_mask(has: HotkeyModifiers) -> u32 {
    let mut modifiers = 0;
    if has.control {
        modifiers |= CONTROL_KEY;
    }
    if has.command {
        modifiers |= CMD_KEY;
    }
    if has.option {
        modifiers |= OPTION_KEY;
    }
    if has.shift {
        modifiers |= SHIFT_KEY;
    }
    modifiers
}

enum Modifier {
    CommandOrControl,
    Control,
    Command,
    Option,
    Shift,
    LeftShift,
}

fn normalized_modifier(value: &str) -> Option<Modifier> {
    match swift_compat::lowercased(swift_compat::trim_whitespaces_and_newlines(value)).as_str() {
        "commandorcontrol" | "cmdorctrl" | "commandorctrl" => Some(Modifier::CommandOrControl),
        "control" | "ctrl" => Some(Modifier::Control),
        "command" | "cmd" | "meta" | "super" => Some(Modifier::Command),
        "option" | "alt" => Some(Modifier::Option),
        "shift" => Some(Modifier::Shift),
        "leftshift" | "left shift" | "lshift" => Some(Modifier::LeftShift),
        _ => None,
    }
}

/// PORT-NOTE: Swift has this function twice, here and (private too) as
/// `normalizeHotkeyKey` in UntypeUISettings.swift; so has the port.
fn normalized_key(value: &str) -> Result<String, UntypeError> {
    static FUNCTION_KEY: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^F(?:[1-9]|1[0-9]|2[0-4])$").expect("valid pattern"));
    let trimmed = swift_compat::trim_whitespaces_and_newlines(value);
    // Swift compares by canonical equivalence: U+1FEF is a grave accent too.
    let lower = swift_compat::lowercased(trimmed).replace('\u{1FEF}', "`");
    let named = match lower.as_str() {
        " " | "space" | "spacebar" => Some("Space"),
        "`" | "grave" | "backquote" => Some("`"),
        "'" | "apostrophe" | "quote" | "singlequote" => Some("'"),
        "esc" | "escape" => Some("Escape"),
        "\r" | "return" | "enter" => Some("Enter"),
        "\t" | "tab" => Some("Tab"),
        "del" | "delete" => Some("Delete"),
        "backspace" => Some("Backspace"),
        "up" | "arrowup" => Some("ArrowUp"),
        "down" | "arrowdown" => Some("ArrowDown"),
        "left" | "arrowleft" => Some("ArrowLeft"),
        "right" | "arrowright" => Some("ArrowRight"),
        "pageup" => Some("PageUp"),
        "pagedown" => Some("PageDown"),
        _ => None,
    };
    if let Some(named) = named {
        return Ok(named.to_string());
    }
    if swift_compat::count(trimmed) == 1
        && trimmed.chars().next().is_some_and(|scalar| !swift_compat::is_in_whitespaces_and_newlines(scalar))
    {
        return Ok(trimmed.to_uppercase());
    }
    let upper = trimmed.to_uppercase();
    if FUNCTION_KEY.is_match(&upper) {
        return Ok(upper);
    }
    // Swift: `trimmed.capitalized == "Home" || trimmed.capitalized == "End"`.
    if trimmed.eq_ignore_ascii_case("home") {
        return Ok("Home".to_string());
    }
    if trimmed.eq_ignore_ascii_case("end") {
        return Ok("End".to_string());
    }
    Err(UntypeError::invalid_configuration(format!("Unsupported hotkey key: {value}.")))
}

#[rustfmt::skip]
const KEY_CODES: [(&str, CGKeyCode); 77] = [
    ("A", 0), ("S", 1), ("D", 2), ("F", 3), ("H", 4), ("G", 5), ("Z", 6), ("X", 7),
    ("C", 8), ("V", 9), ("B", 11), ("Q", 12), ("W", 13), ("E", 14), ("R", 15),
    ("Y", 16), ("T", 17), ("1", 18), ("2", 19), ("3", 20), ("4", 21), ("6", 22),
    ("5", 23), ("=", 24), ("9", 25), ("7", 26), ("-", 27), ("8", 28), ("0", 29),
    ("]", 30), ("O", 31), ("U", 32), ("[", 33), ("I", 34), ("P", 35), ("Enter", 36),
    ("L", 37), ("J", 38), ("'", 39), ("K", 40), (";", 41), ("\\", 42), (",", 43),
    ("/", 44), ("N", 45), ("M", 46), (".", 47), ("Tab", 48), ("Space", 49),
    ("`", 50), ("Backspace", 51), ("Escape", 53), ("F5", 96), ("F6", 97),
    ("F7", 98), ("F3", 99), ("F8", 100), ("F9", 101), ("F11", 103), ("F13", 105),
    ("F16", 106), ("F14", 107), ("F10", 109), ("F12", 111), ("F15", 113),
    ("Home", 115), ("PageUp", 116), ("Delete", 117), ("F4", 118), ("End", 119),
    ("F2", 120), ("PageDown", 121), ("F1", 122), ("ArrowLeft", 123),
    ("ArrowRight", 124), ("ArrowDown", 125), ("ArrowUp", 126),
];

/// Swift `uiDiagnosticLine(_:)`: an error as the UI's event list shows it.
pub fn ui_diagnostic_line(error: &anyhow::Error) -> String {
    if let Some(error) = error.downcast_ref::<UntypeError>() {
        return error.diagnostic_line();
    }
    format!("unknown: {}", swift_compat::localized_description(error))
}
