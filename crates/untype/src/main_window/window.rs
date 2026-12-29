//! The AppKit side of the main window and of its sheets: what the Swift app gets from `NSWindow`,
//! `NSHostingView` and SwiftUI's `.toolbar`.
//!
//! PORT-NOTE: the GPUI content is transparent. What is behind it is AppKit's own: the window
//! background material of the title-bar view (tinted by the desktop picture, as in the Swift app),
//! the sidebar's `NSVisualEffectView`, the sheet material. A fixed background colour would be
//! visibly off: the captures show 241/240/239 where `windowBackgroundColor` is 236.

use gpui_kit::Window;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSAutoresizingMaskOptions,
    NSColor, NSImage, NSRectFill, NSToolbar, NSToolbarDelegate, NSToolbarDisplayMode, NSToolbarItem, NSToolbarItemIdentifier, NSView,
    NSVisualEffectBlendingMode, NSVisualEffectMaterial, NSVisualEffectState, NSVisualEffectView, NSWindow,
    NSWindowOrderingMode, NSWindowTitleVisibility, NSWindowToolbarStyle,
};
use objc2_foundation::{NSArray, NSPoint, NSRect, NSSize, NSString};

use crate::design::ns_view;
use crate::shell::ns_window;

/// The height of the title bar with its toolbar in the look of macOS 26 (`contentLayoutRect`; the
/// Swift app's, in the look before, is 38).
pub const TITLEBAR_HEIGHT: f32 = 40.0;
/// Where the sidebar button of the toolbar ends, with a gap: what stands beside it starts here when
/// the sidebar is closed.
pub(super) const AFTER_TOOLBAR: f32 = 134.0;

/// What the user pressed in the toolbar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolbarAction {
    /// The sidebar button `NavigationSplitView` puts there by itself.
    ToggleSidebar,
    /// `settingsButton` of the compact toolbar.
    Settings,
    /// "Exit Compact Mode".
    ExitCompact,
}

struct ToolbarItemSpec {
    identifier: &'static str,
    symbol: &'static str,
    help: &'static str,
    action: ToolbarAction,
}

const NORMAL_ITEMS: [ToolbarItemSpec; 1] = [ToolbarItemSpec {
    identifier: "untype.toolbar.sidebar",
    symbol: "sidebar.left",
    help: "Hide Sidebar",
    action: ToolbarAction::ToggleSidebar,
}];

const COMPACT_ITEMS: [ToolbarItemSpec; 2] = [
    ToolbarItemSpec {
        identifier: "untype.toolbar.settings",
        symbol: "gearshape",
        help: "Settings and prompts (⌘,)",
        action: ToolbarAction::Settings,
    },
    ToolbarItemSpec {
        identifier: "untype.toolbar.exitCompact",
        symbol: "rectangle.expand.vertical",
        help: "Exit Compact Mode",
        action: ToolbarAction::ExitCompact,
    },
];

fn spec(identifier: &str) -> Option<&'static ToolbarItemSpec> {
    static_items().find(|item| item.identifier == identifier)
}

fn static_items() -> impl Iterator<Item = &'static ToolbarItemSpec> {
    const NORMAL: &[ToolbarItemSpec] = &NORMAL_ITEMS;
    const COMPACT: &[ToolbarItemSpec] = &COMPACT_ITEMS;
    NORMAL.iter().chain(COMPACT)
}

fn identifiers(compact: bool) -> Vec<&'static str> {
    if compact { COMPACT_ITEMS.iter().map(|item| item.identifier).collect() } else { NORMAL_ITEMS.iter().map(|item| item.identifier).collect() }
}

struct ToolbarIvars {
    compact: std::cell::Cell<bool>,
    send: Box<dyn Fn(ToolbarAction)>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "UntypeMainToolbar"]
    #[ivars = ToolbarIvars]
    struct ToolbarDelegate;

    unsafe impl NSObjectProtocol for ToolbarDelegate {}

    unsafe impl NSToolbarDelegate for ToolbarDelegate {
        #[unsafe(method_id(toolbar:itemForItemIdentifier:willBeInsertedIntoToolbar:))]
        fn item(&self, _toolbar: &NSToolbar, identifier: &NSToolbarItemIdentifier, _inserted: bool) -> Option<Retained<NSToolbarItem>> {
            self.make_item(identifier)
        }

        #[unsafe(method_id(toolbarDefaultItemIdentifiers:))]
        fn default_items(&self, _toolbar: &NSToolbar) -> Retained<NSArray<NSToolbarItemIdentifier>> {
            let names: Vec<_> = identifiers(self.ivars().compact.get()).into_iter().map(NSString::from_str).collect();
            NSArray::from_retained_slice(&names)
        }

        #[unsafe(method_id(toolbarAllowedItemIdentifiers:))]
        fn allowed_items(&self, _toolbar: &NSToolbar) -> Retained<NSArray<NSToolbarItemIdentifier>> {
            let names: Vec<_> = static_items().map(|item| NSString::from_str(item.identifier)).collect();
            NSArray::from_retained_slice(&names)
        }
    }

    impl ToolbarDelegate {
        #[unsafe(method(toolbarItemPressed:))]
        fn pressed(&self, sender: &NSToolbarItem) {
            if let Some(spec) = spec(&sender.itemIdentifier().to_string()) {
                (self.ivars().send)(spec.action);
            }
        }
    }
);

impl ToolbarDelegate {
    fn make_item(&self, identifier: &NSToolbarItemIdentifier) -> Option<Retained<NSToolbarItem>> {
        let spec = spec(&identifier.to_string())?;
        let item = NSToolbarItem::initWithItemIdentifier(NSToolbarItem::alloc(self.mtm()), identifier);
        // PORT-NOTE: the compact toolbar's icons are pale in the Swift app; on the glass of macOS 26
        // that reads as "not available", so they have the toolbar's own colour.
        let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(&NSString::from_str(spec.symbol), None);
        item.setImage(image.as_deref());
        item.setBordered(true);
        item.setToolTip(Some(&NSString::from_str(spec.help)));
        unsafe {
            item.setTarget(Some(self as &AnyObject));
            item.setAction(Some(sel!(toolbarItemPressed:)));
        }
        Some(item)
    }
}

/// An `NSVisualEffectView` behind the GPUI view, over the whole content or a part of it.
fn effect_view(
    material: NSVisualEffectMaterial,
    blending: NSVisualEffectBlendingMode,
    state: NSVisualEffectState,
    frame: NSRect,
    mtm: MainThreadMarker,
) -> Retained<NSVisualEffectView> {
    let effect = NSVisualEffectView::initWithFrame(NSVisualEffectView::alloc(mtm), frame);
    effect.setMaterial(material);
    effect.setBlendingMode(blending);
    effect.setState(state);
    effect
}

/// `.preferredColorScheme` (3758-3764): light, dark, or the system's for anything else.
pub(super) fn apply_color_scheme(window: &NSWindow, appearance: &str) {
    let name = match appearance {
        "light" => Some(unsafe { NSAppearanceNameAqua }),
        "dark" => Some(unsafe { NSAppearanceNameDarkAqua }),
        _ => None,
    };
    let current = window.appearance().map(|current| current.name().to_string());
    if current != name.map(|name| name.to_string()) {
        window.setAppearance(name.and_then(NSAppearance::appearanceNamed).as_deref());
    }
}

/// The AppKit parts of the main window, kept by its root view.
pub(super) struct WindowChrome {
    window: Retained<NSWindow>,
    content: Retained<NSView>,
    toolbar: Retained<NSToolbar>,
    delegate: Retained<ToolbarDelegate>,
    sidebar: Retained<NSVisualEffectView>,
    sidebar_width: std::cell::Cell<f32>,
}

impl WindowChrome {
    /// Sets up the window GPUI opened as the Swift app delegate does (89-113), with the toolbar
    /// that SwiftUI adds. `send` gets the toolbar's actions (from inside AppKit's event handling).
    pub(super) fn install(window: &Window, compact: bool, send: impl Fn(ToolbarAction) + 'static) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let ns_window = ns_window(window)?;
        let content = ns_view(window).and_then(|view| unsafe { view.superview() })?;
        // GPUI leaves the window clear and not opaque; the window itself is an ordinary one.
        ns_window.setOpaque(true);
        ns_window.setBackgroundColor(Some(&NSColor::windowBackgroundColor()));
        ns_window.setTitle(&NSString::from_str("untype"));
        ns_window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
        ns_window.setTitlebarAppearsTransparent(true);

        let delegate = ToolbarDelegate::alloc(mtm).set_ivars(ToolbarIvars { compact: std::cell::Cell::new(compact), send: Box::new(send) });
        let delegate: Retained<ToolbarDelegate> = unsafe { msg_send![super(delegate), init] };
        let toolbar = NSToolbar::initWithIdentifier(NSToolbar::alloc(mtm), &NSString::from_str("untype.main"));
        toolbar.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        toolbar.setAllowsUserCustomization(false);
        toolbar.setDisplayMode(NSToolbarDisplayMode::IconOnly);
        ns_window.setToolbarStyle(NSWindowToolbarStyle::UnifiedCompact);
        ns_window.setToolbar(Some(&toolbar));

        // The sidebar column: material `sidebar`, blended with what is behind the window.
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(220.0, content.bounds().size.height));
        let sidebar = effect_view(
            NSVisualEffectMaterial::Sidebar,
            NSVisualEffectBlendingMode::BehindWindow,
            NSVisualEffectState::FollowsWindowActiveState,
            frame,
            mtm,
        );
        sidebar.setAutoresizingMask(NSAutoresizingMaskOptions::ViewHeightSizable);
        sidebar.setHidden(true);
        content.addSubview_positioned_relativeTo(&sidebar, NSWindowOrderingMode::Below, None);
        Some(WindowChrome { window: ns_window, content, toolbar, delegate, sidebar, sidebar_width: std::cell::Cell::new(-1.0) })
    }

    pub(super) fn window(&self) -> &NSWindow {
        &self.window
    }

    /// Shows the sidebar's material `width` points wide (0: none).
    pub(super) fn set_sidebar_width(&self, width: f32) {
        if self.sidebar_width.replace(width) == width {
            return;
        }
        self.sidebar.setHidden(width <= 0.0);
        self.sidebar.setFrame(NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(width.max(0.0) as f64, self.content.bounds().size.height),
        ));
    }

    /// `compactToolbarContent` or the toolbar of the normal layout.
    pub(super) fn set_compact(&self, compact: bool) {
        if self.delegate.ivars().compact.replace(compact) == compact {
            return;
        }
        while self.toolbar.items().count() > 0 {
            self.toolbar.removeItemAtIndex(0);
        }
        for (index, identifier) in identifiers(compact).into_iter().enumerate() {
            self.toolbar.insertItemWithItemIdentifier_atIndex(&NSString::from_str(identifier), index as isize);
        }
    }

    /// The tool tip AppKit gives the sidebar button.
    pub(super) fn set_sidebar_expanded(&self, expanded: bool) {
        let help = NSString::from_str(if expanded { "Hide Sidebar" } else { "Show Sidebar" });
        for item in self.toolbar.items().iter() {
            if item.itemIdentifier().to_string() == NORMAL_ITEMS[0].identifier {
                item.setToolTip(Some(&help));
            }
        }
    }
}

/// What `.regularMaterial` makes of the sheet material: 255 becomes 237/235/235 in light, 40/38/37
/// becomes 48/44/42 in dark (captures).
fn regular_material_on_sheet(dark: bool) -> Retained<NSColor> {
    let (red, green, blue, alpha) = if dark { (1.0, 0.8, 0.7, 0.036) } else { (0.12, 0.0, 0.0, 0.08) };
    NSColor::colorWithSRGBRed_green_blue_alpha(red, green, blue, alpha)
}

define_class!(
    /// A view of one translucent colour, following the window's appearance.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "UntypeSheetTint"]
    struct SheetTint;

    impl SheetTint {
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, dirty: NSRect) {
            let dark = self.effectiveAppearance().name().to_string().contains("Dark");
            regular_material_on_sheet(dark).setFill();
            NSRectFill(dirty);
        }
    }
);

/// The background of a sheet: `.background(.regularMaterial)` on the sheet material of its window
/// (view dump: material 11, behind the window, always active).
pub(super) fn install_sheet_material(window: &Window) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let Some(content) = ns_view(window).and_then(|view| unsafe { view.superview() }) else { return };
    let effect = effect_view(
        NSVisualEffectMaterial::Sheet,
        NSVisualEffectBlendingMode::BehindWindow,
        NSVisualEffectState::Active,
        content.bounds(),
        mtm,
    );
    effect.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable);
    let tint: Retained<SheetTint> = unsafe { msg_send![SheetTint::alloc(mtm), initWithFrame: content.bounds()] };
    tint.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable);
    content.addSubview_positioned_relativeTo(&tint, NSWindowOrderingMode::Below, None);
    content.addSubview_positioned_relativeTo(&effect, NSWindowOrderingMode::Below, None);
}
