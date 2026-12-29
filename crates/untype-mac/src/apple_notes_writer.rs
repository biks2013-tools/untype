//! Port of Sources/UntypeMac/AppleNotesWriter.swift

use std::sync::{LazyLock, Mutex, PoisonError};

use dispatch2::{DispatchQueue, DispatchQueueAttr, DispatchRetained};
use objc2::rc::{Allocated, Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2::{AnyThread, msg_send};
use objc2_foundation::{
    NSAppleEventDescriptor, NSAppleScript, NSAppleScriptErrorMessage, NSAppleScriptErrorNumber, NSDictionary, NSNumber,
    NSString,
};
use untype_core::swift_compat;

/// Writes a note in Apple Notes (plan-076): the Notes app is asked through
/// Apple Events, which macOS lets untype do after the user allows it once
/// (System Settings → Privacy & Security → Automation → untype → Notes).
pub enum AppleNotesWriter {}

/// Swift `AppleNotesWriter.Failure`.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct Failure {
    pub message: String,
}

const SOURCE: &str = r#"on makeNote(theFolder, theBody)
    tell application "Notes"
        if not (exists folder theFolder) then
            make new folder with properties {name:theFolder}
        end if
        make new note at folder theFolder with properties {body:theBody}
    end tell
end makeNote"#;

static QUEUE: LazyLock<DispatchRetained<DispatchQueue>> =
    LazyLock::new(|| DispatchQueue::new("untype.apple-notes", DispatchQueueAttr::SERIAL));
static LOCK: Mutex<()> = Mutex::new(());

// OpenScripting/ASRegistry.h, AE/AEDataModel.h, AE/AppleEvents.h
const AS_APPLE_SCRIPT_SUITE: u32 = u32::from_be_bytes(*b"ascr");
const AS_SUBROUTINE_EVENT: u32 = u32::from_be_bytes(*b"psbr");
const KEY_AS_SUBROUTINE_NAME: u32 = u32::from_be_bytes(*b"snam");
const KEY_DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");
const AUTO_GENERATE_RETURN_ID: i16 = -1;
const ANY_TRANSACTION_ID: i32 = 0;

type ErrorInfo = Option<Retained<NSDictionary<NSString, AnyObject>>>;

impl AppleNotesWriter {
    /// The folder of Notes the meeting notes go to.
    pub const FOLDER_NAME: &'static str = "untype";

    /// Creates a note with `html` as its body in the folder `FOLDER_NAME`
    /// (made when missing). Off the main thread: Notes may have to start,
    /// and the first time macOS asks the user for permission.
    pub async fn create_note(html: &str) -> Result<(), Failure> {
        Self::create_note_with(html, Self::FOLDER_NAME).await
    }

    /// Swift `createNote(html:folder:)`.
    pub async fn create_note_with(html: &str, folder: &str) -> Result<(), Failure> {
        let parameters = [folder.to_string(), html.to_string()];
        let (done, result) = tokio::sync::oneshot::channel();
        QUEUE.exec_async(move || {
            let parameters = parameters.each_ref().map(String::as_str);
            let _ = done.send(Self::call(SOURCE, "makeNote", &parameters).map(|_| ()));
        });
        result.await.expect("the note's work always answers")
    }

    /// Calls `handler` of the AppleScript `source` with text parameters and
    /// returns what it returns as text (`None` when it is not text).
    #[doc(hidden)]
    pub fn call(source: &str, handler: &str, parameters: &[&str]) -> Result<Option<String>, Failure> {
        // AppleScript is not made for two threads at once.
        let _guard = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        autoreleasepool(|_| Self::run(source, handler, parameters))
    }

    fn run(source: &str, handler: &str, parameters: &[&str]) -> Result<Option<String>, Failure> {
        let Some(script) = NSAppleScript::initWithSource(NSAppleScript::alloc(), &NSString::from_str(source)) else {
            return Err(Failure { message: "The script for Apple Notes could not be made.".to_string() });
        };
        let mut error: ErrorInfo = None;
        // SAFETY: the error dictionary has string keys.
        unsafe { script.compileAndReturnError(Some(&mut error)) };
        if let Some(error) = error {
            return Err(failure(&error));
        }
        let text = |value: &str| NSAppleEventDescriptor::descriptorWithString(&NSString::from_str(value));
        let list = NSAppleEventDescriptor::listDescriptor();
        for (index, parameter) in parameters.iter().enumerate() {
            list.insertDescriptor_atIndex(&text(parameter), index as isize + 1);
        }
        // Sent by hand: the bindings have these only with the Core Services types.
        // SAFETY: the argument types are those of NSAppleEventDescriptor.h
        // (AEEventClass, AEEventID and AEKeyword are 32-bit codes, AEReturnID
        // is an SInt16, AETransactionID an SInt32).
        let event: Retained<NSAppleEventDescriptor> = unsafe {
            let event: Allocated<NSAppleEventDescriptor> = NSAppleEventDescriptor::alloc();
            msg_send![
                event,
                initWithEventClass: AS_APPLE_SCRIPT_SUITE,
                eventID: AS_SUBROUTINE_EVENT,
                targetDescriptor: None::<&NSAppleEventDescriptor>,
                returnID: AUTO_GENERATE_RETURN_ID,
                transactionID: ANY_TRANSACTION_ID,
            ]
        };
        let name = text(&swift_compat::lowercased(handler));
        let mut error: ErrorInfo = None;
        // SAFETY: as above; `executeAppleEvent:error:` gives nil on an error,
        // which the generated binding does not allow for.
        let result: Option<Retained<NSAppleEventDescriptor>> = unsafe {
            let _: () = msg_send![&event, setParamDescriptor: &*name, forKeyword: KEY_AS_SUBROUTINE_NAME];
            let _: () = msg_send![&event, setParamDescriptor: &*list, forKeyword: KEY_DIRECT_OBJECT];
            msg_send![&script, executeAppleEvent: &*event, error: &mut error]
        };
        if let Some(error) = error {
            return Err(failure(&error));
        }
        Ok(result.and_then(|result| result.stringValue()).map(|value| value.to_string()))
    }
}

fn failure(error: &NSDictionary<NSString, AnyObject>) -> Failure {
    // SAFETY: constants of Foundation.
    let (number_key, message_key) = unsafe { (NSAppleScriptErrorNumber, NSAppleScriptErrorMessage) };
    let number = error
        .objectForKey(number_key)
        .and_then(|value| value.downcast::<NSNumber>().ok())
        .map(|value| value.as_i64());
    // errAEEventNotPermitted: the user said no, or has not been asked.
    if number == Some(-1743) {
        return Failure {
            message: "untype is not allowed to use Notes. Allow it in System Settings → Privacy & Security → Automation → untype → Notes.".to_string(),
        };
    }
    let message = error
        .objectForKey(message_key)
        .and_then(|value| value.downcast::<NSString>().ok())
        .map_or_else(|| "unknown error".to_string(), |value| value.to_string());
    let number = number.map(|number| format!(" ({number})")).unwrap_or_default();
    Failure { message: format!("Apple Notes: {message}{number}") }
}
