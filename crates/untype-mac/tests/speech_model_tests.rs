//! The speech models of the settings: the lists, and the meetings' own.

use std::collections::HashMap;

use untype_core::config_resolver::ConfigResolver;
use untype_core::resolved_config::{ResolvedConfig, STTProvider};
use untype_core::untype_error::UntypeError;
use untype_mac::pane_scroll_memory::UntypeSettingsView;
use untype_mac::untype_ui_settings::{MeetingPreferences, UntypeUISettings};

fn resolve(arguments: &[String], env: &[(&str, &str)]) -> ResolvedConfig {
    try_resolve(arguments, env).unwrap()
}

fn try_resolve(arguments: &[String], env: &[(&str, &str)]) -> Result<ResolvedConfig, UntypeError> {
    let folder = tempfile::tempdir().unwrap();
    let shell: HashMap<String, String> = env.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect();
    ConfigResolver::new(folder.path(), folder.path(), shell)
        .with_require_protocol_output_for_hybrid(false)
        .with_validate_llm_provider_config(false)
        .resolve(arguments)
}

#[test]
fn the_lists_begin_with_the_default_and_hold_no_superseded_model() {
    for provider in STTProvider::ALL_CASES {
        assert_eq!(provider.models()[0], provider.default_model());
        for model in provider.models() {
            assert_eq!(STTProvider::current_model(model), *model);
            for other in STTProvider::ALL_CASES.into_iter().filter(|other| *other != provider) {
                assert_eq!(STTProvider::model_moving_to(model, other), other.default_model());
            }
        }
    }
    assert_eq!(STTProvider::model_moving_to("my-model", STTProvider::Google), "my-model");
}

#[test]
fn meetings_use_soniox_and_their_own_model_whatever_dictation_uses() {
    let env = [
        ("SONIOX_API_KEY", "s"),
        ("ELEVENLABS_API_KEY", "e"),
        ("UNTYPE_ENDPOINT", "wss://dictation.example.com/x"),
    ];
    let mut settings = UntypeUISettings {
        provider: "elevenlabs".into(),
        model: "scribe_v3_live".into(),
        languages: vec!["el".into()],
        ..Default::default()
    };
    let meeting = resolve(&settings.meeting_arguments().unwrap(), &env);
    assert_eq!((meeting.stt_provider, meeting.model.as_str(), meeting.api_key.as_str()), (STTProvider::Soniox, "stt-rt-v6", "s"));
    assert_eq!(meeting.endpoint, STTProvider::Soniox.default_endpoint());
    let dictation = resolve(&settings.session_arguments().unwrap(), &env);
    assert_eq!((dictation.stt_provider, dictation.model.as_str()), (STTProvider::Elevenlabs, "scribe_v3_live"));
    assert_eq!(dictation.endpoint, "wss://dictation.example.com/x");

    // With Soniox for both, an endpoint of the user's counts for both; the models stay apart.
    settings.provider = "soniox".into();
    settings.model = "my-dictation-model".into();
    settings.meeting.speech_model = Some("my-meeting-model".into());
    let meeting = resolve(&settings.meeting_arguments().unwrap(), &env);
    assert_eq!((meeting.model.as_str(), meeting.endpoint.as_str()), ("my-meeting-model", "wss://dictation.example.com/x"));
}

#[test]
fn the_meetings_model_is_optional_in_the_settings_file() {
    let before = r#"{"language":"en","silenceMinutes":3}"#;
    let read: MeetingPreferences = serde_json::from_str(before).unwrap();
    assert_eq!((read.speech_model.clone(), read.transcription_model().as_str()), (None, "stt-rt-v6"));
    // Not chosen: the file stays as earlier builds write it.
    assert_eq!(serde_json::to_string(&read).unwrap(), before);
    // Earlier builds pass over a key they do not know, as this one does.
    let later = r#"{"language":"en","silenceMinutes":3,"speechModel":" stt-rt-v5 ","ofALaterBuild":1}"#;
    let read: MeetingPreferences = serde_json::from_str(later).unwrap();
    assert_eq!(read.transcription_model(), "stt-rt-v6");
}

#[test]
fn the_model_on_this_mac_needs_no_key_and_no_address() {
    let before = UntypeUISettings { model: "typed-by-hand".into(), sample_rate: 48_000, ..Default::default() };
    let settings = before.merged(&UntypeSettingsView::provider_patch(&before, "local")).unwrap();
    assert_eq!((settings.model.as_str(), settings.sample_rate), ("cohere-transcribe-2", 16_000));
    // An endpoint in the environment is another provider's.
    let config = resolve(&settings.session_arguments().unwrap(), &[("UNTYPE_ENDPOINT", "wss://dictation.example.com/x")]);
    assert_eq!((config.stt_provider, config.api_key.as_str(), config.endpoint.as_str()), (STTProvider::Local, "", ""));
    let back = settings.merged(&UntypeSettingsView::provider_patch(&settings, "soniox")).unwrap();
    assert_eq!(back.model, "stt-rt-v6");

    let refused = |change: &dyn Fn(&mut UntypeUISettings)| {
        let mut settings = settings.clone();
        change(&mut settings);
        try_resolve(&settings.session_arguments().unwrap(), &[]).unwrap_err().message
    };
    assert!(refused(&|s| s.sample_rate = 48_000).contains("must be 16000"));
    assert!(refused(&|s| s.languages = vec!["tr".into()]).contains("does not know the language 'tr'"));
    assert!(refused(&|s| s.model = "other".into()).contains("must be one of cohere-transcribe-2, whisper-large-v3-turbo"));
    // Whisper knows more.
    let whisper = UntypeUISettings { model: STTProvider::WHISPER.into(), languages: vec!["tr".into()], ..settings.clone() };
    assert_eq!(resolve(&whisper.session_arguments().unwrap(), &[]).model, "whisper-large-v3-turbo");
}
