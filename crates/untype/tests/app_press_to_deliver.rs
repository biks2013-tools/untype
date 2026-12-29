//! Runs `examples/app_press_to_deliver.rs`: a dictation, a notice and Push-to-Act through the whole
//! app shell with its real windows. It needs the screen for about ten seconds:
//!
//! ```sh
//! cargo build -p untype --features ui-app --example app_press_to_deliver
//! test_scripts/with-screen.sh cargo test -p untype --features ui-app --test app_press_to_deliver -- --ignored --test-threads=1
//! ```
#![cfg(feature = "ui-app")]

use std::path::PathBuf;
use std::process::Command;

fn example() -> PathBuf {
    // In the `examples` folder of the build folder this test is in.
    let test = std::env::current_exe().unwrap();
    let example = test.ancestors().map(|folder| folder.join("examples/app_press_to_deliver")).find(|example| example.exists());
    example.expect("build it first: cargo build -p untype --features ui-app --example app_press_to_deliver")
}

#[test]
#[ignore = "shows windows: run it through test_scripts/with-screen.sh"]
fn a_dictation_goes_through_the_app_shell_and_the_front_app_stays() {
    run("dictation");
}

#[test]
#[ignore = "opens a Finder window: run it through test_scripts/with-screen.sh"]
fn a_file_is_shown_in_finder_from_a_click() {
    run("finder");
}

#[test]
#[ignore = "shows windows and takes the front: run it through test_scripts/with-screen.sh"]
fn the_windows_open_close_and_remember_as_in_the_swift_app() {
    run("windows");
}

#[test]
#[ignore = "shows windows: run it through test_scripts/with-screen.sh"]
fn the_overlay_is_dragged_and_push_to_act_takes_keys() {
    run("input");
}

fn run(scenario: &str) {
    let home = tempfile::Builder::new().prefix("untype-ui-model").tempdir().unwrap();
    let example = example();
    let output = Command::new(example)
        .env_clear()
        .env("CFFIXED_USER_HOME", home.path())
        .env("HOME", home.path())
        .env("PATH", "/usr/bin:/bin")
        .env("SCENARIO", scenario)
        .env("TZ", "Europe/Athens")
        .current_dir(home.path())
        .output()
        .unwrap();
    let told = String::from_utf8_lossy(&output.stdout);
    println!("{told}");
    assert!(output.status.success(), "{told}{}", String::from_utf8_lossy(&output.stderr));
    assert!(told.contains(" checks") && !told.contains("FAILED"));
}
