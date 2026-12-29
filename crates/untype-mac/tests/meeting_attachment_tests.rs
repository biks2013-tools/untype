//! Port of Tests/UntypeMacTests/MeetingAttachmentTests.swift
//!
//! plan-077: the clipboard is attached to a moment of the meeting.
#![cfg(feature = "data")]

use std::path::{Path, PathBuf};

use jiff::{SignedDuration, Timestamp};
use objc2::AnyThread as _;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_app_kit::{
    NSBitmapImageFileType, NSBitmapImageRep, NSDeviceRGBColorSpace, NSPasteboard, NSPasteboardTypePNG,
    NSPasteboardTypeString, NSPasteboardTypeTIFF, NSPasteboardWriting,
};
use objc2_foundation::{NSArray, NSData, NSDictionary, NSString, NSURL};
use untype_core::meeting_transcript::MeetingFileNames;
use untype_mac::meeting_attachments::{
    MeetingAttachmentIndex, MeetingAttachmentKind, MeetingAttachmentStore, MeetingClipboardContent,
};

fn bitmap(width: isize, height: isize) -> Retained<NSBitmapImageRep> {
    // SAFETY: no planes are given, so AppKit makes the memory itself.
    unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            std::ptr::null_mut(),
            width,
            height,
            8,
            4,
            true,
            false,
            NSDeviceRGBColorSpace,
            0,
            0,
        )
    }
    .unwrap()
}

fn picture_data(width: isize, height: isize, kind: NSBitmapImageFileType) -> Vec<u8> {
    // SAFETY: an empty property list has no value of a wrong type.
    unsafe { bitmap(width, height).representationUsingType_properties(kind, &NSDictionary::new()) }.unwrap().to_vec()
}

fn png_data(width: isize, height: isize) -> Vec<u8> {
    picture_data(width, height, NSBitmapImageFileType::PNG)
}

/// A pasteboard of its own; the user's clipboard is never touched.
struct ScratchPasteboard(Retained<NSPasteboard>);

impl ScratchPasteboard {
    fn new() -> Self {
        let name = NSString::from_str(&format!("untype-test-{}", uuid::Uuid::new_v4()));
        let pasteboard = NSPasteboard::pasteboardWithName(&name);
        pasteboard.clearContents();
        Self(pasteboard)
    }

    fn set_text(&self, text: &str) {
        // SAFETY: AppKit's constant, valid for the life of the process.
        self.0.setString_forType(&NSString::from_str(text), unsafe { NSPasteboardTypeString });
    }

    fn read(&self) -> MeetingClipboardContent {
        MeetingClipboardContent::read_from(&self.0)
    }
}

impl Drop for ScratchPasteboard {
    fn drop(&mut self) {
        // SAFETY: `releaseGlobally` takes no arguments; the pasteboard is
        // not used afterwards.
        let _: () = unsafe { objc2::msg_send![&*self.0, releaseGlobally] };
    }
}

fn text_content(text: &str) -> MeetingClipboardContent {
    MeetingClipboardContent { text: Some(text.to_string()), ..Default::default() }
}

fn names_in(folder: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path()).collect()
}

#[test]
fn text_is_saved_with_the_moment_of_the_meeting() {
    let folder = tempfile::tempdir().unwrap();
    let names = MeetingFileNames::new("recording-2026-11-20-10-30");
    let start = Timestamp::from_second(1_800_000_000).unwrap();
    let store = MeetingAttachmentStore::new(folder.path(), &names, start);

    let result = store.add_at(&text_content("Γειά σου"), 754_300, start + SignedDuration::from_secs(754));

    assert!(result.failures.is_empty());
    let attachment = &result.added[0];
    assert_eq!(attachment.id, 1);
    assert_eq!(attachment.kind, MeetingAttachmentKind::Text);
    assert_eq!(attachment.offset_ms, 754_300);
    assert_eq!(attachment.time, "00:12:34");
    assert_eq!(attachment.characters, Some(8));
    assert_eq!(attachment.file, "attachments/001-00-12-34-text.txt");
    assert_eq!(std::fs::read_to_string(folder.path().join(&attachment.file)).unwrap(), "Γειά σου");

    let index = std::fs::read(folder.path().join("recording-2026-11-20-10-30.attachments.json")).unwrap();
    let index = MeetingAttachmentIndex::decode(&index).unwrap();
    assert_eq!(index.recording, "recording-2026-11-20-10-30");
    assert_eq!(index.started_at, start);
    assert_eq!(index.attachments, result.added);
}

#[test]
fn an_image_and_its_text_are_one_clip_and_files_keep_their_names() {
    let folder = tempfile::tempdir().unwrap();
    let source = tempfile::tempdir().unwrap();
    let file = source.path().join("notes: v2.pdf".replace(':', ""));
    std::fs::write(&file, [1, 2, 3]).unwrap();
    let store = MeetingAttachmentStore::new(folder.path(), &MeetingFileNames::new("recording-x"), Timestamp::now());
    let image = MeetingClipboardContent::image(&png_data(4, 3), true).unwrap();

    let first = store.add(
        &MeetingClipboardContent { image: Some(image), text: Some("caption".to_string()), ..Default::default() },
        1_000,
    );
    let second = store.add(
        &MeetingClipboardContent { files: vec![file, source.path().join("missing.bin")], ..Default::default() },
        2_000,
    );

    let kinds: Vec<_> = first.added.iter().map(|attachment| attachment.kind).collect();
    assert_eq!(kinds, [MeetingAttachmentKind::Image, MeetingAttachmentKind::Text]);
    assert!(first.added.iter().all(|attachment| attachment.clip == 1));
    assert_eq!(first.added[0].width, Some(4));
    assert_eq!(first.added[0].height, Some(3));
    assert_eq!(first.summary(), "image (4×3), text (7 characters)");
    assert_eq!(second.added.len(), 1);
    assert_eq!(second.failures.len(), 1);
    assert_eq!(second.added[0].id, 3);
    assert_eq!(second.added[0].clip, 2);
    assert_eq!(second.added[0].kind, MeetingAttachmentKind::File);
    assert_eq!(second.added[0].bytes, Some(3));
    assert_eq!(second.added[0].original_name.as_deref(), Some("notes v2.pdf"));
    assert!(folder.path().join(&second.added[0].file).exists());
    assert_eq!(store.count(), 3);
}

#[test]
fn nothing_is_written_for_an_empty_clipboard() {
    let folder = tempfile::tempdir().unwrap();
    let store = MeetingAttachmentStore::new(folder.path(), &MeetingFileNames::new("recording-x"), Timestamp::now());
    let result = store.add(&MeetingClipboardContent::default(), 0);
    assert!(result.added.is_empty());
    assert!(names_in(folder.path()).is_empty());
}

#[test]
fn the_clipboard_is_read_as_files_or_as_picture_and_text() {
    assert!(ScratchPasteboard::new().read().is_empty());

    let text = ScratchPasteboard::new();
    text.set_text("  \n ");
    assert!(text.read().is_empty());
    text.0.clearContents();
    text.set_text("hello");
    assert_eq!(text.read(), text_content("hello"));

    let picture = ScratchPasteboard::new();
    let png = png_data(2, 5);
    // SAFETY: AppKit's constants, valid for the life of the process.
    let (png_type, tiff_type) = unsafe { (NSPasteboardTypePNG, NSPasteboardTypeTIFF) };
    picture.0.setData_forType(Some(&NSData::with_bytes(&png)), png_type);
    let read = picture.read();
    let image = read.image.unwrap();
    assert_eq!((image.width, image.height), (2, 5));
    assert_eq!(image.png, png);
    assert_eq!(read.text, None);

    // Not in the Swift test: a TIFF picture is turned into PNG.
    let tiff = ScratchPasteboard::new();
    let data = picture_data(3, 2, NSBitmapImageFileType::TIFF);
    tiff.0.setData_forType(Some(&NSData::with_bytes(&data)), tiff_type);
    let image = tiff.read().image.unwrap();
    assert_eq!((image.width, image.height), (3, 2));
    assert_eq!(image.png[..8], *b"\x89PNG\r\n\x1a\n");
    assert_eq!(MeetingClipboardContent::image(b"no picture", false), None);

    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("a.txt");
    std::fs::write(&file, "x").unwrap();
    let files = ScratchPasteboard::new();
    let url = NSURL::fileURLWithPath(&NSString::from_str(file.to_str().unwrap()));
    let object: Retained<ProtocolObject<dyn NSPasteboardWriting>> = ProtocolObject::from_retained(url);
    files.0.writeObjects(&NSArray::from_retained_slice(&[object]));
    files.set_text("a.txt");
    let copied = files.read();
    assert_eq!(copied.files.iter().filter_map(|file| file.file_name()).collect::<Vec<_>>(), ["a.txt"]);
    assert_eq!(copied.text, None);
}

#[cfg(feature = "models")]
#[test]
fn the_window_asks_to_attach_only_while_recording_and_counts_what_was_attached() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use untype_core::meeting_transcript::{MeetingSegment, MeetingSide};
    use untype_mac::meeting_attachments::MeetingAttachment;
    use untype_mac::transcription_window::{MeetingTranscriptFeed, TranscriptionChannel};
    use url::Url;

    let feed = MeetingTranscriptFeed::new();
    let requests = Arc::new(AtomicUsize::new(0));
    let dropped: Arc<Mutex<Vec<Vec<String>>>> = Arc::default();
    let (counted, seen) = (requests.clone(), dropped.clone());
    feed.set_on_attach_request(Some(Arc::new(move || {
        counted.fetch_add(1, Ordering::SeqCst);
    })));
    feed.set_on_attach_files_request(Some(Arc::new(move |files: Vec<PathBuf>| {
        let names = files.iter().map(|file| file.file_name().unwrap().to_str().unwrap().to_string()).collect();
        seen.lock().unwrap().push(names);
    })));
    let file = Url::from_file_path("/tmp/a.pdf").unwrap();
    let web = Url::parse("https://example.com/x").unwrap();
    feed.attach_clipboard();
    assert_eq!(requests.load(Ordering::SeqCst), 0);
    assert!(!feed.attach_files(&[file.clone()]));
    feed.begin("m");
    // Dropped or chosen files: only files, only while recording.
    assert!(feed.attach_files(&[file, web.clone()]));
    assert!(!feed.attach_files(&[web]));
    assert_eq!(*dropped.lock().unwrap(), [["a.pdf"]]);
    feed.attach_clipboard();
    assert_eq!(requests.load(Ordering::SeqCst), 1);
    let attachment = |id: i64| MeetingAttachment {
        id,
        clip: id,
        offset_ms: 0,
        time: "00:00:00".to_string(),
        attached_at: Timestamp::now(),
        kind: MeetingAttachmentKind::Text,
        file: format!("attachments/{id}.txt"),
        bytes: None,
        original_name: None,
        characters: None,
        width: None,
        height: None,
    };
    let segment = |side| MeetingSegment {
        start_ms: 0,
        end_ms: 1,
        side,
        speaker: None,
        language: None,
        text: "t".to_string(),
        english: None,
    };
    let ids = |channel| feed.rows(channel).iter().map(|row| row.id()).collect::<Vec<_>>();
    feed.set_meeting_folder(Some(PathBuf::from("/tmp/m")));
    feed.add(segment(MeetingSide::You));
    feed.note_attach(vec![attachment(1)], "Attached");
    feed.add(segment(MeetingSide::Call));
    feed.add(segment(MeetingSide::You));
    feed.note_attach(vec![attachment(2)], "Attached");
    assert_eq!(feed.attachment_count(), 2);
    assert_eq!(feed.attach_note().as_deref(), Some("Attached"));
    // At the place of the conversation, on every tab.
    assert_eq!(ids(TranscriptionChannel::Both), ["line-0", "attachment-1", "line-1", "line-2", "attachment-2"]);
    assert_eq!(ids(TranscriptionChannel::Microphone), ["line-0", "attachment-1", "line-2", "attachment-2"]);
    assert_eq!(feed.url_of(&attachment(1)).as_deref(), Some(Path::new("/tmp/m/attachments/1.txt")));
    feed.folder_renamed(Path::new("/tmp/m"), Path::new("/tmp/named"));
    assert_eq!(feed.url_of(&attachment(1)).as_deref(), Some(Path::new("/tmp/named/attachments/1.txt")));
    feed.clear();
    assert!(feed.rows(TranscriptionChannel::Both).is_empty());
    feed.begin("n");
    assert_eq!(feed.attachment_count(), 0);
    assert_eq!(feed.attach_note(), None);
}
