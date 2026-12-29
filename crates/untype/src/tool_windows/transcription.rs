//! Port of Sources/UntypeMac/TranscriptionWindow.swift, lines 308-881: the window of
//! `UntypeTranscriptionWindowController.makeWindow()`, `UntypeTranscriptionView`,
//! `TranscriptionAttachmentRow` and `TranscriptionDeletableRow`.
//!
//! The rows are laid out like the Swift `LazyVStack`: the height of a row that was never on screen
//! is estimated, it is measured when it comes near the viewport, and what is on screen does not
//! move when a row above it turns out taller.

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AnyElement, App, AppContext, Context, Div, Entity, FocusHandle, ImageSource, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    ObjectFit, ParentElement, PathBuilder, Render, RenderImage, Styled, StyledImage, Task, Window, canvas, div,
    img, px,
};
use objc2::AnyThread;
use objc2_app_kit::{NSImage, NSPasteboard, NSPasteboardTypeString, NSWorkspace};
use objc2_foundation::{NSString, NSURL, NSUserDefaults};
use untype_core::meeting_transcript::{MeetingSide, MeetingTranscriptFormat};
use untype_mac::meeting_attachments::{MeetingAttachment, MeetingAttachmentKind};
use untype_mac::transcription_window::{MeetingTranscriptFeed, MeetingTranscriptFeedState, TranscriptionChannel, TranscriptionRow};
use untype_mac::untype_menu_bar_controller::{
    TranscriptionAttachmentRow as AttachmentRules, TranscriptionCopyButton, UntypeTranscriptionView as Rules,
    UntypeTranscriptionWindowController, main_after,
};

use super::support::*;
use crate::design::*;
use crate::model_view::{ModelSubscription, observe_model, observe_model_with};
use crate::shell::dialog::{ConfirmationDialog, DialogButtonRole, confirmation_dialog};
use crate::shell::file_drop::FileDrop;
use crate::shell::menu::{Menu, MenuAnchor, MenuItem, show_menu};
use crate::shell::panels::{OpenPanelOptions, begin_open_panel};

const PADDING: f32 = 12.0;
const ROW_SPACING: f32 = 10.0;
const CONTROLS_HEIGHT: f32 = 38.0;
const STATUS_HEIGHT: f32 = 26.0;
const BODY: SystemFont = SystemFont::system(13.0);
const SPEAKER: SystemFont = SystemFont::system(11.0).weight(Weight::Semibold);
const TIME: SystemFont = SystemFont::system(10.0).design(Design::Monospaced);
const CALLOUT: SystemFont = SystemFont::system(12.0);
/// The gap between the controls (`HStack(spacing: 10)`).
const GAP: f32 = 10.0;
/// The least of it, in a window as narrow as it opens.
const LEAST_GAP: f32 = 4.0;
/// The window opens at this width and is not made narrower: the first row fits with every button. The
/// Swift app opens at 540, goes down to 500 and cuts the row off at both sides.
const LEAST_WIDTH: f64 = 584.0;

type Action = Rc<dyn Fn(&mut Window, &mut App)>;

/// What a drawn row needs: its number in the list, or the side being spoken.
struct RowItem {
    key: u64,
    row: TranscriptionRow,
}

/// The rows of the chosen channel, taken from the feed when it changes.
#[derive(Default)]
struct Rows {
    items: Vec<RowItem>,
    /// The words being spoken, with whose they are.
    speaking: Vec<(MeetingSide, String)>,
}

/// What `.onChange` of the Swift view watches.
#[derive(Clone, PartialEq, Default)]
struct Watched {
    lines: usize,
    attachments: usize,
    in_progress: HashMap<MeetingSide, String>,
    channel: Option<TranscriptionChannel>,
}

/// An attachment's thumbnail, loaded when its row is first shown (`.task(id: url)`).
#[derive(Clone, Default)]
struct Thumbnail {
    /// The picture, and the size it has in the 260 x 150 box.
    image: Option<(Arc<RenderImage>, f32, f32)>,
    text: Option<String>,
    url: Option<PathBuf>,
}

struct Heights {
    width: f32,
    /// Measured heights at `width`.
    exact: HashMap<u64, f32>,
    /// The top of every row in the document, and the end of the last.
    tops: Vec<f32>,
    /// `tops` belongs to these rows.
    count: usize,
    stale: bool,
}

pub(super) struct UntypeTranscriptionView {
    feed: Arc<MeetingTranscriptFeed>,
    state: MeetingTranscriptFeedState,
    rows: Rows,
    watched: Watched,
    channel: TranscriptionChannel,
    follow: bool,
    /// `proxy.scrollTo(bottomID, anchor: .bottom)` was asked for.
    to_bottom: bool,
    copy: Arc<TranscriptionCopyButton>,
    drop: FileDrop,
    focus: FocusHandle,
    scroll: ScrollPane,
    heights: Heights,
    texts: SelectableTexts,
    hovered: Hovered,
    /// The row the user asked to delete, until they confirm.
    pending_delete: Option<TranscriptionRow>,
    thumbnails: RefCell<HashMap<u64, Thumbnail>>,
    channel_picker: SegmentedControl,
    pause: LabelledButton,
    cut: LabelledButton,
    attach: LabelledButton,
    attach_file: LabelledButton,
    ask: LabelledButton,
    copy_button: LabelledButton,
    clear: LabelledButton,
    follow_switch: SwitchControl,
    /// How long the last `render` took, for the probe of long transcripts.
    render_time: std::time::Duration,
    _subscriptions: [ModelSubscription; 2],
}

fn key_of(id: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    id.hash(&mut hasher);
    hasher.finish()
}

fn defaults() -> objc2::rc::Retained<NSUserDefaults> {
    NSUserDefaults::standardUserDefaults()
}

impl UntypeTranscriptionView {
    fn new(feed: Arc<MeetingTranscriptFeed>, open_assistant: Action, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let stored = defaults().stringForKey(&NSString::from_str(Rules::CHANNEL_DEFAULTS_KEY)).map(|value| value.to_string());
        let channel = Rules::channel(stored.as_deref());
        let follow_key = NSString::from_str(Rules::FOLLOW_DEFAULTS_KEY);
        let follow = defaults().objectForKey(&follow_key).is_none() || defaults().boolForKey(&follow_key);
        let copy = TranscriptionCopyButton::new(
            Arc::new(|text| {
                let board = NSPasteboard::generalPasteboard();
                board.clearContents();
                board.setString_forType(&NSString::from_str(text), unsafe { NSPasteboardTypeString });
            }),
            main_after(),
        );
        let this = cx.weak_entity();
        // A button whose action works on the feed.
        let on_feed = |action: fn(&MeetingTranscriptFeed)| {
            let feed = feed.clone();
            move |_: &mut Window, _: &mut App| action(&feed)
        };
        let on_view = |action: fn(&mut Self, &mut Window, &mut Context<Self>)| {
            let this = this.clone();
            move |window: &mut Window, cx: &mut App| {
                let _ = this.update(cx, |view, cx| action(view, window, cx));
            }
        };
        follow_window(window, cx);
        let picker_view = this.clone();
        let titles = TranscriptionChannel::ALL_CASES.map(TranscriptionChannel::title);
        let index = TranscriptionChannel::ALL_CASES.iter().position(|case| *case == channel);
        let channel_picker = segmented(&titles, index, true, window, move |index, _, cx| {
            let _ = picker_view.update(cx, |view, cx| view.set_channel(TranscriptionChannel::ALL_CASES[index], cx));
        });
        channel_picker.set_tooltip(Some("Show what the microphone heard, what the system played (the call), or both"));
        let switch_view = this.clone();
        let follow_switch = switch(follow, window, move |on, _, cx| {
            let _ = switch_view.update(cx, |view, cx| view.set_follow(on, cx));
        });
        follow_switch.set_name("Follow");
        follow_switch.set_tooltip(Some(FOLLOW_HELP));
        let button = |action: Action, help: &str, window: &Window| {
            let button = labelled_button(true, window, move |window, cx| action(window, cx));
            button.set_tooltip((!help.is_empty()).then_some(help));
            button
        };
        let pause = button(Rc::new(on_view(Self::toggle_pause)), "", window);
        let cut = button(Rc::new(on_feed(MeetingTranscriptFeed::cut_at_last_sentence_end)), CUT_HELP, window);
        let attach = button(Rc::new(on_feed(MeetingTranscriptFeed::attach_clipboard)), ATTACH_HELP, window);
        let attach_file = button(Rc::new(on_view(Self::choose_files)), ATTACH_FILE_HELP, window);
        let ask = button(open_assistant, ASK_HELP, window);
        let copy_button = button(Rc::new(on_view(Self::copy_transcript)), "", window);
        let clear = button(Rc::new(on_feed(MeetingTranscriptFeed::clear)), CLEAR_HELP, window);
        let observed = feed.clone();
        let copied = copy.clone();
        let mut view = UntypeTranscriptionView {
            state: feed.state(),
            rows: Rows::default(),
            watched: Watched::default(),
            channel,
            follow,
            to_bottom: false,
            copy,
            drop: FileDrop::new(),
            focus: cx.focus_handle(),
            scroll: ScrollPane::default(),
            heights: Heights { width: 0.0, exact: HashMap::new(), tops: Vec::new(), count: 0, stale: true },
            texts: SelectableTexts::default(),
            hovered: Hovered::default(),
            pending_delete: None,
            thumbnails: RefCell::default(),
            channel_picker,
            pause,
            cut,
            attach,
            attach_file,
            ask,
            copy_button,
            clear,
            follow_switch,
            render_time: std::time::Duration::ZERO,
            _subscriptions: [
                observe_model_with(
                    cx,
                    move |callback| observed.observe(callback),
                    |view: &mut Self, cx| {
                        view.take_state();
                        cx.notify();
                    },
                ),
                observe_model(cx, move |callback| copied.observe(callback)),
            ],
            feed,
        };
        // `.onAppear`: the first `take_state` finds everything changed.
        view.take_state();
        view.to_bottom = view.follow;
        view
    }

    /// Reads the feed, and does what the `.onChange`s of the Swift view do.
    fn take_state(&mut self) {
        self.state = self.feed.state();
        let watched = Watched {
            lines: self.state.lines.len(),
            attachments: self.state.attachments.len(),
            in_progress: self.state.in_progress.clone(),
            channel: Some(self.channel),
        };
        self.rows = Rows {
            items: self.state.rows(self.channel).into_iter().map(|row| RowItem { key: key_of(&row.id()), row }).collect(),
            speaking: self
                .state
                .in_progress_sides(self.channel)
                .into_iter()
                .map(|side| (side, self.state.in_progress.get(&side).cloned().unwrap_or_default()))
                .collect(),
        };
        self.heights.stale = true;
        if watched != self.watched {
            self.watched = watched;
            // `scrollToBottomIfFollowing`.
            self.to_bottom |= self.follow;
        }
    }

    fn set_channel(&mut self, channel: TranscriptionChannel, cx: &mut Context<Self>) {
        let value = NSString::from_str(channel.as_str());
        unsafe { defaults().setObject_forKey(Some(&value), &NSString::from_str(Rules::CHANNEL_DEFAULTS_KEY)) };
        self.channel = channel;
        self.take_state();
        cx.notify();
    }

    fn set_follow(&mut self, follow: bool, cx: &mut Context<Self>) {
        defaults().setBool_forKey(follow, &NSString::from_str(Rules::FOLLOW_DEFAULTS_KEY));
        self.follow = follow;
        // Back in sync: jump to the newest text.
        self.to_bottom |= follow;
        cx.notify();
    }

    fn toggle_pause(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(side) = Rules::pausable_side(self.channel) {
            let feed = self.feed.clone();
            // Outside the view's update: the request goes to the owner of the recorder.
            cx.defer(move |_| feed.toggle_pause(side));
        }
    }

    fn copy_transcript(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.copy.copy(&self.state, self.channel);
    }

    /// "Attach a file": the file dialog, then the chosen files and folders are attached to the
    /// moment the dialog is confirmed.
    fn choose_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options = OpenPanelOptions {
            title: Some("Attach to the meeting".into()),
            prompt: Some("Attach".into()),
            can_choose_files: true,
            can_choose_directories: true,
            allows_multiple_selection: true,
            ..Default::default()
        };
        let feed = self.feed.clone();
        begin_open_panel(options, window, cx, move |paths, _, _| {
            if let Some(paths) = paths {
                attach_paths(&feed, &paths);
            }
        });
    }

    /// The `.confirmationDialog` of the Swift view.
    fn ask_to_delete(&mut self, row: TranscriptionRow, window: &mut Window, cx: &mut Context<Self>) {
        self.pending_delete = Some(row);
        let pending = self.pending_delete.as_ref();
        let dialog = ConfirmationDialog::new(Rules::delete_title(pending), Rules::delete_message(pending))
            .button("Delete", DialogButtonRole::Destructive)
            .button("Cancel", DialogButtonRole::Cancel);
        let this = cx.weak_entity();
        confirmation_dialog(dialog, window, cx, move |pressed, _, cx| {
            let Ok((feed, row)) = this.update(cx, |view, _| (view.feed.clone(), view.pending_delete.take())) else { return };
            if let (Some(0), Some(row)) = (pressed, row) {
                feed.delete(&row);
            }
        });
    }
}

const FOLLOW_HELP: &str = "On: the window stays with the recording, the newest text in view. Off: it stays where you scrolled; new text is still added at the end.";
const CUT_HELP: &str = "End the lines being spoken at their last full stop: the sentences finished so far go into the transcript now (the assistant can read them), the words after them stay in progress. Asking the assistant does this by itself.";
const ATTACH_HELP: &str = "Attach what the clipboard holds (text, a screenshot or other picture, copied files) to this moment of the meeting. It is saved in the meeting folder.";
const ATTACH_FILE_HELP: &str = "Choose files to attach to this moment of the meeting. Files can also be dropped on the transcript.";
const ASK_HELP: &str = "Ask the meeting assistant about this meeting: it reads the transcript and the attachments";
const CLEAR_HELP: &str = "Empty this window. The recording goes on and nothing is removed from the meeting's files.";

/// `feed.attachFiles(urls)`; the feed takes `file:` addresses, as Swift's `[URL]`.
fn attach_paths(feed: &MeetingTranscriptFeed, paths: &[PathBuf]) {
    let urls: Vec<_> = paths
        .iter()
        .filter_map(|path| NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy())).absoluteString())
        .filter_map(|address| address.to_string().parse().ok())
        .collect();
    feed.attach_files(&urls);
}

// ---------------------------------------------------------------------------------------------
// Heights
// ---------------------------------------------------------------------------------------------

fn paperclip_height() -> f32 {
    measured_symbol_frame("paperclip", 11.0, Weight::Semibold).map_or(15.0, |frame| frame.1)
}

/// The header of an attachment: as tall as its paperclip.
fn attachment_header() -> f32 {
    paperclip_height().max(SPEAKER.line_height())
}

fn line_layout(text: &str, width: f32) -> Rc<RichLayout> {
    plain_layout(text, BODY, width)
}

/// The height of a line of the transcript with `lines` lines of text.
fn line_row_height(lines: f32) -> f32 {
    SPEAKER.line_height() + 2.0 + lines * BODY.line_height()
}

impl UntypeTranscriptionView {
    fn thumbnail(&self, key: u64, attachment: &MeetingAttachment, scale: f32, cx: &App) -> Thumbnail {
        let url = self.state.url_of(attachment);
        if let Some(found) = self.thumbnails.borrow().get(&key).filter(|found| found.url == url) {
            return found.clone();
        }
        let mut loaded = Thumbnail { url: url.clone(), ..Default::default() };
        if let Some(url) = &url {
            let path = NSString::from_str(&url.to_string_lossy());
            match attachment.kind {
                MeetingAttachmentKind::Image => {
                    if let Some(image) = NSImage::initWithContentsOfFile(NSImage::alloc(), &path) {
                        // `.aspectRatio(contentMode: .fit)` in 260 x 150: a small picture grows too.
                        let size = image.size();
                        let fit = (260.0 / size.width).min(150.0 / size.height);
                        let (width, height) = ((size.width * fit) as f32, (size.height * fit) as f32);
                        loaded.image = picture(&image, width, height, scale, cx).map(|image| (image, width, height));
                    }
                }
                MeetingAttachmentKind::Text => loaded.text = AttachmentRules::text_preview(url),
                MeetingAttachmentKind::File | MeetingAttachmentKind::Folder => {
                    let icon = NSWorkspace::sharedWorkspace().iconForFile(&path);
                    loaded.image = picture(&icon, 32.0, 32.0, scale, cx).map(|image| (image, 32.0, 32.0));
                }
            }
        }
        self.thumbnails.borrow_mut().insert(key, loaded.clone());
        loaded
    }

    /// The height of a row at `width` points, measured.
    fn measure(&self, item: &RowItem, width: f32, scale: f32, cx: &App) -> f32 {
        match &item.row {
            TranscriptionRow::Line(line) => line_row_height(line_layout(&line.segment.text, width).line_count().max(1) as f32),
            TranscriptionRow::Attachment(shown) => {
                let loaded = self.thumbnail(item.key, &shown.attachment, scale, cx);
                let thumbnail = match shown.attachment.kind {
                    MeetingAttachmentKind::Image => loaded.image.map_or(0.0, |(_, _, height)| height),
                    MeetingAttachmentKind::Text => loaded.text.map_or(0.0, |text| {
                        limited_lines(&text, CALLOUT, width - 16.0, 4).len() as f32 * CALLOUT.line_height()
                    }),
                    MeetingAttachmentKind::File | MeetingAttachmentKind::Folder => {
                        if loaded.image.is_some() { 32.0 } else { CALLOUT.line_height() }
                    }
                };
                // The stack's spacing stands only between two views.
                let spacing = if thumbnail > 0.0 { 4.0 } else { 0.0 };
                16.0 + attachment_header() + spacing + thumbnail
            }
        }
    }

    /// A guess for a row that was not measured yet.
    fn estimate(item: &RowItem, width: f32) -> f32 {
        match &item.row {
            TranscriptionRow::Line(line) => {
                line_row_height((line.segment.text.chars().count() as f32 * 6.4 / width).ceil().max(1.0))
            }
            TranscriptionRow::Attachment(shown) => match shown.attachment.kind {
                MeetingAttachmentKind::Image => 185.0,
                MeetingAttachmentKind::Text => 95.0,
                _ => 67.0,
            },
        }
    }

    fn rebuild_tops(&mut self, width: f32) {
        if self.heights.width != width {
            self.heights.width = width;
            self.heights.exact.clear();
        } else if !self.heights.stale && self.heights.count == self.rows.items.len() {
            return;
        }
        let mut top = PADDING;
        let mut tops = std::mem::take(&mut self.heights.tops);
        tops.clear();
        for item in &self.rows.items {
            tops.push(top);
            top += self.heights.exact.get(&item.key).copied().unwrap_or_else(|| Self::estimate(item, width)) + ROW_SPACING;
        }
        tops.push(top);
        self.heights.tops = tops;
        self.heights.count = self.rows.items.len();
        self.heights.stale = false;
    }

    /// The height of the document: the rows, the words being spoken, the 1-point bottom mark.
    fn document_height(&self, width: f32) -> f32 {
        self.heights.tops.last().copied().unwrap_or(PADDING) + self.tail_height(width) + 1.0 + PADDING
    }

    /// What stands between the rows and the bottom mark.
    fn tail_height(&self, width: f32) -> f32 {
        if self.rows.items.is_empty() && self.rows.speaking.is_empty() {
            let text = Rules::empty_text(&self.state, self.channel);
            return 40.0 + line_layout(&text, width).height() + ROW_SPACING;
        }
        let speaking = |(_, text): &(MeetingSide, String)| {
            line_row_height(plain_layout(text, BODY.italic(), width).line_count().max(1) as f32) + ROW_SPACING
        };
        self.rows.speaking.iter().map(speaking).sum()
    }

    /// The rows to draw: measures what is on screen until it holds, and keeps what the user sees in
    /// its place. Returns the content's width and height and the range of rows.
    fn lay_out(&mut self, width: f32, height: f32, window: &Window, cx: &App) -> (f32, f32, std::ops::Range<usize>) {
        let scale = window.scale_factor();
        let mut content = width;
        // A new width: the row at the top of the window stays there.
        let before = self.heights.width;
        let anchor = {
            let offset = self.scroll.offset();
            let index = self.heights.tops.partition_point(|top| *top <= offset).saturating_sub(1);
            self.heights.tops.get(index).map(|top| (index, offset - top))
        };
        loop {
            let inner = content - 2.0 * PADDING;
            self.rebuild_tops(inner);
            if before != 0.0
                && before != inner
                && let Some((index, inside)) = anchor
                && index > 0
                && let Some(top) = self.heights.tops.get(index)
            {
                self.scroll.set_offset(top + inside);
            }
            let mut range = 0..0;
            for _ in 0..12 {
                let total = self.document_height(inner);
                let limit = ScrollPane::bottom(height, total);
                let offset = if self.to_bottom { limit } else { self.scroll.offset().min(limit) };
                let tops = &self.heights.tops;
                let first = tops.partition_point(|top| *top <= offset - 200.0).saturating_sub(1);
                let last = tops.partition_point(|top| *top < offset + height + 200.0).min(self.rows.items.len());
                range = first.min(last)..last;
                let mut moved = 0.0;
                let mut changed = false;
                for index in range.clone() {
                    let item = &self.rows.items[index];
                    if self.heights.exact.contains_key(&item.key) {
                        continue;
                    }
                    let measured = self.measure(item, inner, scale, cx);
                    let known = self.heights.tops[index + 1] - self.heights.tops[index] - ROW_SPACING;
                    let above = self.heights.tops[index] < offset;
                    self.heights.exact.insert(item.key, measured);
                    if (measured - known).abs() > 0.01 {
                        changed = true;
                        if above {
                            moved += measured - known;
                        }
                    }
                }
                self.scroll.set_offset(offset + if self.to_bottom { 0.0 } else { moved });
                if !changed {
                    break;
                }
                self.heights.stale = true;
                self.rebuild_tops(inner);
            }
            let total = self.document_height(inner);
            if total > height && content == width && uses_legacy_scrollers() {
                content = width - LEGACY_SCROLLER_WIDTH;
                continue;
            }
            if self.to_bottom {
                self.scroll.set_offset(ScrollPane::bottom(height, total));
                self.to_bottom = false;
            }
            return (content, total, range);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------------------------

/// `RoundedRectangle(cornerRadius: 10).strokeBorder(accent, dash: [6, 4])` with its fill, for the
/// files being dragged over the transcript.
fn drop_border(palette: &Palette) -> impl IntoElement {
    let (line, fill) = (palette.accent, with_opacity(palette.accent, 0.08));
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let shape = |mut builder: PathBuilder, inset: f32| {
                let inner = bounds.dilate(px(-inset));
                continuous_rounded_rect(&mut builder, inner, 10.0 - inset);
                builder.build().ok()
            };
            // `.background(color)` of the shape is a rectangle, not cut to the shape.
            window.paint_quad(gpui_kit::fill(bounds, to_hsla(fill)));
            if let Some(path) = shape(PathBuilder::stroke(px(2.0)).dash_array(&[px(6.0), px(4.0)]), 1.0) {
                window.paint_path(path, to_hsla(line));
            }
        },
    )
    .absolute()
    .inset_0()
}

impl UntypeTranscriptionView {
    /// The controls of the first row. SwiftUI's `HStack` gives the titles of the text buttons what
    /// is left of the row, the shortest first; a row that is still too wide is centred and cut off
    /// at both sides (not in a window of `LEAST_WIDTH`).
    fn controls(&mut self, width: f32, palette: &Palette, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let recording = self.state.is_recording;
        let pausable = Rules::pausable_side(self.channel);
        let paused = pausable.is_some_and(|side| self.state.paused.contains(&side));
        self.channel_picker.set_selected(TranscriptionChannel::ALL_CASES.iter().position(|case| *case == self.channel));
        self.follow_switch.set_on(self.follow);
        let (copy_title, copy_symbol) = self.copy.label();
        self.copy_button.set_tooltip(Some(&Rules::copy_help(self.channel)));

        // Leading and trailing buttons, in the order of the row.
        let pause_label = pausable.map(|side| {
            let (title, symbol, help) = Rules::pause_button(side, paused);
            self.pause.set_tooltip(Some(&help));
            ButtonLabel::label(title, symbol)
        });
        // PORT-NOTE: `.tint(accentAmber)` of the Resume button (459) shows nothing: a bordered button
        // that is not prominent ignores its tint on macOS (reference state `x-tr-paused`).
        let mut buttons: Vec<(&LabelledButton, ButtonLabel, bool)> = Vec::new();
        if let Some(label) = pause_label {
            buttons.push((&self.pause, label, recording));
        }
        buttons.push((&self.cut, ButtonLabel::symbol("arrow.turn.down.left"), recording));
        buttons.push((&self.attach, ButtonLabel::label("Attach", "paperclip"), recording));
        buttons.push((&self.attach_file, ButtonLabel::symbol("doc.badge.plus"), recording));
        let trailing = buttons.len();
        buttons.push((&self.ask, ButtonLabel::label("Ask", "sparkles"), true));
        buttons.push((&self.copy_button, ButtonLabel::symbol(copy_symbol), Rules::can_copy(&self.state, self.channel)));
        buttons.push((&self.clear, ButtonLabel::symbol("eraser"), Rules::can_clear(&self.state)));
        let accessible = [(trailing + 1, copy_title), (trailing + 2, "Clear"), (trailing - 1, "Attach a file")];
        for (index, name) in accessible {
            buttons[index].0.set_name(name);
        }
        self.cut.set_name("End the line at the last full stop");

        // The widths.
        let picker = self.channel_picker.layout_size(window);
        let follow_text = text_width("Follow", BODY, window);
        let switch = SWITCH_SIZE;
        let follow_width = follow_text + 8.0 + switch.0;
        let available = width - 2.0 * PADDING;
        let base_width = |button: &LabelledButton, label: &ButtonLabel| {
            let without_title = if label.title.is_some() { label.clone().title_width(Some(0.0)) } else { label.clone() };
            button.layout_size(&without_title, window).0
        };
        let bases: Vec<f32> = buttons.iter().map(|(button, label, _)| base_width(button, label)).collect();
        // Between the leading and the trailing buttons stands `Spacer(minLength: 8)`.
        // The controls are wider than the Swift app's: in a narrow window they stand closer together.
        let gaps = (buttons.len() + 2) as f32;
        let least = picker.0 + follow_width + bases.iter().sum::<f32>() + 8.0;
        let gap = ((available - least) / gaps).clamp(LEAST_GAP, GAP);
        let fixed = picker.0 + follow_width + gap * gaps + 8.0;
        let mut flexible: Vec<usize> = (0..buttons.len()).filter(|index| buttons[*index].1.title.is_some()).collect();
        flexible.sort_by(|a, b| buttons[*a].1.own_title_width(true, window).total_cmp(&buttons[*b].1.own_title_width(true, window)));
        let rigid: f32 = (0..buttons.len()).filter(|index| !flexible.contains(index)).map(|index| bases[index]).sum();
        let mut left_over = available - fixed - rigid;
        let mut titles = vec![0.0; buttons.len()];
        for (done, index) in flexible.iter().enumerate() {
            let share = left_over / (flexible.len() - done) as f32;
            titles[*index] = title_width_for(&buttons[*index].1, share - bases[*index], window);
            // Less room than the sign of a cut title: only the symbol.
            if titles[*index] < button_title_width("…", true, window) {
                titles[*index] = 0.0;
            }
            left_over -= bases[*index] + titles[*index];
        }
        let spacer = 8.0 + left_over.max(0.0);
        let row = available.max(available - left_over);
        let mut x = half_nearest(PADDING + (available - row) / 2.0);

        // The row.
        let middle = CONTROLS_HEIGHT / 2.0;
        let mut controls = div().absolute().top_0().left_0().w(px(width)).h(px(CONTROLS_HEIGHT));
        controls = controls.child(at(x, middle - picker.1 / 2.0, self.channel_picker.element(window, cx)));
        x += picker.0 + gap;
        for (index, (button, label, enabled)) in buttons.into_iter().enumerate() {
            if index == trailing {
                x += spacer + gap;
            }
            let label = match &label.title {
                Some(_) if titles[index] < label.own_title_width(true, window) => label.title_width(Some(titles[index])),
                _ => label,
            };
            let (button_width, button_height) = button.layout_size(&label, window);
            let top = half_down_to(middle - button_height / 2.0);
            controls = controls.child(at(half_nearest(x), top, button.element(label, enabled, window, cx)));
            x += button_width + gap;
        }
        let x = half_nearest(x);
        controls
            .child(at(x, middle - 8.0, div().relative().w(px(follow_text)).child(swift_text("Follow", BODY, to_hsla(palette.primary))).child(help(
                "follow-help",
                FOLLOW_HELP,
                window,
                cx,
            ))))
            .child(at(x + follow_text + 8.0, middle - switch.1 / 2.0, self.follow_switch.element(window, cx)))
    }

    /// The account's warning, over the transcript. Returns it with its height.
    fn banner(&self, warning: &str, width: f32, palette: &Palette, window: &mut Window, cx: &mut Context<Self>) -> (Div, f32) {
        let gold = UntypeDesignTokens::WARN_GOLD;
        let icon = symbol_bitmap("exclamationmark.triangle.fill", BODY, gold, window.scale_factor(), cx);
        let (icon_width, icon_above) = icon.map_or((16.5, 12.0), |icon| (icon.frame.0, icon.frame.1 - icon.baseline_from_bottom));
        let close = symbol_bitmap("xmark", BODY, palette.secondary, window.scale_factor(), cx);
        let (close_width, close_above) = close.map_or((13.5, 11.0), |close| (close.frame.0, close.frame.1 - close.baseline_from_bottom));
        let left = PADDING + icon_width + 8.0;
        let layout = plain_layout(warning, CALLOUT, width - left - 8.0 - 8.0 - 8.0 - close_width - PADDING);
        // `.firstTextBaseline`: the icon and the cross stand on the text's first baseline.
        let baseline = 8.0 + CALLOUT.first_baseline().max(icon_above).max(close_above);
        let text_top = baseline - CALLOUT.first_baseline();
        let height = text_top + layout.height() + 8.0;
        let fill = with_opacity(gold, 0.14);
        let feed = self.feed.clone();
        let color = palette.secondary;
        let banner = div()
            .relative()
            .w(px(width))
            .h(px(height))
            .bg(fill)
            .child(at(PADDING, baseline - icon_above, sf_symbol("exclamationmark.triangle.fill", BODY, gold)))
            .child(at(left, text_top, self.texts.text(1, &layout, palette.primary, Some(fill), cx.entity_id(), window, cx)))
            .child(at(
                width - PADDING - close_width,
                baseline - close_above,
                div()
                    .relative()
                    .child(
                        PlainButton::new("dismiss-warning", move |state, _, _| {
                            sf_symbol("xmark", BODY, with_opacity(color, state.dim())).into_any_element()
                        })
                        .on_click(move |_, _, _| feed.dismiss_account_warning()),
                    )
                    .child(help("dismiss-warning-help", "Hide this warning", window, cx)),
            ));
        (banner, height)
    }

    /// The speaker's name and the time over a line.
    fn line_header(speaker: String, time: String, side: MeetingSide, palette: &Palette, window: &Window) -> Div {
        let color = if side == MeetingSide::You { UntypeDesignTokens::ACCENT_AMBER } else { palette.accent };
        let speaker_width = text_width(&speaker, SPEAKER, window);
        div()
            .relative()
            .child(at(0.0, 0.0, swift_text(speaker, SPEAKER, to_hsla(color))))
            .child(at(speaker_width + 6.0, 0.5, swift_text(time, TIME, to_hsla(palette.tertiary))))
    }

    #[allow(clippy::too_many_arguments)]
    fn attachment_row(
        &self,
        key: u64,
        attachment: &MeetingAttachment,
        width: f32,
        height: f32,
        palette: &Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let loaded = self.thumbnail(key, attachment, window.scale_factor(), cx);
        let hovered = self.hovered.is(key);
        let palette = *palette;
        let title = AttachmentRules::title(attachment);
        let title_width = text_width(&title, SPEAKER, window);
        let icon_width = measured_symbol_frame("paperclip", 11.0, Weight::Semibold).map_or(13.5, |frame| frame.0);
        let header = attachment_header();
        let time = attachment.time.clone();
        let kind = attachment.kind;
        let name = attachment.original_name.clone().unwrap_or_default();
        let text_left = if loaded.image.is_some() { 40.0 } else { 0.0 };
        let name = truncated_middle(&name, CALLOUT, width - 16.0 - text_left, window);
        let lines = loaded.text.as_ref().map(|text| limited_lines(text, CALLOUT, width - 16.0, 4));
        let image = loaded.image.clone();
        let url = loaded.url.clone();
        let label = move |state: PlainButtonState, _: &mut Window, _: &mut App| {
            let secondary = palette.secondary;
            let fill = with_opacity(secondary, if hovered { 0.16 } else { 0.08 });
            let top = 8.0 + header + 4.0;
            let thumbnail = match kind {
                MeetingAttachmentKind::Image => image.map(|(image, shown, high)| {
                    // The frame is 260 points wide whatever the picture's shape is.
                    at(8.0, top, img(ImageSource::Render(image)).w(px(shown)).h(px(high)).object_fit(ObjectFit::Fill).rounded(px(4.0)))
                        .child(
                            div()
                                .absolute()
                                .left(px(-0.5))
                                .top(px(-0.5))
                                .w(px(261.0))
                                .h(px(high + 1.0))
                                .child(continuous_rounded_rectangle(4.5).stroke_border(with_opacity(secondary, 0.3), 1.0)),
                        )
                        .into_any_element()
                }),
                MeetingAttachmentKind::Text => {
                    lines.map(|lines| at(8.0, top, text_lines(lines, CALLOUT, palette.primary, width - 16.0)).into_any_element())
                }
                MeetingAttachmentKind::File | MeetingAttachmentKind::Folder => Some({
                    let text_top = if image.is_some() { 8.5 } else { 0.0 };
                    let icon = image.map(|(image, ..)| at(0.0, 0.0, img(ImageSource::Render(image)).size(px(32.0))));
                    at(8.0, top, div().relative().w(px(width - 16.0)).children(icon).child(at(text_left, text_top, swift_text(name, CALLOUT, to_hsla(palette.primary)))))
                        .into_any_element()
                }),
            };
            div()
                .relative()
                .w(px(width))
                .h(px(height))
                .opacity(state.dim())
                .child(continuous_rounded_rectangle(8.0).fill(to_hsla(fill)))
                .child(at(8.0, 8.0 + (header - paperclip_height()) / 2.0, sf_symbol("paperclip", SPEAKER, secondary)))
                .child(at(8.0 + icon_width + 6.0, 8.0 + (header - 14.0) / 2.0, swift_text(title, SPEAKER, to_hsla(secondary))))
                .child(at(
                    8.0 + icon_width + 6.0 + title_width + 6.0,
                    8.0 + (header - 13.0) / 2.0,
                    // `.tertiary` inside a view with the secondary style.
                    swift_text(time, TIME, to_hsla(palette.tertiary)),
                ))
                .children(thumbnail)
                .into_any_element()
        };
        let opened = url.clone();
        div()
            .relative()
            .w(px(width))
            .h(px(height))
            .child(PlainButton::new(("attachment", key), label).on_click(move |_, _, _| {
                if let Some(url) = &opened {
                    untype_mac::workspace::open_file(url);
                }
            }))
            .child(help(("attachment-help", key), "Open the attachment", window, cx))
            .on_mouse_down(MouseButton::Right, move |event: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                let (open, reveal) = (url.clone(), url.clone());
                let menu = Menu::new()
                    .item(MenuItem::new("Open").on_select(move |_, _| {
                        if let Some(url) = &open {
                            untype_mac::workspace::open_file(url);
                        }
                    }))
                    .item(MenuItem::new("Show in Finder").on_select(move |_, _| {
                        if let Some(url) = &reveal {
                            show_in_finder(url);
                        }
                    }));
                show_menu(menu, MenuAnchor::Context(event.position), window, cx);
            })
            .into_any_element()
    }

    /// `TranscriptionDeletableRow`: the Delete button while the pointer is on the row, and the
    /// context menu.
    #[allow(clippy::too_many_arguments)]
    fn deletable_row(&self, item: &RowItem, top: f32, width: f32, height: f32, palette: &Palette, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let content = match &item.row {
            TranscriptionRow::Line(line) => {
                let layout = line_layout(&line.segment.text, width);
                let speaker = MeetingTranscriptFormat::speaker_label(&line.segment);
                let time = MeetingTranscriptFormat::timestamp(line.segment.start_ms);
                let surface = Some(palette.text_background);
                div()
                    .relative()
                    .size_full()
                    .child(Self::line_header(speaker, time, line.segment.side, palette, window))
                    .child(at(0.0, 16.0, self.texts.text(item.key, &layout, palette.primary, surface, cx.entity_id(), window, cx)))
                    .into_any_element()
            }
            TranscriptionRow::Attachment(shown) => self.attachment_row(item.key, &shown.attachment, width, height, palette, window, cx),
        };
        let can_delete = self.state.is_recording;
        let shows_button = can_delete && self.hovered.is(item.key);
        let row = item.row.clone();
        let for_menu = item.row.clone();
        let this = cx.weak_entity();
        let menu_view = this.clone();
        let trash = shows_button.then(|| {
            let font = SystemFont::system(11.0);
            let frame = measured_symbol_frame("trash", 11.0, Weight::Regular).unwrap_or((12.5, 14.0));
            let size = (frame.0 + 8.0, frame.1 + 8.0);
            let color = palette.secondary;
            // `.regularMaterial` over the transcript (measured).
            let fill = if palette.appearance.is_dark() { srgb8(44, 43, 43) } else { srgb8(236, 235, 235) };
            at(width - size.0, 0.0, div().relative().occlude().child(
                PlainButton::new(("delete", item.key), move |state, _, _| {
                    div()
                        .relative()
                        .w(px(size.0))
                        .h(px(size.1))
                        .opacity(state.dim())
                        .child(continuous_rounded_rectangle(5.0).fill(to_hsla(fill)))
                        .child(at(4.0, 4.0, sf_symbol("trash", font, color)))
                        .into_any_element()
                })
                .on_click(move |_, window, cx| {
                    let _ = this.update(cx, |view, cx| view.ask_to_delete(row.clone(), window, cx));
                }),
            )
            .child(help(("delete-help", item.key), "Delete from the meeting", window, cx)))
        });
        div()
            .absolute()
            .left(px(PADDING))
            .top(px(top))
            .w(px(width))
            .h(px(height))
            .when(can_delete, |this| {
                this.on_mouse_down(MouseButton::Right, move |event: &MouseDownEvent, window, cx| {
                    let (view, row) = (menu_view.clone(), for_menu.clone());
                    let menu = Menu::new().item(MenuItem::new("Delete from the meeting").on_select(move |window, cx| {
                        let _ = view.update(cx, |view, cx| view.ask_to_delete(row.clone(), window, cx));
                    }));
                    show_menu(menu, MenuAnchor::Context(event.position), window, cx);
                })
            })
            .child(content)
            .child(self.hovered.watch(item.key, cx.entity_id()))
            .children(trash)
    }

    fn transcript(&mut self, width: f32, height: f32, palette: &Palette, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let (content_width, total, range) = self.lay_out(width, height, window, cx);
        let inner = content_width - 2.0 * PADDING;
        let mut content = div();
        for index in range {
            let (top, bottom) = (self.heights.tops[index], self.heights.tops[index + 1] - ROW_SPACING);
            content = content.child(self.deletable_row(&self.rows.items[index], top, inner, bottom - top, palette, window, cx));
        }
        let mut top = self.heights.tops.last().copied().unwrap_or(PADDING);
        if self.rows.items.is_empty() && self.rows.speaking.is_empty() {
            let text = Rules::empty_text(&self.state, self.channel);
            content = content.child(at(PADDING, top + 40.0, centered_text(&text, BODY, palette.secondary, inner, window)));
        }
        for (side, text) in &self.rows.speaking {
            let layout = plain_layout(text, BODY.italic(), inner);
            let height = line_row_height(layout.line_count().max(1) as f32);
            let key = key_of(side.as_str());
            let header = Self::line_header(Rules::in_progress_speaker(*side).to_string(), "…".to_string(), *side, palette, window);
            let surface = Some(palette.text_background);
            content = content.child(at(
                PADDING,
                top,
                div().relative().w(px(inner)).h(px(height)).child(header).child(at(
                    0.0,
                    16.0,
                    self.texts.text(key, &layout, palette.secondary, surface, cx.entity_id(), window, cx),
                )),
            ));
            top += height + ROW_SPACING;
        }
        let view = cx.entity_id();
        let pane = self.scroll.element("transcript", view, (width, height), (content_width, total), content, window, cx);
        let shows_drop = self.drop.is_targeted(cx) && self.state.is_recording;
        let feed = self.feed.clone();
        let area = div().id("transcript-area").relative().w(px(width)).h(px(height)).bg(palette.text_background).child(pane);
        let area = self.drop.attach(area, view, move |paths, _, _| attach_paths(&feed, paths));
        div().child(area.when(shows_drop, |this| {
            let dark = palette.appearance.is_dark();
            let on_material = palette.on_material();
            let semibold = BODY.weight(Weight::Semibold);
            // `.regularMaterial` over the tinted transcript (measured).
            let fill = if dark { srgb8(41, 48, 56) } else { srgb8(229, 235, 235) };
            this.child(
                div().absolute().left(px(6.0)).top(px(6.0)).w(px(width - 12.0)).h(px(height - 12.0)).child(drop_border(palette)).child(
                    div().size_full().flex().items_center().justify_center().child(
                        div()
                            .relative()
                            .px(px(12.0))
                            .py(px(8.0))
                            .child(continuous_rounded_rectangle(f32::from(CAPSULE_RADIUS)).fill(to_hsla(fill)))
                            .child(swift_label("Drop to attach to this moment of the meeting", "paperclip", semibold, on_material.primary)),
                    ),
                ),
            )
        }))
    }

    fn status(&self, width: f32, palette: &Palette, window: &Window) -> Div {
        let font = SystemFont::system(11.0);
        let amber = UntypeDesignTokens::ACCENT_AMBER;
        let dot = match (self.state.is_recording, self.state.paused.is_empty()) {
            (true, true) => palette.red,
            (true, false) => amber,
            (false, _) => with_opacity(palette.secondary, 0.5),
        };
        let sync = Rules::follow_label(self.follow);
        let sync_left = width - PADDING - text_width(sync, font, window);
        let text = truncated_middle(&Rules::status_text(&self.state), font, sync_left - 25.0 - 18.0, window);
        div()
            .relative()
            .w(px(width))
            .h(px(STATUS_HEIGHT))
            .child(block(PADDING, 9.5, 7.0, 7.0, dot).rounded_full())
            .child(at(25.0, 6.0, swift_text(text, font, to_hsla(palette.secondary))))
            .child(at(sync_left, 6.0, swift_text(sync, font, to_hsla(if self.follow { palette.secondary } else { amber }))))
    }
}

/// What a button's title takes of `room` points: its own width, the width of the longest shortened
/// title, or all of it when not even "…" fits.
fn title_width_for(label: &ButtonLabel, room: f32, window: &Window) -> f32 {
    let own = label.own_title_width(true, window);
    if own <= room {
        return own;
    }
    let room = room.max(0.0);
    let mut best = None;
    let title: Vec<char> = label.title.as_ref().map(|title| title.chars().collect()).unwrap_or_default();
    for kept in 0..title.len() {
        let shortened: String = title[..kept].iter().collect();
        let width = button_title_width(&format!("{}…", shortened.trim_end()), true, window);
        if width <= room {
            best = Some(width);
        }
    }
    best.unwrap_or_else(|| half_nearest(room))
}

impl Render for UntypeTranscriptionView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let started = std::time::Instant::now();
        let palette = Palette::of(window);
        let (width, height) = (f32::from(window.viewport_size().width), f32::from(window.viewport_size().height));
        self.texts.sweep();
        let mut page = div().relative().size_full().overflow_hidden();
        page = page.child(self.controls(width, &palette, window, cx));
        let mut top = CONTROLS_HEIGHT;
        page = page.child(block(0.0, top, width, 1.0, palette.separator));
        top += 1.0;
        if let Some(warning) = self.state.account_warning.clone() {
            let (banner, banner_height) = self.banner(&warning, width, &palette, window, cx);
            page = page.child(at(0.0, top, banner)).child(block(0.0, top + banner_height, width, 1.0, palette.separator));
            top += banner_height + 1.0;
        }
        let transcript_height = (height - top - 1.0 - STATUS_HEIGHT).max(0.0);
        page = page
            .child(at(0.0, top, self.transcript(width, transcript_height, &palette, window, cx)))
            .child(block(0.0, height - STATUS_HEIGHT - 1.0, width, 1.0, palette.separator))
            .child(at(0.0, height - STATUS_HEIGHT, self.status(width, &palette, window)));
        self.render_time = started.elapsed();
        root(&self.focus).child(swiftui_pixel_rounding().child(page))
    }
}

/// The transcription window (Swift `UntypeTranscriptionWindowController.makeWindow`).
/// `open_assistant`: "Ask", which shows the meeting assistant.
pub fn open_transcription(
    feed: Arc<MeetingTranscriptFeed>,
    open_assistant: Arc<dyn Fn() + Send + Sync>,
    cx: &mut App,
) -> Task<gpui_kit::Result<ToolWindow>> {
    let probe = TranscriptionProbe::default();
    open_transcription_with(feed, open_assistant, probe, cx)
}

/// The view behind an open window, for the behaviour probes of `examples/tool_windows_scenes`.
#[doc(hidden)]
#[derive(Clone, Default)]
pub struct TranscriptionProbe(Rc<RefCell<Option<Entity<UntypeTranscriptionView>>>>);

#[doc(hidden)]
pub fn open_transcription_with(
    feed: Arc<MeetingTranscriptFeed>,
    open_assistant: Arc<dyn Fn() + Send + Sync>,
    probe: TranscriptionProbe,
    cx: &mut App,
) -> Task<gpui_kit::Result<ToolWindow>> {
    let mut spec = UntypeTranscriptionWindowController::SPEC;
    spec.width = spec.width.max(LEAST_WIDTH);
    spec.min_size = spec.min_size.map(|(width, height)| (width.max(LEAST_WIDTH), height));
    open_tool_window(&spec, None, cx, |_, _| {}, move |window, cx| {
        let view = cx.new(|cx| {
            let view = UntypeTranscriptionView::new(feed, Rc::new(move |_, _| open_assistant()), window, cx);
            window.focus(&view.focus, cx);
            view
        });
        *probe.0.borrow_mut() = Some(view.clone());
        view
    })
}

impl TranscriptionProbe {
    fn with<R>(&self, cx: &mut App, work: impl FnOnce(&mut UntypeTranscriptionView, &mut Context<UntypeTranscriptionView>) -> R) -> R {
        let view = self.0.borrow().clone().expect("the window is open");
        view.update(cx, work)
    }

    /// How far the transcript is scrolled.
    pub fn offset(&self, cx: &mut App) -> f32 {
        self.with(cx, |view, _| view.scroll.offset())
    }

    /// The offset of the end of the transcript.
    pub fn end(&self, viewport: f32, cx: &mut App) -> f32 {
        self.with(cx, |view, _| ScrollPane::bottom(viewport, view.document_height(view.heights.width)))
    }

    pub fn scroll_to(&self, offset: f32, cx: &mut App) {
        self.with(cx, |view, cx| {
            view.scroll.set_offset(offset);
            cx.notify();
        });
    }

    pub fn click_follow(&self, cx: &mut App) {
        self.with(cx, |view, cx| view.follow_switch.perform_click(cx));
    }

    pub fn choose_channel(&self, channel: TranscriptionChannel, cx: &mut App) {
        self.with(cx, |view, cx| view.set_channel(channel, cx));
    }

    /// Shows the row as if the pointer were on it, and its text as the native label.
    pub fn hover_row(&self, index: usize, cx: &mut App) {
        self.with(cx, |view, cx| {
            let key = view.rows.items[index].key;
            view.hovered.force(Some(key));
            view.texts.force(Some(key));
            cx.notify();
        });
    }

    pub fn target_drop(&self, targeted: bool, cx: &mut App) {
        self.with(cx, |view, cx| {
            view.drop.set_targeted(targeted);
            cx.notify();
        });
    }

    pub fn ask_to_delete(&self, index: usize, window: &mut Window, cx: &mut App) {
        self.with(cx, |view, cx| {
            let row = view.rows.items[index].row.clone();
            view.ask_to_delete(row, window, cx);
        });
    }

    pub fn choose_files(&self, window: &mut Window, cx: &mut App) {
        self.with(cx, |view, cx| view.choose_files(window, cx));
    }

    pub fn render_time(&self, cx: &mut App) -> std::time::Duration {
        self.with(cx, |view, _| view.render_time)
    }

    /// Whether a native label stands in the place of a text, and whether it has the keyboard.
    pub fn has_label(&self, cx: &mut App) -> bool {
        self.with(cx, |view, _| view.texts.has_label())
    }
}
