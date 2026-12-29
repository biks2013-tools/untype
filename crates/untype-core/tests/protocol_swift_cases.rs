//! The protocol group against what the Swift code itself gives.
//! `tests/fixtures/protocol_cases.json` was written by a Swift program built
//! from `Sources/UntypeCore`, with inputs drawn from a seeded generator:
//! Greek, English and mixed words, marker phrases in every spelling, emoji,
//! combining marks, punctuation and odd white space. Nothing in it was typed
//! by hand. `UNTYPE_PROTOCOL_CASES` names another file of the same form.
#![cfg(feature = "protocol")]

use std::fmt::Debug;
use std::sync::{Arc, LazyLock};

use serde_json::{Value, json};
use untype_core::protocol_jsonl_writer::{JsonlProtocolWriter, ProtocolEvent, ProtocolLanguage};
use untype_core::protocol_marker_matcher::*;
use untype_core::protocol_settings_store::*;
use untype_core::protocol_state_machine::*;
use untype_core::resolved_config::{MarkerConfig, OperatorState, OutputMode, TranslationPolicy};
use untype_core::stream_writer::MemoryOutput;
use untype_core::swift_compat;
use untype_core::swift_json;
use untype_core::transcript_renderer::{TranscriptRenderer, TranscriptRendering as _};
use untype_core::untype_ui_timeline::UntypeUITimelineState;
use untype_core::user_dictionary::*;

static FIXTURE: LazyLock<Value> = LazyLock::new(|| match std::env::var("UNTYPE_PROTOCOL_CASES") {
    Ok(path) => serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap(),
    Err(_) => serde_json::from_str(include_str!("fixtures/protocol_cases.json")).unwrap(),
});

fn cases(name: &str) -> &'static Vec<Value> {
    let cases = FIXTURE[name].as_array().unwrap();
    assert!(!cases.is_empty());
    cases
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap()
}

fn offset(value: &Value) -> usize {
    value.as_u64().unwrap() as usize
}

/// Collects the differences, so that a failure shows how many there are.
#[derive(Default)]
struct Differences(Vec<String>);

impl Differences {
    fn check<T: PartialEq + Debug>(&mut self, what: &str, input: &Value, rust: T, swift: T) {
        if rust != swift {
            self.0.push(format!("{what} {input:?}\n   rust {rust:?}\n  swift {swift:?}"));
        }
    }
}

impl Drop for Differences {
    fn drop(&mut self) {
        if !self.0.is_empty() && !std::thread::panicking() {
            let shown: Vec<&str> = self.0.iter().take(12).map(String::as_str).collect();
            panic!("{} differences\n{}", self.0.len(), shown.join("\n"));
        }
    }
}

fn marker_sets() -> Vec<MarkerConfig> {
    let set = |command: &str, end: &str, aliases: &[&str], cancel: &str, literal: &str| {
        MarkerConfig::new(command, end, aliases.iter().map(|alias| alias.to_string()).collect(), cancel, literal)
    };
    let mut disabled = set("command", "send", &[], "cancel", "literal");
    disabled.voice_commands_enabled = false;
    vec![
        set("command", "command send", &["τέλος εντολής"], "command cancel", "literal phrase"),
        set(" Command! ", "/send", &["Τέλος", " /send ", "/ΤΈΛΟΣ", ""], "ακύρωση", "/literal"),
        set("/straße", "find", &["άιδω", "ΆΔΩ", "send", "1"], "τέλος-εντολής", "café"),
        set("!!", "/", &["กำ x"], "straße", "on"),
        disabled,
    ]
}

fn operators(bits: &Value) -> OperatorState {
    OperatorKey::ALL_CASES
        .into_iter()
        .zip(text(bits).chars())
        .fold(OperatorState::new(false, false, false, false), |state, (key, bit)| state.setting(key, bit == '1'))
}

fn bits(state: &OperatorState) -> String {
    OperatorKey::ALL_CASES.into_iter().map(|key| if state.value(key) { '1' } else { '0' }).collect()
}

fn action_json(action: &ProtocolAction) -> Value {
    match action {
        ProtocolAction::StateChanged { key, value, target_policy } => {
            json!(["state", key.as_str(), value, target_policy.map(TranslationPolicy::as_str)])
        }
        ProtocolAction::StatusReported(report) => json!([
            "status",
            bits(&report.operators),
            report.translation_policy.as_str(),
            report.pending_section
        ]),
        ProtocolAction::SectionSubmitted { section_id, raw_text, operators } => {
            json!(["submitted", section_id, raw_text, operators])
        }
        ProtocolAction::SectionCancelled { section_id, reason } => json!(["cancelled", section_id, reason]),
        ProtocolAction::Warning { message } => json!(["warning", message]),
        ProtocolAction::SectionEmpty => json!(["empty"]),
    }
}

fn write_action(writer: &JsonlProtocolWriter, action: &ProtocolAction) {
    let event = match action.clone() {
        ProtocolAction::StateChanged { key, value, target_policy } => {
            ProtocolEvent::StateChanged { key, value, target_policy }
        }
        ProtocolAction::StatusReported(report) => ProtocolEvent::StatusReported(report),
        ProtocolAction::SectionSubmitted { section_id, raw_text, .. } => {
            ProtocolEvent::SectionSubmitted { section_id, raw_text }
        }
        ProtocolAction::SectionCancelled { section_id, reason } => ProtocolEvent::SectionCancelled { section_id, reason },
        ProtocolAction::Warning { message } => ProtocolEvent::Warning { message },
        ProtocolAction::SectionEmpty => return,
    };
    writer.write(&event).unwrap();
}

#[test]
fn normalization_is_swifts() {
    let mut differences = Differences::default();
    for case in cases("normalize") {
        differences.check("marker", &case[0], normalize_ordinary_marker(text(&case[0])).as_str(), text(&case[1]));
        differences.check("payload", &case[0], normalize_payload_whitespace(text(&case[0])).as_str(), text(&case[2]));
    }
}

#[test]
fn first_markers_and_their_offsets_are_swifts() {
    let mut differences = Differences::default();
    let sets: Vec<_> = marker_sets().iter().map(marker_definitions).collect();
    let as_json = |found: Option<MarkerMatch>| match found {
        Some(found) => json!([found.kind.as_str(), found.phrase, found.start, found.end]),
        None => Value::Null,
    };
    for case in cases("find") {
        let definitions = &sets[offset(&case[0])];
        let input = text(&case[1]);
        differences.check("first", case, as_json(find_first_marker(input, definitions)), case[2].clone());
        let from_offset = find_first_marker_from(input, definitions, offset(&case[3]));
        differences.check("from an offset", case, as_json(from_offset), case[4].clone());
        differences.check("display", case, strip_markers_for_display(input, definitions).as_str(), text(&case[5]));
    }
}

/// The one known difference (see the PORT-NOTE of `strip_markers_for_display`):
/// Swift goes on from an index of the text before the change and misses the
/// marker right behind the one it took out. The other tests hold what the
/// Swift functions give when that index is made anew.
#[test]
fn a_slash_marker_right_behind_a_greek_one_is_found() {
    let sets: Vec<_> = marker_sets().iter().map(marker_definitions).collect();
    for case in cases("stale") {
        let visible = strip_markers_for_display(text(&case[1]), &sets[offset(&case[0])]);
        assert_ne!(visible, text(&case[2]));
        assert_eq!(visible, text(&case[3]));
    }
    // Swift stops the app on this one.
    let markers = MarkerConfig::new("command", "/send", vec!["τέλος".to_string()], "command cancel", "literal phrase");
    assert_eq!(strip_markers_for_display("κείμενο τέλος.", &marker_definitions(&markers)), "κείμενο .");
}

#[test]
fn command_arguments_are_swifts() {
    let mut differences = Differences::default();
    for case in cases("consume") {
        let consumed = consume_command_args(text(&case[0]), offset(&case[1]));
        differences.check(
            "arguments",
            case,
            json!([consumed.operator_name, consumed.value, consumed.end]),
            json!([case[2], case[3], case[4]]),
        );
    }
}

#[test]
fn state_machine_transitions_and_jsonl_lines_are_swifts() {
    let mut differences = Differences::default();
    let sets = marker_sets();
    for case in cases("machine") {
        let policy = TranslationPolicy::from_raw(text(&case[2])).unwrap();
        let machine = VoiceCommandStateMachine::new(&sets[offset(&case[0])], operators(&case[1]), policy);
        let output = Arc::new(MemoryOutput::new());
        let writer = JsonlProtocolWriter::new(output.clone());
        writer.write(&ProtocolEvent::SessionStarted).unwrap();
        for step in case[3].as_array().unwrap() {
            let result = machine.process_final(text(&step[0]));
            result.actions.iter().for_each(|action| write_action(&writer, action));
            differences.check(
                "step",
                case,
                json!([
                    step[0],
                    result.visible_text,
                    result.actions.iter().map(action_json).collect::<Vec<_>>(),
                    bits(&machine.state()),
                    machine.status_report().pending_section
                ]),
                step.clone(),
            );
        }
        let drained = machine.drain_for_shutdown(DrainForShutdownOptions::new(case[4].as_bool().unwrap()));
        drained.iter().for_each(|action| write_action(&writer, action));
        differences.check("drain", case, drained.iter().map(action_json).collect::<Value>(), case[5].clone());
        differences.check("section id", case, machine.make_section_id().as_str(), text(&case[6]));
        writer.write(&ProtocolEvent::SessionEnded { reason: "a/b \"q\"".to_string() }).unwrap();
        writer.end();
        writer.write(&ProtocolEvent::SessionStarted).unwrap();
        differences.check("lines", case, output.text().as_str(), text(&case[7]));
    }
}

#[test]
fn every_event_is_written_as_swift_writes_it() {
    let id = || "s".to_string();
    let report = ProtocolStatusReport {
        operators: OperatorState { window_text: true, ..OperatorState::new(true, false, true, false) },
        translation_policy: TranslationPolicy::Opposite,
        pending_section: true,
    };
    let events = [
        ProtocolEvent::SessionStarted,
        ProtocolEvent::SessionEnded { reason: "x\u{1}\u{7f}\u{2028}".to_string() },
        ProtocolEvent::StateChanged { key: OperatorKey::WindowText, value: false, target_policy: None },
        ProtocolEvent::StateChanged {
            key: OperatorKey::Translate,
            value: true,
            target_policy: Some(TranslationPolicy::ToGreek),
        },
        ProtocolEvent::StatusReported(report),
        ProtocolEvent::SectionSubmitted { section_id: id(), raw_text: "α/β \"\\\n\t".to_string() },
        ProtocolEvent::SectionProcessed {
            section_id: id(),
            operators: vec![OperatorKey::Refine, OperatorKey::WindowText],
            raw_text: "r".to_string(),
            refined_text: None,
            source_language: None,
            target_language: None,
            output_text: "o".to_string(),
        },
        ProtocolEvent::SectionProcessed {
            section_id: id(),
            operators: vec![],
            raw_text: "r".to_string(),
            refined_text: Some("q".to_string()),
            source_language: Some(ProtocolLanguage::Greek),
            target_language: Some(ProtocolLanguage::English),
            output_text: "🙂".to_string(),
        },
        ProtocolEvent::StreamingProgress { section_id: id(), accumulated_text: "e\u{301}".to_string() },
        ProtocolEvent::ClipboardCopied { section_id: id() },
        ProtocolEvent::InputSent { section_id: id() },
        ProtocolEvent::SectionCancelled { section_id: id(), reason: SectionCancelReason::SpokenCancel },
        ProtocolEvent::Warning { message: "w".to_string() },
    ];
    let output = Arc::new(MemoryOutput::new());
    let writer = JsonlProtocolWriter::new(output.clone());
    events.iter().for_each(|event| writer.write(event).unwrap());
    assert_eq!(output.text(), text(&FIXTURE["events"]));
}

#[test]
fn the_settings_file_is_written_as_swift_writes_it() {
    let home = tempfile::tempdir().unwrap();
    let options = ProtocolSettingsStoreOptions::new("untype", home.path());
    let snapshot = ProtocolSettingsSnapshot::new(
        OperatorState { screenshot: true, ..OperatorState::new(true, false, true, false) },
        TranslationPolicy::ToGreek,
    );
    save_persisted_protocol_settings(&snapshot, &options).unwrap();
    let written = std::fs::read_to_string(protocol_settings_path(&options)).unwrap();
    let date = regex::Regex::new(r#""saved_at" : "(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ)""#).unwrap();
    assert!(date.is_match(&written), "{written}");
    assert_eq!(date.replace(&written, r#""saved_at" : "<DATE>""#), text(&FIXTURE["stateFile"]));

    use std::os::unix::fs::PermissionsExt as _;
    let mode = |path: &std::path::Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    let path = protocol_settings_path(&options);
    assert_eq!(mode(&path), 0o600);
    assert_eq!(mode(path.parent().unwrap()), 0o700);
}

#[test]
fn settings_files_are_read_and_refused_as_in_swift() {
    let mut differences = Differences::default();
    let home = tempfile::tempdir().unwrap();
    let options = ProtocolSettingsStoreOptions::new("untype", home.path());
    let path = protocol_settings_path(&options);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    for case in cases("states") {
        std::fs::write(&path, text(&case[0])).unwrap();
        let read = match load_persisted_protocol_settings(&options) {
            Ok(snapshot) => {
                let snapshot = snapshot.unwrap();
                json!([case[0], bits(&snapshot.operators), snapshot.translation_policy])
            }
            Err(error) => json!([case[0], error.message.replace(path.to_str().unwrap(), "<P>")]),
        };
        differences.check("state file", &case[0], read, case.clone());
    }
}

/// The sentences are those of the Swift functions for the same three paths.
#[test]
fn settings_paths_that_cannot_be_used_are_reported_as_in_swift() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("home");
    let options = ProtocolSettingsStoreOptions::new("untype", &home);
    let path = protocol_settings_path(&options);
    std::fs::create_dir_all(&path).unwrap();
    let snapshot =
        ProtocolSettingsSnapshot::new(OperatorState::new(true, false, true, false), TranslationPolicy::Opposite);
    assert_eq!(
        load_persisted_protocol_settings(&options).unwrap_err().message,
        format!(
            "Failed to read protocol settings state at {}: The file “state.json” couldn’t be opened.",
            path.display()
        )
    );
    assert_eq!(
        save_persisted_protocol_settings(&snapshot, &options).unwrap_err().message,
        format!(
            "Failed to write protocol settings state at {}: The file “state.json” couldn’t be saved in the folder “untype”.",
            path.display()
        )
    );
    let file = home.join("f");
    std::fs::write(&file, "").unwrap();
    let options = ProtocolSettingsStoreOptions::new("untype", &file);
    assert_eq!(
        save_persisted_protocol_settings(&snapshot, &options).unwrap_err().message,
        format!(
            "Failed to write protocol settings state at {}: The file “f” couldn’t be saved in the folder “home”.",
            protocol_settings_path(&options).display()
        )
    );
}

#[test]
fn renderer_output_is_swifts() {
    let mut differences = Differences::default();
    for case in cases("renderer") {
        let output = Arc::new(MemoryOutput::new());
        let mode = OutputMode::from_raw(text(&case[0])).unwrap();
        let renderer = TranscriptRenderer::new(output.clone(), mode, case[1].as_bool().unwrap())
            .with_terminal_columns(case[2].as_i64().unwrap());
        for step in case[3].as_array().unwrap() {
            let input = text(&step[1]);
            match text(&step[0]) {
                "partial" => renderer.partial(input),
                "final" => renderer.r#final(input),
                "turn" => renderer.turn_boundary(),
                "refined" => renderer.refined(input),
                _ => renderer.dispose(),
            }
        }
        differences.check("renderer", case, output.text().as_str(), text(&case[4]));
    }
}

#[test]
fn dictionary_and_corrector_are_swifts() {
    let mut differences = Differences::default();
    for case in cases("dictionary") {
        let mut dictionary = UserDictionary::default();
        for step in case[0].as_array().unwrap() {
            if step[0] == "add" {
                let added = dictionary.add(text(&step[1]));
                differences.check("add", case, json!(added.err().map(|error| error.message)), step[2].clone());
            } else {
                let result = match dictionary.note_heard(text(&step[1]), text(&step[2])) {
                    HeardResult::Correct => "correct".to_string(),
                    HeardResult::Added(heard) => format!("added(\"{heard}\")"),
                    HeardResult::Known(heard) => format!("known(\"{heard}\")"),
                    HeardResult::TakenBy(term) => format!("takenBy(\"{term}\")"),
                };
                differences.check("heard", case, result.as_str(), text(&step[3]));
            }
        }
        // The generator adds two entries with empty words to some of them.
        if text(&case[1]).contains(r#""term" : """#) {
            let mut entries = dictionary.entries().to_vec();
            entries.push(DictionaryEntry::new("").with_heard_as(["  "]));
            entries.push(DictionaryEntry::new("x").with_heard_as([""]));
            dictionary = UserDictionary::new(entries);
        }
        let encoded =
            swift_json::encode(&dictionary, swift_json::Options::PRETTY_SORTED_KEYS_WITHOUT_ESCAPING_SLASHES).unwrap();
        differences.check("file", case, encoded.as_str(), text(&case[1]));
        let corrector = DictionaryCorrector::new(&dictionary);
        for sample in case[2].as_array().unwrap() {
            differences.check(
                "corrected",
                &json!([case[0], sample[0]]),
                corrector.apply(text(&sample[0])).as_str(),
                text(&sample[1]),
            );
        }
    }
}

#[test]
fn dictionary_files_are_read_and_refused_as_in_swift() {
    let mut differences = Differences::default();
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("d.json");
    for case in cases("dictionaryFiles") {
        std::fs::write(&path, text(&case[0])).unwrap();
        let read = match UserDictionaryStore::load(&path) {
            Ok(dictionary) => {
                dictionary.entries().iter().map(|entry| json!([entry.term, entry.heard_as])).collect::<Value>()
            }
            Err(error) => json!(error.message.replace(path.to_str().unwrap(), "<P>")),
        };
        differences.check("dictionary file", &case[0], read, case[1].clone());
    }
}

#[test]
fn cleaning_and_comparing_words_are_swifts() {
    let mut differences = Differences::default();
    for case in cases("cleaned") {
        differences.check("cleaned", &case[0], UserDictionary::cleaned(text(&case[0])).as_str(), text(&case[1]));
        differences.check("heard", &case[0], UserDictionary::cleaned_heard(text(&case[0])).as_str(), text(&case[2]));
    }
    for case in cases("same") {
        let (left, right) = (text(&case[0]), text(&case[1]));
        differences.check("same", case, swift_compat::equal_case_insensitive(left, right), case[2] == true);
        differences.check("equal", case, swift_compat::strings_equal(left, right), case[3] == true);
        differences.check("lowercased", case, swift_compat::lowercased(left).as_str(), text(&case[4]));
    }
}

#[test]
fn timeline_is_swifts() {
    let mut differences = Differences::default();
    for case in cases("timeline") {
        let mut timeline = UntypeUITimelineState::default();
        for step in case[0].as_array().unwrap() {
            let (input, time) = (text(&step[1]), step[2].as_str());
            match text(&step[0]) {
                "partial" => timeline.update_partial(input),
                "final" => timeline.commit_final_with(input, "f", time),
                "processed" => timeline.commit_processed_with(input, "p", time),
                "error" => timeline.commit_error_with(input, "e", time),
                "seal" => timeline.seal_current_turn(),
                "clear" => timeline.clear(),
                _ => timeline.clear_partial(),
            }
        }
        differences.check("export", case, timeline.export_plain_text().as_str(), text(&case[1]));
        differences.check("items", case, timeline.visible_item_count(), case[2].as_i64().unwrap());
        differences.check("history items", case, timeline.conversation_history_item_count(), case[3].as_i64().unwrap());
        let history: Value = timeline
            .conversation_history()
            .iter()
            .map(|turn| {
                let records: Vec<Value> = turn
                    .records
                    .iter()
                    .map(|record| json!([record.id, record.kind.as_str(), record.label, record.status, record.text]))
                    .collect();
                json!([turn.id, turn.title, turn.time, turn.status, turn.user_text, records])
            })
            .collect();
        differences.check("history", case, history, case[4].clone());
    }
}

/// Pairs and foldings read off Foundation one by one.
#[test]
fn foundation_text_oddities_are_kept() {
    // `compare(_:options: [.caseInsensitive])` is not symmetric for ß.
    assert!(swift_compat::equal_case_insensitive("sx", "ß"));
    assert!(!swift_compat::equal_case_insensitive("ß", "sx"));
    assert!(!swift_compat::equal_case_insensitive("s", "ß"));
    assert!(!swift_compat::equal_case_insensitive("ex", "é"));
    assert!(!swift_compat::equal_case_insensitive("İ", "i"));
    assert_eq!(swift_compat::lowercased("ΤΕΛΟΣ ΟΣ Σ"), "τελοσ οσ σ");
    let fold = swift_compat::folding_diacritics_and_case;
    assert_eq!(fold("ᾼᾳΐς ẞﬁ"), "ααισ ssfi");
    assert_eq!(fold("a\u{9be}\u{301}"), "a");
    assert_eq!(fold("か\u{301}が"), "かが");
    assert_eq!(fold("\u{510}\u{301}"), "\u{511}\u{301}");
    assert_eq!(fold("\u{958}\u{1C80}"), "\u{958}\u{1C80}");
    assert_eq!(fold("\u{1DE8}\u{20DF}"), "\u{20DF}\u{1DE8}");
}
