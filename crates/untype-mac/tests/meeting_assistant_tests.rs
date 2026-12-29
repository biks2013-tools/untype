//! Port of Tests/UntypeMacTests/MeetingAssistantTests.swift
//!
//! plan-078: the meeting assistant (the app's side of the helper process).
//!
//! Left for the module it needs (MeetingRecorder): the first half of
//! aLineAndAnAttachmentCanBeTakenOutOfTheMeeting (MeetingLiveFiles).

#[cfg(feature = "audio")]
#[test]
fn loud_sound_is_lowered_for_the_dictation_and_put_back() {
    use untype_mac::system_output_volume::OutputVolumeDuck;

    const QUIET: f32 = OutputVolumeDuck::QUIET;
    let mut duck = OutputVolumeDuck::new();
    // Loud: lowered, and back afterwards.
    assert_eq!(duck.begin(Some(0.7)), Some(QUIET));
    assert_eq!(duck.begin(Some(QUIET)), None);
    assert_eq!(duck.end(Some(QUIET)), Some(0.7));
    assert_eq!(duck.previous(), None);
    // Already quiet, or an output without a volume: left alone.
    assert_eq!(duck.begin(Some(0.1)), None);
    assert_eq!(duck.begin(None), None);
    assert_eq!(duck.end(Some(0.1)), None);
    // The user changed the volume during the dictation: theirs stays.
    assert_eq!(duck.begin(Some(0.9)), Some(QUIET));
    assert_eq!(duck.end(Some(0.5)), None);
    assert_eq!(duck.previous(), None);
}

#[cfg(feature = "models")]
mod models {
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use jiff::Timestamp;
    use objc2::AnyThread as _;
    use objc2::runtime::AnyObject;
    use objc2_app_kit::{
        NSAttributedStringDocumentFormats as _, NSDocumentTypeDocumentAttribute, NSFont, NSFontAttributeName,
        NSGraphicsContext, NSRTFTextDocumentType, NSStringDrawing as _,
    };
    use objc2_core_foundation::{CGPoint, CGRect, CGSize, CFURL};
    use objc2_core_graphics::{
        CGPDFContextBeginPage, CGPDFContextClose, CGPDFContextCreateWithURL, CGPDFContextEndPage,
    };
    use objc2_foundation::{NSAttributedString, NSDictionary, NSRange, NSString};
    use untype_core::dotenv_editor::DotenvEditor;
    use untype_core::meeting_transcript::{
        MeetingFileNames, MeetingSegment, MeetingSide, MeetingToken, MeetingTokenAggregator,
    };
    use untype_mac::main_queue::immediate_hop;
    use untype_mac::meeting_assistant::*;
    use untype_mac::meeting_attachments::{
        MeetingAttachment, MeetingAttachmentIndex, MeetingAttachmentKind, MeetingAttachmentStore,
        MeetingClipboardContent,
    };
    use untype_mac::transcription_window::{MeetingTranscriptFeed, TranscriptionChannel};

    fn parse(line: &str) -> Option<MeetingAssistantEvent> {
        MeetingAssistantEvent::parse(line)
    }

    fn texts(model: &MeetingAssistantModel) -> Vec<String> {
        model.state().messages.into_iter().map(|message| message.text).collect()
    }

    #[test]
    fn the_helpers_lines_become_events() {
        use MeetingAssistantEvent as Event;
        let s = |text: &str| text.to_string();
        assert_eq!(
            parse(r#"{"type":"ready","provider":"azure","model":"gpt-5.1"}"#),
            Some(Event::Ready { provider: s("azure"), model: s("gpt-5.1") })
        );
        assert_eq!(parse(r#"{"type":"run_start"}"#), Some(Event::RunStart));
        assert_eq!(parse(r#"{"type":"tool","name":"read_transcript"}"#), Some(Event::Tool(s("read_transcript"))));
        assert_eq!(parse(r#"{"type":"text","delta":"Γειά"}"#), Some(Event::Text { delta: s("Γειά"), reset: false }));
        assert_eq!(
            parse(r#"{"type":"text","delta":"x","reset":true}"#),
            Some(Event::Text { delta: s("x"), reset: true })
        );
        assert_eq!(parse(r#"{"type":"run_end"}"#), Some(Event::RunEnd { failure: None }));
        assert_eq!(
            parse(r#"{"type":"run_end","failure":"aborted"}"#),
            Some(Event::RunEnd { failure: Some(s("aborted")) })
        );
        assert_eq!(
            parse(r#"{"type":"error","message":"no meeting is open"}"#),
            Some(Event::Error(s("no meeting is open")))
        );
        assert_eq!(
            parse(r#"{"type":"fatal","message":"UNTYPE_AGENT_HOME is not set"}"#),
            Some(Event::Fatal(s("UNTYPE_AGENT_HOME is not set")))
        );
        assert_eq!(
            parse(r#"{"type":"opened","key":"k","history":[{"role":"user","text":"q"},{"role":"assistant","text":"a"}]}"#),
            Some(Event::Opened {
                key: s("k"),
                history: vec![
                    AssistantMessage::new(0, AssistantRole::User, "q"),
                    AssistantMessage::new(1, AssistantRole::Assistant, "a")
                ]
            })
        );
        assert_eq!(parse("not json"), None);
        assert_eq!(parse(r#"{"type":"something else"}"#), None);
    }

    #[test]
    fn a_meeting_keeps_its_conversation_when_it_is_named() {
        let key = |path: &str| MeetingAssistantSettings::key(Path::new(path));
        let plain = "/r/recording-2026-11-20-10-10";
        assert_eq!(key(plain), "recording-2026-11-20-10-10");
        assert_eq!(key("/r/Budget-review-Maria-recording-2026-11-20-10-10"), key(plain));
        assert_eq!(key("/r/recording-2026-11-20-10-10 (2)"), "recording-2026-11-20-10-10 (2)");
        assert_eq!(key("/r/2026-11-01 10.00 – Old"), "2026-11-01 10.00 – Old");
    }

    #[test]
    fn the_assistants_model_is_its_own_setting_and_has_no_default() {
        let folder = tempfile::tempdir().unwrap();
        let home = folder.path();
        let map = |pairs: &[(&str, &str)]| -> HashMap<String, String> {
            pairs.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect()
        };
        let shell = map(&[("PATH", "/usr/bin"), ("SONIOX_API_KEY", "shell")]);

        let environment = MeetingAssistantSettings::environment_with(&shell, home).unwrap();
        assert_eq!(MeetingAssistantSettings::choice(&environment), None);
        assert_eq!(environment["UNTYPE_AGENT_HOME"], home.join(".tool-agents/untype/agent").to_str().unwrap());

        let azure = MeetingAssistantChoice::new("azure", "gpt-5.1");
        MeetingAssistantSettings::save_with(&azure, home).unwrap();
        DotenvEditor::upsert(&map(&[("SONIOX_API_KEY", "from-file")]), &DotenvEditor::user_env_url(home)).unwrap();
        let environment = MeetingAssistantSettings::environment_with(&shell, home).unwrap();
        assert_eq!(MeetingAssistantSettings::choice(&environment), Some(azure));
        // The user's file comes before the app's environment, as everywhere in untype.
        assert_eq!(environment["SONIOX_API_KEY"], "from-file");
        assert_eq!(environment["PATH"], "/usr/bin");

        let google = MeetingAssistantChoice::new("google", "gemini-3.5-flash");
        MeetingAssistantSettings::save_with(&google, home).unwrap();
        let environment = MeetingAssistantSettings::environment_with(&HashMap::new(), home).unwrap();
        assert_eq!(MeetingAssistantSettings::choice(&environment), Some(google));
    }

    #[test]
    fn the_catalog_of_models_is_read() {
        let json = r#"{"providers":[{"id":"azure","name":"Azure","configured":true,"models":[{"id":"gpt-5.1","name":"GPT-5.1"}]},{"id":"xai","name":"xAI","configured":false,"models":[]}]}"#;
        let catalog = MeetingAssistantCatalog::decode(json.as_bytes()).unwrap();
        assert_eq!(catalog.providers.iter().map(|provider| provider.id.as_str()).collect::<Vec<_>>(), ["azure", "xai"]);
        assert!(catalog.providers[0].configured);
        assert_eq!(
            catalog.providers[0].models,
            [MeetingAssistantCatalogModel { id: "gpt-5.1".to_string(), name: "GPT-5.1".to_string() }]
        );
    }

    #[test]
    fn without_its_program_the_assistant_says_so_and_keeps_the_question() {
        let model = MeetingAssistantModel::new_with(None, immediate_hop());
        assert!(!model.is_available());
        model.ask("anything");
        // No meeting: nothing is asked.
        assert!(model.state().messages.is_empty());
        model.set_meeting(Some(Path::new("/r/recording-2026-11-20-10-10")), true);
        assert!(model.state().has_meeting);
        assert!(model.state().is_recording);
        model.ask("What was decided?");
        assert_eq!(texts(&model), ["What was decided?"]);
        assert_eq!(
            model.state().problem.as_deref(),
            Some("The assistant is not part of this build of untype.")
        );
        assert!(!model.state().is_busy);
        // The meeting was named: the same conversation, the new name.
        model.folder_renamed(
            Path::new("/r/recording-2026-11-20-10-10"),
            Path::new("/r/Budget-recording-2026-11-20-10-10"),
        );
        assert_eq!(model.state().meeting_name, "Budget-recording-2026-11-20-10-10");
        assert_eq!(model.state().messages.len(), 1);
    }

    #[test]
    fn the_line_being_spoken_is_cut_at_its_last_full_stop() {
        let token = |text: &str, start: i64| MeetingToken {
            speaker: Some("1".to_string()),
            language: Some("en".to_string()),
            start_ms: Some(start),
            end_ms: Some(start + 100),
            ..MeetingToken::new(text, true)
        };
        let mut aggregator = MeetingTokenAggregator::new(MeetingSide::Call).with_offset_ms(1_000);
        // No sentence has ended: nothing is cut, nothing is lost.
        assert!(aggregator.add(&[token("The", 0), token(" price", 100)]).is_empty());
        assert_eq!(aggregator.flush_through_last_sentence_end(), None);
        assert_eq!(aggregator.in_progress_text(&[]), "The price");

        // "3.5" is not a sentence end; the last real one is "ready?".
        aggregator.add(&[
            token(" is", 200), token(" 3", 300), token(".", 400), token("5", 500), token(" million", 600), token(".", 700),
            token(" Are", 800), token(" we", 900), token(" ready", 1_000), token("?", 1_100),
            token(" I", 1_200), token(" think", 1_300),
        ]);
        let cut = aggregator.flush_through_last_sentence_end().unwrap();
        assert_eq!(cut.text, "The price is 3.5 million. Are we ready?");
        assert_eq!(cut.start_ms, 1_000);
        assert_eq!(cut.end_ms, 2_200);
        assert_eq!(cut.speaker.as_deref(), Some("1"));
        // The words after the full stop stay in progress and end normally.
        assert_eq!(aggregator.in_progress_text(&[]), "I think");
        assert_eq!(aggregator.flush_through_last_sentence_end(), None);
        let rest = aggregator.add(&[token(" so", 1_400), token(".", 1_500), MeetingToken::new("<end>", true)]);
        assert_eq!(rest.iter().map(|segment| segment.text.as_str()).collect::<Vec<_>>(), ["I think so."]);
        assert_eq!(rest[0].start_ms, 2_200);
    }

    #[test]
    fn the_window_asks_for_the_cut_only_while_recording_and_a_question_asks_for_it_first() {
        let feed = MeetingTranscriptFeed::new();
        let cuts = Arc::new(AtomicUsize::new(0));
        let counted = cuts.clone();
        feed.set_on_cut_request(Some(Arc::new(move || {
            counted.fetch_add(1, Ordering::SeqCst);
        })));
        feed.cut_at_last_sentence_end();
        assert_eq!(cuts.load(Ordering::SeqCst), 0);
        feed.begin("m");
        feed.cut_at_last_sentence_end();
        assert_eq!(cuts.load(Ordering::SeqCst), 1);

        let model = MeetingAssistantModel::new_with(None, immediate_hop());
        let order: Arc<Mutex<Vec<&str>>> = Arc::default();
        let seen = order.clone();
        model.set_before_ask(Arc::new(move || seen.lock().unwrap().push("cut")));
        model.set_meeting(Some(Path::new("/r/recording-2026-11-20-10-10")), true);
        model.ask("What now?");
        assert_eq!(*order.lock().unwrap(), ["cut"]);
        assert_eq!(texts(&model), ["What now?"]);
    }

    /// PORT-NOTE: the part about the attachments; the part about the
    /// transcript files needs MeetingLiveFiles (MeetingRecorder.swift).
    #[test]
    fn a_line_and_an_attachment_can_be_taken_out_of_the_meeting() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        let names = MeetingFileNames::new("recording-2026-11-20-10-30");
        let start = Timestamp::from_second(1_800_000_000).unwrap();
        let text = |text: &str| MeetingClipboardContent { text: Some(text.to_string()), ..Default::default() };

        // An attachment: its file and its entry go; its number is not used again.
        let store = MeetingAttachmentStore::new(folder, &names, start);
        let first = store.add(&text("one"), 1_000);
        let file = folder.join(&first.added[0].file);
        assert!(file.exists());
        assert!(store.remove(1).unwrap());
        assert!(!store.remove(1).unwrap());
        assert!(!file.exists());
        let second = store.add(&text("two"), 2_000);
        assert_eq!(second.added[0].id, 2);
        let index = MeetingAttachmentIndex::decode(&std::fs::read(folder.join(names.attachments())).unwrap()).unwrap();
        assert_eq!(index.attachments.iter().map(|attachment| attachment.id).collect::<Vec<_>>(), [2]);
    }

    #[test]
    fn a_deleted_row_leaves_the_window_only_when_the_recorder_says_so() {
        let feed = MeetingTranscriptFeed::new();
        let asked: Arc<Mutex<Vec<String>>> = Arc::default();
        let seen = asked.clone();
        feed.set_on_delete_request(Some(Arc::new(move |row| seen.lock().unwrap().push(row.id()))));
        feed.begin("m");
        let segment = |start_ms, side, speaker: Option<&str>, text: &str| MeetingSegment {
            start_ms,
            end_ms: start_ms + 1,
            side,
            speaker: speaker.map(str::to_string),
            language: None,
            text: text.to_string(),
            english: None,
        };
        feed.add(segment(0, MeetingSide::You, None, "a"));
        feed.add(segment(2, MeetingSide::Call, Some("1"), "b"));
        let attachment = MeetingAttachment {
            id: 1,
            clip: 1,
            offset_ms: 3,
            time: "00:00:00".to_string(),
            attached_at: Timestamp::now(),
            kind: MeetingAttachmentKind::Text,
            file: "attachments/1.txt".to_string(),
            bytes: None,
            original_name: None,
            characters: None,
            width: None,
            height: None,
        };
        feed.note_attach(vec![attachment], "x");
        let rows = feed.rows(TranscriptionChannel::Both);
        let ids = || feed.rows(TranscriptionChannel::Both).iter().map(|row| row.id()).collect::<Vec<_>>();
        assert_eq!(ids(), ["line-0", "line-1", "attachment-1"]);
        feed.delete(&rows[0]);
        assert_eq!(*asked.lock().unwrap(), ["line-0"]);
        // Still shown until the recorder has taken it out.
        assert_eq!(ids().len(), 3);
        feed.removed(&rows[0]);
        feed.removed(&rows[2]);
        assert_eq!(ids(), ["line-1"]);
        assert_eq!(feed.attachment_count(), 0);
        feed.end();
        feed.delete(&rows[1]);
        assert_eq!(*asked.lock().unwrap(), ["line-0"]);
    }

    #[test]
    fn the_helper_asks_untype_for_the_text_of_a_document() {
        assert_eq!(
            parse(r#"{"type":"extract","id":"x1","path":"/r/m/attachments/001-a.pdf"}"#),
            Some(MeetingAssistantEvent::Extract {
                id: "x1".to_string(),
                path: "/r/m/attachments/001-a.pdf".to_string()
            })
        );
        assert_eq!(parse(r#"{"type":"extract","id":"x1"}"#), None);
    }

    /// A two-page PDF drawn here.
    fn draw_pdf(path: &Path) {
        let bounds = CGRect { origin: CGPoint { x: 0.0, y: 0.0 }, size: CGSize { width: 400.0, height: 300.0 } };
        let url = CFURL::from_file_path(path).unwrap();
        // SAFETY: the context and the attributes live for the whole drawing.
        unsafe {
            let context = CGPDFContextCreateWithURL(Some(&url), &bounds, None).unwrap();
            let font = NSFont::systemFontOfSize(18.0);
            let font: &AnyObject = &font;
            let attributes = NSDictionary::from_slices(&[NSFontAttributeName], &[font]);
            for words in ["Quarterly budget", "Ξεχωριστή σελίδα"] {
                CGPDFContextBeginPage(Some(&context), None);
                NSGraphicsContext::saveGraphicsState_class();
                NSGraphicsContext::setCurrentContext(Some(&NSGraphicsContext::graphicsContextWithCGContext_flipped(
                    &context, false,
                )));
                NSString::from_str(words)
                    .drawAtPoint_withAttributes(CGPoint { x: 40.0, y: 150.0 }, Some(&attributes));
                NSGraphicsContext::restoreGraphicsState_class();
                CGPDFContextEndPage(Some(&context));
            }
            CGPDFContextClose(Some(&context));
        }
    }

    #[test]
    fn a_pdf_and_a_rich_text_file_give_their_text() {
        let folder = tempfile::tempdir().unwrap();
        let file = |name: &str| -> PathBuf { folder.path().join(name) };

        draw_pdf(&file("report.pdf"));
        let text = MeetingDocumentText::extract(&file("report.pdf")).unwrap();
        assert!(text.contains("--- Page 1 of 2 ---"));
        assert!(text.contains("Quarterly budget"));
        assert!(text.contains("--- Page 2 of 2 ---"));
        assert!(text.contains("Ξεχωριστή σελίδα"));

        let written =
            NSAttributedString::initWithString(NSAttributedString::alloc(), &NSString::from_str("Agreed: ship on Friday"));
        // SAFETY: the attribute's value is a document type, as it must be.
        let data = unsafe {
            let kind: &AnyObject = NSRTFTextDocumentType;
            written
                .dataFromRange_documentAttributes_error(
                    NSRange::new(0, written.length()),
                    &NSDictionary::from_slices(&[NSDocumentTypeDocumentAttribute], &[kind]),
                )
                .unwrap()
        };
        std::fs::write(file("note.rtf"), data.to_vec()).unwrap();
        assert_eq!(MeetingDocumentText::extract(&file("note.rtf")).unwrap(), "Agreed: ship on Friday");

        assert!(MeetingDocumentText::extract(&file("archive.zip")).is_err());
        std::fs::write(file("broken.pdf"), "not a pdf").unwrap();
        assert!(MeetingDocumentText::extract(&file("broken.pdf")).is_err());
    }
}
