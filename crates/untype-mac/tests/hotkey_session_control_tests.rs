//! Not in the Swift tests (the types are private there): the audio gate of
//! push-to-talk and the text output of the UI's event list.
#![cfg(feature = "app")]

use std::sync::{Arc, Mutex};

use untype_core::stream_writer::TextOutput as _;
use untype_core::transcription_session_types::RuntimeAudioGate;
use untype_mac::av_foundation_audio_source::system_uptime;
use untype_mac::hotkey_session_control::HotkeySessionControl;
use untype_mac::ui_event_text_output::UIEventTextOutput;

/// The trace is drawn one chunk late, so it is read a second later.
fn has_sound(control: &HotkeySessionControl) -> bool {
    control.waveform.window(200, system_uptime() + 1.0).iter().any(|sample| *sample != 0.0)
}

#[test]
fn the_gate_opens_on_press_and_closes_on_release() {
    let control = Arc::new(HotkeySessionControl::new());
    let gate: Arc<dyn RuntimeAudioGate> = control.clone();
    assert!(!gate.is_open());
    control.open();
    assert!(gate.is_open());
    control.close();
    assert!(!gate.is_open());
}

#[test]
fn only_samples_behind_an_open_gate_reach_the_trace() {
    let control = HotkeySessionControl::new();
    control.waveform.configure(16_000);
    let loud: Vec<u8> = std::iter::repeat_n(12_000_i16.to_le_bytes(), 3_200).flatten().collect();
    control.observe_audio_samples(&loud);
    assert!(!has_sound(&control));
    control.open();
    control.observe_audio_samples(&loud);
    assert!(has_sound(&control));
    // The trace of the last turn is gone when the next one starts.
    control.close();
    assert!(has_sound(&control));
    control.open();
    assert!(!has_sound(&control));
}

/// The overlay holds the buffer itself, not a copy: what is recorded later is
/// in its trace.
#[test]
fn the_overlay_reads_the_buffer_the_gate_fills() {
    let control = HotkeySessionControl::new();
    let overlay = control.waveform.clone();
    control.waveform.configure(16_000);
    control.open();
    let loud: Vec<u8> = std::iter::repeat_n(12_000_i16.to_le_bytes(), 3_200).flatten().collect();
    control.observe_audio_samples(&loud);
    assert!(overlay.window(200, system_uptime() + 1.0).iter().any(|sample| *sample != 0.0));
}

#[test]
fn every_write_reaches_the_closure_as_it_is() {
    let lines = Arc::new(Mutex::new(Vec::new()));
    let seen = lines.clone();
    let output = UIEventTextOutput::new(move |text| seen.lock().unwrap().push(text.to_string()));
    output.write("{\"a\":1}\n");
    output.write("");
    assert_eq!(*lines.lock().unwrap(), ["{\"a\":1}\n", ""]);
}
