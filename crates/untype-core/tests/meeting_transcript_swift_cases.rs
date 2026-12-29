//! Not in the Swift tests: `fixtures/meeting_transcript_cases.json` holds what
//! MeetingTranscript.swift and AppleNotesHTML.swift (compiled from
//! Sources/UntypeCore) gave for many inputs. The port must give the same.
#![cfg(feature = "meeting")]

use std::fmt::Debug;
use std::sync::LazyLock;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde::Serialize;
use serde_json::Value;
use untype_core::apple_notes_html::AppleNotesHTML;
use untype_core::meeting_transcript::*;
use untype_core::swift_json;

static CASES: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(include_str!("fixtures/meeting_transcript_cases.json")).unwrap());

fn cases(key: &str) -> &'static Vec<Value> {
    CASES[key].as_array().unwrap()
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap()
}

fn optional(value: &Value) -> Option<String> {
    value.as_str().map(str::to_string)
}

fn strings(value: &Value) -> Vec<String> {
    value.as_array().unwrap().iter().map(|item| text(item).to_string()).collect()
}

fn json<T: Serialize>(value: &T) -> String {
    swift_json::encode(value, swift_json::Options::SORTED_KEYS_WITHOUT_ESCAPING_SLASHES).unwrap()
}

fn segments(value: &Value) -> Vec<MeetingSegment> {
    value.as_array().unwrap().iter().map(|item| serde_json::from_str(text(item)).unwrap()).collect()
}

fn token(value: &Value) -> MeetingToken {
    MeetingToken {
        text: text(&value["text"]).to_string(),
        is_final: value["final"].as_bool().unwrap(),
        speaker: optional(&value["speaker"]),
        language: optional(&value["language"]),
        start_ms: value["start"].as_i64(),
        end_ms: value["end"].as_i64(),
    }
}

fn tokens(value: &Value) -> Vec<MeetingToken> {
    value.as_array().unwrap().iter().map(token).collect()
}

/// A Swift `Date`: the bits of its `timeIntervalSinceReferenceDate`.
fn date(value: &Value) -> Timestamp {
    let seconds = f64::from_bits(text(value).parse().unwrap());
    let whole = seconds.floor();
    let nanoseconds = ((seconds - whole) * 1e9).round() as i128;
    Timestamp::from_nanosecond((whole as i128 + 978_307_200) * 1_000_000_000 + nanoseconds).unwrap()
}

fn zone(value: &Value) -> TimeZone {
    TimeZone::get(text(value)).unwrap()
}

/// Collects every difference, so that one run shows them all.
#[derive(Default)]
struct Differences(Vec<String>);

impl Differences {
    fn check<T: PartialEq + Debug>(&mut self, input: impl Debug, got: T, want: T) {
        if got != want {
            self.0.push(format!("{input:?}\n   rust {got:?}\n  swift {want:?}"));
        }
    }
}

impl Drop for Differences {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let shown: Vec<_> = self.0.iter().take(15).cloned().collect();
            assert!(self.0.is_empty(), "{} differences\n{}", self.0.len(), shown.join("\n"));
        }
    }
}

#[test]
fn token_streams_give_the_same_segments_and_live_text() {
    let mut differences = Differences::default();
    for (index, case) in cases("streams").iter().enumerate() {
        let mut aggregator = MeetingTokenAggregator::new(MeetingSide::from_raw(text(&case["side"])).unwrap())
            .with_offset_ms(case["offset"].as_i64().unwrap())
            .with_room_speakers(case["room"].as_bool().unwrap());
        let mut live = MeetingLiveText::new();
        let mut filter = case["lead"]
            .as_i64()
            .map(|lead| MeetingUserVoiceFilter::new(lead).with_keeps_others(case["keeps"].as_bool().unwrap()));
        for (number, frame) in case["frames"].as_array().unwrap().iter().enumerate() {
            let at = |what: &str| format!("stream {index} frame {number} {what}");
            let mut used = tokens(&frame["tokens"]);
            if let Some(filter) = &mut filter {
                used = filter.filter(&used);
                differences.check(at("filtered"), &used, &tokens(&frame["filtered"]));
                differences.check(at("user"), filter.user_speaker(), optional(&frame["user"]));
                let counts = serde_json::json!([
                    filter.kept_words(),
                    filter.dropped_words(),
                    filter.room_speaker_count()
                ]);
                differences.check(at("counts"), &counts, &frame["counts"]);
            }
            let done: Vec<String> = aggregator.add(&used).iter().map(json).collect();
            differences.check(at("done"), done, strings(&frame["done"]));
            differences.check(at("progress"), aggregator.in_progress_text(&used).as_str(), text(&frame["progress"]));
            differences.check(at("live"), live.add(&used).as_str(), text(&frame["live"]));
            if let Some(after) = frame.get("after") {
                let sentence = aggregator.flush_through_last_sentence_end().map(|segment| json(&segment));
                differences.check(at("sentence"), sentence, optional(&frame["sentence"]));
                differences.check(at("after"), aggregator.in_progress_text(&used).as_str(), text(after));
            }
        }
        differences.check(index, aggregator.flush().map(|segment| json(&segment)), optional(&case["last"]));
    }
}

#[test]
fn transcript_lines_and_order() {
    let mut differences = Differences::default();
    for case in cases("lines") {
        let segment: MeetingSegment = serde_json::from_str(text(&case["segment"])).unwrap();
        differences.check(&segment, json(&segment).as_str(), text(&case["segment"]));
        differences.check(&segment, MeetingTranscriptFormat::original_line(&segment).as_str(), text(&case["original"]));
        differences.check(&segment, MeetingTranscriptFormat::english_line(&segment).as_str(), text(&case["english"]));
    }
    for case in cases("ordered") {
        let ordered = MeetingTranscriptFormat::ordered(&segments(&case["in"]));
        let texts: Vec<String> = ordered.into_iter().map(|segment| segment.text).collect();
        differences.check(case, texts, strings(&case["out"]));
    }
}

#[test]
fn per_side_transcript_files() {
    let id = regex::Regex::new(r#""id":"[0-9A-F]{8}(-[0-9A-F]{4}){3}-[0-9A-F]{12}""#).unwrap();
    let mut differences = Differences::default();
    for case in cases("sidecar") {
        let list = segments(&case["segments"]);
        for side in [MeetingSide::You, MeetingSide::Call] {
            let file = MeetingSidecarLine::file(&list, side, date(&case["start"]));
            let file = id.replace_all(&file, r#""id":"ID""#);
            differences.check(side, file.as_ref(), text(&case[side.as_str()]));
        }
    }
    for case in cases("times") {
        let segment = MeetingSegment::new(case[1].as_i64().unwrap(), 0, MeetingSide::You, None, None, "t");
        let line = MeetingSidecarLine::new_with_id(&segment, date(&case[0]), "i");
        differences.check((date(&case[0]), &case[1]), line.timestamp.as_str(), text(&case[2]));
    }
}

#[test]
fn file_names_from_the_start_in_many_time_zones() {
    let mut differences = Differences::default();
    for case in cases("stems") {
        let names = MeetingFileNames::from_start_with(date(&case[1]), &zone(&case[0]));
        differences.check(case, names.stem.as_str(), text(&case[2]));
    }
    let names = MeetingFileNames::new("recording-2026-11-11-14-30");
    let all = vec![
        names.microphone_audio(),
        names.system_audio(),
        names.mixed_audio(),
        names.main_transcript(),
        names.original_transcript(),
        names.microphone_transcript(),
        names.system_transcript(),
        names.segments(),
        names.attachments(),
        names.studio_metadata(),
    ];
    assert_eq!(all, strings(&CASES["files"]));
}

#[test]
fn folder_dates_in_many_time_zones() {
    let mut differences = Differences::default();
    for case in cases("dates") {
        let (zone, name) = (zone(&case[0]), text(&case[1]));
        let want = (!case[3].is_null()).then(|| date(&case[3]));
        differences.check(case, MeetingNaming::date(name, &zone), want);
        differences.check(case, MeetingNaming::friendly_date_with(name, date(&case[2]), &zone), optional(&case[4]));
        differences.check(case, MeetingNaming::folder_name_with(name, "New title", &zone).as_str(), text(&case[5]));
    }
}

#[test]
fn folder_names_titles_and_notes() {
    let mut differences = Differences::default();
    for case in cases("names") {
        let name = text(&case[0]);
        differences.check(("stem", name), MeetingNaming::stem(name), optional(&case[1]));
        differences.check(("prefix", name), MeetingNaming::date_prefix(name), optional(&case[2]));
        differences.check(("title", name), MeetingNaming::title(name), optional(&case[3]));
        differences.check(("slug", name), MeetingNaming::slug(name).as_str(), text(&case[4]));
        differences.check(("sanitize", name), MeetingNaming::sanitize(name).as_str(), text(&case[5]));
        differences.check(("sanitize 7", name), MeetingNaming::sanitize_with(name, 7).as_str(), text(&case[6]));
        let folder = MeetingNaming::folder_name("recording-2026-11-11-14-30", name);
        differences.check(("folder", name), folder.as_str(), text(&case[7]));
        differences.check(("html", name), AppleNotesHTML::body(name, name).as_str(), text(&case[8]));
        let request = MeetingTranslationChunks::request(&[name.to_string(), "b".to_string()]);
        differences.check(("request", name), request.as_str(), text(&case[9]));
    }
    for case in cases("long") {
        differences.check(case, MeetingNaming::sanitize(text(&case[0])).as_str(), text(&case[1]));
        differences.check(case, MeetingNaming::slug(text(&case[0])).as_str(), text(&case[2]));
    }
    let spaced: Vec<u64> = (0..=0x10FFFF)
        .filter_map(char::from_u32)
        .filter(|scalar| MeetingNaming::sanitize(&format!("a{scalar}b")) == "a b")
        .map(|scalar| u64::from(u32::from(scalar)))
        .collect();
    let want: Vec<u64> = cases("spaced").iter().map(|value| value.as_u64().unwrap()).collect();
    assert_eq!(spaced, want);
}

#[test]
fn translation_chunks() {
    let mut differences = Differences::default();
    let lists = |value: &Value| -> Vec<Vec<String>> { value.as_array().unwrap().iter().map(strings).collect() };
    for case in cases("chunks") {
        let lines = strings(&case["lines"]);
        let (characters, max) = (case["chars"].as_i64().unwrap(), case["max"].as_i64().unwrap());
        differences.check(case, MeetingTranslationChunks::chunks_with(&lines, characters, max), lists(&case["out"]));
        differences.check(case, MeetingTranslationChunks::request(&lines).as_str(), text(&case["request"]));
    }
    let case = &CASES["default_chunks"];
    assert_eq!(MeetingTranslationChunks::chunks(&strings(&case["lines"])), lists(&case["out"]));
    for case in cases("parse") {
        let parsed = MeetingTranslationChunks::parse(text(&case[0]), case[1].as_u64().unwrap() as usize);
        differences.check(case, parsed, (!case[2].is_null()).then(|| strings(&case[2])));
    }
}

#[test]
fn silence_monitor() {
    for case in cases("silence") {
        let number = |index: usize| case[index].as_f64().unwrap();
        let mut monitor = MeetingSilenceMonitor::new(number(0), number(1));
        monitor.speech_heard(number(2));
        assert_eq!(monitor.should_stop(number(3)), case[4].as_bool().unwrap(), "{case}");
        assert_eq!(monitor.last_speech(), number(5), "{case}");
    }
}

#[test]
fn tokens_and_segments_are_read_as_foundation_reads_them() {
    let mut differences = Differences::default();
    for case in cases("tokens") {
        let raw: Vec<Value> = serde_json::from_str(text(&case["json"])).unwrap();
        differences.check(case, MeetingToken::parse(&raw), tokens(&case["out"]));
    }
    for case in cases("decode") {
        let segment = serde_json::from_str::<MeetingSegment>(text(&case[0])).ok();
        differences.check(case, segment.map(|segment| json(&segment)), optional(&case[1]));
    }
}

#[test]
fn prompts_and_languages() {
    let prompts = [MeetingTranslationChunks::SYSTEM_PROMPT, MeetingNaming::TITLE_PROMPT];
    assert_eq!(prompts.to_vec(), strings(&CASES["prompts"]));
    let languages: Vec<Vec<String>> = cases("languages").iter().map(strings).collect();
    let ours: Vec<Vec<String>> = MeetingTranscriptLanguage::ALL_CASES
        .iter()
        .map(|language| vec![language.as_str().to_string(), language.title().to_string()])
        .collect();
    assert_eq!(ours, languages);
    assert_eq!(MeetingTranscriptLanguage::from_raw("fr"), None);
}

/// `fixtures/meeting_rename_cases.json`: folders renamed by Swift, with what
/// was on disk before and after.
#[test]
fn renamed_folders_and_their_transcripts() {
    let cases: Vec<Value> = serde_json::from_str(include_str!("fixtures/meeting_rename_cases.json")).unwrap();
    let last = |path: &std::path::Path| path.file_name().unwrap().to_string_lossy().into_owned();
    let mut differences = Differences::default();
    for case in &cases {
        let root = tempfile::tempdir().unwrap();
        for file in strings(&case["made"]) {
            let path = root.path().join(&file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, file).unwrap();
        }
        let folder = root.path().join(text(&case["folder"]));
        differences.check(case, last(&MeetingNaming::main_transcript(&folder)).as_str(), text(&case["main"]));
        let original = MeetingNaming::original_transcript(&folder).map(|path| last(&path));
        differences.check(case, original, optional(&case["original"]));
        let (result, error) = match MeetingNaming::rename(&folder, text(&case["title"])) {
            Ok(target) => (last(&target), String::new()),
            Err(error) => {
                let sentence = untype_core::swift_compat::localized_description(&error);
                (String::new(), sentence.replace(&last(root.path()), "ROOT"))
            }
        };
        differences.check(case, result.as_str(), text(&case["result"]));
        differences.check(case, error.as_str(), text(&case["error"]));
        let mut after = Vec::new();
        for folder in std::fs::read_dir(root.path()).unwrap() {
            let folder = folder.unwrap();
            for file in std::fs::read_dir(folder.path()).unwrap() {
                let path = file.unwrap().path();
                let name = format!("{}/{}", folder.file_name().to_string_lossy(), last(&path));
                after.push(vec![name, std::fs::read_to_string(&path).unwrap()]);
            }
        }
        let mut want: Vec<Vec<String>> = case["after"].as_array().unwrap().iter().map(strings).collect();
        after.sort();
        want.sort();
        differences.check(case, after, want);
    }
}

/// `fixtures/file_url_decomposition_cases.json`: a name, and the same name
/// after `URL.appendingPathComponent(_:)`.
#[test]
fn file_urls_decompose_names() {
    let cases: Vec<[String; 2]> =
        serde_json::from_str(include_str!("fixtures/file_url_decomposition_cases.json")).unwrap();
    let mut differences = Differences::default();
    for [name, want] in cases {
        let got = untype_core::swift_compat::file_system_representation(&format!("x{name}"));
        differences.check(&name, got, format!("x{want}"));
    }
}
