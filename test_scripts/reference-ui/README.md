# Reference UI: captures of the real Swift views

The GPUI rebuild must look like the Swift app. This harness shows any real view of the Swift app in
its real window configuration, with a scripted model state, and captures it by window id. It does
not start the app.

## What it does and what it never does

- `build.sh` copies `Sources/UntypeCore`, `Sources/UntypeMac` and `Vendor/UntypeAEC` of untype-s into
  `$REFERENCE_UI_WORK/pkg`, patches the copy (`patch.py`, rules in `patch_rules.py`), adds the
  `ReferenceUI` executable (`swift/`) and builds it there. Nothing is built inside untype-s or on the
  share, and untype-s is never changed.
- `ReferenceUI` is a bundle-less process (no bundle id, so never `com.local.untype`); it refuses to
  run unless `CFFIXED_USER_HOME` is its home. `run_scene.sh` starts it with `env -i` and a new
  temporary home (deleted afterwards), under `sandbox-exec` with a profile that denies outgoing
  network, `fork`, the microphone and the camera.
- It never makes `UntypeHotkeyMonitor` or `UntypeReturnEscapeKeyTap` work (event taps are replaced
  by a stub that refuses), never calls `configureHotkeyServices`, `startCalendarWatch`,
  `startBalanceWatch`, the updater's checks, the assistant's `start()`, or the recorder. Permission
  questions are answered by fixed values, so no prompt can appear. It sends no keyboard or mouse
  events: state is assigned to the models' properties, and sheets, popovers and tabs that only a
  click opens in the app are opened through the initial value of their `@State` (see Patches).
- Its preferences domain (`ReferenceUI`, not the app's) is emptied at start and at the end.
- The menu-bar scenes add a status item to the menu bar for the seconds of the scene.

## Use

```sh
export REFERENCE_UI_WORK=<a folder on the local disk>     # used here: ~/.cache/untype-2/reference-ui
export UNTYPE_SWIFT_REPO=<a clone of https://github.com/BikS2013-tools-history/untype-s>
test_scripts/reference-ui/build.sh                        # about 30 s after the first build
test_scripts/reference-ui/run_scene.sh settings-speech light [seconds]
DUMP_VIEWS=1 test_scripts/reference-ui/run_scene.sh settings-speech dark
REFERENCE_UI_SIZE=1000x700 test_scripts/reference-ui/run_scene.sh settings-general light
test_scripts/reference-ui/capture_all.sh [light|dark|both] [scene-prefix]
"$REFERENCE_UI_WORK/pkg/.build/debug/ReferenceUI" --list
```

Output, in `$REFERENCE_UI_WORK/captures/`:

| File | Content |
|---|---|
| `<scene>-<appearance>.png` | The scene's first window (`screencapture -x -o -l <id>`), scale 2 |
| `<scene>-<appearance>-sheet.png`, `-sheet2.png` | A sheet (and a sheet on it), cut out of the first capture at the sheet's frame: the window server always captures a sheet together with its window |
| `<scene>-<appearance>-popover.png`, `-other.png` | A popover or another window of the scene, captured by its own id |
| `<scene>-<appearance>.log` | The executable's output: `WINDOW <id> <scene> <w>x<h> key= main= role= class= level= at=<dx>,<dy>` per window (`at`: top-left corner relative to the first window, points), `KEY`, `KEYWINDOW`, `ACTIVE`, `FRONT`, `NOTE`, `READY` |
| `<scene>-<appearance>.state` | The scripted state: `capture.active/key/main/firstResponder` at the capture moment, then the model's fields, and for scenes with a `UntypeUIModel` the whole settings as JSON |
| `<scene>-<appearance>.views.txt` (with `DUMP_VIEWS=1`; `capture_all.sh` sets it) | The NSView tree of every shown window: depth, class, frame in window coordinates with a top-left origin, and per control its size class, font, bezel style, state, placeholder, items; per scroll view its offset and document size; per window its frame, `contentLayoutRect`, style mask, level, collection behaviour, background colour |
| `INDEX.txt` | Every capture with its pixel size and the scene's summary (`capture_all.sh`) |

`ReferenceUI <scene> --appearance light|dark --seconds n [--size WxH] [--dump-views file]`.
The appearance is forced with `NSApp.appearance`; the scene also sets the Theme setting
(`settings.appearance`) to the same value, which is what the main window, the dropdown and Settings
follow in the app.

**Key state.** A surface that takes the keyboard in the app is shown with the app's own show rule
(`NSWindow.showOnActiveDesktop()`); the harness repeats the activation until the app is active and
the window (or its innermost sheet) is key, announces the windows only then, and `run_scene.sh`
repeats the whole run (up to five times) when that did not hold at the capture moment. On a shared
machine another app can take the front; `run_scene.sh` waits while a `drawn_fields_probe` or
`shell_blocks_probe` process exists and leaves one second after each scene. Scenes that the app
shows without activating (overlay, caret indicator, update window, Push-to-Act, status menu) have
`capture.expectsActive=false`; a window among them (the update window) is captured with the app not active.

## Fixed values every scene starts from

`UntypeUIModel()` in an empty temporary home: `UntypeUISettings.default` (provider soniox, model
`stt-rt-v6`, languages el and en, 16000 Hz, dictation mode, hotkey `Control+\`` off, Push-to-Act
`Control+Option+\`` on, LLM azure-openai `gpt-5.4`, window 1180 x 760, History tab), no dictionary,
no voice sample, no prompts on disk (the built-in texts). Then, instead of this Mac's answers:

| Field | Value |
|---|---|
| `settings.appearance` | the capture's appearance |
| `settings.microphoneStatus` | `authorized` |
| `settings.accessibilityStatus` | `trusted` |
| `settings.apiKeyStatus`, `storageStatus`, `expiryStatus` | `configured`, `~/.tool-agents/untype/.env`, `not set` |
| Screen Recording (`CGPreflightScreenCaptureAccess`) | granted |
| App version | `0.1.0 · build 112` (the process has no bundle; the app's own text would be "not an app bundle") |
| Clock of the overlay and caret animations | `systemUptime` 1000.0; date 1798360200 (2026-12-27 10:30:00 Athens) |
| Time zone | Europe/Athens |

A scene's summary says what it changes; the `.state` file has the exact values.

## Scenes

| Scene | State |
|---|---|
| `main-idle` | Main window 1180 x 760, History, no session, nothing in History |
| `main-history` | Main window, History with three turns, idle |
| `main-events` | Main window, Events tab with twelve lines, idle |
| `main-warm` | Main window, push-to-talk session warm (hotkey enabled, not pressed) |
| `main-recording` | Main window while the hotkey is held: recording, a live partial transcript |
| `main-finalizing` | Main window after release: finalizing, the turn's text committed, no output yet |
| `main-error` | Main window, a session issue row in History and the warning in Events, idle |
| `main-sidebar-collapsed` | Main window with the monitor sidebar collapsed |
| `main-compact` | Main window in the compact layout 440 x 260 (UntypeMiniView), idle |
| `main-compact-recording` | Compact layout while recording, live partial, Refine and Input on |
| `main-onboarding` | Main window with microphone, Accessibility and key missing: the onboarding sheet opens by itself |
| `settings-general` | Settings window 860 x 640, General pane, default settings, idle |
| `settings-push-to-talk` | Settings window 860 x 640, Push-to-Talk pane, default settings, idle |
| `settings-push-to-act` | Settings window 860 x 640, Push-to-Act pane, default settings, idle |
| `settings-meetings` | Settings window 860 x 640, Meetings pane, default settings, idle |
| `settings-speech` | Settings window 860 x 640, Speech pane, default settings, idle |
| `settings-speech-bottom` | Settings window, Speech pane scrolled to its end |
| `settings-speech-enabled` | Settings window, Speech pane with the balance warning on at $5 and the model stt-rt-v5, so that "Latest", "Warn below" and "Check now" are enabled |
| `settings-speech-focus` | As settings-speech-enabled, with the Model text field made first responder (makeFirstResponder, no event): focus ring |
| `settings-speech-filled` | Settings window, Speech pane with two dictionary words, a learned voice and the balance warning on |
| `settings-operators` | Settings window 860 x 640, Operators pane, default settings, idle |
| `settings-models` | Settings window 860 x 640, Language Models pane, default settings, idle |
| `settings-models-locked` | Settings window, Language Models while a manual session runs: the session-shaping controls are disabled |
| `settings-prompts` | Settings window, Prompts pane, first prompt file selected, built-in text |
| `settings-prompts-selected` | Settings window, Prompts pane with the third prompt file selected |
| `settings-permissions` | Settings window 860 x 640, Permissions & Keys pane, default settings, idle |
| `settings-permissions-missing` | Settings window, Permissions & Keys with the microphone denied, Screen Recording off and the key missing |
| `settings-general-bottom` | Settings window, General scrolled to its end |
| `settings-general-custom` | Settings window, General scrolled to its end, a session running, the overlay moved and kept visible, Theme set |
| `settings-general-sidebar-focus` | Settings window, General, the sidebar list has the keyboard |
| `settings-general-inactive` | Settings window, General, while another app is active |
| `settings-push-to-talk-enabled` | Settings window, Push-to-Talk with the hotkey on and both hands-free switches on, scrolled to its end |
| `settings-push-to-act-listening` | Settings window, Push-to-Act with the push-to-talk listener on (the long caption) |
| `settings-push-to-act-locked` | Settings window, Push-to-Act while a manual session runs |
| `settings-meetings-middle` | Settings window, Meetings scrolled by 560 |
| `settings-meetings-bottom` | Settings window, Meetings scrolled to its end |
| `settings-meetings-filled` | Settings window, Meetings with an assistant model chosen, microphone only, no silence limit, a calendar command, Screen Recording off |
| `settings-meetings-filled-bottom` | The same scrolled to its end |
| `settings-speech-locked` | Settings window, Speech while a manual session runs |
| `settings-speech-locked-bottom` | The same scrolled to its end |
| `settings-speech-filled-bottom` | Speech with two dictionary words, a learned voice, status lines, scrolled to its end |
| `settings-operators-bottom` | Settings window, Operators scrolled to its end |
| `settings-operators-experimental` | Settings window, Operators with the experimental ones on, scrolled to its end |
| `settings-models-filled` | Settings window, Language Models with both alternatives set, a check that works, one that failed and one running |
| `settings-models-filled-bottom` | The same scrolled to its end |
| `settings-prompts-edited` | Settings window, Prompts with an unsaved edit in the first file |
| `settings-general-long` | Settings window, General with a long update message and long status values |
| `settings-push-to-talk-long` | Settings window, Push-to-Talk with the hotkey on and no listener status, a long hotkey, scrolled to its end |
| `settings-speech-long` | Settings window, Speech with long status lines in every section, scrolled by 330 |
| `settings-models-long` | Settings window, Language Models with failed checks that have long answers |
| `settings-meetings-long` | Settings window, Meetings with a long calendar status, the list of assistant models that cannot be read, scrolled to its end |
| `settings-speech-wide` | Settings window 1000 x 700, Speech pane |
| `settings-prompts-wide` | Settings window 1000 x 700, Prompts pane |
| `settings-typing` | What the Speech pane's text fields show after each typed character (NOTE lines) |
| `settings-typing-focus` | What the Speech pane's text fields show when they get and lose the keyboard and when the setting changes meanwhile (NOTE lines) |
| `settings-typing-hotkey` | What the Hotkey field shows after each typed character (NOTE lines) |
| `settings-prompts-invalid` | Settings window, Prompts, the third file without its placeholders |
| `credentials` | Provider keys editor as the sheet on Settings (Permissions & Keys → Edit Keys…), no key stored |
| `credentials-filled` | Provider keys editor with three keys stored in the temporary home's .env, secrets hidden |
| `credentials-revealed` | Provider keys editor with three keys stored, "Show keys" on |
| `onboarding-granted` | Onboarding as the sheet on Settings (Open Permission Setup…), everything granted |
| `onboarding-missing` | Onboarding sheet on Settings with microphone not determined, Accessibility not trusted, key missing: the permission guide is open |
| `onboarding-key-missing` | Onboarding sheet on Settings with the permissions granted and only the key missing |
| `onboarding-credentials` | Provider keys editor as a sheet on the onboarding sheet (a sheet on a sheet), on Settings |
| `overlay-idle` | Overlay kept on screen, idle, default operators (none on) |
| `overlay-idle-operators` | Overlay idle with Refine, Translate and Input on, Refine and Input pinned |
| `overlay-recording` | Overlay while the hotkey is held: the recording trace (no microphone: the placeholder wave at the frozen time) |
| `overlay-handsfree` | Overlay in a hands-free turn: the trace with the hint over it |
| `overlay-processing` | Overlay while the turn is processed (phase finalizing, processing line not at the caret) |
| `overlay-notice` | Overlay with a plain notice |
| `overlay-notice-detail` | Overlay with a notice and a second line |
| `overlay-saved` | Overlay's saved card after a meeting: link notice with the meeting's name and the Name button |
| `overlay-meeting` | Overlay idle while a meeting is recorded since 1 min 15 s: the red meeting card |
| `overlay-reminder` | Overlay's calendar reminder card |
| `overlay-naming` | Overlay listening to a meeting's name, two words heard, Return and Esc caught |
| `overlay-tray` | Overlay idle with the hover tray open (mouse inside, no chip hovered) |
| `overlay-tray-hover` | Overlay tray open with the Refine chip hovered (its pin badge shows) |
| `overlay-tooltip` | Overlay recording with the Refine chip hovered: the drawn tooltip |
| `caret-indicator` | Caret indicator panel 44 x 14 under a caret at (600, 400), clock frozen |
| `menubar-controls` | Menu-bar dropdown (real NSPopover under the real status item), Controls tab, idle |
| `menubar-operators` | Menu-bar dropdown, Operators tab, Refine and Input on |
| `menubar-recording` | Menu-bar dropdown, Controls tab, while a meeting is recorded and push-to-talk is warm |
| `menubar-overlay-visible` | Menu-bar dropdown with "Keep overlay visible" on: no tab picker |
| `status-menu` | Status-item right-click menu (History, Settings…, Quit untype), opened by the controller's own showMenu() |
| `push-to-act` | Push-to-Act pop-up (PushToActPanelController.show) on a selected sentence, default choice |
| `push-to-act-translate` | Push-to-Act pop-up with Refine and Translate on, an alternative model available, whole field instead of a selection |
| `transcription-empty` | Transcription window 540 x 620, no meeting yet |
| `transcription-lines` | Transcription window after a meeting: five lines (two with an English line), a text attachment after the second |
| `transcription-recording` | Transcription window while recording: five lines, words in progress on both sides, the account warning banner |
| `assistant-empty` | Meeting assistant window 460 x 620, a model chosen, no meeting, no messages |
| `assistant-conversation` | Meeting assistant after a meeting: two questions, two answers (Markdown), a note |
| `assistant-busy` | Meeting assistant while recording: one question, the answer being written, an activity line |
| `assistant-problem` | Meeting assistant with no model chosen: the problem notice and the model picker in the conversation |
| `assistant-model-popover` | Meeting assistant with the model popover open (provider and model pickers) |
| `digest-empty` | Video digest window 640 x 560, no library entries, empty address |
| `digest-list` | Video digest window with four entries (done, done with both outputs, analysed, failed), an address typed |
| `digest-running` | Video digest window while a digest is made: progress line, one waiting |
| `digest-problem` | Video digest window with a problem line |
| `digest-channels` | Channels and topics sheet (600 x 620) on the Video digest window, empty library |
| `conversation-idle` | Video conversation window 600 x 560 on a video, no model chosen yet |
| `conversation-ready` | Video conversation window, Gemini chosen, not talking |
| `conversation-talking` | Video conversation window while talking: listening, level 0.4, four turns |
| `conversation-ended` | Video conversation window after the conversation ended |
| `update-available` | Update window: build 113 is available, with its notes |
| `update-installing` | Update window while the update downloads |
| `update-failed` | Update window after a failed install |
| `update-none` | Update window with no release known |

Window configuration per group:

| Group | How the window is made |
|---|---|
| `main-*` | By hand from `UntypeAppDelegate.applicationDidFinishLaunching` (NativeUntypeUILauncher.swift:86-113): the delegate also starts the hotkey monitor and the watches, so its lines are repeated without them. Titled, closable, miniaturizable, resizable, full-size content, title hidden, transparent title bar, `NSHostingView(UntypeRootView)`, content min 860 x 620 (compact 440 x 260) |
| `settings-*`, `credentials*`, `onboarding-*` | `UntypeSettingsWindowController.makeWindow()` (the real code). The sheets are the real SwiftUI sheets of `UntypeSettingsView` |
| `overlay-*` | `UntypeOverlayController.show(phase:)` (the real controller and panel), then its 30 Hz mouse poll is stopped. "finalizing" and "naming" are assigned to `phase` after the panel is up, because `show(phase: "finalizing")` starts the caret indicator (Accessibility calls to the app in front) and `showNaming()` starts a key tap |
| `caret-indicator` | `CaretIndicatorController.makePanel()` placed with `CaretIndicatorLayout.frame` for a made-up caret; `start()` is not called (it polls the Accessibility API) |
| `menubar-*` | `UntypeMenuBarController` (the real controller: real status item, real `NSPopover`), opened by calling its `statusItemClicked(_:)` directly |
| `status-menu` | The controller's `showMenu()`. The menu's tracking loop blocks the main thread, so the window is found through the window server from a background thread, and the process ends with the menu open |
| `push-to-act*` | `PushToActPanelController.show(…)` (the real code) |
| `transcription-*` | `UntypeTranscriptionWindowController.makeWindow()` |
| `assistant-*` | `UntypeAssistantWindowController.makeWindow()`; `show()` is not called (it starts the helper process). The model gets an installation whose paths are never run, so that the view is the packaged app's, and a catalog of three providers |
| `digest-*` | `VideoDigestWindowController.makeWindow()` |
| `conversation-*` | `VideoConversationWindowController.makeWindow()`; the model's state is assigned instead of `open(_:)`. The talking scenes hold a `VideoConversation` that is never started (no socket, a silent audio object) |
| `update-*` | `UntypeUpdateWindowController.show()` (the real code: floating, not activated) |

## Patches (`patch.py`, `patch_rules.py`)

All are applied to the copy, line by line or as one exact replacement that must match exactly once
(the build stops when the Swift sources changed under a rule).

1. `private`, `fileprivate`, `private(set)`, `fileprivate(set)` removed in UntypeMac; in UntypeCore
   only `private(set)`. No name collision results. The executable uses `@testable import`.
2. Answers of the machine replaced by `ReferenceHooks` (`swift/inject/ReferenceHooks.swift`, added to
   the copy of UntypeMac): `CGPreflightScreenCaptureAccess()`, `CGRequestScreenCaptureAccess()` (false),
   `AXIsProcessTrusted()`, `AXIsProcessTrustedWithOptions(options)`,
   `AVCaptureDevice.authorizationStatus(for: .audio)`.
3. `CGEvent.tapCreate(` replaced by a stub that returns nil; `Process()` by a function that stops the
   process with a message.
4. `setFrameUsingName(…)` replaced by `false` and `setFrameAutosaveName(…)` removed: no remembered frames.
5. `ProcessInfo.processInfo.systemUptime` (NativeUntypeUILauncher.swift) and `context.date`
   (NativeUntypeUILauncher.swift, CaretIndicator.swift) go through `ReferenceHooks.uptime()` /
   `.date(_:)`, which a scene can freeze.
6. `UntypeAppVersion.current` is `0.1.0`, build `112`.
7. Initial values of `@State`: `UntypeSettingsView.showCredentialsEditor`, `.showOnboarding`;
   `UntypeOnboardingView.showCredentials`; `UntypeCredentialsEditorView.revealSecrets`;
   `UntypeMenuBarPanel.selectedTab`; `UntypePromptSettingsView.selection`;
   `UntypeAssistantView.showsModel` (the scene sets it once the window is key and makes the view again), `.draft`; `VideoDigestView.channelsLibrary`.

Left as they are, because they do nothing here: user notifications (the app's own code skips them
without a bundle), `refreshPrimaryDeploymentNote()` (reads the configuration only),
`MeetingAssistantModel.loadCatalog()` (returns at once: the catalog is set), `VideoDigestModel.refresh()`
(returns: no library is configured in the temporary home), `UntypeUIModel`'s workspace observer and
prompt-file watcher.

## Adding a scene

Add a `Scene(name:summary:settle:activates:)` to a list in `swift/Scenes.swift`: make the model
(`harness.makeModel()`), assign its state, make the window with the controller's own `makeWindow()`
and pass it to `harness.show(window)` (or `harness.track(panel, role:)` for a panel the controller
shows itself), then `harness.dumpSettings(model, extra:)` or `harness.dumpState([...])`. `settle` is
the time until the windows are announced (2 s for a sheet). For view state that only a click sets,
add an EXACT rule that takes the `@State`'s initial value from `ReferenceHooks.flag(...)` /
`.value(...)`. Then `build.sh` and `run_scene.sh <scene> light`.

In `overlayScene(…)` label the closure, always: `prepare:` for settings of the model (before the
panel is drawn), `after:` for properties of the controller. A trailing closure without a label binds
to `after:`, and a setting changed there is in the `.state` file but not in the picture (so it was
for `overlay-idle-operators` and `overlay-recording` until 2026-12-27; recaptured since).

## Limits and what could not be made

Not made:

- **A sheet or a popover alone, with transparent corners.** The window server captures a sheet or a
  popover together with its window, also when asked for the sheet's own window id. `-sheet.png` and
  `-popover.png` are cut out of the pair at the frame in the `WINDOW` line (`at=dx,dy`), so their
  corners hold the dimmed window behind. Scale 2 is assumed for the cut.
- **SwiftUI `Menu` and `Picker` lists while open, context menus, `confirmationDialog`,
  `NSOpenPanel`, `NSSavePanel`, alerts.** They open on a click or run a modal loop of their own;
  no synthetic events are sent. Only the status item's menu is captured (`status-menu`).
- **A real microphone trace.** The overlay's recording trace is the code's own placeholder when no
  audio buffer arrives.
- **The caret indicator at a real caret.** Its panel is placed by hand; `start()` asks the
  Accessibility API.
- **Hover, pressed and drag states**, except the tray's hover (`overlay-tray-hover`, a model value)
  and the overlay tooltip.
- **Animations in motion.** Each capture is one frame at a frozen clock.

Limits of what was made:

- **Front and keyboard are not fully in the harness's hands.** The Mac is shared with other
  running apps. `run_scene.sh` repeats a scene up to five times when the window was not key at the
  capture; `NOT KEY <scene>` is printed when it still was not. `.state` starts with what held
  (`capture.active`, `capture.key`, `capture.main`, `capture.firstResponder`). Scenes that most
  often needed repeats: `assistant-model-popover` (a popover closes when the app loses the front;
  the scene opens it only after the window is key) and `push-to-act*` (the panel cancels itself
  when it loses the keyboard; the log then has `NOTE push-to-act cancelled` and the scene is run
  again).
- The update window, the overlay, the caret indicator and the Push-to-Act panel are shown by the
  app without coming to the front. The update scenes are captured with the app not active
  (`capture.active=false`); the harness calls `NSApp.deactivate()` when the launch made it active.
- With a missing permission the main window opens the onboarding sheet by itself, as the app
  does (`main-onboarding`).
- The process has no bundle: no app icon in the title bar or Dock, the status item uses the
  template image the code draws, user notifications are skipped by the app's own code.
- Scroll bars follow this Mac's "Show scroll bars" setting (always visible at capture time).
- Dates follow this Mac's region format (`27 Dec 2026 at 10:18 AM`), in the Athens time zone.
- The capture of a window with an open popover is wider than the window where the popover
  reaches past its edge (1190 px for the 460 pt assistant window).
