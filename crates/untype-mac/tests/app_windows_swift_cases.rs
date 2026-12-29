//! The Push-to-Act pop-up, the menu-bar icon, the Settings window, the
//! prompt editor and the rules of the other windows, against what the Swift
//! code did and said.
#![cfg(feature = "app")]

mod app_support;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use app_support::*;
use jiff::Timestamp;
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::NSString;
use serde_json::{Value, json};
use untype_core::meeting_transcript::{MeetingSegment, MeetingSide};
use untype_core::prompt_file_store::PromptFileStore;
use untype_core::resolved_config::TranslationPolicy;
use untype_core::untype_error::UntypeError;
use untype_mac::meeting_assistant::{MeetingAssistantCatalog, MeetingAssistantChoice, MeetingAssistantState};
use untype_mac::pane_scroll_memory::*;
use untype_mac::push_to_act_panel::*;
use untype_mac::selection_hotkey::PushToActChoice;
use untype_mac::transcription_window::{MeetingTranscriptFeed, TranscriptionChannel};
use untype_mac::untype_menu_bar_controller::*;
use untype_mac::untype_overlay_controller::*;
use untype_mac::untype_updater::{UntypeRelease, UntypeUpdatePhase};

// MARK: Push-to-Act

#[derive(Default)]
struct PushSystem {
    log: Log,
    layout: usize,
    mouse: Mutex<(f64, f64)>,
    height: Mutex<f64>,
    made: Mutex<usize>,
    last: Mutex<Option<(Arc<PushPanel>, PushToActPanelRequest)>>,
}

struct PushPanel {
    number: usize,
    log: Log,
    height: f64,
    visible: AtomicBool,
    key: AtomicBool,
    resign: Arc<dyn Fn() + Send + Sync>,
}

impl PushPanel {
    fn resign(&self) {
        if self.key.swap(false, Ordering::SeqCst) {
            (self.resign)();
        }
    }
}

impl PushToActPanel for PushPanel {
    fn is_visible(&self) -> bool {
        self.visible.load(Ordering::SeqCst)
    }
    fn fitting_size(&self) -> CGSize {
        CGSize::new(440.0, self.height)
    }
    fn set_frame(&self, frame: CGRect) {
        self.log.add(format!("w{}.setFrame {}", self.number, written(frame)));
    }
    fn make_key_and_order_front(&self) {
        self.log.add(format!("w{}.makeKeyAndOrderFront", self.number));
        self.visible.store(true, Ordering::SeqCst);
        self.key.store(true, Ordering::SeqCst);
    }
    fn order_out(&self) {
        self.log.add(format!("w{}.orderOut", self.number));
        self.visible.store(false, Ordering::SeqCst);
        self.resign();
    }
    fn close(&self) {
        self.log.add(format!("w{}.close", self.number));
        self.visible.store(false, Ordering::SeqCst);
        self.resign();
    }
}

impl PushToActPanelSystem for PushSystem {
    fn make_panel(&self, request: PushToActPanelRequest) -> Arc<dyn PushToActPanel> {
        *self.made.lock().unwrap() += 1;
        let number = *self.made.lock().unwrap();
        self.log.add(format!("w{number}.make {:?}x{:?}", request.content_size.width, request.content_size.height));
        let panel = Arc::new(PushPanel {
            number,
            log: self.log.clone(),
            height: *self.height.lock().unwrap(),
            visible: AtomicBool::new(false),
            key: AtomicBool::new(false),
            resign: request.on_resign_key.clone(),
        });
        *self.last.lock().unwrap() = Some((panel.clone(), request));
        panel
    }
    fn mouse_location(&self) -> CGPoint {
        let mouse = *self.mouse.lock().unwrap();
        CGPoint::new(mouse.0, mouse.1)
    }
    fn screens(&self) -> Vec<ScreenInfo> {
        screens(self.layout)
    }
    fn main_screen(&self) -> Option<ScreenInfo> {
        screens(self.layout).pop()
    }
    fn beep(&self) {
        self.log.add("beep");
    }
}

fn choice_text(choice: &PushToActChoice) -> String {
    format!(
        "{},{},{},{},{},{},{},{}",
        choice.refine,
        choice.translate,
        choice.ask,
        choice.followup,
        choice.clipboard,
        choice.screenshot,
        choice.model().as_str(),
        choice.translation_policy.as_str()
    )
}

#[test]
fn the_push_to_act_pop_up_does_what_swifts_does_step_by_step() {
    for (place, sequence) in list(&FIXTURE["push"]["sequences"]).iter().enumerate() {
        let log = Log::default();
        let layout = sequence["layout"].as_u64().unwrap() as usize;
        let system = Arc::new(PushSystem { log: log.clone(), layout, ..Default::default() });
        let controller = PushToActPanelController::new(system.clone());
        for (index, step) in list(&sequence["steps"]).iter().enumerate() {
            let op = &step["op"];
            let open = || system.last.lock().unwrap().clone().filter(|_| controller.is_visible());
            match text(&op[0]) {
                "show" => {
                    let owned = |value: &Value| optional(value).map(str::to_string);
                    *system.height.lock().unwrap() = number(&op[6]);
                    *system.mouse.lock().unwrap() = (number(&op[7]), number(&op[8]));
                    let settings = &SETTINGS[op[1].as_u64().unwrap() as usize];
                    let (ran, cancelled) = (log.clone(), log.clone());
                    controller.show(
                        PushToActPanelContent {
                            choice: PushToActChoice::new(settings, !op[4].is_null(), !op[5].is_null()),
                            selected_text: text(&op[2]).to_string(),
                            whole_field_name: owned(&op[3]),
                            primary_model: "p".to_string(),
                            alternative_model: owned(&op[4]),
                            alternative2_model: owned(&op[5]),
                        },
                        Box::new(move |choice| ran.add(format!("run {}", choice_text(&choice)))),
                        Box::new(move || cancelled.add("cancelled")),
                    );
                }
                "cancel" => controller.cancel(),
                "resign" => {
                    if let Some((panel, _)) = open() {
                        panel.resign();
                    }
                }
                _ => {
                    if let Some((_, request)) = open() {
                        let modifier = op[3].as_i64().unwrap();
                        let handled = (request.on_key_down)(&KeyPress {
                            key_code: op[1].as_u64().unwrap() as u16,
                            command: modifier == 0,
                            control: modifier == 1,
                            option: modifier == 2,
                            characters_ignoring_modifiers: Some(text(&op[2]).to_string()),
                        });
                        if !handled {
                            log.add("super.sendEvent");
                        }
                    }
                }
            }
            let what = format!("sequence {place}, step {index} {op}");
            assert_eq!(log.take(), strings(&step["calls"]), "{what}");
            assert_eq!(json!(controller.is_visible()), step["visible"], "{what}");
            let state = open().map(|(_, request)| request.state);
            assert_eq!(json!(state.as_ref().map(|state| choice_text(&state.choice()))), step["choice"], "{what}");
            assert_eq!(json!(state.as_ref().map(|state| state.character_line())), step["line"], "{what}");
            assert_eq!(json!(state.as_ref().map(|state| state.footer_line())), step["footer"], "{what}");
        }
    }
}

#[test]
fn push_to_act_reads_numbers_and_lays_out_its_pills_as_swift() {
    let whole = strings(&FIXTURE["push"]["whole"]);
    for scalar in (0x21..=0x10FFFF).filter_map(char::from_u32) {
        let expected = whole.iter().position(|characters| characters.contains(scalar)).map(|index| index + 1);
        assert_eq!(whole_number_to_three(&scalar.to_string()), expected, "{scalar:?}");
    }
    let labels: Vec<&str> = TranslationPolicy::ALL_CASES.into_iter().map(PushToActView::label).collect();
    assert_eq!(json!(labels), FIXTURE["push"]["labels"]);
    assert_eq!(PushToActView::WIDTH, number(&FIXTURE["push"]["width"]));
    let row = FlowRow { spacing: 6.0 };
    for flow in list(&FIXTURE["push"]["flows"]) {
        let sizes: Vec<CGSize> =
            list(&flow[1]).iter().map(|size| CGSize::new(number(&size[0]), number(&size[1]))).collect();
        let size = row.size_that_fits(flow[0].as_f64(), &sizes);
        assert_eq!((size.width, size.height), (number(&flow[2][0]), number(&flow[2][1])));
        let places = row.places(CGRect::new(CGPoint::new(7.0, 11.0), size), &sizes);
        let expected: Vec<(f64, f64)> =
            list(&flow[3]).iter().map(|place| (number(&place[0]), number(&place[1]))).collect();
        assert_eq!(places.iter().map(|place| (place.x, place.y)).collect::<Vec<_>>(), expected);
    }
}

// MARK: The menu-bar icon

struct Item(Log, AtomicBool);

impl MenuBarItem for Item {
    fn set_icon(&self, icon: MenuBarIcon) {
        self.0.add(format!("icon {} | {}", icon.symbol, icon.description));
    }
    fn is_popover_shown(&self) -> bool {
        self.1.load(Ordering::SeqCst)
    }
    fn show_popover(&self) {
        self.0.add("popover.show");
        self.1.store(true, Ordering::SeqCst);
    }
    fn make_popover_key(&self) {
        self.0.add("popover.makeKey");
    }
    fn close_popover(&self) {
        self.0.add("popover.close");
        self.1.store(false, Ordering::SeqCst);
    }
    fn show_menu(&self, items: &[Option<MenuBarMenuItem>]) {
        let items: Vec<String> = items
            .iter()
            .map(|item| item.map_or("-|".to_string(), |item| format!("{}|{}", item.title, item.key)))
            .collect();
        self.0.add(format!("menu {}", items.join(";")));
    }
}

#[test]
fn the_menu_bar_icon_does_what_swifts_does_step_by_step() {
    for (place, sequence) in list(&FIXTURE["menu"]["sequences"]).iter().enumerate() {
        let name = format!("menu{place}");
        let log = Log::default();
        let defaults = defaults(&name);
        let key = NSString::from_str(UntypeMenuBarController::WINDOW_OPEN_DEFAULTS_KEY);
        if sequence["was"] == json!(true) {
            defaults.setBool_forKey(true, &key);
        }
        let window = FakeWindow::new(1, &log, sequence["kept"] == json!(true));
        let app = FakeApp::new(&log);
        *app.window.lock().unwrap() = Some(window.clone());
        let item = Arc::new(Item(log.clone(), AtomicBool::new(false)));
        let (tabs, settings) = (log.clone(), log.clone());
        let controller = UntypeMenuBarController::new(
            window,
            item,
            app,
            defaults.clone(),
            Arc::new(move |tab| tabs.add(format!("tab {tab}"))),
            Arc::new(move || settings.add("settings")),
        );
        // The stand-ins' own windows, the main one and the popover's, are made in Swift only.
        let ours = |calls: &Value| -> Vec<String> {
            strings(calls)
                .into_iter()
                .filter(|call| !call.contains(".make 0") && !call.starts_with("defaults"))
                .collect()
        };
        assert_eq!(log.take(), ours(&sequence["created"]), "sequence {place}");
        for (index, step) in list(&sequence["steps"]).iter().enumerate() {
            let op = &step["op"];
            let flag = |index: usize| op[index].as_bool().unwrap();
            match text(&op[0]) {
                "launch" => controller.present_at_launch(flag(1)),
                "recording" => controller.set_recording(flag(1)),
                "window" => controller.show_window(),
                "closeRequest" => controller.handle_close_request(),
                "click" => controller.status_item_clicked(flag(1), flag(2)),
                "history" => controller.choose_history(),
                "didClose" => controller.popover_did_close(),
                _ => {
                    controller.menu_item_chosen(MenuBarMenuAction::History);
                    controller.menu_item_chosen(MenuBarMenuAction::Settings);
                }
            }
            assert_eq!(log.take(), ours(&step["calls"]), "sequence {place}, step {index} {op}");
            for call in strings(&step["calls"]) {
                if let Some(value) = call.strip_prefix("defaults untype.windowDetached=") {
                    assert_eq!(defaults.boolForKey(&key).to_string(), value);
                }
            }
        }
        forget_defaults(&name);
    }
}

fn tone(tone: UntypeStatusTone) -> &'static str {
    match tone {
        UntypeStatusTone::Ok => "ok",
        UntypeStatusTone::Warn => "warn",
        UntypeStatusTone::Recording => "recording",
        UntypeStatusTone::Accent => "accent",
        UntypeStatusTone::Off => "off",
    }
}

#[test]
fn the_dropdown_says_what_swifts_says() {
    for (settings, row) in SETTINGS.iter().zip(list(&FIXTURE["menu"]["panels"])) {
        let (state, running) = (text(&row[0]), row[1].as_bool().unwrap());
        type Panel = UntypeMenuBarPanel;
        let entries: Vec<String> = Panel::operator_entries(settings)
            .iter()
            .map(|entry| {
                format!("{}|{}|{}|{}|{}", entry.key.as_str(), entry.letter, entry.title, entry.detail, entry.is_on)
            })
            .collect();
        let scheme = match preferred_color_scheme(&settings.appearance) {
            Some(ColorScheme::Light) => "light",
            Some(ColorScheme::Dark) => "dark",
            None => "nil",
        };
        let found = json!([
            state,
            running,
            Panel::tab(settings, MenuBarPanelTab::Operators) == MenuBarPanelTab::Operators,
            Panel::state_label(state, running),
            tone(Panel::state_tone(state)),
            Panel::hotkey_hint(settings),
            entries,
            Panel::operators_tab_title(settings),
            Panel::provider_line(settings),
            Panel::overlay_note(settings),
            Panel::operators_on(settings).unwrap_or("No operators".to_string()),
            scheme
        ]);
        assert_eq!(&found, row);
    }
    for row in list(&FIXTURE["menu"]["tones"]) {
        let status = text(&row[0]);
        let found = [
            UntypeStatusToneMap::microphone(status),
            UntypeStatusToneMap::accessibility(status),
            UntypeStatusToneMap::credential(status),
            UntypeStatusToneMap::audio(status),
        ];
        assert_eq!(json!(found.map(tone)), json!(list(row)[1..]), "{status}");
    }
    for wave in list(&FIXTURE["menu"]["waves"]) {
        let bars = waveform_bars(wave[0].as_i64().unwrap(), wave[1].as_i64().unwrap());
        assert_eq!(bars, list(&wave[2]).iter().map(number).collect::<Vec<_>>());
    }
}

// MARK: The Settings window

struct Scroll(Log, Mutex<(f64, f64)>);

impl PaneScrollView for Scroll {
    fn offset(&self) -> f64 {
        self.1.lock().unwrap().0
    }
    fn document_height(&self) -> f64 {
        self.1.lock().unwrap().1
    }
    fn viewport_height(&self) -> f64 {
        500.0
    }
    fn scroll_to(&self, offset: f64) {
        self.0.add(format!("scroll {offset:?}"));
        self.1.lock().unwrap().0 = offset;
    }
}

type Block = Box<dyn FnOnce() + Send>;

#[test]
fn every_settings_pane_keeps_its_scroll_position_as_in_swift() {
    for (place, steps) in list(&FIXTURE["pane"]["sequences"]).iter().enumerate() {
        let log = Log::default();
        let store = UntypePaneScrollStore::new();
        let queue = Queue::default();
        let coordinator = UntypePaneScrollCoordinator::new(store.clone(), queue.hop());
        let scroll = Arc::new(Scroll(log.clone(), Mutex::new((0.0, 0.0))));
        let mut attached = false;
        for (index, step) in list(steps).iter().enumerate() {
            let op = &step["op"];
            match text(&op[0]) {
                "pane" => coordinator.pane_changed(UntypeSettingsPane::from_raw(text(&op[1])).unwrap(), || {
                    attached.then(|| scroll.clone() as Arc<dyn PaneScrollView>)
                }),
                "scrolled" => scroll.1.lock().unwrap().0 = number(&op[1]),
                "height" => scroll.1.lock().unwrap().1 = number(&op[1]),
                "attach" => attached = true,
                "reset" => {
                    store.reset();
                    UntypePaneScrollCoordinator::scroll_to_top(
                        attached.then_some(&*scroll as &dyn PaneScrollView),
                    );
                }
                _ => queue.drain(),
            }
            assert_eq!(log.take(), strings(&step["calls"]), "sequence {place}, step {index} {op}");
            let offsets = UntypeSettingsPane::ALL_CASES.map(|pane| store.offset(pane));
            let expected: Vec<Option<f64>> = list(&step["offsets"]).iter().map(Value::as_f64).collect();
            assert_eq!(offsets.to_vec(), expected, "sequence {place}, step {index} {op}");
        }
    }
}

struct Tab(Log);

impl SettingsTabModel for Tab {
    fn set_settings_tab(&self, tab: &str) {
        self.0.add(format!("settingsTab {tab}"));
    }
}

#[test]
fn the_settings_window_opens_and_closes_as_swifts() {
    let log = Log::default();
    let store = UntypePaneScrollStore::new();
    store.set(12.0, UntypeSettingsPane::Speech);
    let controller = UntypeSettingsWindowController::new(
        Arc::new(Tab(log.clone())),
        store.clone(),
        make_window(&log),
        FakeApp::new(&log),
    );
    controller.show(None);
    controller.show(Some("speech"));
    controller.window_will_close(None);
    assert_eq!(store.offset(UntypeSettingsPane::Speech), None);
    controller.show(Some("prompts"));
    assert_eq!(log.take(), strings(&FIXTURE["pane"]["window"]));

    let panes: Vec<Value> = UntypeSettingsPane::ALL_CASES
        .iter()
        .map(|pane| {
            let color = format!("{:?}", pane.color()).to_lowercase();
            json!([pane.as_str(), pane.title(), pane.symbol(), color, pane.summary(), pane.locks_while_session_active()])
        })
        .collect();
    assert_eq!(json!(panes), FIXTURE["pane"]["panes"]);
    let names = |panes: &[UntypeSettingsPane]| panes.iter().map(|pane| pane.as_str()).collect::<Vec<_>>();
    assert_eq!(json!(UntypeSettingsPane::GROUPS.map(names)), FIXTURE["pane"]["groups"]);
    assert_eq!(json!(names(&UntypeSettingsPane::form_panes())), FIXTURE["pane"]["form"]);
    assert_eq!(UntypeSettingsPane::shown("nonsense"), UntypeSettingsPane::General);
}

#[test]
fn the_settings_say_what_swifts_say() {
    type View = UntypeSettingsView;
    for (index, (settings, row)) in SETTINGS.iter().zip(list(&FIXTURE["rules"]["rows"])).enumerate() {
        let patch = View::provider_patch(settings, ["google", "soniox", "elevenlabs", "nope"][index % 4]);
        let found = json!([
            View::hotkey_status(settings, ["disabled", "listening"][index % 2]),
            View::selection_hotkey_caption(settings),
            View::speech_provider_caption(settings),
            View::alternative_llm_caption(settings),
            View::alternative2_llm_caption(settings),
            View::voice_commands_caption(settings),
            View::experimental_caption(settings),
            View::meeting_mute_caption(&settings.meeting),
            View::meeting_folder(&settings.meeting),
            View::silence_label(&settings.meeting),
            View::overlay_position(settings),
            View::meeting_audio_sources(&settings.meeting),
            patch.provider,
            patch.model,
            View::languages_text(settings)
        ]);
        assert_eq!(&found, row, "settings {index}");
    }
    for case in list(&FIXTURE["rules"]["languages"]) {
        assert_eq!(json!(View::languages_patch(text(&case[0])).languages), case[1]);
    }
    for case in list(&FIXTURE["rules"]["options"]) {
        let options: Vec<[String; 2]> =
            View::provider_options(text(&case[0])).into_iter().map(|(title, value)| [title, value]).collect();
        assert_eq!(json!(options), case[1]);
    }
    let captions = [View::balance_caption(), View::dictionary_caption(4), View::voice_caption(8)];
    assert_eq!(json!(captions), FIXTURE["rules"]["captions"]);
}

#[test]
fn the_prompt_editor_does_what_swifts_does_step_by_step() {
    for (place, steps) in list(&FIXTURE["prompts"]["sequences"]).iter().enumerate() {
        let folder = tempfile::tempdir().unwrap();
        let directory = folder.path().join("prompts");
        let store = PromptFileStore::new(&directory);
        let mut editor = UntypePromptEditor::new(store.clone());
        let mut expected = serde_json::Map::new();
        for (index, step) in list(steps).iter().enumerate() {
            let op = &step["op"];
            match text(&op[0]) {
                "load" => editor.load_all(),
                "reload" => editor.reload_from_disk(),
                "select" => editor.select(text(&op[1])),
                "type" => {
                    let name = editor.selection().to_string();
                    editor.set_draft(&name, text(&op[1]));
                }
                "save" => editor.save(),
                "reset" => editor.reset_to_default(),
                "revert" => editor.revert(),
                "disk" => {
                    let file = PromptFileStore::descriptor(text(&op[1])).unwrap();
                    let _ = std::fs::create_dir_all(&directory);
                    let _ = std::fs::write(store.url(&file), text(&op[2]));
                }
                _ => {
                    let _ = std::fs::remove_dir_all(&directory);
                    let _ = std::fs::remove_file(&directory);
                    if op[1] == json!(true) {
                        std::fs::write(&directory, "x").unwrap();
                    }
                }
            }
            merge(&mut expected, step);
            let file = editor.descriptor();
            let status = editor.status();
            let kind = match &status {
                PromptEditorStatus::Error(_) => "exclamationmark.triangle.fill",
                PromptEditorStatus::Problem(_) => "exclamationmark.triangle",
                PromptEditorStatus::Saved(_) => "checkmark.circle.fill",
                PromptEditorStatus::Unsaved(_) | PromptEditorStatus::Info(_) => "text",
            };
            let line = status.text().replace(directory.to_str().unwrap(), "$DIR");
            let found = json!({
                "file": file.name, "status": [kind, line],
                "flags": [UntypePromptEditor::shows_constraints(&file), editor.can_reset(), editor.can_save()],
                "draft": editor.draft(file.name), "saved": editor.saved(file.name), "last": editor.last_saved_name(),
            });
            for (key, value) in found.as_object().unwrap() {
                // The folder's name is said without its path ("prompts").
                let expected = expected[key].to_string().replace(&format!("uistate-prompts-{place}"), "prompts");
                assert_eq!(value.to_string(), expected, "sequence {place}, step {index} {op}, {key}");
            }
        }
    }
    for (file, row) in PromptFileStore::DESCRIPTORS.iter().zip(list(&FIXTURE["prompts"]["files"])) {
        let found = json!([file.name, UntypePromptEditor::short_title(file), UntypePromptEditor::constraint_note(file)]);
        assert_eq!(&found, row);
    }
}

// MARK: The main window

fn color(tone: Option<UntypeStatusTone>) -> &'static str {
    tone.map_or("nil", self::tone)
}

#[test]
fn the_main_window_and_the_welcome_sheet_say_what_swifts_say() {
    type Root = UntypeRootView;
    type Sheet = UntypeOnboardingView;
    for (index, (settings, row)) in SETTINGS.iter().zip(list(&FIXTURE["root"]["rows"])).enumerate() {
        let skipped = row[0].as_bool().unwrap();
        let sheet = |shown: bool| Root::evaluate_onboarding(settings, skipped).unwrap_or(shown);
        let link = match Sheet::primary_action(settings) {
            OnboardingPrimaryAction::OpenSettings(link) => Some(link),
            _ => None,
        };
        let found = json!([
            skipped,
            sheet(false),
            sheet(true),
            UntypeAppWindowRules::needs_setup(settings, skipped),
            Root::appearance_icon(&settings.appearance),
            Root::appearance_help(&settings.appearance).strip_prefix("Appearance: "),
            Root::output_symbol(settings),
            Root::output_label(settings),
            tone(Root::output_tone(settings)),
            Root::permission_label(settings),
            tone(Root::permission_tone(settings)),
            Sheet::hotkey_tokens(settings),
            Sheet::footer_summary(settings),
            Sheet::primary_action_title(settings),
            link
        ]);
        assert_eq!(&found, row, "settings {index}");
    }
    let events = strings(&FIXTURE["root"]["events"]);
    for case in list(&FIXTURE["root"]["filters"]) {
        assert_eq!(json!(Root::filtered_events(&events, text(&case[0]))), case[1], "{}", case[0]);
    }
    for case in list(&FIXTURE["root"]["lines"]) {
        assert_eq!(color(Root::event_line_tone(text(&case[0]))), text(&case[1]), "{case}");
    }
    for case in list(&FIXTURE["root"]["history"]) {
        assert_eq!(color(Root::history_status_tone(text(&case[0]))), text(&case[1]), "{case}");
    }
    assert_eq!(json!(Root::EVENTS_FILTER_CHOICES.map(|(label, value)| [label, value])), FIXTURE["root"]["choices"]);
}

#[test]
fn the_credentials_sheet_does_what_swifts_does() {
    let fields: Vec<Value> = UntypeCredentialsEditor::SPEECH_FIELDS
        .iter()
        .chain(&UntypeCredentialsEditor::LLM_FIELDS)
        .map(|field| json!([field.key, field.label, field.secret, field.hint]))
        .collect();
    assert_eq!(json!(fields), FIXTURE["root"]["fields"]);
    for sequence in list(&FIXTURE["root"]["credentials"]) {
        let values: HashMap<String, String> = serde_json::from_value(sequence["values"].clone()).unwrap();
        let mut editor = UntypeCredentialsEditor::default();
        editor.load(values);
        for step in list(&sequence["steps"]) {
            if step[0] == json!("set") {
                editor.set_value(text(&step[1]), text(&step[2]));
                assert_eq!(json!([editor.has_changes(), editor.changed_summary()]), json!([step[3], step[4]]));
                continue;
            }
            let log = Log::default();
            let closed = editor.save(|changes| {
                let mut changes: Vec<String> = changes.iter().map(|(key, value)| format!("{key}={value}")).collect();
                changes.sort();
                log.add(format!("save {}", changes.join(";")));
                if sequence["fails"] == json!(true) {
                    return Err(UntypeError::invalid_configuration("cannot write").into());
                }
                Ok(())
            });
            if closed {
                log.add("dismiss");
            }
            assert_eq!(log.take(), strings(&step[1]));
            assert_eq!(json!(editor.error_message), step[2]);
        }
    }
}

// MARK: The other windows

#[test]
fn the_assistants_window_says_what_swifts_says() {
    for case in list(&FIXTURE["other"]["assistant"]) {
        let state = MeetingAssistantState {
            has_meeting: case[0].as_bool().unwrap(),
            is_recording: case[1].as_bool().unwrap(),
            meeting_name: "budget".to_string(),
            ..Default::default()
        };
        assert_eq!(UntypeAssistantView::header_text(&state), text(&case[2]));
        assert_eq!(UntypeAssistantView::empty_text(&state), text(&case[3]));
        assert_eq!(UntypeAssistantView::send(" \n", &state), None);
        assert_eq!(UntypeAssistantView::send(" hi", &state), state.has_meeting.then(|| " hi".to_string()));
        assert_eq!(UntypeAssistantView::send("hi", &MeetingAssistantState { is_busy: true, ..state }), None);
    }
    let catalog = MeetingAssistantCatalog::decode(br#"{"providers":[{"id":"a","name":"A","configured":true,"models":[{"id":"m1","name":"m1"},{"id":"m2","name":"Two"}]},{"id":"b","name":"B","configured":false,"models":[{"id":"m1","name":"One"}]}]}"#).unwrap();
    for sequence in list(&FIXTURE["other"]["pickers"]) {
        let catalog = (sequence[0] == json!(true)).then_some(&catalog);
        let mut picker = MeetingAssistantModelPicker::default();
        let mut choice: Option<MeetingAssistantChoice> = None;
        for step in list(&sequence[1]) {
            match text(&step[0]) {
                "sync" => {
                    choice = Some(MeetingAssistantChoice::new(text(&step[1]), text(&step[2])));
                    picker.sync_from_choice(choice.as_ref(), catalog);
                }
                "provider" => picker.set_provider(text(&step[1]), catalog),
                _ => picker.model_id = text(&step[1]).to_string(),
            }
            let found = json!([picker.provider, picker.model_id, picker.is_current(choice.as_ref())]);
            assert_eq!(found, json!(list(step)[3..]), "{step}");
        }
    }
    let pair = |title: &str, id: &str| (title.to_string(), id.to_string());
    assert_eq!(MeetingAssistantModelPicker::providers(&catalog), [pair("A", "a"), pair("B (no API key)", "b")]);
    let picker = MeetingAssistantModelPicker { provider: "a".into(), model_id: String::new() };
    assert_eq!(picker.models(&catalog), [pair("m1", "m1"), pair("Two (m2)", "m2")]);
}

#[test]
fn markdown_is_read_as_in_swift() {
    for case in list(&FIXTURE["other"]["rendered"]) {
        let runs: Vec<Value> =
            rendered(text(&case[0])).into_iter().map(|run| json!([run.text, run.intent, run.link])).collect();
        assert_eq!(json!(runs), case[1], "{}", case[0]);
    }
}

#[test]
fn the_transcription_window_says_what_swifts_says() {
    for case in list(&FIXTURE["other"]["transcript"]) {
        let feed = MeetingTranscriptFeed::new();
        for op in list(&case[0]) {
            match text(&op[0]) {
                "begin" => feed.begin("sync-1"),
                "pause" => feed.set_paused(op[2].as_bool().unwrap(), MeetingSide::from_raw(text(&op[1])).unwrap()),
                "add" => feed.add(MeetingSegment {
                    start_ms: 1000,
                    end_ms: 2000,
                    side: MeetingSide::You,
                    speaker: None,
                    language: None,
                    text: "hello".to_string(),
                    english: None,
                }),
                "clear" => feed.clear(),
                "end" => feed.end(),
                _ => feed.set_in_progress("words", MeetingSide::Call),
            }
        }
        let (state, channel) = (feed.state(), UntypeTranscriptionView::channel(optional(&case[1])));
        let found = json!([
            UntypeTranscriptionView::empty_text(&state, channel),
            UntypeTranscriptionView::status_text(&state),
            UntypeTranscriptionView::pausable_side(channel).map(MeetingSide::as_str)
        ]);
        assert_eq!(found, json!(list(case)[2..]), "{case}");
    }
}

#[test]
fn the_copy_button_says_copied_for_a_moment() {
    let log = Log::default();
    let waiting: Arc<Mutex<Vec<(f64, Block)>>> = Arc::default();
    let (copies, delays) = (log.clone(), waiting.clone());
    let button = TranscriptionCopyButton::new(
        Arc::new(move |text| copies.add(text)),
        Arc::new(move |seconds, block| delays.lock().unwrap().push((seconds, block))),
    );
    let feed = MeetingTranscriptFeed::new();
    button.copy(&feed.state(), TranscriptionChannel::Both);
    assert!(!button.copied() && log.take().is_empty());
    feed.begin("m");
    feed.add(MeetingSegment {
        start_ms: 0,
        end_ms: 1,
        side: MeetingSide::Call,
        speaker: None,
        language: None,
        text: "hello".to_string(),
        english: None,
    });
    button.copy(&feed.state(), TranscriptionChannel::Microphone);
    assert!(!button.copied());
    button.copy(&feed.state(), TranscriptionChannel::Both);
    assert_eq!((button.copied(), button.label().0), (true, "Copied"));
    assert_eq!(log.take(), [feed.state().text(TranscriptionChannel::Both)]);
    let (seconds, end) = waiting.lock().unwrap().remove(0);
    end();
    assert_eq!((seconds, button.label()), (1.5, ("Copy", "doc.on.doc")));
}

#[test]
fn the_update_row_says_what_swifts_says() {
    let release = UntypeRelease {
        tag: "v0.1.0-build.112".into(),
        version: "0.1.0".into(),
        build: 112,
        notes: String::new(),
        page: "https://x".into(),
        archive: "https://x/a.zip".into(),
        archive_name: "a.zip".into(),
        checksums: "https://x/s".into(),
    };
    for case in list(&FIXTURE["other"]["update"]) {
        let phase = match text(&case[0]) {
            "idle" => UntypeUpdatePhase::Idle,
            "checking" => UntypeUpdatePhase::Checking,
            "upToDate" => UntypeUpdatePhase::UpToDate,
            "available" => UntypeUpdatePhase::Available,
            "installing" => UntypeUpdatePhase::Installing("Downloading".into()),
            _ => UntypeUpdatePhase::Failed("bad".into()),
        };
        let release = (case[2] == json!(true)).then_some(&release);
        let found = UntypeUpdateView::settings_status(case[1] == json!(true), &phase, release);
        assert_eq!(found, text(&case[3]), "{case}");
    }
    assert_eq!(UntypeUpdateView::headline(&release), "untype 0.1.0 · build 112 is available");
    assert_eq!(UntypeUpdateView::menu_row(true, Some(&release)).unwrap(), "Build 112 is available — update…");
    assert_eq!(UntypeUpdateView::menu_row(false, Some(&release)), None);
}

// MARK: Rules with no Swift function of their own

#[test]
fn the_main_window_changes_its_size_around_its_top_edge() {
    type Rules = UntypeAppWindowRules;
    let frame = CGRect::new(CGPoint::new(100.0, 50.0), CGSize::new(1180.0, 760.0));
    let compact = Rules::switched_frame(frame, Rules::MINI_SIZE, CGSize::new(440.0, 292.0));
    assert_eq!((compact.origin.y, compact.size.height), (550.0, 292.0));
    let back = Rules::switched_frame(compact, CGSize::new(1180.0, 760.0), CGSize::new(1180.0, 792.0));
    assert_eq!((back.origin.y, back.size.height), (82.0, 792.0));
    assert_eq!(Rules::size_to_keep(false, CGSize::new(860.0, 620.0)), Some((860.0, 620.0)));
    assert_eq!(Rules::size_to_keep(false, CGSize::new(859.0, 620.0)), None);
    assert_eq!(Rules::size_to_keep(true, CGSize::new(900.0, 700.0)), None);
}

#[test]
fn skipping_the_welcome_sheet_lasts_a_day() {
    let defaults = defaults("onboarding");
    let now = Timestamp::from_second(1_790_000_000).unwrap();
    let later = |seconds: i64| Timestamp::from_second(1_790_000_000 + seconds).unwrap();
    assert!(!UntypeOnboardingView::recently_skipped(&defaults, now));
    UntypeOnboardingView::mark_skipped(&defaults, now);
    assert!(UntypeOnboardingView::recently_skipped(&defaults, later(86_399)));
    assert!(!UntypeOnboardingView::recently_skipped(&defaults, later(86_400)));
    forget_defaults("onboarding");
}

#[test]
fn the_history_folds_long_texts() {
    let long = "é".repeat(281);
    assert_eq!(UntypeRootView::history_preview(&long[2..]), None);
    assert_eq!(UntypeRootView::history_preview(&long), Some(&*"é".repeat(120)));
}
