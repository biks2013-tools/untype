//! Port of Sources/UntypeMac/FocusedInputHelper.swift

use std::io::Write as _;
use std::path::Path;
use std::thread;
use std::time::Duration;

use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::ProtocolObject;
use objc2_app_kit::{NSPasteboard, NSPasteboardItem, NSPasteboardTypeString, NSPasteboardWriting};
use objc2_application_services::AXIsProcessTrustedWithOptions;
use objc2_core_foundation::{CFBoolean, CFDictionary, CFString};
use objc2_core_graphics::{
    CGEvent, CGEventFlags, CGEventSource, CGEventSourceStateID, CGEventTapLocation, CGKeyCode,
};
use objc2_foundation::{NSArray, NSData, NSString};
use unicode_segmentation::UnicodeSegmentation;
use untype_core::swift_compat;
use untype_core::swift_json;

use crate::caret_indicator::ax::{self, Element};
use crate::focused_input_delivery::{
    FocusedInputDeliveryError, FocusedInputDeliveryMethod, FocusedInputDeliveryResult, first_argument,
    main_bundle_path, main_executable_path,
};
use crate::keystroke_forwarding_apps::KeystrokeForwardingApps;
use crate::release_latency_logger::standardized_file_path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FocusedInputHelperExitCode {
    Success,
    InternalFailure,
    ExpectedFailure,
}

impl FocusedInputHelperExitCode {
    /// Swift `rawValue`.
    pub const fn raw_value(self) -> i32 {
        match self {
            Self::Success => 0,
            Self::InternalFailure => 1,
            Self::ExpectedFailure => 2,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FocusedInputHelperRunResult {
    pub result: FocusedInputDeliveryResult,
    pub exit_code: FocusedInputHelperExitCode,
}

impl FocusedInputHelperRunResult {
    pub fn new(result: FocusedInputDeliveryResult, exit_code: FocusedInputHelperExitCode) -> Self {
        Self { result, exit_code }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FocusedInputHelperCommand {
    pub command: String,
    pub method: FocusedInputDeliveryMethod,
}

impl FocusedInputHelperCommand {
    pub fn new(command: impl Into<String>, method: FocusedInputDeliveryMethod) -> Self {
        Self { command: command.into(), method }
    }
}

type Delivery = Result<FocusedInputDeliveryResult, FocusedInputDeliveryError>;

fn failure(code: &str, message: impl Into<String>) -> FocusedInputDeliveryError {
    FocusedInputDeliveryError { code: Some(code.to_string()), ..FocusedInputDeliveryError::new(message) }
}

/// Swift `fputs(line, stderr)`.
fn log(line: &str) {
    let _ = writeln!(std::io::stderr(), "{line}");
}

pub enum FocusedInputHelperMain {}

impl FocusedInputHelperMain {
    pub const HELPER_NAME: &'static str = "untype-input-helper";
    const UNICODE_AUTO_THRESHOLD: usize = 500;
    const HOTKEY_SETTLE_DELAY: Duration = Duration::from_millis(100);
    const UNICODE_INTER_CHARACTER_DELAY: Duration = Duration::from_millis(6);
    const UNICODE_POST_DELIVERY_DELAY: Duration = Duration::from_millis(200);
    const PASTEBOARD_RESTORE_DELAY: Duration = Duration::from_millis(800);
    /// A virtual machine copies the Mac's clipboard to its own after a
    /// moment: Command-V waits for that copy, and the Mac's clipboard is
    /// given back only once the other side has pasted (FR-106).
    const FORWARDED_PASTE_SETTLE: Duration = Duration::from_millis(500);
    const FORWARDED_PASTE_RESTORE_DELAY: Duration = Duration::from_millis(2_500);

    /// Runs a command of the helper in this process. Blocks: a delivery
    /// waits for the target app (up to about 3 seconds).
    ///
    /// PORT-NOTE: nothing here can fail with another error than
    /// `FocusedInputDeliveryError`, so Swift's `internal_error` result (exit
    /// code 1) has no way to come out.
    pub fn run(arguments: &[String], input_data: &[u8]) -> FocusedInputHelperRunResult {
        let run = || -> Delivery {
            let parsed = Self::parse_command(arguments)?;
            match parsed.command.as_str() {
                "diagnose" => Ok(diagnose()),
                // `parse_command` lets nothing else through.
                _ => {
                    let text = swift_compat::string_from_utf8_data(input_data).unwrap_or_default();
                    deliver(&text, parsed.method)
                }
            }
        };
        match autoreleasepool(|_| run()) {
            Ok(result) => FocusedInputHelperRunResult::new(result, FocusedInputHelperExitCode::Success),
            Err(error) => FocusedInputHelperRunResult::new(
                FocusedInputDeliveryResult::failure(
                    error.code.as_deref().unwrap_or("focused_input_helper_failed"),
                    &error.message,
                ),
                FocusedInputHelperExitCode::ExpectedFailure,
            ),
        }
    }

    pub fn parse_command(args: &[String]) -> Result<FocusedInputHelperCommand, FocusedInputDeliveryError> {
        let Some(command) = args.first() else {
            return Err(failure(
                "invalid_command",
                format!(
                    "Usage: {} diagnose | send --method auto|ax-value|unicode-events|paste-keycode",
                    Self::HELPER_NAME
                ),
            ));
        };
        if command == "diagnose" {
            if args.len() != 1 {
                return Err(failure("invalid_command", "diagnose does not accept arguments."));
            }
            return Ok(FocusedInputHelperCommand::new(command, FocusedInputDeliveryMethod::Auto));
        }
        if command != "send" {
            return Err(failure("invalid_command", format!("Unknown helper command: {command}.")));
        }

        let mut method = FocusedInputDeliveryMethod::Auto;
        let mut index = 1;
        while index < args.len() {
            let arg = &args[index];
            if arg != "--method" {
                return Err(failure("invalid_command", format!("Unknown send argument: {arg}.")));
            }
            let Some(value) = args.get(index + 1) else {
                return Err(failure("invalid_method", "--method requires a value."));
            };
            method = FocusedInputDeliveryMethod::from_raw(value)
                .ok_or_else(|| failure("invalid_method", format!("Unsupported focused input method: {value}.")))?;
            index += 2;
        }
        Ok(FocusedInputHelperCommand::new(command, method))
    }

    pub fn encode_result(result: &FocusedInputDeliveryResult) -> String {
        swift_json::encode(result, swift_json::Options::SORTED_KEYS).unwrap_or_else(|_| {
            r#"{"code":"internal_error","message":"Could not encode helper result.","ok":false}"#.to_string()
        })
    }

    pub fn is_browser_bundle_identifier(bundle_identifier: &str) -> bool {
        const EXACT: [&str; 13] = [
            "com.apple.safari",
            "com.apple.safaritechnologypreview",
            "com.google.chrome",
            "com.google.chrome.canary",
            "com.microsoft.edgemac",
            "com.microsoft.edgemac.canary",
            "org.mozilla.firefox",
            "org.mozilla.firefoxdeveloperedition",
            "com.brave.browser",
            "com.vivaldi.vivaldi",
            "com.operasoftware.opera",
            "com.operasoftware.operagx",
            "company.thebrowser.browser",
        ];
        let normalized = swift_compat::lowercased(bundle_identifier);
        EXACT.contains(&normalized.as_str())
            || ["chromium", "firefox", "edgemac", "brave", "vivaldi"]
                .iter()
                .any(|name| swift_compat::contains(&normalized, name))
    }
}

fn deliver(text: &str, method: FocusedInputDeliveryMethod) -> Delivery {
    match method {
        FocusedInputDeliveryMethod::Auto => deliver_auto(text),
        FocusedInputDeliveryMethod::AxValue => ax_insert(text),
        FocusedInputDeliveryMethod::UnicodeEvents => unicode_type(text),
        FocusedInputDeliveryMethod::PasteKeycode => paste(text),
    }
}

fn deliver_auto(text: &str) -> Delivery {
    thread::sleep(FocusedInputHelperMain::HOTKEY_SETTLE_DELAY);
    require_accessibility()?;

    if KeystrokeForwardingApps::contains(ax::frontmost_bundle_identifier().as_deref()) {
        // A virtual machine or remote desktop: only Command-V and the
        // shared clipboard reach the other side. Typed Unicode keystrokes
        // would arrive as one repeated key, so there is no fallback.
        log("virtual machine or remote desktop in front; using paste-keycode.");
        return paste_with_key_code(
            text,
            FocusedInputHelperMain::FORWARDED_PASTE_SETTLE,
            FocusedInputHelperMain::FORWARDED_PASTE_RESTORE_DELAY,
        )
        .map(|result| result.with_target_kind(KeystrokeForwardingApps::TARGET_KIND));
    }

    if focused_element().is_ok_and(|element| is_browser_target(&element)) {
        log("browser focused element detected; trying paste-keycode.");
        if let Ok(result) = paste(text) {
            return Ok(result);
        }
        log("paste-keycode unavailable; trying unicode-events.");

        if text.encode_utf16().count() <= FocusedInputHelperMain::UNICODE_AUTO_THRESHOLD {
            return unicode_type(text);
        }

        return Err(failure(
            "focused_input_delivery_failed",
            "paste-keycode failed and unicode-events was skipped for long browser text.",
        ));
    }

    match ax_insert(text) {
        Ok(result) => return Ok(result),
        Err(error) if error.code.as_deref() == Some("accessibility_not_trusted") => return Err(error),
        Err(_) => log("ax-value unavailable; trying paste-keycode."),
    }

    if let Ok(result) = paste(text) {
        return Ok(result);
    }
    log("paste-keycode unavailable; trying unicode-events.");

    if text.encode_utf16().count() <= FocusedInputHelperMain::UNICODE_AUTO_THRESHOLD {
        return unicode_type(text);
    }

    Err(failure(
        "focused_input_delivery_failed",
        "paste-keycode failed and unicode-events was skipped for long text.",
    ))
}

fn accessibility_trusted() -> bool {
    let options = CFDictionary::<CFString, CFBoolean>::from_slices(
        &[&*CFString::from_static_str("AXTrustedCheckOptionPrompt")],
        &[CFBoolean::new(false)],
    );
    // SAFETY: the dictionary holds the option the call documents.
    unsafe { AXIsProcessTrustedWithOptions(Some(options.as_opaque())) }
}

fn require_accessibility() -> Result<(), FocusedInputDeliveryError> {
    if accessibility_trusted() {
        return Ok(());
    }
    Err(failure(
        "accessibility_not_trusted",
        format!("Grant Accessibility permission to {}.", accessibility_permission_target_name()),
    ))
}

fn accessibility_permission_target_name() -> String {
    let bundle = standardized_file_path(&swift_compat::path_string(&main_bundle_path()));
    let bundle = Path::new(&bundle);
    if bundle.extension().is_some_and(|extension| extension == "app")
        && let Some(name) = bundle.file_stem()
    {
        return name.to_string_lossy().into_owned();
    }
    let last_component = |path: String| {
        Path::new(&path).file_name().map(|name| name.to_string_lossy().into_owned()).filter(|name| !name.is_empty())
    };
    main_executable_path()
        .and_then(last_component)
        .or_else(|| first_argument().and_then(last_component))
        .unwrap_or_else(|| FocusedInputHelperMain::HELPER_NAME.to_string())
}

fn diagnose() -> FocusedInputDeliveryResult {
    let result = FocusedInputDeliveryResult {
        accessibility_trusted: Some(accessibility_trusted()),
        pasteboard_available: Some(true),
        ..FocusedInputDeliveryResult::new(true)
    };
    if result.accessibility_trusted == Some(false) {
        return result;
    }

    let Ok(element) = focused_element() else {
        return FocusedInputDeliveryResult { focused_element_available: Some(false), ..result };
    };
    FocusedInputDeliveryResult {
        target_role: element.string(ax::ROLE),
        target_subrole: element.string(ax::SUBROLE),
        focused_element_available: Some(true),
        ax_value_readable: Some(element.string(ax::VALUE).is_some()),
        ax_value_settable: Some(element.is_settable(ax::VALUE)),
        ax_selected_text_range_readable: Some(element.selected_range().is_some()),
        ax_selected_text_range_settable: Some(element.is_settable(ax::SELECTED_TEXT_RANGE)),
        ax_selected_text_settable: Some(element.is_settable(ax::SELECTED_TEXT)),
        ..result
    }
}

/// The system-wide focused element, with the system's own timeout.
fn focused_element() -> Result<Element, FocusedInputDeliveryError> {
    Element::system_wide()
        .focused()
        .ok_or_else(|| failure("focused_element_unavailable", "Could not read the focused UI element."))
}

fn value_length(element: &Element) -> Option<usize> {
    element.string(ax::VALUE).map(|value| value.encode_utf16().count())
}

fn ax_insert(text: &str) -> Delivery {
    require_accessibility()?;
    let element = focused_element()?;
    let role = element.string(ax::ROLE);
    let subrole = element.string(ax::SUBROLE);

    // Formatting-safe caret insertion via AXSelectedText. This replaces the current
    // selection (or inserts at the caret when the selection is empty) by routing
    // through the control's insertText: implementation, so the inserted run adopts the
    // surrounding typing attributes and the rest of the document is left untouched.
    //
    // We deliberately DO NOT fall back to rewriting the whole kAXValueAttribute: for a
    // rich-text field that exposes a settable AXValue (e.g. the Outlook email compose
    // body, which reports AXTextArea), writing the entire value back as a plain String
    // flattens the whole message to plain text and wipes all formatting — fonts,
    // bold/italic, colors, signatures. Instead, when AXSelectedText is unavailable we
    // fail so auto-delivery falls through to paste-keycode / unicode typing, both of
    // which insert at the caret without destroying surrounding formatting.
    if !element.is_settable(ax::SELECTED_TEXT) {
        return Err(failure(
            "selected_text_not_settable",
            "Focused element does not support caret-safe AXSelectedText insertion.",
        ));
    }

    // Capture the value length before the insertion so we can confirm it actually
    // took effect. Some web/Electron-backed editors (notably the current Outlook
    // compose body) ACCEPT the AXSelectedText write and return success while
    // performing no insertion at all — leaving the message untouched.
    let before_count = value_length(&element);

    if !element.set_string(ax::SELECTED_TEXT, text) {
        return Err(failure("selected_text_not_settable", "Could not set AXSelectedText on the focused element."));
    }

    // Detect the silent no-op: when the value length is readable before and after
    // and an empty caret insertion left it unchanged, the control ignored the write.
    // Fail so auto-delivery falls through to a working method (paste-keycode /
    // unicode typing) instead of reporting a success that never happened. We only
    // treat an UNCHANGED length as a no-op; any length change means real text landed
    // (a replaced selection legitimately changes the length), so we never re-insert
    // and risk duplicating text.
    if !text.is_empty() && before_count.is_some() && value_length(&element) == before_count {
        return Err(failure(
            "selected_text_noop",
            "AXSelectedText insertion was accepted but did not change the field.",
        ));
    }

    Ok(FocusedInputDeliveryResult {
        target_role: role,
        target_subrole: subrole,
        ..FocusedInputDeliveryResult::success("ax-value")
    })
}

fn unicode_type(text: &str) -> Delivery {
    require_accessibility()?;
    let Some(source) = CGEventSource::new(CGEventSourceStateID::CombinedSessionState) else {
        return Err(failure("unicode_events_failed", "Could not create a keyboard event source."));
    };

    for character in text.graphemes(true) {
        let units: Vec<u16> = character.encode_utf16().collect();
        let Some((down, up)) = key_events(&source, 0) else {
            return Err(failure("unicode_events_failed", "Could not create Unicode keyboard events."));
        };
        for event in [&down, &up] {
            CGEvent::set_flags(Some(event), CGEventFlags::empty());
            // SAFETY: the pointer and the length are of the same vector.
            unsafe { CGEvent::keyboard_set_unicode_string(Some(event), units.len() as _, units.as_ptr()) };
        }
        CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&down));
        CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&up));
        thread::sleep(FocusedInputHelperMain::UNICODE_INTER_CHARACTER_DELAY);
    }

    thread::sleep(FocusedInputHelperMain::UNICODE_POST_DELIVERY_DELAY);
    Ok(FocusedInputDeliveryResult::success("unicode-events"))
}

/// A key pressed and released.
fn key_events(
    source: &CGEventSource,
    key_code: CGKeyCode,
) -> Option<(objc2_core_foundation::CFRetained<CGEvent>, objc2_core_foundation::CFRetained<CGEvent>)> {
    Some((
        CGEvent::new_keyboard_event(Some(source), key_code, true)?,
        CGEvent::new_keyboard_event(Some(source), key_code, false)?,
    ))
}

/// [`paste_with_key_code`] with Swift's default delays.
fn paste(text: &str) -> Delivery {
    paste_with_key_code(text, Duration::ZERO, FocusedInputHelperMain::PASTEBOARD_RESTORE_DELAY)
}

fn paste_with_key_code(text: &str, settle: Duration, restore_after: Duration) -> Delivery {
    require_accessibility()?;
    let pasteboard = NSPasteboard::generalPasteboard();
    let snapshot = PasteboardSnapshot::new(&pasteboard);

    pasteboard.clearContents();
    // SAFETY: a constant of AppKit.
    if !pasteboard.setString_forType(&NSString::from_str(text), unsafe { NSPasteboardTypeString }) {
        return Err(failure("pasteboard_unavailable", "Could not write focused input text to pasteboard."));
    }

    let events =
        CGEventSource::new(CGEventSourceStateID::CombinedSessionState).and_then(|source| key_events(&source, 9));
    let Some((down, up)) = events else {
        snapshot.restore(&pasteboard);
        return Err(failure("paste_keycode_failed", "Could not create Command-V keyboard events."));
    };

    if !settle.is_zero() {
        thread::sleep(settle);
    }
    CGEvent::set_flags(Some(&down), CGEventFlags::MaskCommand);
    CGEvent::set_flags(Some(&up), CGEventFlags::MaskCommand);
    CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&down));
    CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&up));

    thread::sleep(restore_after);
    let restored = snapshot.restore(&pasteboard);
    Ok(FocusedInputDeliveryResult {
        clipboard_restored: Some(restored),
        ..FocusedInputDeliveryResult::success("paste-keycode")
    })
}

fn is_browser_target(element: &Element) -> bool {
    element
        .process_identifier()
        .and_then(ax::bundle_identifier)
        .is_some_and(|identifier| FocusedInputHelperMain::is_browser_bundle_identifier(&identifier))
}

/// What a pasteboard holds: for each item its types with their data.
///
/// PORT-NOTE: the types of an item are written back in the order they had;
/// Swift keeps them in a dictionary, whose order changes from run to run.
/// `SelectedTextReader` uses this too; in Swift it has a copy of its own.
#[doc(hidden)]
pub struct PasteboardSnapshot {
    items: Vec<Vec<(String, Vec<u8>)>>,
}

impl PasteboardSnapshot {
    pub fn new(pasteboard: &NSPasteboard) -> Self {
        let items = pasteboard.pasteboardItems().map(|items| {
            items
                .iter()
                .map(|item| {
                    item.types()
                        .iter()
                        .filter_map(|kind| Some((kind.to_string(), item.dataForType(&kind)?.to_vec())))
                        .collect()
                })
                .collect()
        });
        Self { items: items.unwrap_or_default() }
    }

    pub fn restore(&self, pasteboard: &NSPasteboard) -> bool {
        pasteboard.clearContents();
        if self.items.is_empty() {
            return true;
        }
        let items: Vec<Retained<ProtocolObject<dyn NSPasteboardWriting>>> = self
            .items
            .iter()
            .map(|values| {
                let item = NSPasteboardItem::new();
                for (kind, data) in values {
                    item.setData_forType(&NSData::with_bytes(data), &NSString::from_str(kind));
                }
                ProtocolObject::from_retained(item)
            })
            .collect();
        pasteboard.writeObjects(&NSArray::from_retained_slice(&items))
    }
}
