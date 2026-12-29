//! Port of Sources/UntypeMac/UntypeMenuBarController.swift — the `NSStatusItem`, its `NSPopover` and
//! its right-click menu (21–63, 74–80, 88–139). What a click does and when is
//! `untype_mac::untype_menu_bar_controller::UntypeMenuBarController`.
//!
//! **Closing.** The Swift popover is `.transient`: AppKit closes it at a click outside. Here the
//! content is a GPUI window beside the popover's own (`shell::popover`), and whether AppKit takes a
//! click in it for one outside is not documented. So the popover is told to leave closing to the
//! app, and the three things that end a transient popover are listened for: a mouse press in
//! another window of the app, one in another app, and the app losing the front. Escape is a key of
//! the content.

use std::cell::{Cell, RefCell};
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::{Arc, OnceLock, Weak};

use block2::RcBlock;
use dispatch2::MainThreadBound;
use gpui_kit::{AppContext as _, px, size};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject};
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSApplicationDidResignActiveNotification, NSEvent, NSEventMask, NSEventModifierFlags, NSEventType, NSImage,
    NSMenu, NSMenuItem, NSPopoverBehavior, NSSquareStatusItemLength, NSStatusBar, NSStatusBarButton, NSStatusItem,
};
use objc2_foundation::NSString;
use untype_mac::untype_menu_bar_controller::{
    MenuBarIcon, MenuBarItem, MenuBarMenuAction, MenuBarMenuItem, UntypeMenuBarController, UntypeMenuBarPanel as Rules,
};
use untype_mac::untype_ui_model::UntypeUIModel;

use super::main_thread::{NotificationObserver, later, main_thread, with_app};
use super::menu_bar_panel::{PanelActions, UntypeMenuBarPanel};
use crate::shell::ns_window;
use crate::shell::popover::{POPOVER_VEIL, Popover};

type Clicked = Rc<dyn Fn()>;

struct TargetIvars {
    clicked: Clicked,
    chosen: Rc<dyn Fn(MenuBarMenuAction)>,
}

define_class!(
    /// The target of the status item's button and of its menu.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "UntypeStatusItemTarget"]
    #[ivars = TargetIvars]
    struct StatusItemTarget;

    impl StatusItemTarget {
        #[unsafe(method(statusItemClicked:))]
        fn status_item_clicked(&self, _sender: Option<&AnyObject>) {
            (self.ivars().clicked)();
        }

        #[unsafe(method(openHistoryFromMenu:))]
        fn open_history(&self, _sender: Option<&AnyObject>) {
            (self.ivars().chosen)(MenuBarMenuAction::History);
        }

        #[unsafe(method(openSettingsFromMenu:))]
        fn open_settings(&self, _sender: Option<&AnyObject>) {
            (self.ivars().chosen)(MenuBarMenuAction::Settings);
        }
    }
);

struct Parts {
    item: Retained<NSStatusItem>,
    target: Retained<StatusItemTarget>,
    popover: RefCell<Option<Rc<Popover>>>,
    /// A click came before the popover was made.
    show_when_ready: Cell<bool>,
    /// What closes the open popover.
    watching: RefCell<Vec<Watch>>,
    controller: Rc<OnceLock<Weak<UntypeMenuBarController>>>,
}

enum Watch {
    Events(Retained<AnyObject>),
    Notification { _observer: NotificationObserver },
}

impl Drop for Watch {
    fn drop(&mut self) {
        if let Watch::Events(monitor) = self {
            // SAFETY: the monitor came from `NSEvent`.
            unsafe { NSEvent::removeMonitor(monitor) };
        }
    }
}

/// The status item of untype.
pub struct GpuiMenuBarItem(MainThreadBound<Rc<Parts>>);

impl GpuiMenuBarItem {
    /// Adds the item to the menu bar and makes its popover. Give it its controller with
    /// [`Self::set_controller`].
    pub fn new(model: Arc<UntypeUIModel>) -> Arc<Self> {
        let mtm = main_thread();
        let controller: Rc<OnceLock<Weak<UntypeMenuBarController>>> = Rc::default();
        let with_controller = |call: fn(&UntypeMenuBarController)| {
            let controller = controller.clone();
            move || {
                let controller = controller.get().and_then(Weak::upgrade);
                if let Some(controller) = controller {
                    call(&controller);
                }
            }
        };
        let (clicked, chosen) = (controller.clone(), controller.clone());
        let target = StatusItemTarget::alloc(mtm).set_ivars(TargetIvars {
            clicked: Rc::new(move || {
                let Some(controller) = clicked.get().and_then(Weak::upgrade) else { return };
                let event = NSApplication::sharedApplication(main_thread()).currentEvent();
                let right = event.as_ref().is_some_and(|event| event.r#type() == NSEventType::RightMouseUp);
                let control =
                    event.as_ref().is_some_and(|event| event.modifierFlags().contains(NSEventModifierFlags::Control));
                controller.status_item_clicked(right, control);
            }),
            chosen: Rc::new(move |action| {
                if let Some(controller) = chosen.get().and_then(Weak::upgrade) {
                    controller.menu_item_chosen(action);
                }
            }),
        });
        let target: Retained<StatusItemTarget> = unsafe { msg_send![super(target), init] };
        let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSSquareStatusItemLength);
        if let Some(button) = item.button(mtm) {
            unsafe {
                button.setTarget(Some(&target));
                button.setAction(Some(sel!(statusItemClicked:)));
            }
            button.sendActionOn(NSEventMask::LeftMouseUp | NSEventMask::RightMouseUp);
            button.setToolTip(Some(&NSString::from_str("untype")));
        }
        let parts = Rc::new(Parts {
            item,
            target,
            popover: RefCell::new(None),
            show_when_ready: Cell::new(false),
            watching: RefCell::new(Vec::new()),
            controller: controller.clone(),
        });
        let (resized, escaped) = (Rc::downgrade(&parts), Rc::downgrade(&parts));
        let actions = PanelActions {
            open_history: Rc::new(with_controller(UntypeMenuBarController::choose_history)),
            open_settings: Rc::new(with_controller(UntypeMenuBarController::choose_settings)),
            quit: Rc::new(with_controller(UntypeMenuBarController::quit)),
            close: Rc::new(move || {
                if let Some(parts) = escaped.upgrade() {
                    later(move || parts.close());
                }
            }),
            // `sizingOptions = .preferredContentSize`.
            resized: Rc::new(move |height| {
                if let Some(parts) = resized.upgrade() {
                    later(move || {
                        let popover = parts.popover.borrow().clone();
                        if let Some(popover) = popover {
                            popover.set_content_size(size(px(Rules::WIDTH as f32), px(height)));
                        }
                    });
                }
            }),
        };
        let height = UntypeMenuBarPanel::height_of(&model);
        let (closed, made) = (Rc::downgrade(&parts), Rc::downgrade(&parts));
        later(move || {
            with_app(|cx| {
                let popover = Popover::new(
                    size(px(Rules::WIDTH as f32), px(height)),
                    POPOVER_VEIL,
                    cx,
                    move || {
                        if let Some(parts) = closed.upgrade() {
                            parts.watching.borrow_mut().clear();
                            let controller = parts.controller.get().and_then(Weak::upgrade);
                            // After what the row that closed it opened.
                            later(move || {
                                if let Some(controller) = controller {
                                    controller.popover_did_close();
                                }
                            });
                        }
                    },
                    move |window, cx| cx.new(|cx| UntypeMenuBarPanel::new(model, actions, window, cx)),
                );
                cx.spawn(async move |_| match popover.await {
                    Ok(popover) => {
                        popover.popover.setBehavior(NSPopoverBehavior::ApplicationDefined);
                        if let Some(parts) = made.upgrade() {
                            *parts.popover.borrow_mut() = Some(Rc::new(popover));
                            if parts.show_when_ready.take() {
                                parts.show();
                            }
                        }
                    }
                    Err(error) => eprintln!("untype: the menu-bar dropdown could not be made: {error}"),
                })
                .detach();
            });
        });
        Arc::new(Self(MainThreadBound::new(parts, mtm)))
    }

    pub fn set_controller(&self, controller: &Arc<UntypeMenuBarController>) {
        let _ = self.parts().controller.set(Arc::downgrade(controller));
    }

    fn parts(&self) -> &Rc<Parts> {
        self.0.get(main_thread())
    }

    /// The button in the menu bar, for the scenes.
    pub fn button(&self) -> Option<Retained<NSStatusBarButton>> {
        self.parts().item.button(main_thread())
    }

    pub fn popover(&self) -> Option<Rc<Popover>> {
        self.parts().popover.borrow().clone()
    }

    /// Takes the item out of the menu bar.
    pub fn remove(&self) {
        NSStatusBar::systemStatusBar().removeStatusItem(&self.parts().item);
    }
}

impl Parts {
    fn show(self: &Rc<Self>) {
        let popover = self.popover.borrow().clone();
        let (Some(popover), Some(button)) = (popover, self.item.button(main_thread())) else {
            self.show_when_ready.set(true);
            return;
        };
        popover.show(&button);
        self.watch(&popover, &button);
    }

    fn close(&self) {
        self.show_when_ready.set(false);
        let popover = self.popover.borrow().clone();
        if let Some(popover) = popover.filter(|popover| popover.is_shown()) {
            popover.close();
        }
    }

    /// See the module text.
    fn watch(self: &Rc<Self>, popover: &Popover, button: &NSStatusBarButton) {
        let content = with_app(|cx| popover.window.update(cx, |_, window, _| ns_window(window)).ok().flatten()).flatten();
        let own_numbers = [
            content.map(|window| window.windowNumber()),
            popover.popover.contentViewController().and_then(|controller| controller.view().window()).map(|window| window.windowNumber()),
            // A press on the icon is the button's own click, which closes the popover.
            button.window().map(|window| window.windowNumber()),
        ];
        let closer = |parts: &Rc<Self>| {
            let parts = Rc::downgrade(parts);
            move || {
                if let Some(parts) = parts.upgrade() {
                    later(move || parts.close());
                }
            }
        };
        let presses = NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown | NSEventMask::OtherMouseDown;
        let (in_app, in_others, resigned) = (closer(self), closer(self), closer(self));
        let local = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
            // SAFETY: AppKit gives a live event.
            let number = unsafe { event.as_ref() }.windowNumber();
            if !own_numbers.contains(&Some(number)) {
                in_app();
            }
            event.as_ptr()
        });
        let global = RcBlock::new(move |_: NonNull<NSEvent>| in_others());
        let mut watching = self.watching.borrow_mut();
        watching.clear();
        // Mouse presses in other apps need no permission and are only listened to.
        let monitors = unsafe {
            [
                NSEvent::addLocalMonitorForEventsMatchingMask_handler(presses, &local),
                NSEvent::addGlobalMonitorForEventsMatchingMask_handler(presses, &global),
            ]
        };
        watching.extend(monitors.into_iter().flatten().map(Watch::Events));
        watching.push(Watch::Notification {
            _observer: NotificationObserver::new(unsafe { NSApplicationDidResignActiveNotification }, None, resigned),
        });
    }
}

impl MenuBarItem for GpuiMenuBarItem {
    fn set_icon(&self, icon: MenuBarIcon) {
        let image = |icon: MenuBarIcon| {
            NSImage::imageWithSystemSymbolName_accessibilityDescription(
                &NSString::from_str(icon.symbol),
                Some(&NSString::from_str(icon.description)),
            )
        };
        let image = image(icon).or_else(|| image(MenuBarIcon::FALLBACK));
        if let Some(image) = &image {
            image.setTemplate(true);
        }
        if let Some(button) = self.button() {
            button.setImage(image.as_deref());
        }
    }

    fn is_popover_shown(&self) -> bool {
        self.popover().is_some_and(|popover| popover.is_shown())
    }

    fn show_popover(&self) {
        let parts = self.parts().clone();
        later(move || parts.show());
    }

    /// PORT-NOTE: nothing left to do: `Popover::show` makes its content window key.
    fn make_popover_key(&self) {}

    fn close_popover(&self) {
        let parts = self.parts().clone();
        later(move || parts.close());
    }

    fn show_menu(&self, items: &[Option<MenuBarMenuItem>]) {
        let mtm = main_thread();
        let parts = self.parts();
        let menu = NSMenu::new(mtm);
        for item in items {
            let Some(item) = item else {
                menu.addItem(&NSMenuItem::separatorItem(mtm));
                continue;
            };
            let (action, target): (_, Option<&AnyObject>) = match item.action {
                MenuBarMenuAction::History => (sel!(openHistoryFromMenu:), Some(&parts.target)),
                MenuBarMenuAction::Settings => (sel!(openSettingsFromMenu:), Some(&parts.target)),
                MenuBarMenuAction::Quit => (sel!(terminate:), None),
            };
            let menu_item = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(mtm),
                    &NSString::from_str(item.title),
                    Some(action),
                    &NSString::from_str(item.key),
                )
            };
            unsafe { menu_item.setTarget(target) };
            menu.addItem(&menu_item);
        }
        parts.item.setMenu(Some(&menu));
        if let Some(button) = self.button() {
            unsafe { button.performClick(None) };
        }
        parts.item.setMenu(None);
    }
}
