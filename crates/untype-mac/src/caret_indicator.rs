//! Port of Sources/UntypeMac/CaretIndicator.swift
//!
// PORT-NOTE: CaretIndicatorController and CaretIndicatorView are in the app crate

use libc::pid_t;
use objc2_core_foundation::{CGFloat, CGPoint, CGRect, CGSize};
use untype_core::swift_compat;

use ax::Element;

/// The Accessibility, AppKit and Core Foundation calls the modules of the
/// text group share. In Swift every file has private copies of them.
pub(crate) mod ax {
    use std::ffi::c_void;
    use std::ops::Deref;
    use std::ptr::{self, NonNull};

    use libc::pid_t;
    use objc2::rc::autoreleasepool;
    use objc2_app_kit::{NSRunningApplication, NSWorkspace};
    use objc2_application_services::{AXError, AXUIElement, AXValue, AXValueType};
    use objc2_core_foundation::{CFArray, CFEqual, CFRange, CFRetained, CFString, CFType, CGPoint, CGRect};
    use objc2_foundation::NSString;

    pub const ROLE: &str = "AXRole";
    pub const SUBROLE: &str = "AXSubrole";
    pub const VALUE: &str = "AXValue";
    pub const SELECTED_TEXT: &str = "AXSelectedText";
    pub const SELECTED_TEXT_RANGE: &str = "AXSelectedTextRange";
    pub const FOCUSED_UI_ELEMENT: &str = "AXFocusedUIElement";
    pub const FOCUSED_WINDOW: &str = "AXFocusedWindow";
    pub const MAIN_WINDOW: &str = "AXMainWindow";
    pub const WINDOWS: &str = "AXWindows";
    pub const CHILDREN: &str = "AXChildren";
    pub const POSITION: &str = "AXPosition";
    pub const STRING_FOR_RANGE: &str = "AXStringForRange";
    pub const BOUNDS_FOR_RANGE: &str = "AXBoundsForRange";
    pub const SECURE_TEXT_FIELD_SUBROLE: &str = "AXSecureTextField";
    pub const TEXT_AREA_ROLE: &str = "AXTextArea";

    /// An `AXUIElement` that may go from one thread to another.
    #[derive(Clone, Debug)]
    pub struct Element(CFRetained<AXUIElement>);

    // SAFETY: an AXUIElement is an immutable reference to an element of
    // another process (its process and a token); the calls on it are messages
    // to that process and are made from any thread. The Swift code shares it
    // across threads in the same way (`@unchecked Sendable`).
    unsafe impl Send for Element {}
    unsafe impl Sync for Element {}

    impl Deref for Element {
        type Target = AXUIElement;

        fn deref(&self) -> &AXUIElement {
            &self.0
        }
    }

    impl Element {
        /// `AXUIElementCreateSystemWide()`.
        pub fn system_wide() -> Self {
            // SAFETY: takes nothing and gives an owned element.
            Self(unsafe { AXUIElement::new_system_wide() })
        }

        /// `AXUIElementCreateApplication(pid)`.
        pub fn application(pid: pid_t) -> Self {
            // SAFETY: any process identifier is accepted.
            Self(unsafe { AXUIElement::new_application(pid) })
        }

        /// The element in `value`, when it is one.
        pub fn from_value(value: CFRetained<CFType>) -> Option<Self> {
            value.downcast::<AXUIElement>().ok().map(Self)
        }

        /// `AXUIElementSetMessagingTimeout`.
        pub fn set_timeout(&self, seconds: f32) {
            // SAFETY: a plain value on a valid element.
            let _ = unsafe { self.set_messaging_timeout(seconds) };
        }

        /// `AXUIElementGetPid`.
        pub fn process_identifier(&self) -> Option<pid_t> {
            let mut pid: pid_t = 0;
            // SAFETY: the pointer is valid for the call.
            let error = unsafe { self.pid(NonNull::from(&mut pid)) };
            (error == AXError::Success).then_some(pid)
        }

        /// `AXUIElementCopyAttributeValue`.
        pub fn attribute(&self, name: &str) -> Option<CFRetained<CFType>> {
            let mut value: *const CFType = ptr::null();
            // SAFETY: the pointer is valid for the call; what is put there is
            // owned by the caller.
            unsafe {
                let error = self.copy_attribute_value(&CFString::from_str(name), NonNull::from(&mut value));
                retained(error, value)
            }
        }

        /// An attribute `as? String`.
        pub fn string(&self, name: &str) -> Option<String> {
            string_value(&*self.attribute(name)?)
        }

        /// An attribute that is a list of elements (`as? [AXUIElement]`).
        pub fn elements(&self, name: &str) -> Option<Vec<Element>> {
            let array = self.attribute(name)?.downcast::<CFArray>().ok()?;
            // SAFETY: the values of an Accessibility array are CF objects.
            let array = unsafe { array.cast_unchecked::<CFType>() };
            array.iter().map(Element::from_value).collect()
        }

        /// `AXUIElementIsAttributeSettable`, with every error as false.
        pub fn is_settable(&self, name: &str) -> bool {
            let mut settable: u8 = 0;
            // SAFETY: the pointer is valid for the call.
            let error =
                unsafe { self.is_attribute_settable(&CFString::from_str(name), NonNull::from(&mut settable)) };
            error == AXError::Success && settable != 0
        }

        /// `AXUIElementSetAttributeValue` with a string.
        pub fn set_string(&self, name: &str, value: &str) -> bool {
            // SAFETY: text attributes take a CFString.
            let error = unsafe { self.set_attribute_value(&CFString::from_str(name), &CFString::from_str(value)) };
            error == AXError::Success
        }

        /// `kAXSelectedTextRangeAttribute`; None when it is not a range.
        pub fn selected_range(&self) -> Option<CFRange> {
            range_of_value(&*self.attribute(SELECTED_TEXT_RANGE)?)
        }

        /// Sets `kAXSelectedTextRangeAttribute`.
        pub fn set_selected_range(&self, range: CFRange) -> bool {
            let Some(value) = range_value(range) else {
                return false;
            };
            // SAFETY: the attribute takes an AXValue that holds a range.
            let error = unsafe { self.set_attribute_value(&CFString::from_str(SELECTED_TEXT_RANGE), &value) };
            error == AXError::Success
        }

        /// `kAXPositionAttribute`.
        pub fn position(&self) -> Option<CGPoint> {
            let value = self.attribute(POSITION)?;
            let mut point = CGPoint::ZERO;
            // SAFETY: the pointer is to a CGPoint, the type asked for.
            unsafe { read(&value, AXValueType::CGPoint, NonNull::from(&mut point).cast()) }.then_some(point)
        }

        /// The focused control this element (the system or an app) reports.
        pub fn focused(&self) -> Option<Element> {
            Element::from_value(self.attribute(FOCUSED_UI_ELEMENT)?)
        }

        /// `kAXStringForRangeParameterizedAttribute`.
        pub fn string_for_range(&self, location: i64, length: i64) -> Option<String> {
            string_value(&*self.for_range(STRING_FOR_RANGE, location, length)?)
        }

        /// `kAXBoundsForRangeParameterizedAttribute`.
        pub fn bounds_for_range(&self, location: i64, length: i64) -> Option<CGRect> {
            let value = self.for_range(BOUNDS_FOR_RANGE, location, length)?;
            let mut rect = CGRect::ZERO;
            // SAFETY: the pointer is to a CGRect, the type asked for.
            unsafe { read(&value, AXValueType::CGRect, NonNull::from(&mut rect).cast()) }.then_some(rect)
        }

        fn for_range(&self, name: &str, location: i64, length: i64) -> Option<CFRetained<CFType>> {
            let range = range_value(CFRange { location: location as isize, length: length as isize })?;
            let mut result: *const CFType = ptr::null();
            // SAFETY: the parameter is an AXValue that holds a range, as both
            // attributes want it; the result is owned by the caller.
            unsafe {
                let error = self.copy_parameterized_attribute_value(
                    &CFString::from_str(name),
                    &range,
                    NonNull::from(&mut result),
                );
                retained(error, result)
            }
        }

        /// `CFEqual`.
        pub fn is_same(&self, other: &Element) -> bool {
            let (this, other): (&AXUIElement, &AXUIElement) = (self, other);
            CFEqual(Some(this), Some(other))
        }
    }

    /// # Safety
    /// `value` is null or an object this code owns.
    unsafe fn retained(error: AXError, value: *const CFType) -> Option<CFRetained<CFType>> {
        // SAFETY: see above; taken over also after an error, so that nothing leaks.
        let value = NonNull::new(value.cast_mut()).map(|value| unsafe { CFRetained::from_raw(value) });
        value.filter(|_| error == AXError::Success)
    }

    fn range_value(mut range: CFRange) -> Option<CFRetained<AXValue>> {
        // SAFETY: the pointer is to a CFRange, the type named.
        unsafe { AXValue::new(AXValueType::CFRange, NonNull::from(&mut range).cast()) }
    }

    fn range_of_value(value: &CFType) -> Option<CFRange> {
        let mut range = CFRange { location: 0, length: 0 };
        // SAFETY: the pointer is to a CFRange, the type asked for.
        unsafe { read(value, AXValueType::CFRange, NonNull::from(&mut range).cast()) }.then_some(range)
    }

    /// # Safety
    /// `into` points to a value of the type `kind` names.
    unsafe fn read(value: &CFType, kind: AXValueType, into: NonNull<c_void>) -> bool {
        // SAFETY: AXValueGetValue writes only when the value is of `kind`.
        value.downcast_ref::<AXValue>().is_some_and(|value| unsafe { value.value(kind, into) })
    }

    /// `value as? String`. A half of a surrogate pair becomes U+FFFD, one
    /// UTF-16 unit like itself, so that lengths and offsets stay.
    fn string_value(value: &CFType) -> Option<String> {
        value.downcast_ref::<CFString>().map(CFString::to_string)
    }

    /// An `NSString` as a Rust string, by the same rule.
    pub fn string_from_ns(string: &NSString) -> String {
        // SAFETY: NSString and CFString are toll-free bridged.
        unsafe { &*ptr::from_ref(string).cast::<CFString>() }.to_string()
    }

    /// `NSWorkspace.shared.frontmostApplication?.processIdentifier`.
    pub fn frontmost_pid() -> Option<pid_t> {
        autoreleasepool(|_| NSWorkspace::sharedWorkspace().frontmostApplication().map(|app| app.processIdentifier()))
    }

    /// `NSWorkspace.shared.frontmostApplication?.bundleIdentifier`.
    pub fn frontmost_bundle_identifier() -> Option<String> {
        autoreleasepool(|_| {
            NSWorkspace::sharedWorkspace()
                .frontmostApplication()
                .and_then(|app| app.bundleIdentifier())
                .map(|identifier| identifier.to_string())
        })
    }

    /// `NSRunningApplication(processIdentifier: pid)?.bundleIdentifier`.
    pub fn bundle_identifier(pid: pid_t) -> Option<String> {
        autoreleasepool(|_| {
            NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
                .and_then(|app| app.bundleIdentifier())
                .map(|identifier| identifier.to_string())
        })
    }
}

/// Finds the text caret of the focused control through Accessibility.
/// No dependencies on the rest of untype; safe to call off the main thread.
pub enum CaretLocator {}

impl CaretLocator {
    /// Seconds an unresponsive app may hold up one Accessibility call.
    const MESSAGING_TIMEOUT: f32 = 0.25;

    /// The caret (end of the selection) of the system-wide focused control, in
    /// Accessibility screen coordinates (origin top-left of the primary
    /// display). None when the control does not report one, or belongs to
    /// `excluding_pid`.
    pub fn caret_rect(excluding_pid: Option<pid_t>) -> Option<CGRect> {
        let element = Self::focused_element()?;
        element.set_timeout(Self::MESSAGING_TIMEOUT);
        if excluding_pid.is_some() && element.process_identifier() == excluding_pid {
            return None;
        }
        Self::caret_rect_of(&element)
    }

    /// The caret (end of the selection) of `element`.
    ///
    /// The rectangle of an empty range is not trusted first: AppKit text
    /// views report it one line too high. The characters around the caret
    /// give the place instead; the empty range is the last resort (an empty
    /// field).
    fn caret_rect_of(element: &Element) -> Option<CGRect> {
        let selection = element.selected_range()?;
        let caret = selection.location.saturating_add(selection.length) as i64;
        let empty = element.bounds_for_range(caret, 0).filter(|rect| Self::is_usable(*rect));
        // The character after the caret: its leading edge.
        if let Some(next) = element.bounds_for_range(caret, 1).filter(|rect| Self::is_usable(*rect)) {
            return Some(rect(min_x(next), min_y(next), 1.0, height(next)));
        }
        // End of the text: the character before the caret. After a line
        // break the caret is at the start of the line under it.
        if caret > 0
            && let Some(previous) = element.bounds_for_range(caret - 1, 1).filter(|rect| Self::is_usable(*rect))
        {
            let before = element.string_for_range(caret - 1, 1);
            if before.as_deref().and_then(swift_compat::last).is_some_and(is_newline) {
                let x = empty
                    .map(min_x)
                    .or_else(|| element.position().map(|origin| origin.x))
                    .unwrap_or_else(|| min_x(previous));
                return Some(rect(x, max_y(previous), 1.0, height(previous)));
            }
            return Some(rect(max_x(previous), min_y(previous), 1.0, height(previous)));
        }
        let mut found = empty?;
        // An empty field: only the empty range is left. Above the control's
        // own top it is the one-line-too-high answer.
        if let Some(top) = element.position().map(|origin| origin.y)
            && min_y(found) < top - 1.0
        {
            found.origin.y += height(found);
        }
        Some(rect(min_x(found), min_y(found), 1.0, height(found)))
    }

    /// The focused control: asked system-wide, then of the app in front
    /// (the system-wide query fails with "cannot complete" at times).
    pub(crate) fn focused_element() -> Option<Element> {
        let system = Element::system_wide();
        system.set_timeout(Self::MESSAGING_TIMEOUT);
        if let Some(element) = system.focused() {
            return Some(element);
        }
        let application = Element::application(ax::frontmost_pid()?);
        application.set_timeout(Self::MESSAGING_TIMEOUT);
        application.focused()
    }

    /// Some controls answer with an empty or absurd rectangle instead of an
    /// error.
    #[doc(hidden)]
    pub fn is_usable(rect: CGRect) -> bool {
        height(rect) >= 4.0
            && height(rect) <= 400.0
            && rect.origin.x.is_finite()
            && rect.origin.y.is_finite()
            && !(rect.origin.x == 0.0 && rect.origin.y == 0.0 && rect.size.width == 0.0)
    }
}

/// Swift `Character.isNewline`.
pub(crate) fn is_newline(character: &str) -> bool {
    character.chars().next().is_some_and(swift_compat::is_newline_scalar)
}

// `CGRect.minX` and the others, which take a negative size as it is meant.

fn rect(x: CGFloat, y: CGFloat, width: CGFloat, height: CGFloat) -> CGRect {
    CGRect { origin: CGPoint { x, y }, size: CGSize { width, height } }
}

fn min_x(rect: CGRect) -> CGFloat {
    rect.origin.x + rect.size.width.min(0.0)
}

fn max_x(rect: CGRect) -> CGFloat {
    rect.origin.x + rect.size.width.max(0.0)
}

fn min_y(rect: CGRect) -> CGFloat {
    rect.origin.y + rect.size.height.min(0.0)
}

fn max_y(rect: CGRect) -> CGFloat {
    rect.origin.y + rect.size.height.max(0.0)
}

fn height(rect: CGRect) -> CGFloat {
    rect.size.height.abs()
}

/// Where the caret indicator goes for a caret rectangle.
pub enum CaretIndicatorLayout {}

impl CaretIndicatorLayout {
    pub const SIZE: CGSize = CGSize { width: 44.0, height: 14.0 };
    pub const GAP: CGFloat = 3.0;

    /// The indicator's frame in AppKit screen coordinates (origin
    /// bottom-left): under the caret, left-aligned with it; above the caret
    /// when there is no room under it; kept inside the screen. None when the
    /// caret is on no screen.
    ///
    /// - `caret`: the caret in Accessibility coordinates (origin top-left).
    /// - `primary_height`: height of the primary display.
    /// - `screens`: visible frames of the screens, in AppKit coordinates.
    pub fn frame(caret: CGRect, primary_height: CGFloat, screens: &[CGRect]) -> Option<CGRect> {
        let caret_bottom = primary_height - max_y(caret);
        let caret_top = primary_height - min_y(caret);
        let anchor = CGPoint { x: min_x(caret), y: (caret_bottom + caret_top) / 2.0 };
        // `insetBy(dx: -1, dy: -1).contains(anchor)`.
        let screen = *screens.iter().find(|screen| {
            anchor.x >= min_x(**screen) - 1.0
                && anchor.x < max_x(**screen) + 1.0
                && anchor.y >= min_y(**screen) - 1.0
                && anchor.y < max_y(**screen) + 1.0
        })?;
        let mut y = caret_bottom - Self::GAP - Self::SIZE.height;
        if y < min_y(screen) {
            y = caret_top + Self::GAP;
        }
        let x = min_x(caret).max(min_x(screen)).min(max_x(screen) - Self::SIZE.width);
        Some(CGRect { origin: CGPoint { x, y }, size: Self::SIZE })
    }
}
