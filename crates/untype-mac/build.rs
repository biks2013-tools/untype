//! Links WebRTC's echo canceller (vendor/UntypeAEC/libUntypeAEC.a, a static
//! C++ library behind the C interface of untype_aec.h), as Package.swift does
//! with the binary target `UntypeAEC` and `linkedLibrary("c++")`.
use std::path::PathBuf;

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let vendor = manifest.join("../../vendor/UntypeAEC");
    println!("cargo:rustc-link-search=native={}", vendor.display());
    println!("cargo:rustc-link-lib=static=UntypeAEC");
    println!("cargo:rustc-link-lib=c++");
    println!("cargo:rerun-if-changed={}", vendor.join("libUntypeAEC.a").display());
}
