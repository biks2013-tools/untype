//! What the app's AppKit adapters stand on: the way from a call of a model or a controller to GPUI
//! and AppKit.
//!
//! The controllers of `untype-mac` call their panels and windows from two places: from the main
//! queue (the hotkey, a timer), and from inside a GPUI update (a click on a chip runs the model,
//! which shows the overlay). In the second case GPUI's app is borrowed, and an AppKit call that
//! makes a GPUI window tell GPUI something (a frame change) would be lost or panic. So every such
//! call goes through [`later`]: in order, on the next turn of the main queue, where GPUI is free.
// PORT-NOTE: in Swift the same calls act at once. The order between them, and against what is sent
// to the main queue afterwards, is the same; the delay is one turn of the main queue.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::ptr::NonNull;

use block2::RcBlock;
use gpui_kit::{App, AsyncApp};
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject};
use objc2_foundation::{NSNotification, NSNotificationCenter, NSNotificationName};
use untype_mac::main_queue::dispatch_main;

type Work = Box<dyn FnOnce()>;

thread_local! {
    static APP: RefCell<Option<AsyncApp>> = const { RefCell::new(None) };
    static WORK: RefCell<VecDeque<Work>> = const { RefCell::new(VecDeque::new()) };
}

/// Makes GPUI's app known to the adapters. Once, at launch.
pub fn install(cx: &App) {
    APP.with(|app| *app.borrow_mut() = Some(cx.to_async()));
}

pub fn main_thread() -> MainThreadMarker {
    MainThreadMarker::new().expect("the windows are used on the main thread")
}

/// Runs `work` on the next turn of the main queue, after everything given to `later` before it.
/// Main thread.
pub fn later(work: impl FnOnce() + 'static) {
    WORK.with(|queue| queue.borrow_mut().push_back(Box::new(work)));
    dispatch_main(|| {
        let next = WORK.with(|queue| queue.borrow_mut().pop_front());
        if let Some(work) = next {
            work();
        }
    });
}

/// Enters GPUI. Only from work given to [`later`], or from another block of the main queue.
/// None: GPUI has ended.
pub fn with_app<T>(work: impl FnOnce(&mut App) -> T) -> Option<T> {
    let app = APP.with(|app| app.borrow().clone())?;
    Some(app.update(work))
}

/// An observer of the default notification center, removed when it is dropped.
pub struct NotificationObserver(Retained<ProtocolObject<dyn NSObjectProtocol>>);

impl NotificationObserver {
    /// `addObserver(forName:object:queue: nil)`: `handler` runs inside the posting.
    pub fn new(name: &NSNotificationName, object: Option<&AnyObject>, handler: impl Fn() + 'static) -> Self {
        let block = RcBlock::new(move |_: NonNull<NSNotification>| handler());
        // SAFETY: the notifications observed here are posted on the main thread, where the block was made.
        let token = unsafe {
            NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(Some(name), object, None, &block)
        };
        Self(token)
    }
}

impl Drop for NotificationObserver {
    fn drop(&mut self) {
        let token: &AnyObject = (*self.0).as_ref();
        // SAFETY: the token came from the same center.
        unsafe { NSNotificationCenter::defaultCenter().removeObserver(token) };
    }
}
