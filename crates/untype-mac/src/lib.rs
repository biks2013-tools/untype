//! Port of the non-UI part of the Swift module `UntypeMac`
//! (Sources/UntypeMac of untype-s). One Swift file is one module here; see
//! docs/design/porting-conventions.md.

// --- Groups under construction (see Cargo.toml [features]) ---

// Partial: the rest of the file is ported with its own group.
#[cfg(feature = "data")]
pub mod focused_input_delivery;
// Partial: the rest of the file is ported with its own group.
#[cfg(feature = "data")]
pub mod hands_free_punctuation;
#[cfg(feature = "data")]
pub mod keystroke_forwarding_apps;
#[cfg(feature = "data")]
pub mod llm_setup;
#[cfg(feature = "data")]
pub mod mac_os_permission_status;
#[cfg(feature = "data")]
pub mod meeting_attachments;
// Partial: the rest of the file is ported with its own group.
#[cfg(feature = "data")]
pub mod meeting_audio;
#[cfg(feature = "data")]
pub mod meeting_calendar;
#[cfg(feature = "data")]
pub mod release_latency_logger;
#[cfg(feature = "data")]
pub mod selection_hotkey;
// Partial: the rest of the file is ported with its own group.
#[cfg(feature = "data")]
pub mod sentence_context;
#[cfg(feature = "data")]
pub mod untype_overlay_layout;
#[cfg(feature = "data")]
pub mod untype_turn_context;
#[cfg(feature = "data")]
pub mod turn_shortcuts;
#[cfg(feature = "data")]
pub mod untype_ui_settings;
#[cfg(feature = "data")]
pub mod untype_user_notifier;
// Partial: the rest of the file is ported with its own group.
#[cfg(feature = "data")]
pub mod window_text_capture;

#[cfg(feature = "text")]
pub mod caret_indicator;
#[cfg(feature = "text")]
pub mod focused_input_helper;
#[cfg(feature = "text")]
pub mod live_focused_input_typer;
#[cfg(feature = "text")]
pub mod mac_os_clipboard_writer;
#[cfg(feature = "text")]
pub mod selected_text_reader;
#[cfg(feature = "text")]
pub mod terminal_prompt;
#[cfg(feature = "text")]
pub mod turn_field_text;
#[cfg(feature = "text")]
pub mod window_screenshot_capture;

#[cfg(feature = "audio")]
pub mod apple_notes_writer;
#[cfg(feature = "audio")]
pub mod av_foundation_audio_source;
#[cfg(feature = "audio")]
pub mod meeting_echo_canceller;
#[cfg(feature = "audio")]
pub mod system_output_volume;

#[cfg(feature = "hotkeys")]
pub mod untype_hotkey_monitor;
#[cfg(feature = "hotkeys")]
pub mod untype_carbon_hotkey_monitor;
#[cfg(feature = "hotkeys")]
pub mod untype_hotkey_event;
#[cfg(feature = "hotkeys")]
pub mod untype_hotkey_shared_state;
#[cfg(feature = "hotkeys")]
pub mod untype_quartz_hotkey_event_tap;
#[cfg(feature = "hotkeys")]
pub mod untype_return_escape_key_tap;
#[cfg(feature = "hotkeys")]
pub mod untype_hotkey_descriptor;

// Shared by every observable model (see docs/design/porting-conventions.md).
pub mod main_queue;
pub mod workspace;
pub mod observable;

#[cfg(feature = "cli")]
pub mod local_speech;
#[cfg(feature = "cli")]
pub mod speaker_remover;
#[cfg(feature = "models")]
pub mod voice_model;
#[cfg(feature = "models")]
pub mod voice_profile;
#[cfg(feature = "models")]
pub mod meeting_agent;
#[cfg(feature = "models")]
pub mod meeting_assistant;
#[cfg(feature = "models")]
pub mod transcription_window;
#[cfg(feature = "models")]
pub mod untype_updater;

#[cfg(feature = "runtime")]
pub mod transcription_session_runtime;
#[cfg(feature = "runtime")]
pub mod voice_agent_protocol_controller;

// MeetingError under `audio`; the rest of the file under `recorder`.
#[cfg(feature = "audio")]
pub mod meeting_recorder;

#[cfg(feature = "cli")]
pub mod untype_command;
#[cfg(feature = "cli")]
pub mod untype_runtime_factory;
#[cfg(feature = "app")]
pub mod untype_ui_model;
#[cfg(feature = "app")]
pub mod hotkey_session_control;
#[cfg(feature = "app")]
pub mod ui_event_text_output;
#[cfg(feature = "app")]
pub mod push_to_act_panel;
#[cfg(feature = "app")]
pub mod pane_scroll_memory;
#[cfg(feature = "app")]
pub mod untype_menu_bar_controller;
#[cfg(feature = "app")]
pub mod untype_overlay_controller;
