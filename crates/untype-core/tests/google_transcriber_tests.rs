//! Port of Tests/UntypeCoreTests/GoogleTranscriberTests.swift
//!
//! The two tests about `STTProvider` run without the `stt` feature.

use untype_core::resolved_config::STTProvider;

#[test]
fn superseded_speech_models_give_way_to_their_successors() {
    assert_eq!(STTProvider::current_model("stt-rt-v5"), "stt-rt-v6");
    assert_eq!(STTProvider::current_model("scribe_v2_realtime"), "scribe_v3_live");
    assert_eq!(STTProvider::current_model("my-own-model"), "my-own-model");
}

#[test]
fn the_model_follows_a_provider_change_unless_the_user_typed_their_own() {
    assert_eq!(STTProvider::model_moving_to("stt-rt-v6", STTProvider::Google), "gemini-3.5-transcribe-live");
    assert_eq!(STTProvider::model_moving_to("stt-rt-v5", STTProvider::Elevenlabs), "scribe_v3_live");
    assert_eq!(STTProvider::model_moving_to("gemini-3.5-transcribe-live", STTProvider::Soniox), "stt-rt-v6");
    assert_eq!(STTProvider::model_moving_to("my-own-model", STTProvider::Google), "my-own-model");
}

#[cfg(feature = "stt")]
mod stt_support;

#[cfg(feature = "stt")]
mod google {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use base64::Engine as _;
    use bytes::Bytes;
    use jiff::{SignedDuration, Timestamp};
    use serde_json::json;
    use untype_core::exit_code::ExitCode;
    use untype_core::google_transcriber::{GoogleTranscriber, GoogleTranscriberOptions, NowHandler};
    use untype_core::resolved_config::STTProvider;
    use untype_core::soniox_transcriber::{
        RealtimeWebSocketClient, RealtimeWebSocketCloseError, RealtimeWebSocketHandlers,
    };
    use untype_core::transcription_session_types::RuntimeTranscriber;
    use untype_core::untype_error::UntypeError;
    use untype_core::warm_session_recovery::WarmSessionRecovery;

    use crate::stt_support::{Events, json as google_json, strings};

    #[test]
    fn google_request_sends_the_key_in_a_header_not_in_the_url() {
        let request = GoogleTranscriber::request(&google_options(&["el", "en"], true)).unwrap();

        assert_eq!(request.value("x-goog-api-key"), Some("google-test"));
        assert_eq!(request.url, STTProvider::Google.default_endpoint());
        assert!(!request.url.contains("google-test"));
    }

    #[test]
    fn google_request_rejects_another_sample_rate_and_a_bad_endpoint() {
        let mut options = google_options(&["el", "en"], true);
        options.sample_rate = 24_000;
        assert!(GoogleTranscriber::request(&options).is_err());
        let mut options = google_options(&["el", "en"], true);
        options.endpoint = "https://example.com".to_string();
        assert!(GoogleTranscriber::request(&options).is_err());
    }

    #[tokio::test]
    async fn google_start_sends_setup_and_waits_for_the_server_to_accept_it() {
        let sockets = GoogleSocketFactory::new();
        let transcriber = make(&sockets, &["el", "en"], true);

        transcriber.start().await.unwrap();

        let setup = google_json(&sockets.all()[0].sent_texts()[0])["setup"].clone();
        assert_eq!(setup["model"], "models/gemini-3.5-transcribe-live");
        assert_eq!(setup["inputAudioTranscription"]["languageCodes"], json!(["el", "en"]));
        // Endpoint detection on: the server detects speech itself.
        assert!(setup.get("realtimeInputConfig").is_none());
    }

    #[tokio::test]
    async fn google_setup_omits_languages_for_auto_and_disables_detection_when_off() {
        let sockets = GoogleSocketFactory::new();
        let transcriber = make(&sockets, &["auto"], false);

        transcriber.start().await.unwrap();

        let setup = google_json(&sockets.all()[0].sent_texts()[0])["setup"].clone();
        assert!(setup["inputAudioTranscription"].as_object().unwrap().get("languageCodes").is_none());
        assert_eq!(setup["realtimeInputConfig"]["automaticActivityDetection"]["disabled"], true);
    }

    #[tokio::test]
    async fn google_start_fails_with_an_auth_error_when_the_server_refuses_the_key() {
        let sockets = GoogleSocketFactory::refusing(RealtimeWebSocketCloseError::new(
            1007,
            "API key not valid. Please pass a valid API key.",
        ));
        let transcriber = make(&sockets, &["el", "en"], true);

        let error = transcriber.start().await.expect_err("start() should have failed");
        assert_eq!(error.downcast_ref::<UntypeError>().unwrap().code, "google_speech_auth");
        assert!(!WarmSessionRecovery::should_retry_startup(&error));
    }

    #[tokio::test]
    async fn google_start_fails_with_a_configuration_error_for_an_unknown_model() {
        let sockets = GoogleSocketFactory::refusing(RealtimeWebSocketCloseError::new(
            1008,
            "models/nope is not found for API version v1beta, or is not supported for bidiGenerateContent.",
        ));
        let transcriber = make(&sockets, &["el", "en"], true);

        let error = transcriber.start().await.expect_err("start() should have failed");
        assert_eq!(error.downcast_ref::<UntypeError>().unwrap().exit_code, ExitCode::Configuration);
        assert!(!WarmSessionRecovery::should_retry_startup(&error));
    }

    #[tokio::test]
    async fn google_push_audio_sends_base64_pcm_and_commit_ends_the_audio_stream() {
        let sockets = GoogleSocketFactory::new();
        let transcriber = make(&sockets, &["el", "en"], true);
        transcriber.start().await.unwrap();

        transcriber.push_audio(Bytes::from_static(&[1, 2, 3, 4])).await.unwrap();
        transcriber.commit().await.unwrap();

        let texts = sockets.all()[0].sent_texts();
        let audio = google_json(&texts[1])["realtimeInput"]["audio"].clone();
        assert_eq!(audio["data"], base64::engine::general_purpose::STANDARD.encode([1, 2, 3, 4]));
        assert_eq!(audio["mimeType"], "audio/pcm;rate=16000");
        assert_eq!(google_json(&texts[2])["realtimeInput"]["audioStreamEnd"], true);
    }

    #[tokio::test]
    async fn google_marks_speech_explicitly_when_endpoint_detection_is_off() {
        let sockets = GoogleSocketFactory::new();
        let transcriber = make(&sockets, &["el", "en"], false);
        transcriber.start().await.unwrap();

        // Silence (the closed push-to-talk gate) opens nothing.
        transcriber.push_audio(Bytes::from_static(&[0; 8])).await.unwrap();
        transcriber.commit().await.unwrap();
        transcriber.push_audio(Bytes::from_static(&[5, 6])).await.unwrap();
        transcriber.push_audio(Bytes::from_static(&[7, 8])).await.unwrap();
        transcriber.commit().await.unwrap();
        transcriber.commit().await.unwrap();

        assert_eq!(kinds(&sockets.all()[0])[1..], ["audio", "activityStart", "audio", "audio", "activityEnd"]);
    }

    #[tokio::test]
    async fn google_emits_interim_text_as_partials_and_finished_sentences_as_finals() {
        let sockets = GoogleSocketFactory::new();
        let transcriber = make(&sockets, &["el", "en"], true);
        let events = Events::default();
        transcriber.set_handlers(events.handlers());
        transcriber.start().await.unwrap();

        for frame in [
            r#"{"serverContent":{},"voiceActivity":{"type":"ACTIVITY_START","audioOffset":"0.2s"}}"#,
            r#"{"serverContent":{"interimInputTranscription":{"text":"Καλη"}}}"#,
            r#"{"serverContent":{"inputTranscription":{"text":" Καλημέρα. "}}}"#,
            r#"{"serverContent":{"generationComplete":true}}"#,
        ] {
            transcriber.handle_text_frame(frame).await;
        }

        assert_eq!(events.partials(), ["Καλη"]);
        assert_eq!(events.finals(), ["Καλημέρα."]);
        assert!(events.errors().is_empty());
    }

    #[tokio::test]
    async fn google_reports_a_closed_stream_once() {
        let sockets = GoogleSocketFactory::new();
        let transcriber = make(&sockets, &["el", "en"], true);
        let events = Events::default();
        transcriber.set_handlers(events.handlers());
        transcriber.start().await.unwrap();

        let socket = sockets.all()[0].clone();
        let handlers = socket.handlers.lock().unwrap().clone();
        (handlers.error)(RealtimeWebSocketCloseError::new(1008, "The operation was aborted.").into()).await;
        (handlers.closed)().await;
        transcriber.push_audio(Bytes::from_static(&[1, 2])).await.unwrap();

        let codes: Vec<String> = events.errors().into_iter().map(|error| error.code).collect();
        assert_eq!(codes, ["google_speech_network"]);
        // Nothing is sent to a connection that is gone.
        assert_eq!(socket.sent_texts().len(), 1);
    }

    #[tokio::test]
    async fn google_replaces_an_aging_connection_at_a_quiet_moment() {
        let sockets = GoogleSocketFactory::new();
        let clock = GoogleClock::new();
        let transcriber = make_with_now(&sockets, &["el", "en"], true, clock.now());
        let events = Events::default();
        transcriber.set_handlers(events.handlers());
        transcriber.start().await.unwrap();

        // Speech without a finished sentence yet: not a quiet moment.
        clock.advance(500);
        transcriber.push_audio(Bytes::from_static(&[1, 2])).await.unwrap();
        transcriber.push_audio(Bytes::from_static(&[0; 4])).await.unwrap();
        assert_eq!(sockets.all().len(), 1);

        // The sentence is finished: the next silence is a quiet moment.
        transcriber.handle_text_frame(r#"{"serverContent":{"inputTranscription":{"text":"ok"}}}"#).await;
        transcriber.push_audio(Bytes::from_static(&[0; 4])).await.unwrap();
        google_wait(|| sockets.all().len() == 2 && sockets.all()[0].close_count() == 1).await;

        transcriber.push_audio(Bytes::from_static(&[9, 9])).await.unwrap();
        assert_eq!(kinds(&sockets.all()[1]), ["setup", "audio"]);
        // The replaced connection ended without an error for the session.
        let closed = sockets.all()[0].handlers.lock().unwrap().closed.clone();
        closed().await;
        assert!(events.errors().is_empty());
    }

    #[tokio::test]
    async fn google_replaces_the_connection_before_the_server_limit_even_during_speech() {
        let sockets = GoogleSocketFactory::new();
        let clock = GoogleClock::new();
        let transcriber = make_with_now(&sockets, &["el", "en"], true, clock.now());
        transcriber.start().await.unwrap();

        clock.advance(561);
        transcriber.push_audio(Bytes::from_static(&[1, 2])).await.unwrap();
        google_wait(|| sockets.all().len() == 2 && sockets.all()[0].close_count() == 1).await;

        // The old connection was told the audio ended, so its sentence is finished.
        assert_eq!(kinds(&sockets.all()[0]).last().map(String::as_str), Some("audioStreamEnd"));
    }

    #[tokio::test]
    async fn google_stop_ends_the_stream_and_closes_once() {
        let sockets = GoogleSocketFactory::new();
        let transcriber = make(&sockets, &["el", "en"], true);
        transcriber.start().await.unwrap();

        transcriber.stop().await.unwrap();
        transcriber.stop().await.unwrap();

        assert_eq!(kinds(&sockets.all()[0]), ["setup", "audioStreamEnd"]);
        assert_eq!(sockets.all()[0].close_count(), 1);
    }

    // Not in the Swift tests: the paths they leave out.

    #[tokio::test]
    async fn google_go_away_carries_open_speech_over_to_the_new_connection() {
        let sockets = GoogleSocketFactory::new();
        let transcriber = make(&sockets, &["el"], false);
        transcriber.start().await.unwrap();
        transcriber.push_audio(Bytes::from_static(&[1, 2])).await.unwrap();
        transcriber.handle_text_frame(r#"{"goAway":{"timeLeft":"5s"}}"#).await;
        transcriber.handle_text_frame(r#"{"goAway":{"timeLeft":"4s"}}"#).await;
        google_wait(|| sockets.all().len() == 2 && sockets.all()[0].close_count() == 1).await;
        assert_eq!(sockets.all().len(), 2);
        assert_eq!(kinds(&sockets.all()[0]), ["setup", "activityStart", "audio", "activityEnd"]);
        assert_eq!(kinds(&sockets.all()[1]), ["setup", "activityStart"]);
    }

    #[tokio::test]
    async fn google_setup_that_is_not_answered_times_out_or_is_cancelled_by_stop() {
        let silent = GoogleSocketFactory::silent();
        let transcriber = make_options(&silent, google_options(&["el"], true).with_setup_timeout_nanoseconds(50_000_000));
        let error = transcriber.start().await.unwrap_err();
        assert_eq!(
            *error.downcast_ref::<UntypeError>().unwrap(),
            UntypeError::google_speech_network("Google speech-to-text did not accept the session within 0 s.")
        );
        assert_eq!(silent.all()[0].close_count(), 1);

        let transcriber = Arc::new(make(&silent, &["el"], true));
        let starting = tokio::spawn({
            let transcriber = transcriber.clone();
            async move { transcriber.start().await }
        });
        google_wait(|| silent.all().get(1).is_some_and(|socket| !socket.sent_texts().is_empty())).await;
        tokio::time::sleep(Duration::from_millis(20)).await;
        transcriber.stop().await.unwrap();
        let error = starting.await.unwrap().unwrap_err();
        assert_eq!(
            *error.downcast_ref::<UntypeError>().unwrap(),
            UntypeError::google_speech_network(
                "Google speech-to-text connection failed: The operation couldn’t be completed. (Swift.CancellationError error 1.)"
            )
        );
    }

    // MARK: Helpers

    fn google_options(languages: &[&str], endpoint_detection: bool) -> GoogleTranscriberOptions {
        GoogleTranscriberOptions::new(
            "google-test",
            "gemini-3.5-transcribe-live",
            STTProvider::Google.default_endpoint(),
            strings(languages),
            16_000,
            endpoint_detection,
        )
        .with_commit_drain_nanoseconds(0)
        .with_setup_timeout_nanoseconds(2_000_000_000)
    }

    fn make_options(sockets: &Arc<GoogleSocketFactory>, options: GoogleTranscriberOptions) -> GoogleTranscriber {
        let sockets = sockets.clone();
        GoogleTranscriber::new(options, Arc::new(move || sockets.make()))
    }

    fn make(sockets: &Arc<GoogleSocketFactory>, languages: &[&str], endpoint_detection: bool) -> GoogleTranscriber {
        make_options(sockets, google_options(languages, endpoint_detection))
    }

    fn make_with_now(
        sockets: &Arc<GoogleSocketFactory>,
        languages: &[&str],
        endpoint_detection: bool,
        now: NowHandler,
    ) -> GoogleTranscriber {
        let sockets = sockets.clone();
        GoogleTranscriber::new_with_now(
            google_options(languages, endpoint_detection),
            Arc::new(move || sockets.make()),
            now,
        )
    }

    struct GoogleClock {
        value: Arc<Mutex<Timestamp>>,
    }

    impl GoogleClock {
        fn new() -> Self {
            Self { value: Arc::new(Mutex::new(Timestamp::from_second(1_000_000).unwrap())) }
        }

        fn now(&self) -> NowHandler {
            let value = self.value.clone();
            Arc::new(move || *value.lock().unwrap())
        }

        fn advance(&self, seconds: i64) {
            let mut value = self.value.lock().unwrap();
            *value = value.checked_add(SignedDuration::from_secs(seconds)).unwrap();
        }
    }

    /// Accepts the setup frame like the server does, refuses it, or leaves
    /// it unanswered.
    #[derive(Clone)]
    enum Answer {
        Accept,
        Refuse(RealtimeWebSocketCloseError),
        Nothing,
    }

    struct GoogleSocketFactory {
        sockets: Mutex<Vec<Arc<MockGoogleWebSocket>>>,
        answer: Answer,
    }

    impl GoogleSocketFactory {
        fn new() -> Arc<Self> {
            Arc::new(Self { sockets: Mutex::default(), answer: Answer::Accept })
        }

        fn refusing(refusal: RealtimeWebSocketCloseError) -> Arc<Self> {
            Arc::new(Self { sockets: Mutex::default(), answer: Answer::Refuse(refusal) })
        }

        fn silent() -> Arc<Self> {
            Arc::new(Self { sockets: Mutex::default(), answer: Answer::Nothing })
        }

        fn all(&self) -> Vec<Arc<MockGoogleWebSocket>> {
            self.sockets.lock().unwrap().clone()
        }

        fn make(&self) -> Arc<dyn RealtimeWebSocketClient> {
            let socket = Arc::new(MockGoogleWebSocket {
                answer: self.answer.clone(),
                texts: Mutex::default(),
                closes: Mutex::default(),
                handlers: Mutex::default(),
            });
            self.sockets.lock().unwrap().push(socket.clone());
            socket
        }
    }

    struct MockGoogleWebSocket {
        answer: Answer,
        texts: Mutex<Vec<String>>,
        closes: Mutex<usize>,
        handlers: Mutex<RealtimeWebSocketHandlers>,
    }

    impl MockGoogleWebSocket {
        fn sent_texts(&self) -> Vec<String> {
            self.texts.lock().unwrap().clone()
        }

        fn close_count(&self) -> usize {
            *self.closes.lock().unwrap()
        }
    }

    #[async_trait::async_trait]
    impl RealtimeWebSocketClient for MockGoogleWebSocket {
        fn set_handlers(&self, handlers: RealtimeWebSocketHandlers) {
            *self.handlers.lock().unwrap() = handlers;
        }

        async fn connect(&self) -> anyhow::Result<()> {
            Ok(())
        }

        async fn send_text(&self, text: &str) -> anyhow::Result<()> {
            self.texts.lock().unwrap().push(text.to_string());
            if !text.contains(r#""setup""#) {
                return Ok(());
            }
            let handlers = self.handlers.lock().unwrap().clone();
            let answer = self.answer.clone();
            tokio::spawn(async move {
                match answer {
                    Answer::Refuse(refusal) => {
                        (handlers.error)(refusal.into()).await;
                        (handlers.closed)().await;
                    }
                    Answer::Accept => (handlers.text)(r#"{"setupComplete":{}}"#.to_string()).await,
                    Answer::Nothing => {}
                }
            });
            Ok(())
        }

        async fn send_binary(&self, _data: Bytes) -> anyhow::Result<()> {
            Ok(())
        }

        fn close(&self) {
            *self.closes.lock().unwrap() += 1;
        }
    }

    fn google_frame_kind(text: &str) -> String {
        let object = google_json(text);
        if object.get("setup").is_some() {
            return "setup".to_string();
        }
        let mut keys: Vec<String> =
            object["realtimeInput"].as_object().map(|input| input.keys().cloned().collect()).unwrap_or_default();
        keys.sort();
        keys.into_iter().next().unwrap_or_else(|| "unknown".to_string())
    }

    fn kinds(socket: &MockGoogleWebSocket) -> Vec<String> {
        socket.sent_texts().iter().map(|text| google_frame_kind(text)).collect()
    }

    async fn google_wait(condition: impl Fn() -> bool) {
        for _ in 0..400 {
            if condition() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("condition not reached in time");
    }
}
