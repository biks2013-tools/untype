//! Port of Sources/UntypeMac/NativeUntypeUILauncher.swift — `UntypeAppDelegate.configureApplicationMenu`
//! (285–338): the application's menu bar as an `NSMenu`. Its contents are
//! `untype_mac::untype_overlay_controller::main_menu`.
//!
//! PORT-NOTE: the lines of the Edit menu go to what has the keyboard. That may be an AppKit text (a
//! selectable label, a field of a panel), which hears them through the responder chain as in Swift,
//! or a field drawn in a GPUI window, which hears the kit's actions. The keys (⌘C and the others)
//! reach a drawn field before the menu is asked.

use std::rc::Rc;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, Sel};
use gpui_kit::component::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};
use gpui_kit::{Action, App, Window};
use objc2::{DefinedClass, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::{NSApplication, NSEventModifierFlags, NSMenu, NSMenuItem, NSResponder};
use objc2_foundation::NSString;
use untype_mac::untype_overlay_controller::{MainMenuAction, main_menu};

use super::main_thread::{later, main_thread, with_app};

pub struct MenuIvars {
    show_settings: Rc<dyn Fn()>,
    show_history: Rc<dyn Fn()>,
}

define_class!(
    /// The delegate as the target of the two menu items that are untype's own.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "UntypeMainMenuTarget"]
    #[ivars = MenuIvars]
    pub struct MainMenuTarget;

    impl MainMenuTarget {
        #[unsafe(method(showSettingsFromMenu:))]
        fn show_settings(&self, _sender: Option<&AnyObject>) {
            (self.ivars().show_settings)();
        }

        #[unsafe(method(showHistoryFromMenu:))]
        fn show_history(&self, _sender: Option<&AnyObject>) {
            (self.ivars().show_history)();
        }

        /// A line of the Edit menu; its tag is its place in [`EDIT_LINES`].
        #[unsafe(method(editFromMenu:))]
        fn edit(&self, sender: &NSMenuItem) {
            let Some((selector, action)) = edit_line(sender.tag()) else { return };
            let app = NSApplication::sharedApplication(main_thread());
            let sender = sender.retain();
            later(move || {
                if native_text(selector).is_none() && with_app(|cx| in_key_window(cx, |window, cx| window.dispatch_action(action, cx))).flatten().is_some() {
                    return;
                }
                // An AppKit text, or a window that is not GPUI's (a save panel).
                if let Some(target) = appkit_target(selector) {
                    unsafe { app.sendAction_to_from(selector, Some(&target), Some(&sender)) };
                }
            });
        }

        #[unsafe(method(validateMenuItem:))]
        fn validate(&self, item: &NSMenuItem) -> bool {
            can_choose(item)
        }
    }
);

/// Whether a line of the menu can be chosen now.
fn can_choose(item: &NSMenuItem) -> bool {
    if item.action() != Some(sel!(editFromMenu:)) {
        return true;
    }
    let Some((selector, action)) = edit_line(item.tag()) else { return false };
    match native_text(selector) {
        // The text says itself whether there is something to undo or to copy; it is asked
        // about its own selector.
        Some(text) => {
            let asked = NSMenuItem::new(main_thread());
            unsafe { asked.setAction(Some(selector)) };
            let answers: bool = unsafe { msg_send![&*text, respondsToSelector: sel!(validateMenuItem:)] };
            !answers || unsafe { msg_send![&*text, validateMenuItem: &*asked] }
        }
        None => {
            let in_field = with_app(|cx| in_key_window(cx, |window, cx| window.is_action_available(&*action, cx))).flatten();
            in_field.unwrap_or_else(|| appkit_target(selector).is_some())
        }
    }
}

/// The lines of the Edit menu, as the selector of an AppKit text and as the action of a drawn field.
fn edit_line(tag: isize) -> Option<(Sel, Box<dyn Action>)> {
    Some(match EDIT_LINES.get(usize::try_from(tag).ok()?)? {
        MainMenuAction::Undo => (sel!(undo:), Box::new(Undo)),
        MainMenuAction::Redo => (sel!(redo:), Box::new(Redo)),
        MainMenuAction::Cut => (sel!(cut:), Box::new(Cut)),
        MainMenuAction::Copy => (sel!(copy:), Box::new(Copy)),
        MainMenuAction::Paste => (sel!(paste:), Box::new(Paste)),
        MainMenuAction::SelectAll => (sel!(selectAll:), Box::new(SelectAll)),
        _ => return None,
    })
}

const EDIT_LINES: [MainMenuAction; 6] =
    [MainMenuAction::Undo, MainMenuAction::Redo, MainMenuAction::Cut, MainMenuAction::Copy, MainMenuAction::Paste, MainMenuAction::SelectAll];

/// The AppKit text that has the keyboard, when it hears `selector`. GPUI's own view hears none of
/// them.
fn native_text(selector: Sel) -> Option<Retained<NSResponder>> {
    let responder = NSApplication::sharedApplication(main_thread()).keyWindow()?.firstResponder()?;
    let hears: bool = unsafe { msg_send![&*responder, respondsToSelector: selector] };
    hears.then_some(responder)
}

/// Who hears `selector` in AppKit's responder chain, never GPUI's application delegate: it hears all of
/// these too, for menus made with GPUI, and without such a menu it waits for its own lock for ever
/// (`handle_menu_item` of gpui_platform_macos 0.3.0), and the app with it.
fn appkit_target(selector: Sel) -> Option<Retained<AnyObject>> {
    let app = NSApplication::sharedApplication(main_thread());
    let target = unsafe { app.targetForAction(selector) }?;
    let delegate: Option<Retained<AnyObject>> = unsafe { msg_send![&*app, delegate] };
    (delegate.as_deref().map(std::ptr::from_ref) != Some(std::ptr::from_ref(&*target))).then_some(target)
}

/// Works in the GPUI window that is the key window (a sheet, not the window it stands on).
fn in_key_window<R>(cx: &mut App, work: impl FnOnce(&mut Window, &mut App) -> R) -> Option<R> {
    let key = cx.windows().into_iter().find(|handle| handle.update(cx, |_, window, _| window.is_window_active()).unwrap_or(false))?;
    key.update(cx, |_, window, cx| work(window, cx)).ok()
}

fn selector(action: MainMenuAction) -> Sel {
    match action {
        MainMenuAction::About => sel!(orderFrontStandardAboutPanel:),
        MainMenuAction::Settings => sel!(showSettingsFromMenu:),
        MainMenuAction::Hide => sel!(hide:),
        MainMenuAction::HideOthers => sel!(hideOtherApplications:),
        MainMenuAction::ShowAll => sel!(unhideAllApplications:),
        MainMenuAction::Quit => sel!(terminate:),
        MainMenuAction::CloseWindow => sel!(performClose:),
        MainMenuAction::Undo => sel!(undo:),
        MainMenuAction::Redo => sel!(redo:),
        MainMenuAction::Cut => sel!(cut:),
        MainMenuAction::Copy => sel!(copy:),
        MainMenuAction::Paste => sel!(paste:),
        MainMenuAction::SelectAll => sel!(selectAll:),
        MainMenuAction::History => sel!(showHistoryFromMenu:),
        MainMenuAction::Minimize => sel!(performMiniaturize:),
    }
}

/// Makes the menu bar and gives it to the app. Keep the target: a menu item does not.
pub fn configure_application_menu(show_settings: Rc<dyn Fn()>, show_history: Rc<dyn Fn()>) -> Retained<MainMenuTarget> {
    let mtm = main_thread();
    let app = NSApplication::sharedApplication(mtm);
    let target = MainMenuTarget::alloc(mtm).set_ivars(MenuIvars { show_settings, show_history });
    let target: Retained<MainMenuTarget> = unsafe { msg_send![super(target), init] };
    let bar = NSMenu::new(mtm);
    for (title, items) in main_menu() {
        let holder = NSMenuItem::new(mtm);
        bar.addItem(&holder);
        let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(title));
        for item in items {
            let Some(item) = item else {
                menu.addItem(&NSMenuItem::separatorItem(mtm));
                continue;
            };
            let menu_item = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(mtm),
                    &NSString::from_str(item.title),
                    Some(selector(item.action)),
                    &NSString::from_str(item.key),
                )
            };
            let mut modifiers = NSEventModifierFlags::Command;
            if item.option {
                modifiers |= NSEventModifierFlags::Option;
            }
            if item.shift {
                modifiers |= NSEventModifierFlags::Shift;
            }
            menu_item.setKeyEquivalentModifierMask(modifiers);
            if let Some(line) = EDIT_LINES.iter().position(|action| *action == item.action) {
                menu_item.setTag(line as isize);
                unsafe {
                    menu_item.setTarget(Some(&target));
                    menu_item.setAction(Some(sel!(editFromMenu:)));
                }
            }
            if matches!(item.action, MainMenuAction::Settings | MainMenuAction::History) {
                unsafe { menu_item.setTarget(Some(&target)) };
            }
            menu.addItem(&menu_item);
        }
        holder.setSubmenu(Some(&menu));
        if title == "Window" {
            app.setWindowsMenu(Some(&menu));
        }
    }
    app.setMainMenu(Some(&bar));
    target
}
