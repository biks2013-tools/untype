//! Push-to-talk, a notice and Push-to-Act through the whole app shell: the real launch path
//! (`UntypeAppDelegate::application_did_finish_launching`), the real `UntypeUIModel`,
//! `TranscriptionSessionRuntime`, `VoiceAgentProtocolController` and overlay controller, and the real
//! AppKit windows. Stand-ins (`crates/untype-mac/tests/ui_model_support`): the hotkey monitor, the
//! microphone, the speech provider, the field the text goes to, the caret, the mouse.
//!
//! `SCENARIO=windows`: the main window, Settings and the dropdown instead (these take the front, as in
//! the app).
//!
//! It checks that the app in front never changes, that the overlay is never key, and that what
//! happens comes in order. `tests/app_press_to_deliver.rs` runs it in a home of its own; it shows
//! windows for some seconds, so run it through `test_scripts/with-screen.sh`.

#[cfg(feature = "ui-app")]
#[path = "app_press_to_deliver/scenes.rs"]
mod scenes;

fn main() {
    #[cfg(feature = "ui-app")]
    scenes::main();
    #[cfg(not(feature = "ui-app"))]
    eprintln!("build with --features ui-app");
}
