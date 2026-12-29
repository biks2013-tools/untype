//! Port of Sources/UntypeMac/MeetingAttachments.swift
//!
//! plan-077: what the clipboard holds is attached to the meeting being
//! recorded, at the moment of the conversation the user asks for it.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use bytes::Bytes;
use jiff::Timestamp;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread as _, ClassType as _};
use objc2_app_kit::{
    NSBitmapImageFileType, NSBitmapImageRep, NSPasteboard, NSPasteboardType, NSPasteboardTypePNG,
    NSPasteboardTypeString, NSPasteboardTypeTIFF, NSPasteboardURLReadingFileURLsOnlyKey,
};
use objc2_foundation::{
    NSArray, NSData, NSDictionary, NSError, NSFileManager, NSNumber, NSString, NSURL, NSURLFileSizeKey,
};
use serde::Serialize;
use serde_json::Value;
use untype_core::meeting_transcript::{MeetingFileNames, MeetingTranscriptFormat};
use untype_core::swift_compat::{
    self, CocoaError, DecodingError, JSONDecodable, decode_optional, decode_required,
};
use untype_core::swift_json;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum MeetingAttachmentKind {
    Text,
    Image,
    File,
    Folder,
}

impl MeetingAttachmentKind {
    /// Swift `rawValue`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Image => "image",
            Self::File => "file",
            Self::Folder => "folder",
        }
    }

    /// Swift `MeetingAttachmentKind(rawValue:)`.
    pub fn from_raw(raw_value: &str) -> Option<Self> {
        [Self::Text, Self::Image, Self::File, Self::Folder].into_iter().find(|case| case.as_str() == raw_value)
    }
}

impl JSONDecodable for MeetingAttachmentKind {
    fn decode_json(value: &Value) -> Result<Self, DecodingError> {
        let raw_value = swift_compat::decode_string(value)?;
        Self::from_raw(raw_value).ok_or_else(|| {
            DecodingError::DataCorrupted(format!(
                "Cannot initialize MeetingAttachmentKind from invalid String value {raw_value}"
            ))
        })
    }
}

/// `decode(Date.self, forKey: key)` with the ISO-8601 strategy.
fn decode_date(container: &serde_json::Map<String, Value>, key: &str) -> Result<Timestamp, DecodingError> {
    let text = swift_compat::decode_string(swift_compat::decode_member(container, key)?)?;
    swift_json::iso8601::parse(text)
        .ok_or_else(|| DecodingError::DataCorrupted("Expected date string to be ISO8601-formatted.".to_string()))
}

/// One thing attached to a meeting: a file in the meeting folder and the
/// moment of the recording it belongs to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingAttachment {
    /// 1, 2, … in the order they were attached.
    pub id: i64,
    /// The attach action it came from: everything attached with one press
    /// (several files, or an image and its text) has the same number.
    pub clip: i64,
    /// Milliseconds since the meeting started, on the clock of the
    /// transcript's `startMs` and of the audio files.
    pub offset_ms: i64,
    /// `offset_ms` as the transcript writes it (`00:12:34`).
    pub time: String,
    #[serde(with = "swift_json::iso8601")]
    pub attached_at: Timestamp,
    pub kind: MeetingAttachmentKind,
    /// Where it was saved, relative to the meeting folder.
    pub file: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes: Option<i64>,
    /// The name of the copied file or folder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub original_name: Option<String>,
    /// Text: how many characters.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub characters: Option<i64>,
    /// Image: its size in pixels.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<i64>,
}

untype_core::swift_decodable!(MeetingAttachment {
    id: decode_required = "id",
    clip: decode_required = "clip",
    offset_ms: decode_required = "offsetMs",
    time: decode_required = "time",
    attached_at: decode_date = "attachedAt",
    kind: decode_required = "kind",
    file: decode_required = "file",
    bytes: decode_optional = "bytes",
    original_name: decode_optional = "originalName",
    characters: decode_optional = "characters",
    width: decode_optional = "width",
    height: decode_optional = "height",
});

/// `<stem>.attachments.json`: every attachment of a meeting.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingAttachmentIndex {
    pub version: i64,
    /// The stem of the recording's files (`recording-yyyy-MM-dd-HH-mm`).
    pub recording: String,
    /// When the recording started (offset 0).
    #[serde(with = "swift_json::iso8601")]
    pub started_at: Timestamp,
    pub attachments: Vec<MeetingAttachment>,
}

untype_core::swift_decodable!(MeetingAttachmentIndex {
    version: decode_required = "version",
    recording: decode_required = "recording",
    started_at: decode_date = "startedAt",
    attachments: decode_required = "attachments",
});

impl MeetingAttachmentIndex {
    /// The Swift initializer with `version` (1) and `attachments` (none) at
    /// their defaults.
    pub fn new(recording: impl Into<String>, started_at: Timestamp) -> Self {
        Self { version: 1, recording: recording.into(), started_at, attachments: Vec::new() }
    }

    pub fn decode(data: &[u8]) -> Result<Self, DecodingError> {
        Self::decode_json(&swift_compat::decode_json(data)?)
    }

    pub fn encoded(&self) -> anyhow::Result<Vec<u8>> {
        Ok(swift_json::encode(self, swift_json::Options::PRETTY_SORTED_KEYS_WITHOUT_ESCAPING_SLASHES)?.into_bytes())
    }
}

/// Swift `MeetingClipboardContent.Image`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MeetingClipboardImage {
    pub png: Bytes,
    pub width: i64,
    pub height: i64,
}

/// What the clipboard holds that can be attached. Copied files come alone
/// (the clipboard's text and picture are then only their names and icons);
/// otherwise the picture and the text, whichever are there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MeetingClipboardContent {
    pub files: Vec<PathBuf>,
    pub image: Option<MeetingClipboardImage>,
    pub text: Option<String>,
}

impl MeetingClipboardContent {
    pub fn is_empty(&self) -> bool {
        self.files.is_empty() && self.image.is_none() && self.text.is_none()
    }

    /// Pictures as applications put them on the clipboard (a screenshot is
    /// PNG or TIFF). Not PDF: office applications add one to copied text.
    fn image_types() -> Retained<NSArray<NSPasteboardType>> {
        // SAFETY: AppKit's constants, valid for the life of the process.
        let (png, tiff) = unsafe { (NSPasteboardTypePNG, NSPasteboardTypeTIFF) };
        NSArray::from_retained_slice(&[
            NSString::from_str(&png.to_string()),
            NSString::from_str(&tiff.to_string()),
            NSString::from_str("public.jpeg"),
            NSString::from_str("public.heic"),
            NSString::from_str("com.compuserve.gif"),
            NSString::from_str("com.microsoft.bmp"),
        ])
    }

    /// Swift `read()`: the general pasteboard.
    pub fn read() -> Self {
        Self::read_from(&NSPasteboard::generalPasteboard())
    }

    /// Swift `read(_ pasteboard:)`.
    pub fn read_from(pasteboard: &NSPasteboard) -> Self {
        let files: Vec<PathBuf> = file_urls(pasteboard)
            .iter()
            .filter_map(|url| url.path())
            .map(|path| PathBuf::from(path.to_string()))
            .filter(|path| swift_compat::file_exists(path))
            .collect();
        if !files.is_empty() {
            return Self { files, ..Self::default() };
        }
        let mut content = Self::default();
        if let Some(data_type) = pasteboard.availableTypeFromArray(&Self::image_types())
            && let Some(data) = pasteboard.dataForType(&data_type)
        {
            // SAFETY: AppKit's constant, valid for the life of the process.
            let is_png = data_type.to_string() == unsafe { NSPasteboardTypePNG }.to_string();
            content.image = Self::image(&data.to_vec(), is_png);
        }
        // SAFETY: as above.
        if let Some(text) = pasteboard.stringForType(unsafe { NSPasteboardTypeString }) {
            let text = text.to_string();
            if !swift_compat::trim_whitespaces_and_newlines(&text).is_empty() {
                content.text = Some(text);
            }
        }
        content
    }

    /// The picture as PNG, with its size in pixels (nil when the data is
    /// not a picture).
    ///
    /// Swift `image(from:isPNG:)`.
    pub fn image(data: &[u8], is_png: bool) -> Option<MeetingClipboardImage> {
        let bitmap = NSBitmapImageRep::initWithData(NSBitmapImageRep::alloc(), &NSData::with_bytes(data))?;
        let png = if is_png {
            Bytes::copy_from_slice(data)
        } else {
            // SAFETY: an empty property list has no value of a wrong type.
            let converted = unsafe {
                bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
            }?;
            Bytes::from(converted.to_vec())
        };
        Some(MeetingClipboardImage { png, width: bitmap.pixelsWide() as i64, height: bitmap.pixelsHigh() as i64 })
    }
}

/// `pasteboard.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL] ?? []`.
fn file_urls(pasteboard: &NSPasteboard) -> Vec<Retained<NSURL>> {
    let classes = NSArray::from_slice(&[NSURL::class()]);
    let yes = NSNumber::new_bool(true);
    // SAFETY: the option takes a boolean number, and the class given,
    // NSURL, can be read from a pasteboard.
    let objects = unsafe {
        let options: Retained<NSDictionary<NSString, AnyObject>> =
            NSDictionary::from_slices(&[NSPasteboardURLReadingFileURLsOnlyKey], &[yes.as_ref() as &AnyObject]);
        pasteboard.readObjectsForClasses_options(&classes, Some(&options))
    };
    objects.map_or_else(Vec::new, |objects| {
        objects.iter().filter_map(|object| object.downcast::<NSURL>().ok()).collect()
    })
}

/// What one attach action saved, and what it could not.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MeetingAttachmentResult {
    pub added: Vec<MeetingAttachment>,
    pub failures: Vec<String>,
}

struct StoreState {
    index: MeetingAttachmentIndex,
    clips: i64,
    /// Numbers are never used twice, also after an attachment is removed.
    last_id: i64,
}

/// Saves the attachments of one meeting: the files under `attachments/` of
/// the meeting folder, and `<stem>.attachments.json` rewritten after every
/// one of them, so what was attached is on disk during the meeting.
///
/// PORT-NOTE: a Swift `actor`. Here the state is behind a lock and the
/// methods are plain functions that work on the disk; call them from
/// `tokio::task::spawn_blocking` where that would hold up a task.
pub struct MeetingAttachmentStore {
    folder: PathBuf,
    index_url: PathBuf,
    state: Mutex<StoreState>,
}

impl MeetingAttachmentStore {
    pub const FOLDER_NAME: &'static str = "attachments";

    pub fn new(folder: impl Into<PathBuf>, names: &MeetingFileNames, start: Timestamp) -> Self {
        let folder = folder.into();
        Self {
            index_url: swift_compat::appending_path_component(&folder, &names.attachments()),
            folder,
            state: Mutex::new(StoreState {
                index: MeetingAttachmentIndex::new(names.stem.clone(), start),
                clips: 0,
                last_id: 0,
            }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, StoreState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn count(&self) -> usize {
        self.lock().index.attachments.len()
    }

    /// Swift `add(_:offsetMs:)`, attached now.
    pub fn add(&self, content: &MeetingClipboardContent, offset_ms: i64) -> MeetingAttachmentResult {
        self.add_at(content, offset_ms, Timestamp::now())
    }

    /// Swift `add(_:offsetMs:at:)`.
    pub fn add_at(&self, content: &MeetingClipboardContent, offset_ms: i64, date: Timestamp) -> MeetingAttachmentResult {
        let mut result = MeetingAttachmentResult::default();
        if content.is_empty() {
            return result;
        }
        let mut state = self.lock();
        let directory = swift_compat::appending_path_component(&self.folder, Self::FOLDER_NAME);
        if let Err(error) = swift_compat::create_directory(&directory, true, None) {
            result.failures.push(error.to_string());
            return result;
        }
        state.clips += 1;
        let clip = state.clips;
        let time = MeetingTranscriptFormat::timestamp(offset_ms);

        let mut save = |kind: MeetingAttachmentKind,
                        name: &str,
                        write: &dyn Fn(&Path) -> Result<(), CocoaError>,
                        fill: &dyn Fn(&mut MeetingAttachment)| {
            let id = state.last_id + 1;
            let file_name = Self::file_name(id, &time, name);
            let target = swift_compat::appending_path_component(&directory, &file_name);
            let saved = (|| -> anyhow::Result<MeetingAttachment> {
                write(&target)?;
                let mut attachment = MeetingAttachment {
                    id,
                    clip,
                    offset_ms: offset_ms.max(0),
                    time: time.clone(),
                    attached_at: date,
                    kind,
                    file: format!("{}/{file_name}", Self::FOLDER_NAME),
                    bytes: None,
                    original_name: None,
                    characters: None,
                    width: None,
                    height: None,
                };
                fill(&mut attachment);
                state.last_id = id;
                state.index.attachments.push(attachment.clone());
                swift_compat::write_atomically(&self.index_url, &state.index.encoded()?)?;
                Ok(attachment)
            })();
            match saved {
                Ok(attachment) => result.added.push(attachment),
                Err(error) => result.failures.push(swift_compat::localized_description(&error)),
            }
        };

        for file in &content.files {
            let is_directory = file.is_dir();
            let size = file_size(file);
            let name = file.file_name().map_or_else(|| "/".to_string(), |name| name.to_string_lossy().into_owned());
            save(
                if is_directory { MeetingAttachmentKind::Folder } else { MeetingAttachmentKind::File },
                &name,
                &|target| copy_item(file, target),
                &|attachment| {
                    attachment.original_name = Some(name.clone());
                    attachment.bytes = if is_directory { None } else { size };
                },
            );
        }
        if let Some(image) = &content.image {
            save(
                MeetingAttachmentKind::Image,
                "image.png",
                &|target| swift_compat::write_atomically(target, &image.png),
                &|attachment| {
                    attachment.bytes = Some(image.png.len() as i64);
                    attachment.width = Some(image.width);
                    attachment.height = Some(image.height);
                },
            );
        }
        if let Some(text) = &content.text {
            save(
                MeetingAttachmentKind::Text,
                "text.txt",
                &|target| swift_compat::write_atomically(target, text.as_bytes()),
                &|attachment| {
                    attachment.bytes = Some(text.len() as i64);
                    attachment.characters = Some(swift_compat::count(text) as i64);
                },
            );
        }
        result
    }

    /// Takes an attachment out of the meeting: its file (the copy in the
    /// meeting folder) is deleted and it leaves the index. False when
    /// there is none with that number.
    pub fn remove(&self, id: i64) -> anyhow::Result<bool> {
        let mut state = self.lock();
        let Some(position) = state.index.attachments.iter().position(|attachment| attachment.id == id) else {
            return Ok(false);
        };
        let file = swift_compat::appending_path_component(&self.folder, &state.index.attachments[position].file);
        if swift_compat::file_exists(&file) {
            NSFileManager::defaultManager()
                .removeItemAtURL_error(&file_url(&file))
                .map_err(|error| foundation_error(&error))?;
        }
        state.index.attachments.remove(position);
        swift_compat::write_atomically(&self.index_url, &state.index.encoded()?)?;
        Ok(true)
    }

    /// `003-00-12-34-<name>`: in order, with the moment of the meeting.
    #[doc(hidden)]
    pub fn file_name(id: i64, time: &str, name: &str) -> String {
        // PORT-NOTE: `%03d` prints the low 32 bits of Swift's 64-bit Int.
        format!("{:03}-{}-{}", id as i32, time.replace(':', "-"), name.replace('/', "-").replace(':', "-"))
    }
}

fn file_url(path: &Path) -> Retained<NSURL> {
    NSURL::fileURLWithPath(&NSString::from_str(&swift_compat::path_string(path)))
}

fn foundation_error(error: &NSError) -> CocoaError {
    CocoaError { description: error.localizedDescription().to_string(), source: None }
}

/// `FileManager.default.copyItem(at:to:)`.
fn copy_item(from: &Path, to: &Path) -> Result<(), CocoaError> {
    NSFileManager::defaultManager()
        .copyItemAtURL_toURL_error(&file_url(from), &file_url(to))
        .map_err(|error| foundation_error(&error))
}

/// `(try? file.resourceValues(forKeys: [.fileSizeKey]))?.fileSize`.
fn file_size(path: &Path) -> Option<i64> {
    let mut value: Option<Retained<AnyObject>> = None;
    // SAFETY: the value of this key is a number, which is checked below.
    unsafe { file_url(path).getResourceValue_forKey_error(&mut value, NSURLFileSizeKey) }.ok()?;
    Some(value?.downcast::<NSNumber>().ok()?.as_i64())
}

impl MeetingAttachmentResult {
    /// What was attached, for the user and the log: kinds and sizes only,
    /// never names or text.
    pub fn summary(&self) -> String {
        self.added
            .iter()
            .map(|attachment| match attachment.kind {
                MeetingAttachmentKind::Text => format!("text ({} characters)", attachment.characters.unwrap_or(0)),
                MeetingAttachmentKind::Image => {
                    format!("image ({}×{})", attachment.width.unwrap_or(0), attachment.height.unwrap_or(0))
                }
                MeetingAttachmentKind::File => "file".to_string(),
                MeetingAttachmentKind::Folder => "folder".to_string(),
            })
            .collect::<Vec<_>>()
            .join(", ")
    }
}
