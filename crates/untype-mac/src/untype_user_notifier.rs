//! Port of Sources/UntypeMac/UntypeUserNotifier.swift

use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, Ordering};

use block2::RcBlock;
use objc2::runtime::Bool;
use objc2_foundation::{NSBundle, NSError, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNMutableNotificationContent, UNNotificationRequest, UNNotificationSound,
    UNUserNotificationCenter,
};

/// Posts macOS notifications (Notification Center banners). untype runs as a
/// menu-bar app, so a banner is the one place the user sees a problem with
/// the main window closed. macOS asks for permission the first time; if the
/// user declines, posting does nothing and the overlay notice and the
/// History row still tell them.
#[derive(Default)]
pub struct UntypeUserNotifier {
    authorization_requested: AtomicBool,
}

impl UntypeUserNotifier {
    /// Swift `UntypeUserNotifier.shared`.
    pub fn shared() -> &'static Self {
        static SHARED: LazyLock<UntypeUserNotifier> = LazyLock::new(UntypeUserNotifier::default);
        &SHARED
    }

    /// UNUserNotificationCenter needs an app bundle; `cargo run` and the
    /// tests have none, and touching the center there raises an exception.
    fn is_available(&self) -> bool {
        let bundle = NSBundle::mainBundle();
        bundle.bundleIdentifier().is_some()
            && bundle.bundleURL().pathExtension().is_some_and(|extension| extension.to_string() == "app")
    }

    pub fn post(&self, title: &str, body: &str, identifier: &str) {
        if !self.is_available() {
            return;
        }
        let center = UNUserNotificationCenter::currentNotificationCenter();
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(title));
        content.setBody(&NSString::from_str(body));
        content.setSound(Some(&UNNotificationSound::defaultSound()));
        // The same identifier replaces the banner still in Notification
        // Center instead of stacking copies of it.
        let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
            &NSString::from_str(&format!("untype.{identifier}")),
            &content,
            None,
        );
        let needs_authorization = !self.authorization_requested.swap(true, Ordering::SeqCst);
        if needs_authorization {
            let waiting = center.clone();
            let handler = RcBlock::new(move |granted: Bool, _error: *mut NSError| {
                if granted.as_bool() {
                    waiting.addNotificationRequest_withCompletionHandler(&request, None);
                }
            });
            center.requestAuthorizationWithOptions_completionHandler(
                UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound,
                &handler,
            );
        } else {
            center.addNotificationRequest_withCompletionHandler(&request, None);
        }
    }
}
