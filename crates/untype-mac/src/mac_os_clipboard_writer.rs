//! Port of Sources/UntypeMac/MacOSClipboardWriter.swift

use std::sync::Arc;

use objc2::rc::autoreleasepool;
use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
use objc2_foundation::NSString;

use crate::focused_input_delivery::FocusedInputDeliveryError;

/// What writes the text; the system pasteboard unless a test gives another.
pub type ClipboardStringWriter = Arc<dyn Fn(&str) -> anyhow::Result<()> + Send + Sync>;

#[derive(Clone)]
pub struct MacOSClipboardWriter {
    write_string: ClipboardStringWriter,
}

impl Default for MacOSClipboardWriter {
    /// Swift `MacOSClipboardWriter()`.
    fn default() -> Self {
        Self::new(Arc::new(|text| Ok(Self::write_to_system_pasteboard(text)?)))
    }
}

impl MacOSClipboardWriter {
    pub fn new(write_string: ClipboardStringWriter) -> Self {
        Self { write_string }
    }

    pub async fn copy(&self, text: &str) -> anyhow::Result<()> {
        (self.write_string)(text)
    }

    pub fn write_to_system_pasteboard(text: &str) -> Result<(), FocusedInputDeliveryError> {
        autoreleasepool(|_| {
            let pasteboard = NSPasteboard::generalPasteboard();
            pasteboard.clearContents();
            // SAFETY: a constant of AppKit.
            if !pasteboard.setString_forType(&NSString::from_str(text), unsafe { NSPasteboardTypeString }) {
                return Err(FocusedInputDeliveryError {
                    code: Some("clipboard_unavailable".to_string()),
                    ..FocusedInputDeliveryError::new("Could not write text to the macOS pasteboard.")
                });
            }
            Ok(())
        })
    }
}
