//! Stamps the binaries of this crate as built against the macOS 26 SDK (and for macOS 14 and later).
//!
//! AppKit decides by the SDK version recorded in the executable (LC_BUILD_VERSION) which look it
//! gives what is its own: title bars, window buttons, toolbars, menus, alerts, panels, and some
//! system colours. The app's controls are drawn in the look of macOS 26 (`gpui-lib`), so the rest
//! has it too: the user's decision of 2026-12-27. Until then the stamp was 14.0, the Swift app's,
//! for the look before.
//!
//! The number is fixed, not the SDK of the machine that builds: with 27 AppKit hides the pictures
//! of menu lines, and a newer Xcode would change the look without anybody asking for it.
fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        // Every linked target: the app, the examples and the test executables (so that the unit
        // tests resolve the system colours the way the app does).
        println!("cargo:rustc-link-arg=-Wl,-platform_version,macos,14.0,26.0");
    }
}
