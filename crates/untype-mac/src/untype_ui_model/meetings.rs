//! Recording a meeting, its transcript, attachments and name (Swift lines
//! 2944–3461).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use untype_core::apple_notes_html::AppleNotesHTML;
use untype_core::meeting_transcript::{MeetingNaming, MeetingSide, MeetingTranscriptFormat};
use untype_core::provider_account_alert::ProviderAccountAlert;
use untype_core::swift_compat;
use untype_core::swift_json;

use super::collaborators::{UntypeUIMeetingHandlers, UntypeUINotice};
use super::{UntypeUIModel, last_path_component, resolve_config};
use crate::apple_notes_writer::AppleNotesWriter;
use crate::meeting_attachments::MeetingClipboardContent;
use crate::meeting_calendar::{CalendarAttendee, CalendarMeeting, MeetingCalendar};
use crate::meeting_recorder::{MeetingError, MeetingRecorder, MeetingRecordingOptions, MeetingStopReason};
use crate::transcription_window::TranscriptionRow;
use crate::system_output_volume::OutputVolumeDuck;
use crate::untype_ui_settings::MacSound;

/// `folder.lastPathComponent` as a title: its words, with spaces (the
/// folder has `-`); empty until the meeting has a name.
fn title_words(folder_name: &str) -> String {
    swift_compat::replacing_occurrences(&MeetingNaming::title(folder_name).unwrap_or_default(), "-", " ")
}

impl UntypeUIModel {
    /// The overlay's and the dropdown's record button: starts a meeting
    /// recording, or stops the one in progress and saves its transcript.
    pub fn toggle_meeting_recording(&self) {
        if self.meeting_recorder.is_recording() {
            self.publish(|state| state.meeting_busy = true);
            self.show_notice(UntypeUINotice::new("Saving the meeting transcript…"));
            self.main.task(self.meeting_recorder.clone().stop(MeetingStopReason::User));
            return;
        }
        if self.read(|state| state.meeting_busy) {
            return;
        }
        let options = match self.meeting_options() {
            Ok(options) => options,
            Err(error) => {
                self.meeting_start_failed(&error);
                return;
            }
        };
        self.publish(|state| state.meeting_busy = true);
        let now = self.system.now();
        {
            let mut inner = self.inner();
            inner.recording_started_at = Some(now);
            if let Some(me) = inner.calendar_me.clone() {
                let meeting = inner.recording_calendar_meeting.clone().or_else(|| {
                    MeetingCalendar::meeting_for_recording(now, now, &inner.calendar_meetings, &me).cloned()
                });
                if let Some(meeting) = meeting {
                    inner.reminder_queue.handle(&meeting);
                }
            }
        }
        self.with_overlay(|overlay| {
            if overlay.reminder_meeting_id().is_some() {
                overlay.hide_now();
            }
            // The red trace shows at once; the audio fills it as soon as the
            // capture runs.
            overlay.set_meeting(Some(now));
        });
        self.connect_meeting();
        let model_box = self.model_box();
        self.main.task(async move {
            let Some(model) = model_box.model() else {
                return;
            };
            // Before the start: the first words can come while it connects.
            model.transcript_feed.begin("");
            let recorder = model.meeting_recorder.clone();
            match recorder.clone().start(options).await {
                Ok(()) => {
                    let folder = recorder.folder();
                    model.transcript_feed.set_meeting_folder(folder.clone());
                    model.assistant.set_meeting(folder.as_deref(), true);
                    model.publish(|state| {
                        state.meeting_busy = false;
                        state.meeting_recording = true;
                    });
                    model.with_overlay(|overlay| overlay.set_meeting(recorder.start_date()));
                }
                Err(error) => {
                    model.publish(|state| state.meeting_busy = false);
                    model.transcript_feed.end();
                    model.with_overlay(|overlay| overlay.set_meeting(None));
                    model.meeting_start_failed(&error);
                }
            }
        });
    }

    /// The handlers of the recorder, of the transcription window and of the
    /// assistant for the recording that starts (lines 2975–3036).
    fn connect_meeting(&self) {
        // `{ [weak self] … in self?.… }`.
        let weak = || {
            let model_box = self.model_box();
            move |work: &mut dyn FnMut(&UntypeUIModel)| {
                if let Some(model) = model_box.model() {
                    work(&model);
                }
            }
        };
        let (event, finished, lost, segments, in_progress) = (weak(), weak(), weak(), weak(), weak());
        self.meeting_recorder.set_handlers(UntypeUIMeetingHandlers {
            on_event: Arc::new(move |line| event(&mut |model| model.append_event(&line))),
            on_finished: Arc::new(move |reason, folder| {
                finished(&mut |model| {
                    model.transcript_feed.end();
                    model.meeting_finished(&reason, folder.as_deref());
                });
            }),
            // The live transcription lost its connection: the recording goes on (the audio is saved).
            on_transcription_lost: Arc::new(move |side, is_lost| {
                let which = if side == MeetingSide::You { "of the microphone" } else { "of the call" };
                lost(&mut |model| {
                    model.show_notice(if is_lost {
                        UntypeUINotice::new(format!(
                            "Live transcript {which}: connection lost. Still recording; connecting again…"
                        ))
                        .with_seconds(6.0)
                    } else {
                        UntypeUINotice::new(format!("Live transcript {which}: connected again")).with_seconds(3.0)
                    });
                });
            }),
            on_segment: Arc::new(move |segment| {
                segments(&mut |model| model.transcript_feed.add(segment.clone()));
            }),
            on_in_progress: Arc::new(move |side, text| {
                in_progress(&mut |model| model.transcript_feed.set_in_progress(&text, side));
            }),
        });
        let (pause, attach, delete, cut, before_ask, files) = (weak(), weak(), weak(), weak(), weak(), weak());
        // Pause / Resume in the transcription window (plan-074).
        self.transcript_feed.set_on_pause_request(Some(Arc::new(move |side, paused| {
            pause(&mut |model| {
                let is_paused = model.meeting_recorder.set_paused(paused, side);
                model.transcript_feed.set_paused(is_paused, side);
                if is_paused {
                    // The words in progress on that side will not be finished.
                    model.transcript_feed.set_in_progress("", side);
                }
            });
        })));
        self.transcript_feed.set_on_attach_request(Some(Arc::new(move || {
            attach(&mut |model| model.attach_clipboard_to_meeting());
        })));
        self.transcript_feed.set_on_delete_request(Some(Arc::new(move |row| {
            delete(&mut |model| model.delete_from_meeting(row));
        })));
        self.transcript_feed.set_on_cut_request(Some(Arc::new(move || {
            cut(&mut |model| {
                let lines = model.meeting_recorder.cut_at_last_sentence_end();
                let note = if lines == 0 {
                    "No sentence has ended yet: nothing to put in the transcript".to_string()
                } else {
                    format!("Ended at the last full stop: {lines} line{} added", if lines == 1 { "" } else { "s" })
                };
                model.transcript_feed.note_attach(Vec::new(), &note);
                model.append_event(&format!(
                    "diagnostic.info: [untype] meeting lines ended at the last full stop on request: {lines}"
                ));
            });
        })));
        self.assistant.set_before_ask(Arc::new(move || {
            // What was said up to the last full stop is in the transcript
            // before the assistant reads it.
            before_ask(&mut |model| {
                if !model.meeting_recorder.is_recording() {
                    return;
                }
                let lines = model.meeting_recorder.cut_at_last_sentence_end();
                if lines > 0 {
                    model.append_event(&format!(
                        "diagnostic.info: [untype] meeting lines ended at the last full stop for the assistant: {lines}"
                    ));
                }
            });
        }));
        self.transcript_feed.set_on_attach_files_request(Some(Arc::new(move |chosen| {
            files(&mut |model| {
                let content = MeetingClipboardContent { files: chosen.clone(), ..Default::default() };
                model.attach_to_meeting(content, "files");
            });
        })));
    }

    /// Attaches what the clipboard holds (text, a picture, copied files) to
    /// this moment of the meeting being recorded (plan-077). From the
    /// transcription window, the overlay's tray and the dropdown.
    pub fn attach_clipboard_to_meeting(&self) {
        if !self.meeting_recorder.is_recording() {
            self.show_notice(UntypeUINotice::new("No meeting is being recorded"));
            return;
        }
        let content = self.system.read_clipboard();
        if content.is_empty() {
            let note = "Nothing to attach: the clipboard has no text, picture or file";
            self.transcript_feed.note_attach(Vec::new(), note);
            self.show_notice(UntypeUINotice::new(note));
            return;
        }
        self.attach_to_meeting(content, "clipboard");
    }

    /// Delete on a row of the transcription window: the line or the
    /// attachment leaves the meeting being recorded and its files.
    fn delete_from_meeting(&self, row: &TranscriptionRow) {
        match row {
            TranscriptionRow::Line(line) => {
                if self.meeting_recorder.remove(&line.segment) {
                    self.transcript_feed.removed(row);
                    self.append_event(&format!(
                        "diagnostic.info: [untype] meeting line deleted from the transcript on request ({} characters, at {})",
                        swift_compat::count(&line.segment.text),
                        MeetingTranscriptFormat::timestamp(line.segment.start_ms)
                    ));
                } else {
                    self.transcript_feed
                        .note_attach(Vec::new(), "The line could not be deleted: the recording has ended");
                }
            }
            TranscriptionRow::Attachment(shown) => {
                let (model_box, row, id) = (self.model_box(), row.clone(), shown.id());
                self.main.task(async move {
                    let Some(model) = model_box.model() else {
                        return;
                    };
                    match model.meeting_recorder.clone().remove_attachment(id).await {
                        Ok(true) => {
                            model.transcript_feed.removed(&row);
                            model.append_event(&format!(
                                "diagnostic.info: [untype] meeting attachment #{id} deleted on request"
                            ));
                        }
                        Ok(false) => model
                            .transcript_feed
                            .note_attach(Vec::new(), "The attachment could not be deleted: the recording has ended"),
                        Err(error) => {
                            model
                                .transcript_feed
                                .note_attach(Vec::new(), "The attachment could not be deleted — see Events");
                            model.append_event(&format!(
                                "diagnostic.warning: [untype] meeting attachment could not be deleted: {error}"
                            ));
                        }
                    }
                });
            }
        }
    }

    /// Saves `content` (the clipboard's, or files dropped on or chosen in
    /// the transcription window) at this moment of the meeting.
    fn attach_to_meeting(&self, content: MeetingClipboardContent, source: &'static str) {
        if !self.meeting_recorder.is_recording() {
            self.show_notice(UntypeUINotice::new("No meeting is being recorded"));
            return;
        }
        let model_box = self.model_box();
        self.main.task(async move {
            let Some(model) = model_box.model() else {
                return;
            };
            let Some(result) = model.meeting_recorder.clone().attach(content).await else {
                return;
            };
            let time = result.added.first().map(|added| added.time.clone()).unwrap_or_default();
            if !result.added.is_empty() {
                let bytes: i64 = result.added.iter().filter_map(|added| added.bytes).sum();
                model.append_event(&format!(
                    "diagnostic.info: [untype] meeting attachment saved at {time} ({source}): {}; {bytes} bytes",
                    result.summary()
                ));
            }
            for failure in &result.failures {
                model.append_event(&format!(
                    "diagnostic.warning: [untype] meeting attachment could not be saved: {failure}"
                ));
            }
            let note = if result.added.is_empty() {
                "Could not attach — see Events".to_string()
            } else if result.failures.is_empty() {
                format!("Attached at {time}: {}", result.summary())
            } else {
                format!("Attached at {time}: {} · {} failed — see Events", result.summary(), result.failures.len())
            };
            model.transcript_feed.note_attach(result.added, &note);
            model.show_notice(UntypeUINotice::new(note));
        });
    }

    /// While the user dictates into the assistant window, loud sound from
    /// the Mac (the call) is lowered so that speech recognition hears the
    /// user; it goes back when the dictation ends (plan-078). And it is
    /// silenced in every dictation when Settings → Push-to-Talk says so, but
    /// not while a meeting is recorded: the user would miss what is said.
    pub(super) fn update_output_volume_duck(&self) {
        if !self.is_hotkey_pressed() {
            self.restore_output_volume();
            return;
        }
        let silences = self.settings().sound_while_dictating() == MacSound::Silence
            && !self.read(|state| state.meeting_recording || state.meeting_busy);
        let target = if silences {
            0.0
        } else if self.assistant_window_is_key() {
            OutputVolumeDuck::QUIET
        } else {
            return;
        };
        let whom = if silences { "" } else { " to the assistant" };
        let current = self.system.output_volume();
        let Some(quiet) = self.inner().output_volume_duck.begin_at(current, target) else {
            return;
        };
        if self.system.set_output_volume(quiet) {
            self.append_event(&format!(
                "diagnostic.info: [untype] sound lowered while dictating{whom} ({}% → {}%)",
                percent(current.unwrap_or(0.0)),
                percent(quiet)
            ));
        } else {
            self.inner().output_volume_duck.end(None);
            self.append_event(&format!(
                "diagnostic.warning: [untype] the sound could not be lowered while dictating{whom}: this output has no volume untype can set"
            ));
        }
    }

    /// Puts the sound back where it was (the dictation ended, or untype quits).
    pub fn restore_output_volume(&self) {
        if self.inner().output_volume_duck.previous().is_none() {
            return;
        }
        let current = self.system.output_volume();
        let volume = self.inner().output_volume_duck.end(current);
        if let Some(volume) = volume {
            self.system.set_output_volume(volume);
            self.append_event(&format!("diagnostic.info: [untype] sound back to {}%", percent(volume)));
        } else {
            self.append_event(
                "diagnostic.info: [untype] sound left as it is: it was changed during the dictation",
            );
        }
    }

    /// A dictation turn (hotkey held, or hands-free) is kept out of the
    /// meeting being recorded when Settings → Meetings says so.
    pub(super) fn update_meeting_microphone_mute(&self) {
        let muted =
            self.read(|state| state.hotkey_pressed && state.settings.meeting.mutes_microphone_while_dictating());
        self.meeting_recorder.set_microphone_muted(muted);
    }

    pub(super) fn meeting_options(&self) -> anyhow::Result<MeetingRecordingOptions> {
        let settings = self.settings();
        let voice_sample = self.read(|state| state.voice_sample.clone());
        let config = resolve_config(&settings.meeting_arguments()?)?;
        let meeting = &settings.meeting;
        if meeting.keeps_only_my_voice() && voice_sample.is_none() {
            self.append_event(
                "diagnostic.warning: [untype] meeting: only my voice is on but your voice is not learned yet (Settings → Speech → Learn); everything the microphone hears is transcribed",
            );
            self.show_notice(UntypeUINotice::new("Voice not learned: the microphone's transcript is not filtered"));
        }
        // The microphone's speakers are always told apart; Only my voice
        // drops the others instead of naming them.
        let room_speakers = !meeting.keeps_only_my_voice();
        // Naming the user is optional: a sample that cannot be used (other
        // sample rate) is left out rather than stopping the recording, as it
        // does for Only my voice, which depends on it.
        let sample =
            voice_sample.filter(|sample| !room_speakers || sample.sample_rate == MeetingRecorder::SAMPLE_RATE);
        if room_speakers && sample.is_none() {
            self.append_event(
                "diagnostic.info: [untype] meeting: no usable voice sample (Settings → Speech → Learn), so the people at the microphone are numbered and nobody is marked as you",
            );
        }
        Ok(MeetingRecordingOptions::from_config(
            &config,
            meeting.folder_url(),
            meeting.silence_minutes,
            meeting.transcript_language()?,
            meeting.audio_settings()?,
            meeting.removes_speaker_sound(),
            sample,
            room_speakers,
        )?)
    }

    /// ✎ on the saved notice: listen to a description of the meeting, turn
    /// it into a short title and rename the folder and its transcript.
    pub fn name_meeting(&self, folder: &Path) {
        if self.meeting_namer.is_listening() {
            return;
        }
        let options = match self.meeting_options() {
            Ok(options) => options,
            Err(error) => {
                self.naming_not_started(&error);
                return;
            }
        };
        {
            let mut inner = self.inner();
            inner.naming_folder = Some(folder.to_path_buf());
            inner.naming_llm = Some(options.llm.clone());
        }
        let (done, heard) = (self.model_box(), self.model_box());
        self.meeting_namer.set_handlers(
            Arc::new(move |spoken| {
                if let Some(model) = done.model() {
                    model.naming_heard(spoken);
                }
            }),
            Arc::new(move |text| {
                if let Some(model) = heard.model() {
                    model.with_overlay(|overlay| overlay.set_naming_heard(&text));
                }
            }),
        );
        self.with_overlay(|overlay| overlay.show_naming());
        let (namer, model_box) = (self.meeting_namer.clone(), self.model_box());
        self.main.task(async move {
            if let Err(error) = namer.start(options).await
                && let Some(model) = model_box.model()
            {
                model.naming_not_started(&error);
            }
        });
    }

    fn naming_not_started(&self, error: &anyhow::Error) {
        self.append_event(&format!("diagnostic.warning: [untype] meeting naming could not start: {error}"));
        self.show_notice(UntypeUINotice::new("Naming could not start — see Events"));
    }

    pub fn finish_meeting_naming(&self) {
        self.main.task(self.meeting_namer.clone().finish());
    }

    pub fn cancel_meeting_naming(&self) {
        self.main.task(self.meeting_namer.clone().cancel());
    }

    fn naming_heard(&self, spoken: Option<String>) {
        let (folder, llm) = {
            let inner = self.inner();
            (inner.naming_folder.clone(), inner.naming_llm.clone())
        };
        let Some(folder) = folder else {
            return;
        };
        let (Some(spoken), Some(llm)) = (spoken, llm) else {
            self.show_saved_notice(&folder, "Not renamed");
            return;
        };
        self.with_overlay(|overlay| overlay.show_naming_working(&spoken));
        let (title, model_box) = (self.system.meeting_title(spoken, llm), self.model_box());
        self.main.task(async move {
            let title = title.await;
            let Some(model) = model_box.model() else {
                return;
            };
            match MeetingNaming::rename(&folder, &title) {
                Ok(renamed) => {
                    model.meeting_renamed(&folder, &renamed);
                    model.inner().naming_folder = None;
                    model.append_event(&format!(
                        "diagnostic.info: [untype] meeting named: {}",
                        last_path_component(&renamed)
                    ));
                    model.show_saved_notice(&renamed, "Renamed");
                }
                Err(error) => {
                    model.append_event(&format!(
                        "diagnostic.warning: [untype] meeting could not be renamed: {error}"
                    ));
                    model.show_notice(UntypeUINotice::new("Could not rename the meeting — see Events"));
                }
            }
        });
    }

    fn meeting_renamed(&self, folder: &Path, renamed: &Path) {
        self.publish(|state| state.last_meeting_folder = Some(renamed.to_path_buf()));
        self.transcript_feed.folder_renamed(folder, renamed);
        self.assistant.folder_renamed(folder, renamed);
    }

    /// `MeetingNaming.friendlyDate(of:)`, with today from the system.
    fn friendly_date(&self, folder_name: &str) -> Option<String> {
        MeetingNaming::friendly_date_with(folder_name, self.system.now(), &TimeZone::system())
    }

    /// The saved card: what happened, the meeting's name in full (its date
    /// until it has one), Open (the meeting folder in Finder) and Name / Rename.
    fn show_saved_notice(&self, folder: &Path, headline: &str) {
        let transcript = MeetingNaming::main_transcript(folder);
        let name = last_path_component(folder);
        let title = title_words(&name);
        let shown = if title.is_empty() {
            self.friendly_date(&name).unwrap_or(name)
        } else {
            title.clone()
        };
        let (system, opened) = (self.system.clone(), folder.to_path_buf());
        let (model_box, named) = (self.model_box(), folder.to_path_buf());
        self.show_notice(UntypeUINotice {
            text: headline.to_string(),
            detail: Some(shown),
            seconds: 12.0,
            action: Some(Arc::new(move || {
                // The meeting folder in Finder, with the transcript selected.
                if swift_compat::file_exists(&transcript) {
                    system.reveal(&transcript);
                } else {
                    system.open(&opened);
                }
            })),
            rename_action: Some(Arc::new(move || {
                if let Some(model) = model_box.model() {
                    model.name_meeting(&named);
                }
            })),
            rename_label: if title.is_empty() { "Name" } else { "Rename" }.to_string(),
        });
    }

    /// The finished transcript as a note in Apple Notes, when the user has
    /// switched that on (plan-076). The files are saved either way.
    fn save_to_apple_notes(&self, folder: &Path) {
        if !self.read(|state| state.settings.meeting.saves_to_apple_notes()) {
            return;
        }
        let transcript = swift_compat::read_string(&MeetingNaming::main_transcript(folder))
            .ok()
            .filter(|transcript| !swift_compat::trim_whitespaces_and_newlines(transcript).is_empty());
        let Some(transcript) = transcript else {
            self.append_event(
                "diagnostic.warning: [untype] meeting transcript not saved to Apple Notes: the transcript file is empty or cannot be read",
            );
            return;
        };
        let name = last_path_component(folder);
        let title = title_words(&name);
        let date = self.friendly_date(&name).unwrap_or(name);
        let heading = if title.is_empty() { format!("Meeting · {date}") } else { format!("{title} · {date}") };
        let html = AppleNotesHTML::body(&heading, &transcript);
        let characters = swift_compat::count(&transcript);
        let (main, model_box) = (self.main.clone(), self.model_box());
        let note = self.system.create_apple_note(html);
        self.main.task(async move {
            let result = main.off_main(note).await;
            let Some(model) = model_box.model() else {
                return;
            };
            match result {
                Ok(()) => model.append_event(&format!(
                    "diagnostic.info: [untype] meeting transcript saved to Apple Notes (folder “{}”, {characters} characters)",
                    AppleNotesWriter::FOLDER_NAME
                )),
                Err(error) => {
                    model.append_event(&format!(
                        "diagnostic.warning: [untype] meeting transcript not saved to Apple Notes: {error}"
                    ));
                    model.show_notice(UntypeUINotice::new("Not saved to Apple Notes — see Events"));
                }
            }
        });
    }

    pub fn open_meetings_folder(&self) {
        let (last, root) =
            self.read(|state| (state.last_meeting_folder.clone(), state.settings.meeting.folder_url()));
        let _ = swift_compat::create_directory(&root, true, None);
        self.system.open(&last.unwrap_or(root));
    }

    /// The assistant window opens on the meeting being recorded; without
    /// one, on the last meeting of this session.
    pub fn prepare_assistant_meeting(&self) {
        let recorded = if self.meeting_recorder.is_recording() { self.meeting_recorder.folder() } else { None };
        if let Some(folder) = recorded {
            self.assistant.set_meeting(Some(&folder), true);
        } else if !self.assistant.state().has_meeting
            && let Some(folder) =
                self.read(|state| state.last_meeting_folder.clone()).filter(|folder| swift_compat::file_exists(folder))
        {
            self.assistant.set_meeting(Some(&folder), false);
        }
    }

    fn meeting_start_failed(&self, error: &anyhow::Error) {
        {
            let mut inner = self.inner();
            inner.recording_calendar_meeting = None;
            inner.recording_started_at = None;
        }
        self.append_event(&format!("diagnostic.warning: [untype] meeting recording could not start: {error}"));
        let not_allowed =
            matches!(error.downcast_ref::<MeetingError>(), Some(MeetingError::ScreenRecordingPermission));
        self.show_notice(UntypeUINotice::new(if not_allowed {
            "Allow Screen & System Audio Recording for untype, then try again"
        } else {
            "Meeting recording could not start — see Events"
        }));
    }

    fn meeting_finished(&self, reason: &MeetingStopReason, folder: Option<&Path>) {
        self.publish(|state| {
            state.meeting_busy = false;
            state.meeting_recording = false;
            if let Some(folder) = folder {
                state.last_meeting_folder = Some(folder.to_path_buf());
            }
        });
        if let Some(folder) = folder {
            // The recording ended: the assistant goes on answering about it.
            self.assistant.set_meeting(Some(folder), false);
        }
        self.with_overlay(|overlay| overlay.set_meeting(None));
        let headline = match reason {
            MeetingStopReason::User => {
                self.check_soniox_balance(false);
                "Meeting saved".to_string()
            }
            MeetingStopReason::Silence { minutes } => format!("Ended · {minutes} min silence"),
            MeetingStopReason::Failure(message) => {
                self.check_soniox_balance(true);
                if let Some(alert) = ProviderAccountAlert::make_for_meeting_failure(message) {
                    self.notify_throttled(&alert);
                }
                "Stopped by an error".to_string()
            }
        };
        let (calendar_meeting, started_at) = {
            let mut inner = self.inner();
            (inner.recording_calendar_meeting.take(), inner.recording_started_at.take())
        };
        let Some(folder) = folder.filter(|folder| swift_compat::file_exists(&MeetingNaming::main_transcript(folder)))
        else {
            self.show_notice(UntypeUINotice::new(headline));
            return;
        };
        let has_calendar = self.read(|state| state.settings.meeting.calendar_command_line().is_some());
        let started_at = started_at
            .filter(|_| has_calendar && MeetingNaming::title(&last_path_component(folder)).is_none());
        let Some(started_at) = started_at else {
            self.show_saved_notice(folder, &headline);
            self.save_to_apple_notes(folder);
            return;
        };
        self.show_notice(UntypeUINotice::new("Naming it from your calendar…").with_seconds(30.0));
        let (model_box, folder) = (self.model_box(), folder.to_path_buf());
        self.main.task(async move {
            if let Some(model) = model_box.model() {
                let ended_at = model.system.now();
                model.name_from_calendar(folder, started_at, ended_at, calendar_meeting, &headline).await;
            }
        });
    }

    /// A recording made during a meeting of the calendar takes that
    /// meeting's name (the model refines the subject and the required
    /// participants) and starts with a header saying what it was. The user
    /// can still rename it from the saved card.
    async fn name_from_calendar(
        &self,
        folder: PathBuf,
        started_at: Timestamp,
        ended_at: Timestamp,
        chosen: Option<CalendarMeeting>,
        headline: &str,
    ) {
        if chosen.is_none() {
            self.refresh_calendar().await;
        }
        let found = {
            let inner = self.inner();
            inner.calendar_me.clone().and_then(|me| {
                let meeting = chosen.or_else(|| {
                    MeetingCalendar::meeting_for_recording(started_at, ended_at, &inner.calendar_meetings, &me).cloned()
                })?;
                Some((me, meeting))
            })
        };
        let Some((me, meeting)) = found else {
            self.show_saved_notice(&folder, headline);
            self.save_to_apple_notes(&folder);
            return;
        };
        let title = self.calendar_title(&meeting, &me).await;
        match self.rename_from_calendar(&folder, &meeting, &me, &title) {
            Ok(renamed) => {
                self.append_event(&format!(
                    "diagnostic.info: [untype] meeting named from the calendar: {}",
                    last_path_component(&renamed)
                ));
                self.show_saved_notice(&renamed, headline);
                self.save_to_apple_notes(&renamed);
            }
            Err(error) => {
                self.append_event(&format!(
                    "diagnostic.warning: [untype] meeting could not be named from the calendar: {error}"
                ));
                self.show_saved_notice(&folder, headline);
                self.save_to_apple_notes(&folder);
            }
        }
    }

    /// Lines 3424–3437: the header in the transcripts, `meeting.json`, the name.
    fn rename_from_calendar(
        &self,
        folder: &Path,
        meeting: &CalendarMeeting,
        me: &str,
        title: &str,
    ) -> anyhow::Result<PathBuf> {
        let header = MeetingCalendar::transcript_header(meeting, me);
        let files = [Some(MeetingNaming::main_transcript(folder)), MeetingNaming::original_transcript(folder)];
        for file in files.into_iter().flatten() {
            if let Ok(text) = swift_compat::read_string(&file) {
                swift_compat::write_string_atomically(&file, &(header.clone() + &text))?;
            }
        }
        let json = swift_json::encode(&MeetingFile::new(meeting), swift_json::Options::PRETTY_SORTED_KEYS_WITHOUT_ESCAPING_SLASHES)?;
        swift_compat::write_data(&swift_compat::appending_path_component(folder, "meeting.json"), json.as_bytes())?;
        let renamed = MeetingNaming::rename(folder, title)?;
        self.meeting_renamed(folder, &renamed);
        Ok(renamed)
    }

    async fn calendar_title(&self, meeting: &CalendarMeeting, me: &str) -> String {
        let plain = MeetingCalendar::plain_title(meeting, me);
        let Ok(options) = self.meeting_options() else {
            return plain;
        };
        let Ok(Some(model)) = self.system.make_translator(&options.llm, MeetingCalendar::TITLE_PROMPT) else {
            return plain;
        };
        let request = MeetingCalendar::title_request(meeting, me);
        let asked = model.clone();
        let answer = self.main.off_main(async move { asked.refine(&request).await }).await;
        let Ok(answer) = answer else {
            self.append_event(
                "diagnostic.warning: [untype] the calendar title model did not answer; using the calendar subject",
            );
            model.dispose();
            return plain;
        };
        model.dispose();
        let first = swift_compat::split_character(&answer, "\n").first().copied().unwrap_or(&answer);
        let title = MeetingNaming::sanitize(first);
        if title.is_empty() { plain } else { title }
    }
}

/// A `CalendarMeeting` as `meeting.json` holds it: the encoder of that file
/// writes its dates as ISO 8601 (`dateEncodingStrategy`), which the
/// `Serialize` of the meeting itself does not.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct MeetingFile<'a> {
    id: &'a str,
    subject: &'a str,
    #[serde(with = "swift_json::iso8601")]
    start: Timestamp,
    #[serde(with = "swift_json::iso8601")]
    end: Timestamp,
    online: bool,
    organizer_name: &'a str,
    organizer_address: &'a str,
    attendees: &'a [CalendarAttendee],
    #[serde(skip_serializing_if = "Option::is_none")]
    my_response: Option<&'a str>,
}

impl<'a> MeetingFile<'a> {
    fn new(meeting: &'a CalendarMeeting) -> Self {
        Self {
            id: &meeting.id,
            subject: &meeting.subject,
            start: meeting.start,
            end: meeting.end,
            online: meeting.online,
            organizer_name: &meeting.organizer_name,
            organizer_address: &meeting.organizer_address,
            attendees: &meeting.attendees,
            my_response: meeting.my_response.as_deref(),
        }
    }
}

/// `Int((volume * 100).rounded())`, in `Float` as in Swift.
fn percent(volume: f32) -> i64 {
    (volume * 100.0).round() as i64
}
