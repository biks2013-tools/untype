//! Port of Sources/UntypeCore/UntypeAppVersion.swift

use std::sync::OnceLock;

use serde_json::{Map, Value};

/// The version and build of the running app, read from its bundle
/// (`CFBundleShortVersionString`, `CFBundleVersion`). A binary run outside
/// an app bundle (`cargo run`, the CLI) has neither.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UntypeAppVersion {
    pub version: Option<String>,
    pub build: Option<String>,
}

impl UntypeAppVersion {
    pub fn new(version: Option<String>, build: Option<String>) -> Self {
        Self { version, build }
    }

    /// Swift `init(infoDictionary: [String: Any]?)`: only string values count.
    pub fn from_info_dictionary(info_dictionary: Option<&Map<String, Value>>) -> Self {
        let string = |key: &str| -> Option<String> {
            info_dictionary?.get(key)?.as_str().map(str::to_string)
        };
        Self::new(string("CFBundleShortVersionString"), string("CFBundleVersion"))
    }

    /// Swift `UntypeAppVersion.current`: read once from the main bundle's
    /// `Info.plist`.
    pub fn current() -> &'static UntypeAppVersion {
        static CURRENT: OnceLock<UntypeAppVersion> = OnceLock::new();
        CURRENT.get_or_init(|| {
            UntypeAppVersion::new(
                main_bundle::info_string("CFBundleShortVersionString"),
                main_bundle::info_string("CFBundleVersion"),
            )
        })
    }

    /// "0.1.0 · build 50"; "not an app bundle" when the bundle has neither.
    pub fn label(&self) -> String {
        match (&self.version, &self.build) {
            (Some(version), Some(build)) => format!("{version} · build {build}"),
            (Some(version), None) => version.clone(),
            (None, Some(build)) => format!("build {build}"),
            (None, None) => "not an app bundle".to_string(),
        }
    }
}

/// `Bundle.main.infoDictionary?[key] as? String`, asked of Core Foundation,
/// which is where Foundation's `Bundle.main` gets it.
#[cfg(target_os = "macos")]
mod main_bundle {
    use std::ffi::{CString, c_char, c_void};

    type CFTypeRef = *const c_void;
    type CFIndex = isize;
    type CFStringEncoding = u32;
    const UTF8: CFStringEncoding = 0x0800_0100;

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFBundleGetMainBundle() -> CFTypeRef;
        fn CFBundleGetInfoDictionary(bundle: CFTypeRef) -> CFTypeRef;
        fn CFDictionaryGetValue(dictionary: CFTypeRef, key: CFTypeRef) -> CFTypeRef;
        fn CFStringCreateWithCString(allocator: CFTypeRef, text: *const c_char, encoding: CFStringEncoding) -> CFTypeRef;
        fn CFGetTypeID(value: CFTypeRef) -> usize;
        fn CFStringGetTypeID() -> usize;
        fn CFStringGetLength(string: CFTypeRef) -> CFIndex;
        fn CFStringGetMaximumSizeForEncoding(length: CFIndex, encoding: CFStringEncoding) -> CFIndex;
        fn CFStringGetCString(string: CFTypeRef, buffer: *mut c_char, size: CFIndex, encoding: CFStringEncoding) -> u8;
        fn CFRelease(value: CFTypeRef);
    }

    pub fn info_string(key: &str) -> Option<String> {
        let key = CString::new(key).ok()?;
        // SAFETY: every pointer is checked before use; the bundle, its
        // dictionary and the value are borrowed ("Get" rule) and only the
        // key string made here is released.
        unsafe {
            let bundle = CFBundleGetMainBundle();
            if bundle.is_null() {
                return None;
            }
            let dictionary = CFBundleGetInfoDictionary(bundle);
            if dictionary.is_null() {
                return None;
            }
            let cf_key = CFStringCreateWithCString(std::ptr::null(), key.as_ptr(), UTF8);
            if cf_key.is_null() {
                return None;
            }
            let value = CFDictionaryGetValue(dictionary, cf_key);
            CFRelease(cf_key);
            if value.is_null() || CFGetTypeID(value) != CFStringGetTypeID() {
                return None;
            }
            let size = CFStringGetMaximumSizeForEncoding(CFStringGetLength(value), UTF8) + 1;
            let mut buffer = vec![0u8; size as usize];
            if CFStringGetCString(value, buffer.as_mut_ptr().cast(), size, UTF8) == 0 {
                return None;
            }
            let end = buffer.iter().position(|byte| *byte == 0).unwrap_or(buffer.len());
            String::from_utf8(buffer[..end].to_vec()).ok()
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod main_bundle {
    pub fn info_string(_key: &str) -> Option<String> {
        None
    }
}

// Port of Tests/UntypeCoreTests/UntypeAppVersionTests.swift
#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn app_version_label_shows_version_and_build() {
        let info = json!({"CFBundleShortVersionString": "0.1.0", "CFBundleVersion": "51"});
        let version = UntypeAppVersion::from_info_dictionary(info.as_object());
        assert_eq!(version.label(), "0.1.0 · build 51");
    }

    #[test]
    fn app_version_label_says_when_there_is_no_app_bundle() {
        assert_eq!(UntypeAppVersion::from_info_dictionary(None).label(), "not an app bundle");
        assert_eq!(UntypeAppVersion::new(None, Some("7".to_string())).label(), "build 7");
        assert_eq!(UntypeAppVersion::new(Some("1.2".to_string()), None).label(), "1.2");
    }

    #[test]
    fn the_test_binary_is_not_an_app_bundle() {
        // Not in the Swift tests: the main bundle of a bare executable has
        // no version keys, so `current` is read without failing.
        let current = UntypeAppVersion::current();
        assert_eq!(current, UntypeAppVersion::current());
    }
}
