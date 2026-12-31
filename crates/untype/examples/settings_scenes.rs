//! The reference scenes of the Settings window (`settings-*`), each with a
//! scripted state: `SCENE=<name> SCENE_APPEARANCE=light|dark`. Prints
//! `CAPTURE <name> <window id>` when the window can be captured and quits by itself.
//! `SCENE=behaviour` operates every control of every pane inside the process and prints `PASS` or
//! `FAIL` per control; `SCENE=window` goes through showing, closing and showing again.
//!
//! Run it through `test_scripts/window-compare/settings/run_scene.sh`, which gives it a temporary
//! home; it refuses to start without one.

#[cfg(not(feature = "ui-settings"))]
fn main() {
    eprintln!("build with --features ui-settings");
}

#[cfg(feature = "ui-settings")]
#[path = "../tests/settings_support/mod.rs"]
mod settings_support;

#[cfg(feature = "ui-settings")]
fn main() {
    scenes::main();
}

#[cfg(feature = "ui-settings")]
mod scenes {
    use std::rc::Rc;
    use std::sync::Arc;
    use std::time::Duration;

    use gpui_kit::*;
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSWindow};
    use objc2_foundation::NSSize;
    use untype::design::{Appearance, bind_focus_traversal_keys};
    use untype::settings_window::*;
    use untype::shell::ns_window;
    use untype_core::llm_failure_notice::{LLMFailureCause, LLMIdentity, LLMSlot};
    use untype_core::prompt_file_store::PromptFileStore;
    use untype_core::resolved_config::LLMProvider;
    use untype_core::user_dictionary::{DictionaryEntry, UserDictionary};
    use untype_core::voice_filter::VoiceSample;
    use untype_mac::llm_setup::LLMConnectionCheckOutcome as Outcome;
    use untype_mac::main_queue::main_hop;
    use untype_mac::meeting_assistant::{
        MeetingAssistantCatalog, MeetingAssistantCatalogModel, MeetingAssistantCatalogProvider, MeetingAssistantChoice,
    };
    use untype_mac::untype_menu_bar_controller::AppActivation;
    use untype_mac::untype_ui_model::{LanguageModelCheck, UntypeUIModel};
    use untype_mac::untype_ui_settings::UntypeOverlayPosition;

    use super::settings_support::*;

    /// The state a scene gives the window (Scenes.swift, SettingsScenes.swift).
    #[derive(Clone, Default)]
    struct Scene {
        pane: &'static str,
        state: Vec<fn(&mut Snapshot)>,
        drafts: Option<fn(&mut Drafts)>,
        scroll: Option<f32>,
        size: Option<(f32, f32)>,
        focus: Option<&'static str>,
        sidebar_focus: bool,
        inactive: bool,
        prompt: Option<usize>,
        /// Typed into the prompt editor; true: over its text.
        typed: Option<(&'static str, bool)>,
        screen_recording_off: bool,
    }

    fn scene(name: &str) -> Option<Scene> {
        let pane = |pane| Scene { pane, ..Default::default() };
        let end = Some(10_000.0);
        Some(match name {
            "settings-general" => pane("general"),
            "settings-push-to-talk" => pane("push-to-talk"),
            "settings-push-to-act" => pane("push-to-act"),
            "settings-push-to-talk-sound" => Scene {
                scroll: Some(260.0),
                state: vec![|s| s.state.settings.mac_sound = Some("remove".into())],
                ..pane("push-to-talk")
            },
            "settings-meetings" => pane("meetings"),
            "settings-speech" => pane("speech"),
            "settings-operators" => pane("operators"),
            "settings-models" => pane("models"),
            "settings-prompts" => pane("prompts"),
            "settings-permissions" => pane("permissions"),
            "settings-speech-bottom" => Scene { scroll: end, ..pane("speech") },
            "settings-speech-enabled" => Scene { state: vec![speech_enabled], ..pane("speech") },
            "settings-speech-focus" => Scene { state: vec![speech_enabled, model_after_focus], focus: Some("speech.languages"), ..pane("speech") },
            "settings-speech-local" => Scene {
                state: vec![|s| {
                    s.state.settings.provider = "local".into();
                    s.state.settings.model = "cohere-transcribe-2".into();
                    s.state.local_speech.installed = vec!["cohere-transcribe-2"];
                }],
                ..pane("speech")
            },
            "settings-speech-whisper" => Scene {
                state: vec![|s| {
                    s.state.settings.provider = "local".into();
                    s.state.settings.model = "whisper-large-v3-turbo".into();
                    s.state.local_speech.installed = vec!["whisper-large-v3-turbo"];
                }],
                ..pane("speech")
            },
            "settings-speech-filled" => Scene { state: vec![speech_filled], ..pane("speech") },
            "settings-models-locked" => Scene { state: vec![manual_session], ..pane("models") },
            "settings-prompts-selected" => Scene { prompt: Some(2), ..pane("prompts") },
            "settings-permissions-missing" => {
                Scene { state: vec![permissions_missing], screen_recording_off: true, ..pane("permissions") }
            }
            "settings-general-bottom" => Scene { scroll: end, ..pane("general") },
            "settings-general-custom" => Scene {
                scroll: end,
                state: vec![manual_session, |s| {
                    s.state.settings.overlay_position = Some(UntypeOverlayPosition::new(100.0, 100.0));
                    s.state.settings.overlay_always_visible = true;
                }],
                ..pane("general")
            },
            "settings-general-long" => Scene {
                state: vec![|s| {
                    s.state.settings.model = "a-very-long-model-name-that-somebody-typed-into-the-field-of-the-model-by-mistake".into();
                    s.state.audio_status = "an audio status that is much longer than any the app writes, to see what the row does with it".into();
                }],
                ..pane("general")
            },
            "settings-general-sidebar-focus" => Scene { sidebar_focus: true, ..pane("general") },
            "settings-general-inactive" => Scene { inactive: true, ..pane("general") },
            "settings-push-to-talk-enabled" => Scene { scroll: end, state: vec![hands_free], ..pane("push-to-talk") },
            "settings-push-to-talk-long" => Scene {
                scroll: end,
                state: vec![|s| {
                    s.state.settings.hotkey_enabled = true;
                    s.state.settings.hotkey = "Control+Option+Shift+Command+`".into();
                }],
                ..pane("push-to-talk")
            },
            "settings-push-to-act-listening" => Scene { state: vec![hands_free], ..pane("push-to-act") },
            "settings-push-to-act-locked" => Scene { state: vec![manual_session], ..pane("push-to-act") },
            "settings-meetings-middle" => Scene { scroll: Some(560.0), ..pane("meetings") },
            "settings-meetings-bottom" => Scene { scroll: end, ..pane("meetings") },
            "settings-meetings-filled" => meetings_filled(None),
            "settings-meetings-filled-bottom" => meetings_filled(end),
            "settings-meetings-long" => Scene {
                scroll: end,
                state: vec![|s| {
                    s.assistant.catalog_problem = Some("The list of models could not be read.".into());
                    s.state.calendar_status = "The calendar could not be read: the command ended with status 1. Its last line: m365mail: you are not signed in; run m365mail login and try again (AADSTS700082: the refresh token has expired due to inactivity).".into();
                }],
                ..pane("meetings")
            },
            "settings-speech-locked" => Scene { state: vec![manual_session], ..pane("speech") },
            "settings-speech-locked-bottom" => Scene { scroll: end, state: vec![manual_session], ..pane("speech") },
            "settings-speech-filled-bottom" => Scene { scroll: end, state: vec![speech_teaching], ..pane("speech") },
            "settings-speech-long" => Scene { scroll: Some(330.0), state: vec![speech_enabled, speech_long], ..pane("speech") },
            "settings-speech-wide" => Scene { size: Some((1000.0, 700.0)), ..pane("speech") },
            "settings-operators-bottom" => Scene { scroll: end, ..pane("operators") },
            "settings-operators-experimental" => Scene { scroll: end, state: vec![experimental], ..pane("operators") },
            "settings-models-filled" => Scene { state: vec![models_filled], ..pane("models") },
            "settings-models-filled-bottom" => Scene { scroll: end, state: vec![models_filled], ..pane("models") },
            "settings-models-long" => Scene { state: vec![models_filled, models_long], ..pane("models") },
            "settings-prompts-edited" => Scene { typed: Some((" Always.", false)), ..pane("prompts") },
            "settings-prompts-invalid" => Scene { prompt: Some(2), typed: Some(("Translate this.", true)), ..pane("prompts") },
            "settings-prompts-wide" => Scene { size: Some((1000.0, 700.0)), ..pane("prompts") },
            _ => return None,
        })
    }

    fn speech_enabled(s: &mut Snapshot) {
        s.state.settings.model = "stt-rt-v5".into();
        s.state.settings.balance_alert.threshold_usd = Some(5.0);
    }

    /// The field has had the keyboard: in the Swift app that alone writes its text, and the old model
    /// becomes the new one. (The scene's state is laid over the model, which has the new one.)
    static FOCUSED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

    fn model_after_focus(s: &mut Snapshot) {
        if FOCUSED.load(std::sync::atomic::Ordering::Relaxed) {
            s.state.settings.model = "stt-rt-v6".into();
        }
    }

    fn dictionary() -> UserDictionary {
        UserDictionary::new(vec![
            DictionaryEntry { term: "untype".into(), heard_as: vec!["on type".into(), "untied".into()] },
            DictionaryEntry { term: "Soniox".into(), heard_as: Vec::new() },
        ])
    }

    fn voice_sample() -> VoiceSample {
        VoiceSample::new(vec![0; 16_000 * 2 * 4], 16_000)
    }

    fn speech_filled(s: &mut Snapshot) {
        s.state.dictionary = dictionary();
        s.state.voice_sample = Some(voice_sample());
        s.state.settings.balance_alert.threshold_usd = Some(5.0);
        s.state.balance_status = "Balance $12.40 · checked 10:30".into();
    }

    fn speech_teaching(s: &mut Snapshot) {
        s.state.dictionary = dictionary();
        s.state.dictionary_status = "Say “Soniox” now.".into();
        s.state.dictionary_teaching = Some("Soniox".into());
        s.state.voice_sample = Some(voice_sample());
        s.state.voice_learn_status = "Your voice is learned.".into();
        s.state.settings.voice_filter.enabled = Some(true);
        s.state.settings.voice_commands = false;
    }

    fn speech_long(s: &mut Snapshot) {
        s.state.balance_status = "The balance needs a Soniox organization API key; the transcription key cannot read it. An organization admin creates one at console.soniox.com.".into();
        s.state.dictionary_status = "The dictionary file cannot be read and is not written over: /Users/reference/.tool-agents/untype/dictionary.json is not valid JSON, line 12.".into();
        s.state.voice_learn_status = "Your voice was not learned: nothing was heard for eight seconds. Check the microphone in System Settings and press Learn again in a quiet place.".into();
    }

    fn manual_session(s: &mut Snapshot) {
        s.state.is_running = true;
        s.state.session_state = "listening".into();
        s.state.capture_state = "listening".into();
        s.state.audio_status = "active".into();
        s.can_reshape_session = false;
    }

    fn permissions_missing(s: &mut Snapshot) {
        s.state.settings.microphone_status = "denied".into();
        s.state.settings.api_key_status = "missing".into();
        s.state.settings.storage_status = "not found".into();
    }

    fn hands_free(s: &mut Snapshot) {
        s.state.settings.hotkey_enabled = true;
        s.state.hotkey_monitor_status = "global event tap + carbon hotkey ready".into();
        s.state.settings.hands_free.user_punctuates = Some(true);
        s.state.settings.hands_free.period_after_pause = Some(true);
    }

    fn experimental(s: &mut Snapshot) {
        let settings = &mut s.state.settings;
        settings.experimental_operators = true;
        settings.refine = true;
        settings.focused_input = true;
        settings.followup = true;
    }

    fn meetings_filled(scroll: Option<f32>) -> Scene {
        Scene {
            pane: "meetings",
            scroll,
            screen_recording_off: true,
            drafts: Some(|drafts| {
                drafts.assistant_provider = "azure".into();
                drafts.assistant_model = "gpt-5.1".into();
                drafts.calendar_command = "/usr/local/bin/m365mail calendar export --from {from} --to {to}".into();
            }),
            state: vec![|s| {
                let model = |id: &str, name: &str| MeetingAssistantCatalogModel { id: id.into(), name: name.into() };
                s.assistant.catalog = Some(MeetingAssistantCatalog {
                    providers: vec![
                        MeetingAssistantCatalogProvider {
                            id: "azure".into(),
                            name: "Azure OpenAI".into(),
                            configured: true,
                            models: vec![model("gpt-5.1", "GPT-5.1"), model("gpt-5.4", "gpt-5.4")],
                        },
                        MeetingAssistantCatalogProvider {
                            id: "google".into(),
                            name: "Google".into(),
                            configured: false,
                            models: vec![model("gemini-3-pro", "Gemini 3 Pro")],
                        },
                    ],
                });
                s.assistant.choice = Some(MeetingAssistantChoice::new("azure", "gpt-5.1"));
                let home = std::env::var("CFFIXED_USER_HOME").unwrap();
                let meeting = &mut s.state.settings.meeting;
                meeting.audio_sources = Some("microphone".into());
                meeting.mute_while_dictating = Some(false);
                meeting.silence_minutes = 0;
                meeting.folder = Some(format!("{home}/Documents/Work/Projects/2026/Customers/Recorded meetings and calls"));
                meeting.calendar_command = Some("/usr/local/bin/m365mail calendar export --from {from} --to {to}".into());
                meeting.only_my_voice = Some(true);
                s.state.calendar_status = "3 online meetings today, read at 10:30".into();
                s.state.voice_sample = Some(voice_sample());
            }],
            ..Default::default()
        }
    }

    fn models_filled(s: &mut Snapshot) {
        let settings = &mut s.state.settings;
        settings.alt_llm_provider = "anthropic".into();
        settings.alt_llm_model = "claude-sonnet-4-6".into();
        settings.alt2_llm_provider = "openai".into();
        settings.alt2_llm_model = String::new();
        s.state.primary_deployment_note = None;
        let check = |outcome| Some(LanguageModelCheck { settings_key: String::new(), outcome });
        s.checks = [
            check(Some(Outcome::Works {
                identity: LLMIdentity::new(LLMSlot::Primary, LLMProvider::AzureOpenAI, "gpt-5.4-eu"),
                milliseconds: 840,
            })),
            check(Some(Outcome::Failed {
                identity: LLMIdentity::new(LLMSlot::Alternative, LLMProvider::Anthropic, "claude-sonnet-4-6"),
                cause: LLMFailureCause::KeyRejected { status: Some(401) },
                detail: "invalid x-api-key".into(),
            })),
            check(None),
        ];
    }

    fn models_long(s: &mut Snapshot) {
        s.checks[0] = Some(LanguageModelCheck {
            settings_key: String::new(),
            outcome: Some(Outcome::NotSetUp {
                provider: "azure-openai".into(),
                reason: "AZURE_OPENAI_ENDPOINT is not set. Provide via <cwd>/.env, ~/.tool-agents/untype/.env, or shell environment.".into(),
            }),
        });
    }

    /// The statuses every scene starts from (Harness.swift `makeModel`).
    fn fixed_statuses(s: &mut Snapshot, appearance: Appearance) {
        let settings = &mut s.state.settings;
        settings.appearance = appearance.as_str().into();
        settings.microphone_status = "authorized".into();
        settings.accessibility_status = "trusted".into();
        settings.api_key_status = "configured".into();
        settings.storage_status = "~/.tool-agents/untype/.env".into();
        settings.expiry_status = "not set".into();
        s.version_label = "0.1.0 · build 112".into();
    }

    struct Activation {
        activates: bool,
    }

    impl AppActivation for Activation {
        fn activate_ignoring_other_apps(&self) {
            if self.activates {
                #[allow(deprecated)]
                application().activateIgnoringOtherApps(true);
            }
        }
        fn is_active(&self) -> bool {
            application().isActive()
        }
        fn hide(&self) {}
        fn terminate(&self) {}
        fn has_visible_titled_window(&self) -> bool {
            false
        }
    }

    fn application() -> objc2::rc::Retained<NSApplication> {
        NSApplication::sharedApplication(MainThreadMarker::new().expect("main thread"))
    }

    struct Stage {
        settings: Rc<SettingsWindow>,
        model: Arc<UntypeUIModel>,
        log: Log,
        scene: Scene,
        name: String,
    }

    pub fn main() {
        require_isolation();
        forget_preferences();
        let name = std::env::var("SCENE").expect("SCENE=<name>");
        let appearance = match std::env::var("SCENE_APPEARANCE").as_deref() {
            Ok("dark") => Appearance::Dark,
            _ => Appearance::Light,
        };
        let is_script = name == "behaviour" || name == "window";
        let Some(scene) = (if is_script { Some(Scene { pane: "general", ..Default::default() }) } else { scene(&name) }) else {
            eprintln!("no scene {name}");
            std::process::exit(2);
        };
        // The app enters its runtime on the main thread for as long as it runs.
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let _entered = runtime.enter();
        let handle = runtime.handle().clone();
        gpui_kit::application().with_assets(gpui_kit::assets::Assets).run(move |cx| {
            gpui_kit::init(cx);
            bind_focus_traversal_keys(cx);
            bind_settings_keys(cx);
            cx.set_activation_policy(ActivationPolicy::Accessory);
            application().setAppearance(Some(&appearance.ns_appearance()));
            let log = Log::default();
            let model = UntypeUIModel::new_with(Arc::new(StandInSystem(log.clone())), main_hop(), handle);
            model.set_overlay(Some(Arc::new(StandInOverlay(log.clone()))));
            let host = StandInHost { log: log.clone(), granted: !scene.screen_recording_off };
            let settings = Rc::new(SettingsWindow::new(
                model.clone(),
                Rc::new(host),
                sheets(&log),
                Arc::new(Activation { activates: !scene.inactive }),
                cx,
            ));
            settings.show(Some(scene.pane));
            let stage = Stage { settings, model, log, scene, name };
            cx.spawn(async move |cx| {
                run(stage, appearance, cx).await;
                forget_preferences();
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    }

    fn sheets(log: &Log) -> SettingsSheets {
        let (credentials, onboarding) = (log.clone(), log.clone());
        SettingsSheets {
            credentials: Rc::new(move |_, _| credentials.add("credentials sheet")),
            onboarding: Rc::new(move |_, _| onboarding.add("onboarding sheet")),
        }
    }

    async fn pause(cx: &AsyncApp, millis: u64) {
        cx.background_executor().timer(Duration::from_millis(millis)).await;
    }

    /// The view and its GPUI window, once open.
    async fn opened(stage: &Stage, cx: &mut AsyncApp) -> (Entity<UntypeSettingsView>, AnyWindowHandle) {
        for _ in 0..200 {
            if let Some(view) = stage.settings.view()
                && let Some(handle) = cx.update(|cx| cx.windows().first().copied())
            {
                return (view, handle);
            }
            pause(cx, 20).await;
        }
        panic!("the window did not open");
    }

    async fn run(stage: Stage, appearance: Appearance, cx: &mut AsyncApp) {
        let (view, handle) = opened(&stage, cx).await;
        macro_rules! with {
            (|$view:ident, $window:ident, $cx:ident| $body:expr) => {
                cx.update(|cx| handle.update(cx, |_, $window, cx| view.update(cx, |$view, $cx| $body))).unwrap()
            };
        }
        let scene = stage.scene.clone();
        if stage.name == "behaviour" {
            return super::behaviour::run(&stage.model, &stage.log, view, handle, cx).await;
        }
        if stage.name == "window" {
            return super::behaviour::window(&stage.settings, &stage.model, view, handle, cx).await;
        }
        let states = scene.state.clone();
        with!(|view, _window, cx| {
            view.set_snapshot_override(Some(Rc::new(move |snapshot| {
                fixed_statuses(snapshot, appearance);
                for state in &states {
                    state(snapshot);
                }
            })));
            cx.notify();
        });
        pause(cx, 250).await;
        with!(|view, window, cx| {
            if let Some(drafts) = scene.drafts {
                drafts(&mut view.context().drafts.borrow_mut());
            }
            if let Some(index) = scene.prompt {
                let prompts = view.prompts().clone();
                prompts.update(cx, |prompts, cx| prompts.select(PromptFileStore::DESCRIPTORS[index].name, cx));
            }
            if let (Some((width, height)), Some(ns_window)) = (scene.size, ns_window(window)) {
                let resized: objc2::rc::Retained<NSWindow> = ns_window;
                objc_later(move || {
                    resized.setContentSize(NSSize::new(width as f64, height as f64));
                    resized.center();
                });
            }
            cx.notify();
        });
        pause(cx, 250).await;
        with!(|view, window, cx| {
            if let Some(scroll) = scene.scroll {
                let form = view.pane_scroll_view();
                let highest = (form.document_height() - form.viewport_height()).max(0.0);
                println!("NOTE document height {} visible {}", form.document_height(), form.viewport_height());
                form.scroll_to((scroll as f64).min(highest));
            }
            if let Some(key) = scene.focus {
                println!("NOTE focus {key} {}", view.operate(Operation::Focus(key), window, cx));
            }
            if scene.sidebar_focus {
                view.focus_sidebar(window, cx);
            }
            if let Some((text, replace)) = scene.typed {
                view.prompts().clone().update(cx, |prompts, cx| prompts.type_text(text, replace, window, cx));
            }
            cx.notify();
        });
        if scene.focus.is_some() {
            pause(cx, 200).await;
            FOCUSED.store(true, std::sync::atomic::Ordering::Relaxed);
            with!(|_view, _window, cx| cx.notify());
        }
        pause(cx, 700).await;
        with!(|view, window, _cx| {
            let ns_window = ns_window(window).unwrap();
            let form = view.pane_scroll_view();
            println!(
                "NOTE key={} active={} document={} appearance={}",
                ns_window.isKeyWindow(),
                application().isActive(),
                form.document_height(),
                Appearance::of(window).as_str()
            );
            println!("CAPTURE {} {}", stage.name, ns_window.windowNumber());
        });
        pause(cx, 1300).await;
        // Whether it still was at the capture.
        with!(|_view, window, _cx| println!("NOTE key={} afterwards", ns_window(window).unwrap().isKeyWindow()));
    }

    /// After GPUI's update: AppKit calls the window back when it is resized.
    fn objc_later(call: impl FnOnce() + 'static) {
        untype::shell::after_delay_in_common_modes(0.0, call);
    }
}

#[cfg(feature = "ui-settings")]
#[path = "../tests/settings_support/behaviour.rs"]
mod behaviour;
