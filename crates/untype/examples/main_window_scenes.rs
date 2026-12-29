//! The reference scenes of the main window and its sheets (`main-*`, `credentials*`, `onboarding-*`
//! of `test_scripts/reference-ui`), with the same scripted state, and a behaviour script (`probe`).
//!
//! `SCENE=<name> SCENE_APPEARANCE=light|dark`, started by
//! `test_scripts/window-compare/main/run.sh`. It refuses to run without `CFFIXED_USER_HOME`. Prints
//! `CAPTURE <name> <window id>` when the window is ready and quits by itself. No network,
//! microphone, clipboard write or input event is used.

#[cfg(feature = "ui-main")]
#[path = "main_window_scenes/scenes.rs"]
mod scenes;

fn main() {
    #[cfg(feature = "ui-main")]
    scenes::main();
    #[cfg(not(feature = "ui-main"))]
    eprintln!("build with --features ui-main");
}
