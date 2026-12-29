//! `NSOpenPanel` and `NSSavePanel`, run the way the Swift app runs them: `runModal()`, an
//! application-modal panel that is not attached to a window.
//!
//! GPUI's own `cx.prompt_for_paths` / `cx.prompt_for_new_path` use `beginWithCompletionHandler`
//! (the app's windows stay usable while the panel is open) and cannot set the message, the allowed
//! types or the file-name field as the Swift call sites do; they are not used.
//!
//! `runModal` blocks in a nested run loop: it is started from a spawned task so that GPUI is not
//! borrowed, and the result is delivered to `on_done` with the window and the app free to update.

use std::cell::RefCell;
use std::path::PathBuf;

use gpui_kit::{App, Window};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{MainThreadMarker, Message, msg_send};
use objc2_app_kit::{NSModalResponseOK, NSOpenPanel, NSSavePanel};
use objc2_foundation::{NSMutableArray, NSString, NSURL};

/// How an open panel is set up (the properties the Swift call sites set).
#[derive(Clone, Debug, Default)]
pub struct OpenPanelOptions {
    pub title: Option<String>,
    pub message: Option<String>,
    pub prompt: Option<String>,
    pub can_choose_files: bool,
    pub can_choose_directories: bool,
    pub allows_multiple_selection: bool,
    pub can_create_directories: bool,
    pub directory: Option<PathBuf>,
    /// File-name extensions without the dot; empty: any file.
    pub allowed_extensions: Vec<String>,
}

/// How a save panel is set up.
#[derive(Clone, Debug, Default)]
pub struct SavePanelOptions {
    pub title: Option<String>,
    pub message: Option<String>,
    pub prompt: Option<String>,
    pub name_field: Option<String>,
    pub can_create_directories: bool,
    pub directory: Option<PathBuf>,
    pub allowed_extensions: Vec<String>,
}

thread_local! {
    static OPEN_PANEL: RefCell<Option<Retained<NSSavePanel>>> = const { RefCell::new(None) };
}

/// The panel that is open now, if any: for probes and tests (`cancel`), from
/// [`super::after_delay_in_common_modes`].
pub fn open_modal_panel() -> Option<Retained<NSSavePanel>> {
    OPEN_PANEL.with(|open| open.borrow().clone())
}

fn configure(
    panel: &NSSavePanel,
    title: &Option<String>,
    message: &Option<String>,
    prompt: &Option<String>,
    directory: &Option<PathBuf>,
    extensions: &[String],
    can_create_directories: bool,
) {
    if let Some(title) = title {
        panel.setTitle(Some(&NSString::from_str(title)));
    }
    if let Some(message) = message {
        panel.setMessage(Some(&NSString::from_str(message)));
    }
    if let Some(prompt) = prompt {
        panel.setPrompt(Some(&NSString::from_str(prompt)));
    }
    if let Some(directory) = directory {
        let url = NSURL::fileURLWithPath_isDirectory(&NSString::from_str(&directory.to_string_lossy()), true);
        panel.setDirectoryURL(Some(&url));
    }
    panel.setCanCreateDirectories(can_create_directories);
    if !extensions.is_empty() {
        // `UTType(filenameExtension:)`, through the runtime (AppKit links UniformTypeIdentifiers).
        let types: Retained<NSMutableArray<AnyObject>> = NSMutableArray::new();
        for extension in extensions {
            let found: Option<Retained<AnyObject>> =
                unsafe { msg_send![objc2::class!(UTType), typeWithFilenameExtension: &*NSString::from_str(extension)] };
            if let Some(found) = found {
                types.addObject(&found);
            }
        }
        let _: () = unsafe { msg_send![panel, setAllowedContentTypes: &*types] };
    }
}

fn path_of(url: &NSURL) -> Option<PathBuf> {
    url.path().map(|path| PathBuf::from(path.to_string()))
}

fn run(panel: &NSSavePanel) -> bool {
    OPEN_PANEL.with(|open| *open.borrow_mut() = Some(panel.retain()));
    let response = panel.runModal();
    OPEN_PANEL.with(|open| *open.borrow_mut() = None);
    response == NSModalResponseOK
}

/// `NSOpenPanel().runModal()`. `on_done` gets the chosen paths, or `None` when cancelled.
pub fn open_panel(
    options: OpenPanelOptions,
    window: &mut Window,
    cx: &mut App,
    on_done: impl FnOnce(Option<Vec<PathBuf>>, &mut Window, &mut App) + 'static,
) {
    let handle = window.window_handle();
    cx.spawn(async move |cx| {
        let Some(mtm) = MainThreadMarker::new() else { return };
        let panel = NSOpenPanel::openPanel(mtm);
        panel.setCanChooseFiles(options.can_choose_files);
        panel.setCanChooseDirectories(options.can_choose_directories);
        panel.setAllowsMultipleSelection(options.allows_multiple_selection);
        configure(
            &panel,
            &options.title,
            &options.message,
            &options.prompt,
            &options.directory,
            &options.allowed_extensions,
            options.can_create_directories,
        );
        let chosen = run(&panel).then(|| panel.URLs().iter().filter_map(|url| path_of(&url)).collect::<Vec<_>>());
        let _ = cx.update(|cx| handle.update(cx, |_, window, cx| on_done(chosen, window, cx)));
    })
    .detach();
}

/// `NSOpenPanel().begin { … }`: a panel that is not modal, the app's windows stay usable while it is
/// open. `on_done` gets the chosen paths, or `None` when cancelled.
pub fn begin_open_panel(
    options: OpenPanelOptions,
    window: &mut Window,
    cx: &mut App,
    on_done: impl FnOnce(Option<Vec<PathBuf>>, &mut Window, &mut App) + 'static,
) {
    let handle = window.window_handle();
    cx.spawn(async move |cx| {
        let Some(mtm) = MainThreadMarker::new() else { return };
        let panel = NSOpenPanel::openPanel(mtm);
        panel.setCanChooseFiles(options.can_choose_files);
        panel.setCanChooseDirectories(options.can_choose_directories);
        panel.setAllowsMultipleSelection(options.allows_multiple_selection);
        configure(
            &panel,
            &options.title,
            &options.message,
            &options.prompt,
            &options.directory,
            &options.allowed_extensions,
            options.can_create_directories,
        );
        let (sender, receiver) = tokio::sync::oneshot::channel::<bool>();
        let sender = RefCell::new(Some(sender));
        let block = block2::RcBlock::new(move |response: objc2_app_kit::NSModalResponse| {
            if let Some(sender) = sender.borrow_mut().take() {
                let _ = sender.send(response == NSModalResponseOK);
            }
        });
        OPEN_PANEL.with(|open| *open.borrow_mut() = Some(Retained::into_super(panel.clone())));
        panel.beginWithCompletionHandler(&block);
        let accepted = receiver.await.unwrap_or(false);
        OPEN_PANEL.with(|open| *open.borrow_mut() = None);
        let chosen = accepted.then(|| panel.URLs().iter().filter_map(|url| path_of(&url)).collect::<Vec<_>>());
        let _ = cx.update(|cx| handle.update(cx, |_, window, cx| on_done(chosen, window, cx)));
    })
    .detach();
}

/// `NSSavePanel().runModal()`. `on_done` gets the chosen path, or `None` when cancelled.
pub fn save_panel(
    options: SavePanelOptions,
    window: &mut Window,
    cx: &mut App,
    on_done: impl FnOnce(Option<PathBuf>, &mut Window, &mut App) + 'static,
) {
    let handle = window.window_handle();
    cx.spawn(async move |cx| {
        let Some(mtm) = MainThreadMarker::new() else { return };
        let panel = NSSavePanel::savePanel(mtm);
        if let Some(name) = &options.name_field {
            panel.setNameFieldStringValue(&NSString::from_str(name));
        }
        configure(
            &panel,
            &options.title,
            &options.message,
            &options.prompt,
            &options.directory,
            &options.allowed_extensions,
            options.can_create_directories,
        );
        let chosen = run(&panel).then(|| panel.URL().and_then(|url| path_of(&url))).flatten();
        let _ = cx.update(|cx| handle.update(cx, |_, window, cx| on_done(chosen, window, cx)));
    })
    .detach();
}
