//! Port of Sources/UntypeCore/BundledAppLaunch.swift

use std::path::Path;

pub enum BundledAppLaunch {}

impl BundledAppLaunch {
    pub fn should_launch_ui(arguments: &[String], bundle_url: Option<&Path>) -> bool {
        if arguments.first().map(String::as_str) == Some("ui") {
            return true;
        }
        // Swift: `bundleURL?.pathExtension == "app"`.
        if bundle_url.and_then(Path::extension).and_then(|extension| extension.to_str()) != Some("app") {
            return false;
        }
        if arguments.is_empty() {
            return true;
        }
        arguments.iter().all(|argument| crate::swift_compat::has_prefix(argument, "-psn_"))
    }
}
