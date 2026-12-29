//! `NSWorkspace.shared`: opening files and addresses, and showing files in Finder.
//!
//! PORT-NOTE: Swift calls these at once. `activateFileViewerSelecting` waits for Finder's answer in
//! a nested event loop, which runs what else is waiting for the main thread. Called from a click,
//! that is while GPUI's app is borrowed, one of GPUI's own tasks ran in that loop, borrowed the app
//! again, and the app ended (build 115, "Open" of a saved meeting). So all of them run on the next
//! turn of the main queue, after the click. Nothing else in the app may call them directly.

use std::path::Path;

use objc2::rc::autoreleasepool;
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSArray, NSString, NSURL};

use crate::main_queue::dispatch_main;

/// `NSWorkspace.shared.open(URL(fileURLWithPath: file))`.
pub fn open_file(file: &Path) {
    let path = swift_path(file);
    dispatch_main(move || {
        autoreleasepool(|_| {
            NSWorkspace::sharedWorkspace().openURL(&NSURL::fileURLWithPath(&NSString::from_str(&path)));
        });
    });
}

/// `NSWorkspace.shared.open(URL(string: address))`; nothing when it is no address.
pub fn open_address(address: &str) {
    let address = address.to_string();
    dispatch_main(move || {
        autoreleasepool(|_| {
            if let Some(url) = NSURL::URLWithString(&NSString::from_str(&address)) {
                NSWorkspace::sharedWorkspace().openURL(&url);
            }
        });
    });
}

/// `NSWorkspace.shared.activateFileViewerSelecting([file])`.
pub fn reveal(file: &Path) {
    let path = swift_path(file);
    dispatch_main(move || {
        autoreleasepool(|_| {
            let url = NSURL::fileURLWithPath(&NSString::from_str(&path));
            NSWorkspace::sharedWorkspace().activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&[url]));
        });
    });
}

fn swift_path(file: &Path) -> String {
    untype_core::swift_compat::path_string(file).to_string()
}
