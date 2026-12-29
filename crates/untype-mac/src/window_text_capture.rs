//! Port of Sources/UntypeMac/WindowTextCapture.swift
//!
//! The captured text, which `untype_turn_context` holds, is always here; what
//! captures it is behind the feature `text`.

#[cfg(feature = "text")]
pub use text::*;

/// The text of the active app's window (the Window text operator),
/// including what is scrolled out of view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowText {
    pub text: String,
    /// The app the window belongs to, named in the prompt.
    pub app_name: String,
    /// Whether the window held more text than `WindowTextCollector.maxCharacters`.
    pub truncated: bool,
}

impl WindowText {
    /// The Swift initializer with `truncated` at its default, false.
    pub fn new(text: impl Into<String>, app_name: impl Into<String>) -> Self {
        Self { text: text.into(), app_name: app_name.into(), truncated: false }
    }

    pub fn with_truncated(mut self, truncated: bool) -> Self {
        self.truncated = truncated;
        self
    }
}

#[cfg(feature = "text")]
mod text {
    use std::time::{Duration, Instant};

    use libc::pid_t;
    use objc2_application_services::AXIsProcessTrusted;
    use untype_core::settings_deep_links::UntypeSettingsDeepLink;
    use untype_core::swift_compat;

    use super::WindowText;
    use crate::caret_indicator::ax::{self, Element};
    use crate::terminal_prompt::TerminalPromptParser;

    /// One element of a window's Accessibility tree, as far as the text
    /// collection needs it.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct WindowTextNode {
        pub role: String,
        pub subrole: Option<String>,
        pub value: Option<String>,
        pub children: Vec<WindowTextNode>,
    }

    /// Turns a window's Accessibility tree into its text: the values of its
    /// text elements in reading order, one per line. Pure.
    pub enum WindowTextCollector {}

    /// The lines collected so far, and whether the limit was reached.
    #[derive(Default)]
    struct Lines {
        lines: Vec<String>,
        count: usize,
        truncated: bool,
    }

    impl WindowTextCollector {
        /// Longest text sent (characters); the rest of the window is dropped.
        pub const MAX_CHARACTERS: usize = 30_000;

        /// Roles whose value is text shown in the window.
        const TEXT_ROLES: [&'static str; 5] =
            ["AXStaticText", "AXTextArea", "AXTextField", "AXComboBox", "AXHeading"];
        /// Subtrees that are chrome, not content.
        const SKIPPED_ROLES: [&'static str; 4] = ["AXMenuBar", "AXMenu", "AXToolbar", "AXScrollBar"];

        /// The text and whether it was cut at [`Self::MAX_CHARACTERS`].
        pub fn text(root: &WindowTextNode) -> (String, bool) {
            Self::text_with(root, Self::MAX_CHARACTERS)
        }

        pub fn text_with(root: &WindowTextNode, max_characters: usize) -> (String, bool) {
            let mut lines = Lines::default();
            collect(root, &mut lines, max_characters);
            (lines.lines.join("\n"), lines.truncated)
        }

        /// Whether the collection goes into `role`'s children.
        #[doc(hidden)]
        pub fn descends(role: &str, subrole: Option<&str>, has_text: bool) -> bool {
            if Self::SKIPPED_ROLES.contains(&role) || subrole == Some(ax::SECURE_TEXT_FIELD_SUBROLE) {
                return false;
            }
            // A text element's children repeat its value (web views).
            !(has_text && Self::TEXT_ROLES.contains(&role))
        }

        /// The text `role` contributes itself, cleaned; None for none.
        #[doc(hidden)]
        pub fn own_text(role: &str, subrole: Option<&str>, value: Option<&str>) -> Option<String> {
            if !Self::TEXT_ROLES.contains(&role) || subrole == Some(ax::SECURE_TEXT_FIELD_SUBROLE) {
                return None;
            }
            // A terminal's empty cells come as U+0000 (see
            // `TerminalPromptParser::spaces_for_empty_cells`): spaces, not glue.
            let cleaned = TerminalPromptParser::spaces_for_empty_cells(value?);
            let cleaned = swift_compat::replacing_occurrences(&cleaned, "\u{FFFC}", "");
            let cleaned = swift_compat::trim_whitespaces_and_newlines(&cleaned);
            (!cleaned.is_empty()).then(|| cleaned.to_string())
        }
    }

    impl Lines {
        /// Adds `piece` unless it repeats the previous line; false once the
        /// limit is reached.
        fn append(&mut self, piece: String, limit: usize) -> bool {
            if self.lines.last().is_some_and(|last| swift_compat::strings_equal(last, &piece)) {
                return true;
            }
            // `count` may be one over the limit (the line break counts).
            let room = limit.saturating_sub(self.count);
            if room == 0 {
                self.truncated = true;
                return false;
            }
            let size = swift_compat::count(&piece);
            if size > room {
                self.lines.push(swift_compat::prefix(&piece, room).to_string());
                self.count = limit;
                self.truncated = true;
                return false;
            }
            self.lines.push(piece);
            self.count += size + 1;
            true
        }
    }

    fn collect(node: &WindowTextNode, lines: &mut Lines, limit: usize) {
        if lines.truncated {
            return;
        }
        let own = WindowTextCollector::own_text(&node.role, node.subrole.as_deref(), node.value.as_deref());
        let has_text = own.is_some();
        if own.is_some_and(|own| !lines.append(own, limit)) {
            return;
        }
        if !WindowTextCollector::descends(&node.role, node.subrole.as_deref(), has_text) {
            return;
        }
        for child in &node.children {
            collect(child, lines, limit);
        }
    }

    #[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
    #[error("{message}")]
    pub struct WindowTextError {
        pub message: String,
    }

    impl WindowTextError {
        pub fn new(message: impl Into<String>) -> Self {
            Self { message: message.into() }
        }
    }

    /// Reads the text of an app's front window through Accessibility. Read
    /// only; safe off the main thread. Needs the Accessibility permission.
    pub enum WindowTextCapture {}

    impl WindowTextCapture {
        /// Elements visited at most, and seconds spent at most, in one window.
        const MAX_ELEMENTS: usize = 20_000;
        const TIME_BUDGET: Duration = Duration::from_secs(2);
        const MAX_DEPTH: usize = 80;

        /// Blocks for as long as the app takes to answer (about 2 seconds at
        /// most): call it on a thread that may wait.
        pub fn capture(pid: pid_t, app_name: &str) -> Result<WindowText, WindowTextError> {
            // SAFETY: only reads the state of the permission.
            if !unsafe { AXIsProcessTrusted() } {
                return Err(WindowTextError::new(format!(
                    "Accessibility permission is missing: allow untype in System Settings → Privacy & Security → {}.",
                    UntypeSettingsDeepLink::accessibility_pane_name()
                )));
            }
            let application = Element::application(pid);
            application.set_timeout(0.5);
            let Some(window) = front_window(&application) else {
                return Err(WindowTextError::new(format!("{app_name} has no window to read.")));
            };
            let mut walk = Walk { lines: Lines::default(), visited: 0, deadline: Instant::now() + Self::TIME_BUDGET };
            walk.visit(&window, 0);
            let text = walk.lines.lines.join("\n");
            if text.is_empty() {
                return Err(WindowTextError::new(format!(
                    "The window of {app_name} reports no text through Accessibility."
                )));
            }
            Ok(WindowText::new(text, app_name).with_truncated(walk.lines.truncated))
        }
    }

    fn front_window(application: &Element) -> Option<Element> {
        for name in [ax::FOCUSED_WINDOW, ax::MAIN_WINDOW] {
            if let Some(window) = application.attribute(name).and_then(Element::from_value) {
                return Some(window);
            }
        }
        application.elements(ax::WINDOWS)?.into_iter().next()
    }

    struct Walk {
        lines: Lines,
        visited: usize,
        deadline: Instant,
    }

    impl Walk {
        fn visit(&mut self, element: &Element, depth: usize) {
            if self.lines.truncated {
                return;
            }
            self.visited += 1;
            if self.visited > WindowTextCapture::MAX_ELEMENTS
                || depth > WindowTextCapture::MAX_DEPTH
                || Instant::now() >= self.deadline
            {
                self.lines.truncated = true;
                return;
            }
            let role = element.string(ax::ROLE).unwrap_or_default();
            let subrole = element.string(ax::SUBROLE);
            let value = if WindowTextCollector::TEXT_ROLES.contains(&role.as_str()) {
                element.string(ax::VALUE)
            } else {
                None
            };
            let own = WindowTextCollector::own_text(&role, subrole.as_deref(), value.as_deref());
            let has_text = own.is_some();
            if own.is_some_and(|own| !self.lines.append(own, WindowTextCollector::MAX_CHARACTERS)) {
                return;
            }
            if !WindowTextCollector::descends(&role, subrole.as_deref(), has_text) {
                return;
            }
            for child in element.elements(ax::CHILDREN).unwrap_or_default() {
                self.visit(&child, depth + 1);
            }
        }
    }
}
