//! The reference scenes of the tool windows (`transcription-*`, `assistant-*`, `digest-*`,
//! `conversation-*`, `update-*` of `test_scripts/reference-ui`), with the same scripted state, and
//! probes of their behaviour (`probe-*`).
//!
//! `SCENE=<name> SCENE_APPEARANCE=light|dark`, started by
//! `test_scripts/window-compare/tools/run.sh`. It refuses to run without `CFFIXED_USER_HOME`. Prints
//! `CAPTURE <name> <window id>` when the window is ready and quits by itself. No helper process,
//! network, microphone, clipboard write or input event is used: the models are stand-ins that hold
//! the state of the scene.

#[cfg(feature = "ui-tools")]
#[path = "tool_windows_scenes/scenes.rs"]
mod scenes;

fn main() {
    #[cfg(feature = "ui-tools")]
    scenes::main();
    #[cfg(not(feature = "ui-tools"))]
    eprintln!("build with --features ui-tools");
}
