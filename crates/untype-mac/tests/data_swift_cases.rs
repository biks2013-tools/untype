//! The data group against what the real Swift code gave for the same inputs
//! (`fixtures/data_group.json`, written by a Swift program that calls
//! `UntypeMac` of untype-s; macOS 27).
#![cfg(feature = "data")]

mod data_support;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use data_support::{patch_from_json, printed, write_state};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use serde::Serialize;
use serde_json::{Value, json};
use untype_core::config_resolver::ConfigResolver;
use untype_core::llm_failure_notice::{LLMFailureCause, LLMIdentity, LLMSetupProblem, LLMSlot};
use untype_core::meeting_transcript::MeetingFileNames;
use untype_core::protocol_state_machine::OperatorKey;
use untype_core::resolved_config::{LLMConfig, LLMProvider, OperatorState, ResolvedConfig};
use untype_core::swift_compat::{self, DecodingError, JSONDecodable as _};
use untype_core::swift_json::{self, Options};
use untype_core::untype_error::UntypeError;
use untype_mac::focused_input_delivery::FocusedInputDeliveryError;
use untype_mac::keystroke_forwarding_apps::KeystrokeForwardingApps;
use untype_mac::llm_setup::{LLMConnectionCheck, LLMConnectionCheckOutcome, LLMSetup};
use untype_mac::mac_os_permission_status::UntypePermissionStatus;
use untype_mac::meeting_attachments::{
    MeetingAttachmentIndex, MeetingAttachmentResult, MeetingAttachmentStore, MeetingClipboardContent,
    MeetingClipboardImage,
};
use untype_mac::meeting_calendar::{CalendarAttendee, CalendarCommand, MeetingCalendar, is_emoji_decoration};
use untype_mac::release_latency_logger::{
    ReleaseLatencyDurations, ReleaseLatencyFocusedInput, ReleaseLatencyJsonlLogger, ReleaseLatencyLogRecord,
    ReleaseLatencyLogWriting as _, release_latency_timestamp, standardized_file_path,
};
use untype_mac::selection_hotkey::{PushToActChoice, SelectionHotkeyPlan};
use untype_mac::untype_overlay_layout::{
    UntypeOverlayLayout, UntypeOverlayOperators, UntypeOverlaySummary, UntypeWaveform, UntypeWaveformBuffer,
};
use untype_mac::untype_ui_settings::{
    MeetingPreferences, UntypeOverlayPosition, UntypeUISettings, UntypeUISettingsPatch, UntypeUISettingsStore,
};

static FIXTURE: LazyLock<Value> = LazyLock::new(|| {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/data_group.json");
    // With every number read exactly, which `serde_json` alone does not do.
    swift_compat::decode_json_exact(&std::fs::read(path).unwrap()).unwrap()
});

fn output(name: &str) -> &'static Value {
    &FIXTURE["outputs"][name]
}

/// Every input of a section with what Swift made of it; all differences are
/// reported together.
fn check(name: &str, port: impl Fn(&Value) -> Value) {
    let inputs = FIXTURE["inputs"][name].as_array().unwrap();
    let outputs = output(name).as_array().unwrap();
    assert_eq!(inputs.len(), outputs.len());
    assert!(!inputs.is_empty());
    let mut wrong = Vec::new();
    for (index, (input, expected)) in inputs.iter().zip(outputs).enumerate() {
        let actual = port(input);
        if !same(&actual, expected) {
            wrong.push(format!("#{index} {input}\n  swift {expected}\n  rust  {actual}"));
        }
    }
    let count = wrong.len();
    wrong.truncate(8);
    assert!(wrong.is_empty(), "{count} of {} differ in {name}:\n{}", inputs.len(), wrong.join("\n"));
}

/// Equality with `1` and `1.0` the same: the fixture went through
/// `JSONSerialization`. (Text that Swift encoded is compared as text.)
fn same(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Number(left), Value::Number(right)) => left.as_f64() == right.as_f64(),
        (Value::Array(left), Value::Array(right)) => {
            left.len() == right.len() && left.iter().zip(right).all(|(left, right)| same(left, right))
        }
        (Value::Object(left), Value::Object(right)) => {
            left.len() == right.len()
                && left.iter().all(|(key, value)| right.get(key).is_some_and(|other| same(value, other)))
        }
        _ => left == right,
    }
}

fn encoded<T: Serialize>(value: &T) -> String {
    swift_json::encode(value, Options::SORTED_KEYS_WITHOUT_ESCAPING_SLASHES).unwrap()
}

fn attempt<T: Into<Value>>(result: Result<T, UntypeError>) -> Value {
    match result {
        Ok(value) => value.into(),
        Err(error) => json!({ "error": error.diagnostic_line() }),
    }
}

fn mask_saved_at(file: &str) -> String {
    let form = regex::Regex::new(r#""saved_at" : "\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ""#).unwrap();
    assert!(form.is_match(file), "{file}");
    form.replace(file, r#""saved_at" : "<now>""#).into_owned()
}

fn applied(patches: &Value) -> Result<UntypeUISettings, UntypeError> {
    patches
        .as_array()
        .unwrap()
        .iter()
        .try_fold(UntypeUISettings::default(), |settings, patch| settings.merged(&patch_from_json(patch)))
}

fn optional(value: &Value) -> Option<String> {
    value.as_str().map(str::to_string)
}

fn shell_of(value: &Value) -> HashMap<String, String> {
    serde_json::from_value(value.clone()).unwrap()
}

fn permissions() -> UntypePermissionStatus {
    UntypePermissionStatus::new("authorized", "not trusted")
}

// MARK: - ui-state.json

#[test]
fn default_settings_are_swifts() {
    assert_eq!(encoded(&UntypeUISettings::default()), output("patch_dumps_default").as_str().unwrap());
}

#[test]
fn patches_give_the_settings_the_file_and_the_arguments_of_swift() {
    check("patches", |patches| {
        attempt(applied(patches).map(|settings| {
            let home = tempfile::tempdir().unwrap();
            UntypeUISettingsStore::save_with(&settings, home.path()).unwrap();
            let file = std::fs::read_to_string(UntypeUISettingsStore::path_with(home.path())).unwrap();
            let again = UntypeUISettingsStore::load_with(home.path()).unwrap();
            json!({
                "settings": encoded(&settings),
                "file": mask_saved_at(&file),
                "args": settings.session_arguments().unwrap(),
                "reloads": encoded(&again) == encoded(&settings),
            })
        }))
    });
}

#[test]
fn hotkeys_are_normalized_as_in_swift() {
    check("hotkeys", |hotkey| {
        attempt(
            UntypeUISettings::default()
                .merged(&UntypeUISettingsPatch {
                    hotkey: optional(hotkey),
                    selection_hotkey_enabled: Some(false),
                    ..Default::default()
                })
                .map(|settings| settings.hotkey),
        )
    });
    check("hotkey_pairs", |pair| {
        attempt(
            UntypeUISettings::default()
                .merged(&UntypeUISettingsPatch {
                    hotkey: optional(&pair[0]),
                    selection_hotkey: optional(&pair[1]),
                    selection_hotkey_enabled: pair[2].as_bool(),
                    ..Default::default()
                })
                .map(|settings| settings.selection_hotkey),
        )
    });
}

#[test]
fn state_files_load_or_fail_as_in_swift() {
    check("files", |contents| {
        let home = tempfile::tempdir().unwrap();
        write_state(home.path(), contents.as_str().unwrap());
        match UntypeUISettingsStore::load_with(home.path()) {
            Ok(settings) => encoded(&settings).into(),
            Err(error) => json!({ "error": error.diagnostic_line().replace(&printed(home.path()), "<T>") }),
        }
    });
}

#[test]
fn the_ui_starts_with_the_settings_swift_starts_with() {
    check("load_for_ui", |case| {
        let (home, cwd) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let config = home.path().join(".tool-agents/untype");
        std::fs::create_dir_all(&config).unwrap();
        for (key, path) in [
            ("cwd_env", cwd.path().join(".env")),
            ("user_env", config.join(".env")),
            ("protocol", config.join("state.json")),
            ("state", config.join("ui-state.json")),
        ] {
            if let Some(contents) = case[key].as_str() {
                std::fs::write(path, contents).unwrap();
            }
        }
        let masked = |text: &str| text.replace(&printed(home.path()), "<H>").replace(&printed(cwd.path()), "<C>");
        let shell = shell_of(&case["shell"]);
        let refreshed = |settings: &UntypeUISettings| {
            masked(&encoded(&settings.refreshing_credential_status_with(cwd.path(), home.path(), &shell, &permissions)))
        };
        let mut given = Value::Null;
        if !case["patches"].is_null() {
            let Ok(settings) = applied(&case["patches"]) else { return Value::Null };
            UntypeUISettingsStore::save_with(&settings, home.path()).unwrap();
            given = refreshed(&settings).into();
        }
        let result = UntypeUISettingsStore::load_for_ui_with(cwd.path(), home.path(), &shell, &permissions);
        json!({
            "settings": masked(&encoded(&result.settings)),
            "error": result.error_message.as_deref().map(masked),
            "given": given,
            "default": refreshed(&UntypeUISettings::default()),
        })
    });
}

#[test]
fn files_that_cannot_be_read_or_written_give_swifts_errors() {
    use std::os::unix::fs::PermissionsExt as _;
    let errors = output("errors");
    let temp = tempfile::tempdir().unwrap();
    let home = |name: &str| -> PathBuf {
        let home = temp.path().join(name);
        std::fs::create_dir(&home).unwrap();
        home
    };
    let expect = |key: &str, home: &Path, error: UntypeError| {
        let expected = errors[key].as_str().unwrap();
        // The folder of `save_blocked` had a number for a name.
        let expected = regex::Regex::new(r"“\d+”").unwrap().replace(expected, "“<N>”").into_owned();
        let name = home.file_name().unwrap().to_str().unwrap();
        let actual = error.diagnostic_line().replace(&printed(home), "<T>").replace(&format!("“{name}”"), "“<N>”");
        assert_eq!(actual, expected, "{key}");
    };
    let save = |settings: &UntypeUISettings, home: &Path| UntypeUISettingsStore::save_with(settings, home).unwrap_err();

    let infinite = UntypeUISettings { window_width: f64::INFINITY, ..Default::default() };
    let place = home("a");
    expect("save_inf", &place, save(&infinite, &place));
    let not_a_number =
        UntypeUISettings { overlay_position: Some(UntypeOverlayPosition::new(f64::NAN, 0.0)), ..Default::default() };
    expect("save_nan", &place, save(&not_a_number, &place));
    let blocked = home("b");
    std::fs::write(blocked.join(".tool-agents"), "x").unwrap();
    expect("save_blocked", &blocked, save(&UntypeUISettings::default(), &blocked));
    let folder = home("c");
    std::fs::create_dir_all(UntypeUISettingsStore::path_with(&folder)).unwrap();
    expect("save_onto_folder", &folder, save(&UntypeUISettings::default(), &folder));
    expect("load_folder", &folder, UntypeUISettingsStore::load_with(&folder).unwrap_err());
    let unreadable = home("d");
    write_state(&unreadable, "{}");
    let path = UntypeUISettingsStore::path_with(&unreadable);
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0)).unwrap();
    expect("load_unreadable", &unreadable, UntypeUISettingsStore::load_with(&unreadable).unwrap_err());
}

#[test]
fn the_state_file_and_its_folder_are_the_users_only() {
    use std::os::unix::fs::PermissionsExt as _;
    let home = tempfile::tempdir().unwrap();
    UntypeUISettingsStore::save_with(&UntypeUISettings::default(), home.path()).unwrap();
    let path = UntypeUISettingsStore::path_with(home.path());
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&path), 0o600);
    assert_eq!(mode(path.parent().unwrap()), 0o700);
    assert_eq!(std::fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
}

#[test]
fn per_turn_operators_are_swifts() {
    check("per_turn", |patch| {
        let settings = UntypeUISettings::default().merged(&patch_from_json(patch)).unwrap();
        let each = |per_turn: bool| -> Vec<Vec<String>> {
            OperatorKey::ALL_CASES.into_iter().map(|key| settings.setting_per_turn(key, per_turn)).collect()
        };
        json!({
            "settings": encoded(&settings),
            "reset": settings.per_turn_reset_patch().map(|reset| encoded(&settings.merged(&reset).unwrap())),
            "on": each(true),
            "off": each(false),
        })
    });
}

#[test]
fn meeting_preferences_resolve_as_in_swift() {
    let cwd = printed(&std::env::current_dir().unwrap());
    let home = printed(&untype_core::untype_home::untype_home_directory());
    check("folders", |folder| {
        let preferences = MeetingPreferences { folder: optional(folder), ..Default::default() };
        printed(&preferences.folder_url()).replace(&cwd, "<CWD>").replace(&home, "<HOME>").into()
    });
    check("prefs", |case| {
        let preferences: MeetingPreferences = serde_json::from_value(case.clone()).unwrap();
        json!({
            "audio": attempt(preferences.audio_settings().map(|audio| {
                json!([audio.sources.as_str(), audio.layout.as_str(), audio.summary(), audio.is_mixed().to_string()])
            })),
            "language": attempt(preferences.transcript_language().map(|language| language.as_str())),
            "line": preferences.calendar_command_line(),
        })
    });
}

// MARK: - Push-to-Act

fn operators(state: Option<OperatorState>) -> Value {
    state.map(|state| encoded(&state)).into()
}

fn choice(choice: &PushToActChoice) -> Value {
    json!({
        "preferences": encoded(&choice.preferences()),
        "operators": operators(choice.operators()),
        "models": choice.available_models().iter().map(|model| model.as_str()).collect::<Vec<_>>(),
    })
}

#[test]
fn push_to_act_choices_are_swifts() {
    check("push_to_act", |case| {
        let settings = UntypeUISettings::default().merged(&patch_from_json(&case["patch"])).unwrap();
        let mut run =
            PushToActChoice::new(&settings, case["alt"].as_bool().unwrap(), case["alt2"].as_bool().unwrap());
        let start = choice(&run);
        let toggled: Vec<bool> =
            case["keys"].as_str().unwrap().chars().map(|key| run.toggle(&key.to_string())).collect();
        let keyed = choice(&run);
        run.cycle_translation_policy();
        json!({
            "start": start,
            "toggled": toggled,
            "keyed": keyed,
            "cycled": choice(&run),
            "plan": operators(SelectionHotkeyPlan::operators(&settings)),
        })
    });
}

// MARK: - The calendar

fn athens() -> TimeZone {
    TimeZone::get("Europe/Athens").unwrap()
}

fn unix(seconds: i64) -> Timestamp {
    Timestamp::from_second(seconds).unwrap()
}

fn unix_seconds(date: Timestamp) -> f64 {
    date.as_microsecond() as f64 / 1e6
}

#[test]
fn calendar_documents_are_read_as_in_swift() {
    let now = unix(1_794_384_000 + 7 * 60 + 59);
    let person =
        |person: &CalendarAttendee| json!([person.name, person.address, person.required, person.response]);
    let people = |people: &[CalendarAttendee]| people.iter().map(person).collect::<Vec<_>>();
    check("calendar_docs", |text| {
        attempt(MeetingCalendar::parse_document(text.as_str().unwrap().as_bytes()).map(|(me, meetings)| {
            let meetings: Vec<Value> = meetings
                .iter()
                .map(|meeting| {
                    json!({
                        "id": meeting.id,
                        "subject": meeting.subject,
                        "start": unix_seconds(meeting.start),
                        "end": unix_seconds(meeting.end),
                        "online": meeting.online,
                        "organizer": [meeting.organizer_name, meeting.organizer_address],
                        "attendees": people(&meeting.attendees),
                        "myResponse": meeting.my_response,
                        "answer": MeetingCalendar::my_response(meeting, &me),
                        "cancelled": MeetingCalendar::is_cancelled(meeting),
                        "isOrganizer": MeetingCalendar::is_organizer(meeting, &me),
                        "others": people(&MeetingCalendar::others(meeting, &me)),
                        "attended": MeetingCalendar::is_attended(meeting, &me),
                        "participants": MeetingCalendar::participants(meeting, &me),
                        "title": MeetingCalendar::plain_title(meeting, &me),
                        "request": MeetingCalendar::title_request(meeting, &me),
                        "header": MeetingCalendar::transcript_header_with(meeting, &me, &athens()),
                        "caption": MeetingCalendar::reminder_caption(meeting, now),
                        "detail": MeetingCalendar::reminder_detail(meeting, &me),
                        "json": encoded(meeting),
                    })
                })
                .collect();
            json!({ "me": me, "meetings": meetings })
        }))
    });
    assert_eq!(MeetingCalendar::TITLE_PROMPT, output("title_prompt").as_str().unwrap());
}

#[test]
fn calendar_names_subjects_and_dates_are_swifts() {
    check("names", |name| {
        let name = name.as_str().unwrap();
        json!([MeetingCalendar::display_name(name), MeetingCalendar::clean_subject(name)])
    });
    check("dates", |text| MeetingCalendar::date(text.as_str().unwrap()).map(unix_seconds).into());
}

#[test]
fn the_emoji_taken_out_of_a_subject_are_swifts() {
    let mut ranges: Vec<[u32; 2]> = Vec::new();
    for scalar in ('\0'..=char::MAX).filter(|scalar| is_emoji_decoration(*scalar)) {
        let value = scalar as u32;
        match ranges.last_mut() {
            Some(last) if last[1] + 1 == value => last[1] = value,
            _ => ranges.push([value, value]),
        }
    }
    assert_eq!(json!(ranges), *output("emoji"));
}

#[test]
fn calendar_command_templates_are_swifts() {
    check("templates", |template| {
        attempt(CalendarCommand::new(template.as_str().unwrap()).map(|command| {
            command.command_line_with(unix(1_794_384_000), unix(1_800_000_000), &athens())
        }))
    });
}

#[test]
fn calendar_commands_end_as_in_swift() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    check("commands", |case| {
        let (line, timeout) = (case[0].as_str().unwrap(), case[1].as_f64().unwrap());
        attempt(runtime.block_on(CalendarCommand::run(line, timeout)).map(|data| {
            if data.len() > 5000 { format!("#{}", data.len()) } else { String::from_utf8(data).unwrap() }
        }))
    });
}

// MARK: - The latency log

#[test]
fn latency_records_are_written_byte_for_byte() {
    check("latency", |case| {
        let duration = |index: usize| case["durations"][index].as_f64();
        let focused = &case["focused"];
        let record = ReleaseLatencyLogRecord {
            schema_version: 1,
            turn_id: optional(&case["turnId"]).unwrap(),
            release_timestamp: optional(&case["releaseTimestamp"]).unwrap(),
            trigger: optional(&case["trigger"]).unwrap(),
            stt_provider: optional(&case["sttProvider"]).unwrap(),
            quick_close: case["quickClose"].as_bool().unwrap(),
            text_source: optional(&case["textSource"]).unwrap(),
            outcome: optional(&case["outcome"]).unwrap(),
            total_ms: case["totalMs"].as_f64().unwrap(),
            durations_ms: ReleaseLatencyDurations {
                provider_commit_request_ms: duration(0),
                provider_final_wait_ms: duration(1),
                runtime_scheduling_ms: duration(2),
                protocol_submission_ms: duration(3),
                protocol_operator_processing_ms: duration(4),
                refine_ms: duration(5),
                translate_ms: duration(6),
                ask_ms: duration(7),
                clipboard_ms: duration(8),
                focused_input_ms: duration(9),
            },
            sections_processed: case["sectionsProcessed"].as_i64().unwrap(),
            focused_input: ReleaseLatencyFocusedInput {
                attempted: focused[0].as_bool().unwrap(),
                ok: focused[1].as_bool(),
                method: optional(&focused[2]),
                code: optional(&focused[3]),
                accessibility_trusted: focused[4].as_bool(),
                focused_element_available: focused[5].as_bool(),
                target_role: optional(&focused[6]),
                target_subrole: optional(&focused[7]),
                target_kind: optional(&focused[8]),
            },
            error_code: optional(&case["errorCode"]),
            error_message: optional(&case["errorMessage"]),
        };
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("a/log.jsonl");
        ReleaseLatencyJsonlLogger::new(path.to_str().unwrap()).append(&record).unwrap();
        let line = std::fs::read_to_string(&path).unwrap();
        let json = swift_compat::decode_json_exact(line.as_bytes()).unwrap();
        assert_eq!(ReleaseLatencyLogRecord::decode_json(&json).unwrap(), record);
        line.into()
    });
}

#[test]
fn latency_paths_timestamps_and_errors_are_swifts() {
    let cwd = printed(&std::env::current_dir().unwrap());
    let home = printed(&untype_core::untype_home::untype_home_directory());
    check("paths", |path| {
        standardized_file_path(path.as_str().unwrap()).replace(&cwd, "<CWD>").replace(&home, "<HOME>").into()
    });
    let timestamps: Vec<String> = [0.0, 1_800_000_000.1234, 1_794_384_000.9996_f64]
        .map(|seconds| release_latency_timestamp(Timestamp::from_microsecond((seconds * 1e6).round() as i64).unwrap()))
        .to_vec();
    assert_eq!(json!(timestamps), *output("timestamps"));

    let errors = output("errors");
    let failure = |error: anyhow::Error| encoded(&ReleaseLatencyFocusedInput::failure(&error));
    assert_eq!(failure(UntypeError::invalid_configuration("x").into()), errors["failure_plain"]);
    let coded = FocusedInputDeliveryError { code: Some("c".to_string()), ..FocusedInputDeliveryError::new("m") };
    assert_eq!(failure(coded.into()), errors["failure_coded"]);
    assert_eq!(failure(FocusedInputDeliveryError::new("m").into()), errors["failure_uncoded"]);

    let temp = tempfile::tempdir().unwrap();
    let folder = temp.path().join("inner");
    std::fs::create_dir(&folder).unwrap();
    let names = |error: anyhow::Error| {
        let parent = temp.path().file_name().unwrap().to_str().unwrap();
        format!("OTHER {error}").replace("“inner”", "“<N>”").replace(parent, "<B>")
    };
    let record = |total_ms: f64| ReleaseLatencyLogRecord {
        schema_version: 1,
        turn_id: "t".to_string(),
        release_timestamp: String::new(),
        trigger: String::new(),
        stt_provider: String::new(),
        quick_close: false,
        text_source: String::new(),
        outcome: String::new(),
        total_ms,
        durations_ms: ReleaseLatencyDurations::default(),
        sections_processed: 0,
        focused_input: ReleaseLatencyFocusedInput::not_attempted(),
        error_code: None,
        error_message: None,
    };
    let logger = ReleaseLatencyJsonlLogger::new(folder.join("l").to_str().unwrap());
    assert_eq!(names(logger.append(&record(f64::NAN)).unwrap_err()), errors["append_nan"]);
    let logger = ReleaseLatencyJsonlLogger::new(folder.to_str().unwrap());
    assert_eq!(names(logger.append(&record(1.0)).unwrap_err()), errors["append_folder"]);
    let reset = ReleaseLatencyJsonlLogger::reset_on_start_if_needed(folder.to_str().unwrap());
    assert_eq!(names(reset.unwrap_err()), errors["reset_folder"]);
}

// MARK: - Attachments

#[test]
fn attachment_indexes_are_read_and_written_as_in_swift() {
    check("file_names", |case| {
        MeetingAttachmentStore::file_name(
            case[0].as_i64().unwrap(),
            case[1].as_str().unwrap(),
            case[2].as_str().unwrap(),
        )
        .into()
    });
    check("index_files", |text| match MeetingAttachmentIndex::decode(text.as_str().unwrap().as_bytes()) {
        Ok(index) => String::from_utf8(index.encoded().unwrap()).unwrap().into(),
        Err(error) => {
            let debug = DecodingError::debug_description(&error);
            json!({ "error": error.to_string(), "debug": debug })
        }
    });
}

#[test]
fn attaching_and_removing_leaves_the_files_swift_leaves() {
    let (folder, source) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let start = unix(1_800_000_000);
    let from = |name: &str| swift_compat::appending_path_component(source.path(), name);
    std::fs::write(from("a:b.pdf"), [1, 2, 3]).unwrap();
    std::fs::create_dir_all(from("dir/sub")).unwrap();
    std::fs::write(from("dir/sub/f.txt"), "x").unwrap();
    std::os::unix::fs::symlink("a:b.pdf", from("link")).unwrap();
    std::os::unix::fs::symlink("dir", from("dirlink")).unwrap();
    let store = MeetingAttachmentStore::new(folder.path(), &MeetingFileNames::new("recording-x"), start);
    let expected = output("attachment_store").as_array().unwrap();

    // `enc` of the Swift program wrote the dates as seconds since 2001.
    let attached_at = regex::Regex::new(r#""attachedAt":("[^"]*"|[0-9.]+)"#).unwrap();
    let without_dates = |value: &Value| attached_at.replace_all(value.as_str().unwrap(), r#""attachedAt":0"#).into_owned();
    let compare = |index: usize, result: &MeetingAttachmentResult| {
        let swift = &expected[index];
        let added: Vec<String> =
            result.added.iter().map(|attachment| without_dates(&encoded(attachment).into())).collect();
        assert_eq!(added, swift["added"].as_array().unwrap().iter().map(without_dates).collect::<Vec<_>>());
        assert_eq!(result.summary(), swift["summary"]);
        let digits = regex::Regex::new(r"folder “[^”]*”").unwrap();
        let failures: Vec<String> =
            result.failures.iter().map(|failure| digits.replace(failure, "folder “<N>”").into_owned()).collect();
        let swift_failures: Vec<String> = swift["failures"]
            .as_array()
            .unwrap()
            .iter()
            .map(|failure| digits.replace(failure.as_str().unwrap(), "folder “<N>”").into_owned())
            .collect();
        assert_eq!(failures, swift_failures);
    };

    let files = ["a:b.pdf", "missing.bin", "dir", "link", "dirlink", "άλφα.txt"].map(from).to_vec();
    let later = Timestamp::from_millisecond(1_800_000_001_700).unwrap();
    compare(0, &store.add_at(&MeetingClipboardContent { files, ..Default::default() }, 754_300, later));
    let image = MeetingClipboardImage { png: vec![9, 9].into(), width: 3, height: 4 };
    let text = Some("Γειά 👩‍👩‍👧\r\n".to_string());
    compare(1, &store.add_at(&MeetingClipboardContent { files: vec![], image: Some(image), text }, -5, start));
    assert_eq!(json!(store.remove(2).unwrap()), expected[2]);
    assert_eq!(json!(store.remove(2).unwrap()), expected[3]);
    assert_eq!(json!(store.count()), expected[4]);
    let letter = MeetingClipboardContent { text: Some("t".to_string()), ..Default::default() };
    compare(5, &store.add_at(&letter, 3_600_000 * 100, start));
    let blocked = tempfile::tempdir().unwrap();
    std::fs::write(blocked.path().join("attachments"), "").unwrap();
    let blocked_store = MeetingAttachmentStore::new(blocked.path(), &MeetingFileNames::new("r"), start);
    compare(6, &blocked_store.add_at(&letter, 0, start));

    let index = std::fs::read_to_string(folder.path().join("recording-x.attachments.json")).unwrap();
    assert_eq!(index, expected[7].as_str().unwrap());
    let mut names = vec!["attachments".to_string(), "recording-x.attachments.json".to_string()];
    for entry in std::fs::read_dir(folder.path().join("attachments")).unwrap() {
        names.push(format!("attachments/{}", entry.unwrap().file_name().to_str().unwrap()));
    }
    names.sort();
    assert_eq!(json!(names), expected[8]);
}

// MARK: - The overlay

#[test]
fn overlay_summaries_are_swifts() {
    for (policy, expected) in output("summaries").as_object().unwrap() {
        for (bits, expected) in expected.as_array().unwrap().iter().enumerate() {
            let on = |bit: usize| bits >> bit & 1 == 1;
            let summary = UntypeOverlaySummary::new(&UntypeOverlayOperators {
                refine: on(0),
                translate: on(1),
                ask: on(2),
                followup: on(3),
                selection: on(4),
                alternative: on(5),
                screenshot: on(6),
                clipboard: on(7),
                focused_input: on(8),
                translation_policy: policy,
            });
            assert_eq!(format!("{}|{}", summary.action, summary.detail), expected.as_str().unwrap());
        }
    }
    let frame = UntypeOverlayLayout::default()
        .panel_frame(CGRect::new(CGPoint::new(-1440.5, 33.25), CGSize::new(1439.0, 900.0)));
    let frame = json!([frame.origin.x, frame.origin.y, frame.size.width, frame.size.height]);
    assert!(same(&frame, output("frame")), "{frame}");
}

#[test]
fn the_microphone_trace_is_swifts_bit_for_bit() {
    check("waveform", |case| {
        let buffer = UntypeWaveformBuffer::new(case["duration"].as_f64().unwrap());
        buffer.configure(case["rate"].as_i64().unwrap());
        let mut windows = Vec::new();
        for step in case["ops"].as_array().unwrap() {
            match step[0].as_str().unwrap() {
                "append" => {
                    let samples = step[1].as_array().unwrap();
                    let mut pcm: Vec<u8> =
                        samples.iter().flat_map(|sample| (sample.as_i64().unwrap() as i16).to_le_bytes()).collect();
                    if step[3].as_bool().unwrap() {
                        pcm.push(7);
                    }
                    buffer.append(&pcm, step[2].as_f64().unwrap());
                }
                "window" => windows.push(json!(
                    buffer
                        .window(step[1].as_i64().unwrap(), step[2].as_f64().unwrap())
                        .into_iter()
                        .map(f32::to_bits)
                        .collect::<Vec<_>>()
                )),
                _ => buffer.clear(),
            }
        }
        windows.into()
    });
    check("gain", |peak| UntypeWaveform::gain(peak.as_f64().unwrap() as f32).to_bits().into());
    check("smooth", |case| {
        let number = |index: usize| case[index].as_f64().unwrap();
        UntypeWaveform::smoothed(number(0) as f32, number(1) as f32, number(2)).to_bits().into()
    });
}

// MARK: - Language models, apps

#[test]
fn language_model_setups_are_swifts() {
    fn problem(problem: &LLMSetupProblem) -> Value {
        json!([problem.slot.as_str(), problem.provider, problem.reason])
    }
    fn model(config: Option<&LLMConfig>) -> Value {
        config.map(|config| json!([config.enabled.to_string(), config.provider.as_str(), config.model])).into()
    }
    check("llm", |case| {
        let value = |key: &str| optional(&case[key]).unwrap();
        let settings = UntypeUISettings {
            llm_enabled: case["llmEnabled"].as_bool().unwrap(),
            llm_provider: value("llmProvider"),
            llm_model: value("llmModel"),
            alt_llm_provider: value("altLlmProvider"),
            alt_llm_model: value("altLlmModel"),
            alt2_llm_provider: value("alt2LlmProvider"),
            alt2_llm_model: value("alt2LlmModel"),
            ..Default::default()
        };
        let temp = tempfile::tempdir().unwrap();
        let shell = shell_of(&case["shell"]);
        let resolve = |arguments: &[String]| -> anyhow::Result<ResolvedConfig> {
            Ok(ConfigResolver::new(temp.path(), temp.path(), shell.clone())
                .with_require_protocol_output_for_hybrid(false)
                .resolve(arguments)?)
        };
        let session = match LLMSetup::session_config(&settings, &resolve) {
            Ok((config, problems)) => json!({
                "llm": model(Some(&config.llm)),
                "alt": model(config.alternative_llm.as_ref()),
                "alt2": model(config.alternative_llm2.as_ref()),
                "problems": problems.iter().map(problem).collect::<Vec<_>>(),
            }),
            Err(error) => json!({ "error": error.downcast_ref::<UntypeError>().unwrap().diagnostic_line() }),
        };
        let identities: Vec<Value> = LLMSlot::ALL_CASES
            .into_iter()
            .map(|slot| match LLMConnectionCheck::identity(&settings, slot, &resolve) {
                Ok(identity) => {
                    identity.map(|llm| json!([llm.slot.as_str(), llm.provider.as_str(), llm.model])).into()
                }
                Err(failed) => json!({ "problem": problem(&failed) }),
            })
            .collect();
        json!({ "session": session, "identities": identities })
    });
}

#[test]
fn check_results_read_as_in_swift() {
    let mut outcomes = vec![
        LLMConnectionCheckOutcome::NotConfigured,
        LLMConnectionCheckOutcome::NotSetUp { provider: "p".to_string(), reason: "r".to_string() },
    ];
    for milliseconds in [0, 49, 50, 149, 150, 250, 1234, 1250, 12345] {
        let identity = LLMIdentity::new(LLMSlot::Primary, LLMProvider::Google, "g");
        outcomes.push(LLMConnectionCheckOutcome::Works { identity, milliseconds });
    }
    for provider in [LLMProvider::AzureOpenAI, LLMProvider::Google, LLMProvider::OpenAI] {
        for cause in [
            LLMFailureCause::KeyRejected { status: Some(401) },
            LLMFailureCause::KeyRejected { status: None },
            LLMFailureCause::ModelNotFound,
            LLMFailureCause::RateLimited,
            LLMFailureCause::RequestRejected { status: 400 },
            LLMFailureCause::ProviderError { status: Some(500) },
            LLMFailureCause::ProviderError { status: None },
            LLMFailureCause::Timeout,
            LLMFailureCause::Network,
            LLMFailureCause::UnexpectedAnswer,
            LLMFailureCause::NotConfigured,
            LLMFailureCause::Unknown,
        ] {
            let identity = LLMIdentity::new(LLMSlot::Primary, provider, "m");
            outcomes.push(LLMConnectionCheckOutcome::Failed { identity, cause, detail: "raw".to_string() });
        }
    }
    let read: Vec<Value> = outcomes
        .iter()
        .map(|outcome| json!([LLMConnectionCheck::summary(outcome), LLMConnectionCheck::advice(outcome)]))
        .collect();
    assert_eq!(json!(read), *output("outcomes"));
}

#[test]
fn keystroke_forwarding_apps_are_swifts() {
    check("apps", |bundle| KeystrokeForwardingApps::contains(bundle.as_str()).into());
}

/// Expected values printed by `JSONDecoder` (`decode(Double.self)`).
#[test]
fn doubles_are_read_exactly() {
    let read = |token: &str| -> Option<f64> {
        let json = swift_compat::decode_json_exact(format!("{{\"<double 0>\":\"{token}\",\"x\":{token}}}").as_bytes());
        let json = json.ok()?;
        assert_eq!(json["<double 0>"], token);
        swift_compat::decode_double(&json["x"]).ok()
    };
    for (token, expected) in [
        ("373.11115210708124", Some(373.11115210708124)),
        ("1e-400", None),
        ("-1e-400", None),
        ("2e-324", None),
        ("1e-310", Some(1e-310)),
        ("4.9e-324", Some(5e-324)),
        ("0.0e-400", Some(0.0)),
        ("1e308", Some(1e308)),
        ("1e309", None),
        ("1.7976931348623157e308", Some(f64::MAX)),
        ("0.1e1", Some(1.0)),
        ("123456789012345678901234567890", Some(1.2345678901234568e29)),
        ("1E5", Some(100_000.0)),
        ("1e+5", Some(100_000.0)),
        ("12", Some(12.0)),
        ("01", None),
        ("1.", None),
    ] {
        assert_eq!(read(token), expected, "{token}");
    }
    assert!(read("-0").is_some_and(|zero| zero == 0.0 && zero.is_sign_negative()));
}

/// Outside an app bundle there is no notification center to call; Swift's
/// `isAvailable` guards against the exception it would raise.
#[test]
fn posting_a_notification_without_a_bundle_does_nothing() {
    untype_mac::untype_user_notifier::UntypeUserNotifier::shared().post("title", "body", "id");
}
