//! Port of Sources/UntypeMac/TranscriptionWindow.swift
//!
//! What the transcription window shows, without the window itself.
// PORT-NOTE: views ported in the app crate: UntypeTranscriptionWindowController
// (305-342), UntypeTranscriptionView (344-735), TranscriptionAttachmentRow
// (736-850), TranscriptionDeletableRow (851-881).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use untype_core::meeting_transcript::{MeetingSegment, MeetingSide, MeetingTranscriptFormat};
use untype_core::swift_compat;
use url::Url;

use crate::main_queue::dispatch_main_after;
use crate::meeting_attachments::MeetingAttachment;
use crate::observable::{ObserverToken, Observers};
use crate::release_latency_logger::standardized_file_path;

/// Which side of the meeting the transcription window shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TranscriptionChannel {
    Both,
    Microphone,
    System,
}

impl TranscriptionChannel {
    pub const ALL_CASES: [Self; 3] = [Self::Both, Self::Microphone, Self::System];

    /// Swift `rawValue`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Both => "both",
            Self::Microphone => "microphone",
            Self::System => "system",
        }
    }

    pub fn from_raw(raw_value: &str) -> Option<Self> {
        Self::ALL_CASES.into_iter().find(|case| case.as_str() == raw_value)
    }

    pub const fn title(self) -> &'static str {
        match self {
            Self::Both => "Both",
            Self::Microphone => "Microphone",
            Self::System => "System",
        }
    }

    pub fn includes(self, side: MeetingSide) -> bool {
        match self {
            Self::Both => true,
            Self::Microphone => side == MeetingSide::You,
            Self::System => side == MeetingSide::Call,
        }
    }
}

/// One line of the transcription window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TranscriptionLine {
    pub id: i64,
    pub segment: MeetingSegment,
}

/// Something attached during the meeting, where the window shows it: after
/// the lines that were there when it was attached (plan-077).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TranscriptionAttachment {
    pub attachment: MeetingAttachment,
    /// How many lines the transcript had when it was attached.
    pub position: i64,
}

impl TranscriptionAttachment {
    pub fn id(&self) -> i64 {
        self.attachment.id
    }
}

/// One row of the transcription window, in the order shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TranscriptionRow {
    Line(TranscriptionLine),
    Attachment(TranscriptionAttachment),
}

impl TranscriptionRow {
    pub fn id(&self) -> String {
        match self {
            Self::Line(line) => format!("line-{}", line.id),
            Self::Attachment(attachment) => format!("attachment-{}", attachment.id()),
        }
    }
}

/// The published properties of [`MeetingTranscriptFeed`], and what can be
/// read from them.
#[derive(Clone, Debug, Default)]
pub struct MeetingTranscriptFeedState {
    pub lines: Vec<TranscriptionLine>,
    /// The words of the sentence being spoken on each side.
    pub in_progress: HashMap<MeetingSide, String>,
    pub is_recording: bool,
    /// The name of the meeting folder (empty before the first recording).
    pub meeting_name: String,
    /// Lines before this id were cleared from the window (they are still in
    /// the meeting's files).
    pub cleared_before: i64,
    /// The sides whose capture the user has paused.
    pub paused: HashSet<MeetingSide>,
    /// What was attached to this meeting, in order (plan-077).
    pub attachments: Vec<TranscriptionAttachment>,
    /// The meeting folder (it changes when the meeting is named).
    pub meeting_folder: Option<PathBuf>,
    /// Attachments before this one were cleared from the window.
    cleared_attachments: usize,
    /// What the last attach action did, shown for a moment.
    pub attach_note: Option<String>,
    /// A standing warning about the speech provider's account (low or used-up
    /// balance), shown as a banner above the transcript. It is about the
    /// account, not one meeting, so a new recording keeps it.
    pub account_warning: Option<String>,
    dismissed_account_warning: Option<String>,
    /// Lines and attachments taken out of the meeting.
    removed_lines: HashSet<i64>,
    removed_attachments: HashSet<i64>,
    attach_note_number: i64,
}

impl MeetingTranscriptFeedState {
    pub fn attachment_count(&self) -> i64 {
        self.attachments.len() as i64 - self.removed_attachments.len() as i64
    }

    /// The file of an attachment (nil before the folder is known).
    pub fn url_of(&self, attachment: &MeetingAttachment) -> Option<PathBuf> {
        self.meeting_folder.as_deref().map(|folder| swift_compat::appending_path_component(folder, &attachment.file))
    }

    /// Swift `rows(for:)`.
    pub fn rows(&self, channel: TranscriptionChannel) -> Vec<TranscriptionRow> {
        let mut rows = Vec::new();
        let mut pending = self
            .attachments
            .iter()
            .skip(self.cleared_attachments)
            .filter(|attachment| !self.removed_attachments.contains(&attachment.id()))
            .peekable();
        for line in self.shown_lines(channel) {
            while let Some(next) = pending.next_if(|next| next.position <= line.id) {
                rows.push(TranscriptionRow::Attachment(next.clone()));
            }
            rows.push(TranscriptionRow::Line(line.clone()));
        }
        rows.extend(pending.cloned().map(TranscriptionRow::Attachment));
        rows
    }

    fn shown_lines(&self, channel: TranscriptionChannel) -> impl Iterator<Item = &TranscriptionLine> {
        self.lines
            .iter()
            .skip(self.cleared_before as usize)
            .filter(move |line| !self.removed_lines.contains(&line.id) && channel.includes(line.segment.side))
    }

    /// Swift `lines(for:)`.
    pub fn lines_for(&self, channel: TranscriptionChannel) -> Vec<TranscriptionLine> {
        self.shown_lines(channel).cloned().collect()
    }

    /// Swift `text(for:)`.
    pub fn text(&self, channel: TranscriptionChannel) -> String {
        let lines: Vec<String> =
            self.shown_lines(channel).map(|line| MeetingTranscriptFormat::english_line(&line.segment)).collect();
        lines.join("\n")
    }

    /// Swift `inProgressSides(for:)`.
    pub fn in_progress_sides(&self, channel: TranscriptionChannel) -> Vec<MeetingSide> {
        [MeetingSide::You, MeetingSide::Call]
            .into_iter()
            .filter(|side| channel.includes(*side) && self.in_progress.contains_key(side))
            .collect()
    }

    fn set_meeting_folder(&mut self, folder: Option<PathBuf>) {
        if let Some(folder) = &folder {
            self.meeting_name = last_path_component(folder);
        }
        self.meeting_folder = folder;
    }
}

/// `url.lastPathComponent`; of the root it is `/`.
pub(crate) fn last_path_component(path: &Path) -> String {
    path.file_name().map_or_else(|| swift_compat::path_string(path), |name| name.to_string_lossy().into_owned())
}

/// `url.standardizedFileURL.path`.
///
/// PORT-NOTE: Swift compares whole `URL`s, where a folder's address may end
/// with a slash or not; a path has none, so the two are equal here.
pub(crate) fn standardized(path: &Path) -> String {
    standardized_file_path(&swift_compat::path_string(path))
}

/// A `[URL]` element that `isFileURL`, as a path.
fn file_path(url: &Url) -> Option<PathBuf> {
    if url.scheme() != "file" {
        return None;
    }
    // The host of a file URL is not part of its path.
    let mut url = url.clone();
    let _ = url.set_host(None);
    url.to_file_path().ok()
}

type PauseRequest = Arc<dyn Fn(MeetingSide, bool) + Send + Sync>;
type Request = Arc<dyn Fn() + Send + Sync>;
type FilesRequest = Arc<dyn Fn(Vec<PathBuf>) + Send + Sync>;
type DeleteRequest = Arc<dyn Fn(&TranscriptionRow) + Send + Sync>;

#[derive(Clone, Default)]
struct Requests {
    pause: Option<PauseRequest>,
    attach: Option<Request>,
    attach_files: Option<FilesRequest>,
    delete: Option<DeleteRequest>,
    cut: Option<Request>,
}

/// The live transcript of the meeting being recorded (kept after it ends,
/// until the next one starts), for the transcription window. Finished
/// segments are only ever added at the end; the words still being spoken
/// are held per side and replaced as they change.
///
/// Main thread (`@MainActor`). The requests and the observers are called
/// with no lock held, so they may call the feed.
#[derive(Default)]
pub struct MeetingTranscriptFeed {
    state: Arc<Mutex<MeetingTranscriptFeedState>>,
    requests: Mutex<Requests>,
    observers: Observers,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl MeetingTranscriptFeed {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// A copy of the published properties.
    pub fn state(&self) -> MeetingTranscriptFeedState {
        lock(&self.state).clone()
    }

    /// Reads the published properties without copying a long transcript.
    /// `read` must not call the feed.
    pub fn read<T>(&self, read: impl FnOnce(&MeetingTranscriptFeedState) -> T) -> T {
        read(&lock(&self.state))
    }

    pub fn observe(&self, callback: Arc<dyn Fn() + Send + Sync>) -> ObserverToken {
        self.observers.observe(callback)
    }

    fn changed(&self) {
        self.observers.changed();
    }

    /// Changes the published properties, then tells the observers once.
    fn update<T>(&self, change: impl FnOnce(&mut MeetingTranscriptFeedState) -> T) -> T {
        let result = change(&mut lock(&self.state));
        self.changed();
        result
    }

    fn requests(&self) -> Requests {
        lock(&self.requests).clone()
    }

    // MARK: - Published properties, one by one

    pub fn lines(&self) -> Vec<TranscriptionLine> {
        self.read(|state| state.lines.clone())
    }

    pub fn in_progress(&self, side: MeetingSide) -> Option<String> {
        self.read(|state| state.in_progress.get(&side).cloned())
    }

    pub fn is_recording(&self) -> bool {
        self.read(|state| state.is_recording)
    }

    pub fn meeting_name(&self) -> String {
        self.read(|state| state.meeting_name.clone())
    }

    pub fn cleared_before(&self) -> i64 {
        self.read(|state| state.cleared_before)
    }

    pub fn paused(&self) -> HashSet<MeetingSide> {
        self.read(|state| state.paused.clone())
    }

    pub fn attachments(&self) -> Vec<TranscriptionAttachment> {
        self.read(|state| state.attachments.clone())
    }

    pub fn meeting_folder(&self) -> Option<PathBuf> {
        self.read(|state| state.meeting_folder.clone())
    }

    pub fn attachment_count(&self) -> i64 {
        self.read(MeetingTranscriptFeedState::attachment_count)
    }

    pub fn attach_note(&self) -> Option<String> {
        self.read(|state| state.attach_note.clone())
    }

    pub fn account_warning(&self) -> Option<String> {
        self.read(|state| state.account_warning.clone())
    }

    // MARK: - Requests to the owner of the recorder

    /// Asks the recorder to pause or resume a side (set by the owner of
    /// the recorder); it answers with `set_paused`.
    pub fn set_on_pause_request(&self, request: Option<PauseRequest>) {
        lock(&self.requests).pause = request;
    }

    /// Asks the owner of the recorder to attach what the clipboard holds.
    pub fn set_on_attach_request(&self, request: Option<Request>) {
        lock(&self.requests).attach = request;
    }

    /// Asks the owner of the recorder to attach these files or folders
    /// (dropped on the window, or chosen with "Attach a file").
    pub fn set_on_attach_files_request(&self, request: Option<FilesRequest>) {
        lock(&self.requests).attach_files = request;
    }

    /// Asks the owner of the recorder to take a line or an attachment out
    /// of the meeting; it answers with `removed`.
    pub fn set_on_delete_request(&self, request: Option<DeleteRequest>) {
        lock(&self.requests).delete = request;
    }

    /// Asks the owner of the recorder to end the lines being spoken at
    /// their last full stop.
    pub fn set_on_cut_request(&self, request: Option<Request>) {
        lock(&self.requests).cut = request;
    }

    // MARK: -

    /// A row's Delete: take it out of the meeting (only while it is
    /// recorded: afterwards the files are final).
    pub fn delete(&self, row: &TranscriptionRow) {
        if !self.is_recording() {
            return;
        }
        if let Some(request) = self.requests().delete {
            request(row);
        }
    }

    /// The answer: the row is out of the meeting.
    pub fn removed(&self, row: &TranscriptionRow) {
        self.update(|state| match row {
            TranscriptionRow::Line(line) => state.removed_lines.insert(line.id),
            TranscriptionRow::Attachment(attachment) => state.removed_attachments.insert(attachment.id()),
        });
    }

    /// The window's button: what was said so far goes into the transcript.
    pub fn cut_at_last_sentence_end(&self) {
        if !self.is_recording() {
            return;
        }
        if let Some(request) = self.requests().cut {
            request();
        }
    }

    /// The window's button: attach the clipboard to this moment.
    pub fn attach_clipboard(&self) {
        if !self.is_recording() {
            return;
        }
        if let Some(request) = self.requests().attach {
            request();
        }
    }

    /// Files dropped on the window or chosen in the file dialog: attach
    /// them to this moment. False when nothing was asked (not recording,
    /// or no file among them).
    pub fn attach_files(&self, urls: &[Url]) -> bool {
        let files: Vec<PathBuf> = urls.iter().filter_map(file_path).collect();
        if !self.is_recording() || files.is_empty() {
            return false;
        }
        if let Some(request) = self.requests().attach_files {
            request(files);
        }
        true
    }

    /// Where the meeting's files are.
    pub fn set_meeting_folder(&self, folder: Option<PathBuf>) {
        self.update(|state| state.set_meeting_folder(folder));
    }

    /// The meeting was named: its folder moved.
    pub fn folder_renamed(&self, from: &Path, to: &Path) {
        if self.meeting_folder().is_some_and(|folder| standardized(&folder) == standardized(from)) {
            self.set_meeting_folder(Some(to.to_path_buf()));
        }
    }

    /// The file of an attachment (nil before the folder is known).
    pub fn url_of(&self, attachment: &MeetingAttachment) -> Option<PathBuf> {
        self.read(|state| state.url_of(attachment))
    }

    /// The rows of `channel` the window shows: its lines, and every
    /// attachment at the place of the conversation it was attached.
    pub fn rows(&self, channel: TranscriptionChannel) -> Vec<TranscriptionRow> {
        self.read(|state| state.rows(channel))
    }

    /// nil clears the banner. A warning the user closed stays closed until
    /// its text changes (the balance in it moved).
    pub fn set_account_warning(&self, warning: Option<&str>) {
        if warning.is_some() && self.read(|state| state.dismissed_account_warning.as_deref() == warning) {
            return;
        }
        self.update(|state| {
            if warning.is_none() {
                state.dismissed_account_warning = None;
            }
            state.account_warning = warning.map(str::to_string);
        });
    }

    pub fn dismiss_account_warning(&self) {
        self.update(|state| state.dismissed_account_warning = state.account_warning.take());
    }

    /// The answer: what was attached, and what to tell the user.
    pub fn note_attach(&self, added: Vec<MeetingAttachment>, note: &str) {
        let number = self.update(|state| {
            let position = state.lines.len() as i64;
            state
                .attachments
                .extend(added.into_iter().map(|attachment| TranscriptionAttachment { attachment, position }));
            state.attach_note = Some(note.to_string());
            state.attach_note_number += 1;
            state.attach_note_number
        });
        let state = Arc::downgrade(&self.state);
        let observers = self.observers.clone();
        dispatch_main_after(4.0, move || {
            let Some(state) = state.upgrade() else {
                return;
            };
            let expired = {
                let mut state = lock(&state);
                let is_last = state.attach_note_number == number;
                if is_last {
                    state.attach_note = None;
                }
                is_last
            };
            if expired {
                observers.changed();
            }
        });
    }

    /// The window's button: pause the side, or resume it.
    pub fn toggle_pause(&self, side: MeetingSide) {
        if !self.is_recording() {
            return;
        }
        if let Some(request) = self.requests().pause {
            let is_paused = self.read(|state| state.paused.contains(&side));
            request(side, !is_paused);
        }
    }

    /// The recorder's answer: `side` is paused, or runs.
    pub fn set_paused(&self, is_paused: bool, side: MeetingSide) {
        self.update(|state| if is_paused { state.paused.insert(side) } else { state.paused.remove(&side) });
    }

    /// Empties the window: the lines shown so far are no longer shown. The
    /// recording and its files are not touched; new text keeps coming.
    pub fn clear(&self) {
        self.update(|state| {
            state.cleared_before = state.lines.len() as i64;
            state.cleared_attachments = state.attachments.len();
        });
    }

    /// A new recording: the previous transcript goes.
    pub fn begin(&self, meeting_name: &str) {
        self.update(|state| {
            state.lines.clear();
            state.cleared_before = 0;
            state.in_progress.clear();
            state.paused.clear();
            state.attachments.clear();
            state.removed_lines.clear();
            state.removed_attachments.clear();
            state.cleared_attachments = 0;
            state.meeting_folder = None;
            state.attach_note = None;
            state.meeting_name = meeting_name.to_string();
            state.is_recording = true;
        });
    }

    /// The meeting folder's name, known once the recording runs.
    pub fn set_meeting_name(&self, name: &str) {
        self.update(|state| state.meeting_name = name.to_string());
    }

    pub fn add(&self, segment: MeetingSegment) {
        self.update(|state| {
            let side = segment.side;
            state.lines.push(TranscriptionLine { id: state.lines.len() as i64, segment });
            // The sentence is finished: its words are in the line now.
            state.in_progress.remove(&side);
        });
    }

    pub fn set_in_progress(&self, text: &str, side: MeetingSide) {
        let trimmed = swift_compat::trim_whitespaces_and_newlines(text);
        let next = (!trimmed.is_empty()).then(|| trimmed.to_string());
        if self.in_progress(side) != next {
            self.update(|state| match next {
                Some(next) => state.in_progress.insert(side, next),
                None => state.in_progress.remove(&side),
            });
        }
    }

    pub fn end(&self) {
        self.update(|state| {
            state.in_progress.clear();
            state.paused.clear();
            state.is_recording = false;
        });
    }

    /// The finished lines of `channel` that the window shows (those added
    /// since the last clear), in the order they arrived. Swift `lines(for:)`.
    pub fn lines_for(&self, channel: TranscriptionChannel) -> Vec<TranscriptionLine> {
        self.read(|state| state.lines_for(channel))
    }

    /// What has been transcribed so far on `channel`, one finished sentence
    /// per line (`[00:00:07] Speaker 1: text`), for copying.
    pub fn text(&self, channel: TranscriptionChannel) -> String {
        self.read(|state| state.text(channel))
    }

    /// The sides of `channel` that have words in progress, microphone first.
    pub fn in_progress_sides(&self, channel: TranscriptionChannel) -> Vec<MeetingSide> {
        self.read(|state| state.in_progress_sides(channel))
    }
}
