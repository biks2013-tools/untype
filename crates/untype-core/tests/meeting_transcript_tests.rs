//! Port of Tests/UntypeMacTests/MeetingTranscriptTests.swift
//!
//! Left for the modules it needs:
//! `meetingPreferencesDefaultToEnglishAndThreeMinutesAndRoundTrip`
//! (UntypeUISettings, MeetingPreferences).
#![cfg(feature = "meeting")]

use std::fs;
use std::path::Path;

use jiff::Timestamp;
use jiff::civil::date;
use jiff::tz::TimeZone;
use serde_json::json;
use untype_core::meeting_transcript::*;

fn token(text: &str, start: Option<i64>, end: Option<i64>) -> MeetingToken {
    MeetingToken { language: Some("en".to_string()), start_ms: start, end_ms: end, ..MeetingToken::new(text, true) }
}

fn some(text: &str) -> Option<String> {
    Some(text.to_string())
}

fn athens() -> TimeZone {
    TimeZone::get("Europe/Athens").unwrap()
}

fn at(year: i16, month: i8, day: i8, hour: i8, minute: i8) -> Timestamp {
    athens().to_timestamp(date(year, month, day).at(hour, minute, 0, 0)).unwrap()
}

fn last(path: &Path) -> &str {
    path.file_name().unwrap().to_str().unwrap()
}

fn strings(texts: &[&str]) -> Vec<String> {
    texts.iter().map(|text| text.to_string()).collect()
}

#[test]
fn aggregator_ends_segments_at_markers_and_ignores_non_final_tokens() {
    let mut aggregator = MeetingTokenAggregator::new(MeetingSide::You).with_offset_ms(1_000);
    assert!(
        aggregator
            .add(&[
                token("Hel", Some(0), Some(200)),
                token("lo", Some(200), Some(400)),
                MeetingToken { is_final: false, ..token(" there", None, None) },
            ])
            .is_empty()
    );
    let done = aggregator.add(&[token(" world", Some(400), Some(700)), token("<end>", None, None)]);
    assert_eq!(done, [MeetingSegment::new(1_000, 1_700, MeetingSide::You, None, some("en"), "Hello world")]);
    assert_eq!(aggregator.flush(), None);
}

#[test]
fn aggregator_splits_the_call_side_when_the_speaker_changes() {
    let mut aggregator = MeetingTokenAggregator::new(MeetingSide::Call);
    let done = aggregator.add(&[
        MeetingToken { speaker: some("1"), ..token("Yes,", Some(0), Some(300)) },
        MeetingToken { speaker: some("1"), ..token(" agreed.", Some(300), Some(600)) },
        MeetingToken { speaker: some("2"), language: some("el"), ..token("Συμφωνώ", Some(700), Some(1_100)) },
    ]);
    assert_eq!(done.len(), 1);
    assert_eq!(done[0].speaker.as_deref(), Some("1"));
    assert_eq!(done[0].text, "Yes, agreed.");
    let last = aggregator.flush().unwrap();
    assert_eq!(last.speaker.as_deref(), Some("2"));
    assert_eq!(last.language.as_deref(), Some("el"));
    assert_eq!(last.text, "Συμφωνώ");
}

#[test]
fn tokens_are_parsed_from_soniox_frames() {
    let parsed = MeetingToken::parse(&[
        json!({"text": "Γεια", "is_final": true, "speaker": "2", "language": "el", "start_ms": 120, "end_ms": 480}),
        json!({"text": "<end>", "is_final": true}),
        json!({"is_final": true}),
    ]);
    assert_eq!(parsed.len(), 2);
    assert_eq!(
        parsed[0],
        MeetingToken {
            text: "Γεια".to_string(),
            is_final: true,
            speaker: some("2"),
            language: some("el"),
            start_ms: Some(120),
            end_ms: Some(480),
        }
    );
    assert!(parsed[1].is_marker());
}

#[test]
fn transcript_lines_name_the_speakers_and_keep_the_language_in_the_original() {
    let call = MeetingSegment::new(735_400, 737_000, MeetingSide::Call, some("spk:3"), some("el"), "Συμφωνώ.")
        .with_english(some("I agree."));
    let you = MeetingSegment::new(5_000, 6_000, MeetingSide::You, None, some("en"), "Good morning.");
    assert_eq!(MeetingTranscriptFormat::original_line(&call), "[00:12:15] Speaker 3 [el]: Συμφωνώ.");
    assert_eq!(MeetingTranscriptFormat::english_line(&call), "[00:12:15] Speaker 3: I agree.");
    assert_eq!(MeetingTranscriptFormat::english_line(&you), "[00:00:05] You: Good morning.");
    assert_eq!(MeetingTranscriptFormat::ordered(&[call.clone(), you.clone()]), [you, call]);
}

#[test]
fn meeting_folder_names_follow_the_start_time() {
    let start = at(2026, 11, 11, 14, 30);
    assert_eq!(MeetingTranscriptFormat::folder_name_with(start, &athens()), "recording-2026-11-11-14-30");
}

#[test]
fn silence_monitor_stops_only_after_the_limit_without_speech() {
    let mut monitor = MeetingSilenceMonitor::new(180.0, 100.0);
    assert!(!monitor.should_stop(279.0));
    monitor.speech_heard(250.0);
    assert!(!monitor.should_stop(400.0));
    assert!(monitor.should_stop(430.0));
    assert!(!MeetingSilenceMonitor::new(0.0, 0.0).should_stop(10_000.0));
}

#[test]
fn translation_chunks_respect_limits_and_answers_are_matched_line_by_line() {
    let counts = |chunks: Vec<Vec<String>>| chunks.iter().map(Vec::len).collect::<Vec<_>>();
    let lines: Vec<String> = (1..=7).map(|number| format!("line {number}")).collect();
    assert_eq!(counts(MeetingTranslationChunks::chunks_with(&lines, 1_000, 3)), [3, 3, 1]);
    assert_eq!(counts(MeetingTranslationChunks::chunks_with(&strings(&["aaaa", "bbbb", "cccc"]), 8, 10)), [2, 1]);

    assert_eq!(MeetingTranslationChunks::request(&strings(&["Γεια", "Τι\nκάνεις"])), "1|Γεια\n2|Τι κάνεις");
    assert_eq!(
        MeetingTranslationChunks::parse("2|How are you\n1| Hello ", 2),
        Some(strings(&["Hello", "How are you"]))
    );
    assert_eq!(MeetingTranslationChunks::parse("1|Hello", 2), None);
}

#[test]
fn meeting_names_keep_the_date_and_are_safe_file_names() {
    assert_eq!(MeetingNaming::date_prefix("2026-11-11 14.30 (2)").as_deref(), Some("2026-11-11 14.30"));
    assert_eq!(MeetingNaming::date_prefix("Notes"), None);
    assert_eq!(MeetingNaming::sanitize(" \"Budget: Q1/Q2 review\". "), "Budget Q1 Q2 review");
    // The ntakker form: <title>-recording-<date>, with - for spaces.
    assert_eq!(
        MeetingNaming::folder_name("recording-2026-11-11-14-30", "Budget review with Maria"),
        "Budget-review-with-Maria-recording-2026-11-11-14-30"
    );
    assert_eq!(
        MeetingNaming::folder_name("Old-title-recording-2026-11-11-14-30", "New title"),
        "New-title-recording-2026-11-11-14-30"
    );
    assert_eq!(
        MeetingNaming::folder_name("recording-2026-11-11-14-30 (2)", "Budget"),
        "Budget-recording-2026-11-11-14-30"
    );
    assert_eq!(MeetingNaming::folder_name("recording-2026-11-11-14-30", "  "), "recording-2026-11-11-14-30");
    // Folders made before take the new form when named.
    assert_eq!(
        MeetingNaming::folder_name_with("2026-11-11 14.30", "Budget review", &athens()),
        "Budget-review-recording-2026-11-11-14-30"
    );
    assert_eq!(
        MeetingNaming::folder_name_with("2026-11-11 14.30 – Old title", "New title", &athens()),
        "New-title-recording-2026-11-11-14-30"
    );
    assert_eq!(MeetingNaming::folder_name("Notes", "Budget"), "Budget-Notes");
}

#[test]
fn meeting_folder_names_give_back_their_stem_and_title() {
    assert_eq!(MeetingNaming::stem("recording-2026-11-11-14-30"), some("recording-2026-11-11-14-30"));
    assert_eq!(MeetingNaming::stem("ai-strategy-recording-2026-11-12-14-11"), some("recording-2026-11-12-14-11"));
    assert_eq!(MeetingNaming::stem("2026-11-11 14.30"), None);
    assert_eq!(MeetingNaming::title("recording-2026-11-11-14-30"), None);
    assert_eq!(MeetingNaming::title("recording-2026-11-11-14-30 (2)"), None);
    assert_eq!(MeetingNaming::title("ai-strategy-recording-2026-11-12-14-11"), some("ai-strategy"));
    assert_eq!(MeetingNaming::title("2026-11-11 14.30"), None);
    assert_eq!(MeetingNaming::title("2026-11-11 14.30 – Budget review"), some("Budget review"));
    assert_eq!(MeetingNaming::title("Notes"), None);
}

#[test]
fn renaming_an_older_meeting_moves_the_folder_and_its_main_transcript() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("2026-11-11 14.30");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("transcript.txt"), "english").unwrap();
    fs::write(folder.join("transcript.original.txt"), "original").unwrap();

    let named = MeetingNaming::rename(&folder, "Budget review with Maria").unwrap();
    assert_eq!(last(&named), "Budget-review-with-Maria-recording-2026-11-11-14-30");
    assert_eq!(
        last(&MeetingNaming::main_transcript(&named)),
        "Budget-review-with-Maria-recording-2026-11-11-14-30.txt"
    );
    assert_eq!(fs::read_to_string(MeetingNaming::main_transcript(&named)).unwrap(), "english");
    assert!(named.join("transcript.original.txt").exists());

    let renamed = MeetingNaming::rename(&named, "Q1 numbers with John").unwrap();
    assert_eq!(last(&renamed), "Q1-numbers-with-John-recording-2026-11-11-14-30");
    assert_eq!(fs::read_to_string(MeetingNaming::main_transcript(&renamed)).unwrap(), "english");
}

#[test]
fn renaming_keeps_the_names_of_files_that_carry_the_recording_stem() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("recording-2026-11-11-14-30");
    fs::create_dir_all(&folder).unwrap();
    let names = MeetingFileNames::new("recording-2026-11-11-14-30");
    fs::write(folder.join(names.main_transcript()), "english").unwrap();
    fs::write(folder.join(names.original_transcript()), "original").unwrap();
    assert_eq!(last(&MeetingNaming::main_transcript(&folder)), names.main_transcript());
    assert_eq!(last(&MeetingNaming::original_transcript(&folder).unwrap()), names.original_transcript());

    let named = MeetingNaming::rename(&folder, "Budget review with Maria").unwrap();
    assert_eq!(last(&named), "Budget-review-with-Maria-recording-2026-11-11-14-30");
    assert_eq!(last(&MeetingNaming::main_transcript(&named)), names.main_transcript());
    assert_eq!(fs::read_to_string(MeetingNaming::main_transcript(&named)).unwrap(), "english");
    let mut found: Vec<String> =
        fs::read_dir(&named).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
    found.sort();
    let mut wanted = [names.original_transcript(), names.main_transcript()];
    wanted.sort();
    assert_eq!(found, wanted);
}

#[test]
fn titles_keep_the_topic_and_people_separator() {
    assert_eq!(MeetingNaming::sanitize("Onboarding plan · Maria"), "Onboarding plan · Maria");
    assert_eq!(MeetingNaming::slug("Onboarding plan · Maria"), "Onboarding-plan-Maria");
    assert_eq!(
        MeetingNaming::folder_name("recording-2026-11-11-22-59", "Onboarding plan · Maria"),
        "Onboarding-plan-Maria-recording-2026-11-11-22-59"
    );
}

#[test]
fn live_text_keeps_final_words_and_replaces_pending_ones() {
    let mut live = MeetingLiveText::new();
    assert_eq!(live.add(&[MeetingToken::new("Budget", false)]), "Budget");
    assert_eq!(live.add(&[MeetingToken::new("Budget", true), MeetingToken::new(" revue", false)]), "Budget revue");
    assert_eq!(
        live.add(&[
            MeetingToken::new(" review", true),
            MeetingToken::new("<end>", true),
            MeetingToken::new("  with Maria", false),
        ]),
        "Budget review with Maria"
    );
    assert_eq!(live.add(&[]), "Budget review");
    assert_eq!(live.text(), "Budget review");
}

#[test]
fn friendly_date_reads_the_folder_date_as_people_say_it() {
    let now = at(2026, 11, 11, 23, 30);
    let friendly = |name: &str| MeetingNaming::friendly_date_with(name, now, &athens());
    assert_eq!(friendly("2026-11-11 22.38"), some("Today 22:38"));
    assert_eq!(friendly("2026-11-10 09.05 – Budget"), some("Yesterday 09:05"));
    assert_eq!(friendly("2026-10-02 14.00"), some("2 Oct 14:00"));
    assert_eq!(friendly("Budget review"), None);
    assert_eq!(friendly("recording-2026-11-11-22-38"), some("Today 22:38"));
    assert_eq!(friendly("Budget-review-recording-2026-11-10-09-05"), some("Yesterday 09:05"));
}
