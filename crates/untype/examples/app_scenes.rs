//! The reference scenes of the app shell: overlay, caret indicator, menu-bar dropdown, status-item
//! menu, Push-to-Act, with the scripted state of `test_scripts/reference-ui/swift/Scenes.swift`.
//!
//! `SCENE=<name> SCENE_APPEARANCE=light|dark`; `SCENE_UPTIME` moves the frozen clock (1000). Prints
//! `CAPTURE <name> <window id>` when the window is ready and quits by itself. Run it with
//! `test_scripts/window-compare/app/run_scene.sh`, which gives it a home of its own.
//!
//! The model is the real `UntypeUIModel` with the stand-ins of
//! `crates/untype-mac/tests/ui_model_support`: no microphone, no network, no hotkey, no key tap.

#[cfg(feature = "ui-app")]
#[path = "app_scenes/scenes.rs"]
mod scenes;

fn main() {
    #[cfg(feature = "ui-app")]
    scenes::main();
    #[cfg(not(feature = "ui-app"))]
    eprintln!("build with --features ui-app");
}
