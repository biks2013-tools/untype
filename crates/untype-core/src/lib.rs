//! Port of the Swift module `UntypeCore` (Sources/UntypeCore). One Swift file is
//! one module here, named after the file. See `docs/design/porting-conventions.md`.

pub mod swift_compat;
pub mod swift_json;

pub mod bundled_app_launch;
pub mod config_resolver;
pub mod dotenv;
pub mod dotenv_editor;
pub mod env_chain;
pub mod env_template;
pub mod exit_code;
pub mod google_transcriber;
pub mod hotkey_tap_or_hold;
pub mod llm_failure_notice;
pub mod prompt_config;
pub mod prompt_file_store;
pub mod release_latency_logging_config;
pub mod resolved_config;
pub mod settings_deep_links;
pub mod signal_shutdown_waiter;
pub mod stream_writer;
pub mod text_refining;
pub mod transcription_session_types;
pub mod untype_app_version;
pub mod untype_error;
pub mod untype_event_log_file;
pub mod untype_home;
pub mod warm_session_recovery;

// --- Groups under construction (see Cargo.toml [features]) ---

#[cfg(feature = "protocol")]
pub mod protocol_jsonl_writer;
#[cfg(feature = "protocol")]
pub mod protocol_marker_matcher;
#[cfg(feature = "protocol")]
pub mod protocol_settings_store;
#[cfg(feature = "protocol")]
pub mod protocol_state_machine;
#[cfg(feature = "protocol")]
pub mod transcript_renderer;
#[cfg(feature = "protocol")]
pub mod untype_ui_export;
#[cfg(feature = "protocol")]
pub mod untype_ui_timeline;
#[cfg(feature = "protocol")]
pub mod user_dictionary;

#[cfg(feature = "stt")]
pub mod eleven_labs_transcriber;
#[cfg(feature = "stt")]
pub mod soniox_balance;
#[cfg(feature = "stt")]
pub mod soniox_transcriber;
#[cfg(feature = "stt")]
pub mod voice_filter;
pub mod voice_judge;

#[cfg(feature = "llm")]
pub mod llm_refiners;
#[cfg(feature = "llm")]
pub mod provider_account_alert;

#[cfg(feature = "meeting")]
pub mod apple_notes_html;
#[cfg(feature = "meeting")]
pub mod meeting_transcript;
