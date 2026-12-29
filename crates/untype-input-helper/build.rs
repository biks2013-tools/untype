//! The same stamp as the app and as the Swift helper (`minos 14.0`, `sdk 14.0`); the reason is in
//! `crates/untype/build.rs`. The packaging script checks both binaries.
fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rustc-link-arg=-Wl,-platform_version,macos,14.0,14.0");
    }
}
