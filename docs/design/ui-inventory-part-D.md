# Part D: transcription window, meeting assistant, Push-to-Act pop-up, video windows, notifications

Source folder: `Sources/UntypeMac/` of https://github.com/BikS2013-tools-history/untype-s. Abbreviations used for references:

- **TW** = `TranscriptionWindow.swift`, **MA** = `MeetingAssistant.swift`, **PA** = `PushToActPanel.swift`, **VC** = `VideoConversationWindow.swift`, **VD** = `VideoDigestWindow.swift`
- **NL** = `NativeUntypeUILauncher.swift` (only cited for wiring), **Core/** = `Sources/UntypeCore/`

Conventions:

- "default" = the code gives no value and SwiftUI/AppKit decides. Items marked *(platform behaviour)* are not in the code; check them against the running app.
- Deployment target: macOS 14 (`Package.swift:8`).
- `.continuous` = the "squircle" corner. `RoundedRectangle(cornerRadius: 8)` without a style also defaults to `.continuous` *(platform behaviour)*.
- Design token values (`UntypeDesignSystem.swift:12-21`): `accentAmber` sRGB 0.961, 0.639, 0.259; `accentAmberStrong` 0.878, 0.522, 0.110; `warnGold` 0.941, 0.725, 0.310; `cornerLarge` 16; `cornerMedium` 10; `cornerSmall` 6.
- Of the shared design components only `UntypeDesignTokens` is used in these files. None of `UntypeBrandMark`, `UntypeStatusDot`, `UntypeStatusPill`, `UntypeOperatorChip`, `UntypeRecordButton`, `UntypeWaveformView`, `UntypeKbd`, `UntypeSectionHeader` appears.

---

## 1. Windows, panels, popovers, sheets, menus, alerts, dialogs, notifications

### 1.0 Common "show" rule of the four titled windows

`NSWindow.showOnActiveDesktop()` in `UntypeMenuBarController.swift:151-163`, in this order:

1. `collectionBehavior.insert(.moveToActiveSpace)` (before activation, so macOS does not switch desktop)
2. `NSApp.activate(ignoringOtherApps: true)`
3. `makeKeyAndOrderFront(nil)`

So all four activate the app. Common to all four: plain `NSWindow` (no subclass), `styleMask: [.titled, .closable, .miniaturizable, .resizable]`, `backing: .buffered`, `defer: false`, `isReleasedWhenClosed = false`, `contentView = NSHostingView(rootView:)`. Created lazily on first `show()`, then kept and reused (state survives closing). **Not set, so default**: level (normal), isOpaque, backgroundColor, hasShadow, isMovableByWindowBackground, hidesOnDeactivate, titleVisibility, titlebarAppearsTransparent, toolbar.

Position rule, same in all four: `if !window.setFrameUsingName(name) { window.center() }`, then `window.setFrameAutosaveName(name)`.

The app is an accessory (`NL:39` `setActivationPolicy(.accessory)`, `LSUIElement`), so there is no Dock icon.

| Window | Controller | makeWindow | Title | contentRect | Min size | Autosave name | Delegate |
|---|---|---|---|---|---|---|---|
| Transcription | `UntypeTranscriptionWindowController` TW:307-342 | TW:325-341 | `Transcription` (TW:332) | 540 x 620 (TW:327) | `contentMinSize` 500 x 260 (TW:333); view `.frame(minWidth: 500, minHeight: 260)` (TW:406) | `untype.transcriptionWindow.v1` (TW:309) | none |
| Meeting assistant | `UntypeAssistantWindowController` MA:693-732 | MA:715-731 | `Meeting assistant` (MA:722) | 460 x 620 (MA:717) | `contentMinSize` 380 x 300 (MA:723); view min 380 x 300 (MA:826) | `untype.assistantWindow.v1` (MA:695) | none |
| Video conversation | `VideoConversationWindowController` VC:416-468 | VC:452-467 | `Talk about a video` (VC:429) or `Video agent` (VC:435); set on every show (VC:442) | 600 x 560 (VC:454) | no `contentMinSize`; view min 520 x 440 (VC:282) | `untype.videoConversationWindow.v1` (VC:417) | self (VC:460) |
| Video digest | `VideoDigestWindowController` VD:579-612 | VD:596-611 | `Video digest` (VD:603) | 640 x 560 (VD:598) | no `contentMinSize`; view min 560 x 420 (VD:403) | `untype.videoDigestWindow.v1` (VD:580) | none |

No window has a max size. For the two video windows the minimum comes only from the SwiftUI frame; `NSHostingView` as content view passes it on to the window *(platform behaviour)*, so the rebuild should set it explicitly.

Window specifics:

- **Transcription** TW:319-323 `show()`: make or reuse, then `showOnActiveDesktop()`. Opened from the menu-bar dropdown ("Transcription window", Cmd-3 per the comment TW:305-306). Its `openAssistant` closure calls `model.showAssistantWindow` (NL:173-175).
- **Assistant** MA:708-713 `show()`: also calls `model.start()` (starts the helper process) before showing. `isKey` (MA:704-706) = `NSApp.isActive && window?.isKeyWindow == true`, read by the dictation code (NL:1057, NL:3145). NL:153-156 calls `prepareAssistantMeeting()` before `show()`. Opened from the dropdown ("Meeting assistant", Cmd-4 per comment MA:691-692) and from Ask in the transcription window.
- **Video conversation**: one controller (one window) for both uses; `show(entry)` VC:427-430, `showAgent(library:)` VC:433-436, `present` VC:439-444. Delegate callback `windowWillClose` VC:447-449 calls `model.end()`: closing the window ends the paid conversation. Owned by `VideoDigestModel.talkWindow` (VD:32, VD:51-66), made on first use.
- **Video digest** VD:589-593.

### 1.1 Push-to-Act pop-up (`PushToActKeyPanel`, PA:140-152; created in PA:26-94)

- `private final class PushToActKeyPanel: NSPanel`.
- `contentRect: NSRect(x: 0, y: 0, width: PushToActView.width /* 440 */, height: 300)` (PA:52); the final size is `hosting.fittingSize` (PA:70).
- `styleMask: [.borderless, .nonactivatingPanel]` (PA:53), `backing: .buffered`, `defer: false`.
- `level = .modalPanel` (PA:57).
- `collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .transient, .ignoresCycle]` (PA:58).
- `isOpaque = false`, `backgroundColor = .clear`, `hasShadow = true`, `hidesOnDeactivate = false`, `isReleasedWhenClosed = false`, `becomesKeyOnlyIfNeeded = false` (PA:59-64).
- `canBecomeKey` true, `canBecomeMain` false (PA:143-144). `isFloatingPanel`, `isMovableByWindowBackground`, title settings: not set.
- `contentView = NSHostingView(rootView: PushToActView(state: state))` (PA:68-69).
- **Position** (PA:71-82): screen = first `NSScreen.screens` whose `frame` contains `NSEvent.mouseLocation`, else `NSScreen.main` (PA:132-135). With `frame = screen.visibleFrame` and AppKit's y-up axis:
  - `x = frame.midX - size.width / 2`
  - `y = frame.midY - size.height / 2 + frame.height * 0.12` (12 % of the visible height **above** centre; in a y-down system subtract it)
  - `width = size.width`, `height = size.height`; `display: true`
  - The size is measured once at opening and not updated later (text changes in the hint row do not resize it).
- **Showing**: `makeKeyAndOrderFront(nil)` (PA:93), **no `NSApp.activate`**: the app that holds the selection stays frontmost while the panel has the keyboard. No screen: the panel keeps its 440 x 300 rect at 0,0.
- **Closing**: observer of `NSWindow.didResignKeyNotification` for the panel on the main queue calls `cancel()` (PA:83-91), so any click elsewhere cancels. `close()` (PA:118-130) removes the observer first, clears `onKeyDown`, `orderOut(nil)`, `panel.close()`, drops the state. `show()` starts with `close()` (PA:36), which does **not** call `onCancel`.
- `cancel()` PA:98-105: no-op when there is no panel; closes, then calls `onCancel`. Caller's onCancel (NL:1963-1971): restores the caret of a whole-field selection, and reactivates the target app with `.activateAllWindows` if it is no longer frontmost.
- `run()` PA:107-116: when `!choice.canRun` → `NSSound.beep()` and stays open; else closes, then `onRun(choice)`.
- **Key handling**: `sendEvent` override (PA:146-151): every `.keyDown` goes first to `onKeyDown`; if it returns true the event is swallowed. Handler `handleKey` PA:185-208:

| Key | Action |
|---|---|
| keyCode 36 (Return), 76 (keypad Enter) | `run()` |
| keyCode 53 (Esc) | `cancel()` |
| any key with Command, Control or Option | not handled (returns false → `super.sendEvent`) |
| digits `1`, `2`, `3` (range `1...TranslationPolicy.allCases.count`) | `selectTranslation(allCases[digit-1])`: sets the direction and turns Translate on |
| `r` `t` `a` `f` `c` `w` | toggle Refine, Translate, Ask, Follow-up, Clipboard, Screenshot |
| `l` | next configured model: primary → alternative → alternative 2 → primary; beep if only one is configured |
| anything else (including Tab, Space, arrows) | `NSSound.beep()`, swallowed |

  Return/Enter/Esc are tested before the modifiers, so they work with any modifier. Key comes from `charactersIgnoringModifiers?.lowercased().first`; Shift is allowed. A Greek keyboard layout sends Greek letters, which are not mapped (they beep).
  Toggle logic: `SelectionHotkey.swift:198-216` (toggle), select/selectTranslation `:163-169`, `:221-224`; `canRun` = refine or translate or ask (`:172-174`).
- `isVisible` PA:22-24.
- Inputs (NL:1951-1961): `wholeFieldName` is `"whole field"`, `"terminal prompt"` or nil; `alternativeModel` / `alternative2Model` nil when provider or model is empty.

### 1.2 Popover

- Assistant model popover: MA:849-853 `.popover(isPresented: $showsModel, arrowEdge: .bottom)` on the header button. Content: `MeetingAssistantModelPicker` + `.padding(14)` + `.frame(width: 340)`. Default behaviour (closes on outside click) and system popover look. It does not close itself after "Use this model".

### 1.3 Sheet

- Channels and topics: VD:405-407 `.sheet(item: $channelsLibrary)` on the video digest view; content `VideoChannelsView`, fixed 600 x 620 (VD:551). Item `LibraryFolder` (VD:423-426), id = folder path. Closed by Done (`channelsLibrary = nil`). Opened only if `model.library()` is non-nil; otherwise the reason appears as `model.problem`.

### 1.4 Confirmation dialogs (`.confirmationDialog`, on macOS an alert attached to the window *(platform behaviour)*)

| Where | Title | Message | Buttons in code order |
|---|---|---|---|
| TW:407-423, `titleVisibility: .visible`, shown while `pendingDelete != nil` | attachment: `Delete this attachment from the meeting?` (TW:428); line: `Delete this line from the meeting?` (TW:430) | attachment: `Its copy in the meeting folder is deleted and it leaves the list of attachments. The original is not touched.` (TW:435); line: `It leaves the transcript and its files. The audio recording is not changed.` (TW:437) | `Delete` role destructive → `feed.delete(row)`, clears `pendingDelete`; `Cancel` role cancel → clears it |
| VD:387-397, `titleVisibility: .visible`, `presenting: deleting` | `Delete “<title>”?` (curly quotes) | `Its folder goes to the Trash with everything in it (<size>: audio, transcript, digest, full transcript, screenshots). untype studio no longer lists it.` | `Move to Trash` role destructive → `model.delete(entry)`; `Cancel` role cancel → nothing |

There is **no `NSAlert`** in any of the ten files.

### 1.5 Menus

- `Menu("Earlier conversations (N)")` VC:252-258, `.frame(maxWidth: 260)`: one button per saved conversation; choosing sets `model.reading`.
- `Menu("Documents (N)")` VC:261-267, `.frame(maxWidth: 200)`: one button per document; opens the file.
- Context menus:
  - attachment row TW:774-781: `Open`, `Show in Finder`
  - every transcript row TW:875-879: `Delete from the meeting` (destructive), only if `canDelete`. The attachment row sits inside this wrapper, so two context menus are nested there; the inner one (Open / Show in Finder) wins on the row's own area *(platform behaviour, verify)*.
  - video list row VD:377-384: `Talk about it…` (if `canTalk`), `Show in Finder`, `Delete…` (destructive, disabled while `model.running != nil && entry.stage != .done`)
  - channel row VD:560-562: `Open on YouTube`

### 1.6 Open panel

`NSOpenPanel` TW:617-633 (`chooseFiles`): `title = "Attach to the meeting"`, `prompt = "Attach"`, `allowsMultipleSelection = true`, `canChooseFiles = true`, `canChooseDirectories = true`. Nothing else set (no content types, message or directory). Shown with `panel.begin { }`: free-standing and non-blocking, not a sheet. On `.OK`: `feed.attachFiles(panel.urls)`; the attachment time is the moment of confirmation. No `NSSavePanel` anywhere.

### 1.7 User notifications (`UntypeUserNotifier.swift:10-48`)

- `UNUserNotificationCenter.current()`; content: `title`, `body`, `sound = .default` (lines 26-30). No subtitle, category, actions, attachments, badge or thread id.
- Request identifier `"untype.\(identifier)"`, `trigger: nil` (immediate) (line 33). The same identifier replaces the earlier banner.
- Available only when `Bundle.main.bundleIdentifier != nil` and the bundle path extension is `app` (18-20); otherwise a silent no-op.
- First post of each launch calls `requestAuthorization(options: [.alert, .sound])` and adds the request only if granted (38-43); later posts call `add` directly.
- **No `UNUserNotificationCenterDelegate` exists in the app**: a click on the banner only does the system default, and no banner is shown while untype is the active app *(platform behaviour)*.
- Callers:

| Line | Title | Body | Identifier |
|---|---|---|---|
| NL:1299-1303 | `untype can't transcribe` | `BalanceWarningPolicy.message(…)` (`Core/SonioxBalance.swift:145-152`) | `soniox_billing` |
| NL:2775 | `alert.title` | `alert.body` | `alert.key` |
| NL:3384 | `alert.title` (`Meeting recording stopped`) | `alert.body` | `alert.key` (`soniox_billing_meeting`) |

  Alert texts: `Core/ProviderAccountAlert.swift:23-81` and `:85-165`. NL:2775 and NL:3384 are throttled by `providerAlertThrottle`.

### 1.8 The other files

- `MeetingRecorder.swift`: no window, panel, alert or notification. Only the system permission prompt: `CGPreflightScreenCaptureAccess()` then `CGRequestScreenCaptureAccess()` and `throw MeetingError.screenRecordingPermission` (217-220). `SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)` at 1175; no `SCContentSharingPicker`.
- `MeetingCalendar.swift`: imports only Foundation and UntypeCore; no UI, no EventKit.
- `MeetingAttachments.swift`: no UI; reads the pasteboard (section 7).
- `WindowScreenshotCapture.swift`: no UI; the same system prompt (28-35), pasteboard write (81-94), single-window capture (section 7).

---

## 2. Views

### 2.1 `MeetingTranscriptFeed` (TW:61-303): what the view reads

`@MainActor ObservableObject`. Published: `lines` (63), `inProgress: [MeetingSide: String]` (65), `isRecording` (66), `meetingName` (68), `clearedBefore` (71), `paused: Set<MeetingSide>` (73), `attachments` (78), `meetingFolder` (80), `attachNote: String?` (85), `accountWarning: String?` (89); private published `clearedAttachments` (83), `removedLines` (100), `removedAttachments` (101).

Behaviour the views depend on:

- `rows(for:)` TW:175-187: lines of the channel in arrival order; each not-cleared, not-removed attachment goes **before** the first line whose `id >= attachment.position`; the rest go at the end. `position` = `lines.count` when attached (208). Attachments show on every channel, including Microphone and System.
- `lines(for:)` 287-289: drops the first `clearedBefore`, removes deleted ones, filters by side.
- `inProgressSides(for:)` 300-302: microphone (`.you`) first, then `.call`; only sides with words.
- `text(for:)` 293-297: `MeetingTranscriptFormat.englishLine` joined with `\n`. Attachments are not included.
- `attachmentCount` 81 = attachments − removed (cleared ones still count).
- `noteAttach` 207-218: `attachNote` disappears after **4 s** (`4_000_000_000` ns) unless a newer note replaced it.
- `clear()` 239-242: view-only. `begin()` 245-258 resets everything except `accountWarning`. `end()` 279-283 empties `inProgress` and `paused`.
- `setAccountWarning` 191-199 / `dismissAccountWarning` 201-204: a dismissed warning stays hidden until its text changes; nil resets that.
- `delete`, `cutAtLastSentenceEnd`, `attachClipboard`, `attachFiles`, `togglePause`: no-ops when `!isRecording`.
- `setInProgress` 271-277: trimmed; empty → nil; published only on change. `add` 265-269 clears `inProgress` of that side.
- `TranscriptionChannel` TW:6-26: `both` / `microphone` / `system`, titles `Both`, `Microphone`, `System`.
- Row ids: `line-<id>`, `attachment-<id>` (TW:49-54).

### 2.2 `UntypeTranscriptionView` (TW:344-735)

State: `@ObservedObject feed`; `openAssistant` closure; `@AppStorage("untype.transcriptionWindow.channel")` String, default `both` (351); `@AppStorage("untype.transcriptionWindow.follow")` Bool, default `true` (355); `@State copied` false (357), `dropTargeted` false (359), `pendingDelete: TranscriptionRow?` (361). Static `bottomID = "transcription-bottom"` (345).

**`body` TW:390-424**
```
VStack(spacing 0)  .frame(minWidth 500, minHeight 260)  .confirmationDialog (1.4)
  controls                 .padding(h 12, v 8)
  Divider
  if feed.accountWarning:  accountWarningBanner ; Divider
  transcript               (takes the remaining height)
  Divider
  status                   .padding(h 12, v 6)
```

**`accountWarningBanner(_:)` TW:367-388**
```
HStack(alignment firstTextBaseline, spacing 8)
  .padding(h 12) .padding(v 8) .frame(maxWidth inf, leading) .background(warnGold 0.14)
  Image exclamationmark.triangle.fill   fg warnGold, default body font
  Text(verbatim: warning)               .callout, fixedSize(h false, v true), selectable
  Spacer(minLength 8)
  Button [Image xmark]                  .borderless, help "Hide this warning"
```

**`controls` TW:440-523**
```
HStack(spacing 10)                       (default vertical centre)
  Picker segmented, labelsHidden, fixedSize  [Both | Microphone | System]
  if pausableSide != nil:  Button Label(Pause|Resume)     small, icon + text, tint accentAmber when paused
  Button Label "End the line at the last full stop"        small, icon only
  Button Label "Attach" paperclip                          small, icon + text
  Button Label "Attach a file" doc.badge.plus              small, icon only
  Spacer(minLength 8)
  Button Label "Ask" sparkles                              small, icon + text
  Button Label Copy|Copied                                 small, icon only
  Button Label "Clear" eraser                              small, icon only
  Toggle "Follow"                                          switch, small, fixedSize
```
`pausableSide` TW:709-715: Both → nil (no Pause button), Microphone → `.you`, System → `.call`.

**`transcript` TW:525-613**
```
ScrollViewReader
  ScrollView (vertical)   .background(NSColor.textBackgroundColor)
    LazyVStack(alignment leading, spacing 10)  .padding(12) .frame(maxWidth inf, leading)
      if no rows and no in-progress sides:
        Text(emptyText)   fg secondary, body font, frame(maxWidth inf, center), padding(top 40)
      ForEach(rows):
        TranscriptionDeletableRow(canDelete: feed.isRecording)
          .line       → row(time: HH:MM:SS, speaker: speakerLabel, side, text: segment.text, pending false)
          .attachment → TranscriptionAttachmentRow
      ForEach(in-progress sides):
        row(time "…", speaker "You"|"Call", side, text, pending true)     (not deletable)
      Color.clear .frame(height 1) .id(bottomID)
    .overlay if dropTargeted && feed.isRecording:
      RoundedRectangle(10, continuous)
        .strokeBorder(accentColor, lineWidth 2, dash [6, 4])
        .background(accentColor 0.08)          (a rectangle behind the outline, not clipped to its corners)
        .overlay(Label "Drop to attach to this moment of the meeting" paperclip
                   font 13 semibold, padding(h 12, v 8), background regularMaterial in Capsule)
        .padding(6)  .allowsHitTesting(false)
```
Note: a line shows `segment.text` (the original), while Copy uses `segment.english ?? segment.text`.

**`row(time:speaker:side:text:pending:)` TW:657-674**
```
VStack(alignment leading, spacing 2)
  HStack(spacing 6)
    Text(speaker)  11 semibold   fg: .you → accentAmber, .call → accentColor
    Text(time)     10 monospaced fg tertiary
  Text(text)       13, italic when pending, fg secondary when pending else primary,
                   selectable, frame(maxWidth inf, leading)
```

**`emptyText` TW:676-689**, first match wins:

1. recording and `clearedBefore > 0`: `Cleared. New text will appear here; the meeting's files keep everything.`
2. recording and the tab's side is paused: `The microphone is paused. Press Resume to capture it again.` / `The system audio is paused. …`
3. recording: Both → `Listening…`, else `Nothing from this side yet.`
4. not recording, no meeting name: `Start a meeting recording to see its transcript here.`
5. else `Nothing from this side in the last recording.`

**`status` TW:691-706**
```
HStack(spacing 6)
  Circle 7 x 7    recording & nothing paused → Color.red ; recording & paused → accentAmber ; else secondary 0.5
  Text(statusText)  11, secondary, lineLimit 1, truncation middle
  Spacer(minLength 6)
  Text("In sync" | "Out of sync")  11, fg secondary when follow else accentAmber
```

### 2.3 `TranscriptionAttachmentRow` (TW:739-850)

Inputs `attachment`, `url: URL?`. `@State image: NSImage?`, `text: String?`, `hovered`.
```
Button(plain) → open()      help "Open the attachment"; onHover; contextMenu; task(id: url){ load() }
  VStack(alignment leading, spacing 4)
    .padding(8) .frame(maxWidth inf, leading)
    .background(RoundedRectangle(8 continuous) fill secondary 0.08, hovered 0.16)
    .contentShape(RoundedRectangle(8 continuous))
    HStack(spacing 6)  fg secondary
      Image paperclip       11 semibold
      Text(title)           11 semibold
      Text(attachment.time) 10 monospaced, tertiary
    thumbnail
```
**`thumbnail` TW:787-820**
```
.image  (when loaded): Image resizable, aspect fit, frame(maxWidth 260, maxHeight 150, leading)
                       clip RoundedRectangle(4 continuous), overlay stroke secondary 0.3 (default line width 1)
.text   (when loaded): Text 12, primary, lineLimit 4, multiline leading
.file/.folder:         HStack(spacing 8)
                         Image(file icon) resizable 32 x 32 (when loaded)
                         Text(originalName ?? "") 12, primary, lineLimit 1, truncation middle
```
`load()` TW:837-849, runs on the main actor: image from the file; text = first **400** characters (UTF-8); file/folder = `NSWorkspace.shared.icon(forFile:)`. A nil url leaves the thumbnail empty.

### 2.4 `TranscriptionDeletableRow<Content>` (TW:853-881)

Inputs `canDelete`, `delete`, `content`; `@State hovered`.
```
content
  .overlay(topTrailing) if hovered && canDelete:
     Button(plain) fg secondary, help "Delete from the meeting"
       Image trash  11, padding 4, background regularMaterial in RoundedRectangle(5 continuous)
  .onHover
  .contextMenu if canDelete
```

### 2.5 `MeetingAssistantModel` (MA:349-689): what the views read

Published: `messages`, `streaming`, `isBusy`, `activity: String?`, `problem: String?`, `meetingName`, `isRecording`, `hasMeeting`, `modelLabel` (never shown by these views), `choice` (provider, model), `catalog`, `catalogProblem` (MA:351-366). `isAvailable` = the helper is bundled (389-391).

- `ask` 436-455: trims; adds the user message; `isBusy = true`, `activity = "Thinking…"`, `streaming = ""`.
- Events 552-614: `text` appends to (or replaces) `streaming` and sets `activity = nil`; `runEnd` turns the trimmed `streaming` into an assistant message, adds a note on failure, clears busy; `error` adds a note; `fatal` sets `problem`.
- `setMeeting` 397-414: another meeting empties the conversation. `start` 463-501, `stop` 457-459 (abort), `choose` 533-548 (saves, restarts the helper if it ran), `loadCatalog` 516-529 (once).
- Activity texts MA:680-688: `Reading the transcript…`, `Searching the transcript…`, `Looking at an attachment…`, `Looking at the meeting…`, `Working…`; plus `Thinking…`.
- Problem texts: `The assistant is not part of this build of untype.` (469), `The assistant's settings cannot be read: <error>` (476), `Choose the assistant's model first.` (481), `The assistant could not be started: <error>` (499), `The assistant's model could not be saved: <error>` (546), `The assistant stopped (status <n>). Ask again to restart it.` (659). Catalog: `The list of models could not be read: <error>` (526).
- Notes in the conversation: `Stopped.` or `The assistant could not answer: <failure>` (594), or the raw error message (605).

### 2.6 `MeetingAssistantModelPicker` (MA:736-805)

`@ObservedObject model`; `@State provider = ""`, `modelID = ""`. Also used in Settings → Meetings (comment MA:735).
```
VStack(alignment leading, spacing 8)
  if catalog:
    Picker "Provider"   default (pop-up) style: "Choose…"(tag "") + providers
    Picker "Model"      default (pop-up) style: "Choose…"(tag "") + models of the provider; disabled when provider ""
    HStack (default spacing)
      Button "Use this model"   default style; disabled: provider or model empty, or already current
      if choice: Text "Now: <provider> / <model>"  11 secondary
  else if catalogProblem:  Text 11 secondary
  else if isAvailable:     ProgressView small (spinner)
  else:                    Text "The assistant is not part of this build of untype."  11 secondary
```
`onAppear` 781-784: `loadCatalog()`, copy the current choice into the pickers. On `choice` change: copy again (785-787). On provider change: empties `modelID` unless the new provider has that model (788-792).

### 2.7 `UntypeAssistantView` (MA:807-1000)

`@ObservedObject model`; `@State draft = ""`, `showsModel = false`; `@FocusState inputFocused`. `bottomID = "assistant-bottom"` (808).

**`body` MA:815-828**
```
VStack(spacing 0) .frame(minWidth 380, minHeight 300) .onAppear{ inputFocused = true }
  header        .padding(h 12, v 8)
  Divider
  conversation
  Divider
  input         .padding(10)
```
**`header` MA:830-855**
```
HStack(spacing 6)
  Circle 7 x 7      recording → Color.red, else secondary 0.5
  Text(headerText)  11, secondary, lineLimit 1, truncation middle
  Spacer(minLength 6)
  Button Label(choice.model | "Choose a model", cpu)  font 11, controlSize small → popover (1.2)
```
**`conversation` MA:864-910**
```
ScrollViewReader > ScrollView  .background(NSColor.textBackgroundColor)
  LazyVStack(alignment leading, spacing 10) .padding(12) .frame(maxWidth inf, leading)
    if problem:
      notice(problem)
      if choice == nil && isAvailable:
        MeetingAssistantModelPicker .padding(10) .background(RoundedRectangle(8 continuous) fill secondary 0.08)
    else if messages empty && !isBusy:
      Text(emptyText)  secondary, body font, multiline center, frame(maxWidth inf, center), padding(top 40), padding(h 20)
    ForEach(messages): bubble(role, text)
    if streaming not empty: bubble(.assistant, streaming)
    if activity: HStack(spacing 6): ProgressView small ; Text(activity) 12 secondary
    Color.clear height 1 id bottomID
```
**`notice` MA:921-926**: `Label(text, exclamationmark.triangle)` font 12, fg accentAmber, frame(maxWidth inf, leading).

**`bubble` MA:928-952**
```
.user:       HStack(default spacing): Spacer(minLength 40) ;
             Text 13, selectable, padding(h 10, v 7), background RoundedRectangle(10 continuous) fill accentColor 0.18
.assistant:  Text(inline Markdown) 13, selectable, frame(maxWidth inf, leading), no background
.note:       Text 12, secondary, frame(maxWidth inf, leading), not selectable
```
`rendered` MA:956-959: `AttributedString(markdown:)` with `.inlineOnlyPreservingWhitespace`: only bold, italics, code, links; headings and lists stay as typed; falls back to plain text.

**`input` MA:961-990**
```
HStack(alignment bottom, spacing 8)
  TextField "Ask about the meeting"  axis vertical, lineLimit 1...6, plain, font 13
     padding(h 10, v 7), background RoundedRectangle(8 continuous) fill secondary 0.1, disabled when !hasMeeting
  if isBusy: Button(plain) Image stop.circle.fill 22      help "Stop the answer"
  else:      Button(plain) Image arrow.up.circle.fill 22  help "Ask (Return)", disabled when blank or !hasMeeting
```
The two round buttons have no explicit colour (default label colour of a plain button, dimmed when disabled). `send()` MA:992-999: ignored while busy; empties `draft`, then asks with the untrimmed text (`ask` trims).

**`emptyText` MA:912-919**: `Start a meeting recording, then ask about it here.` / recording: `Ask about the meeting while it goes on: what was said, what was decided, what an attachment shows.` / ended: `Ask about this meeting: what was said, what was decided, what an attachment shows.`

### 2.8 `PushToActView` (PA:211-348)

`@ObservedObject state: PushToActPanelState` (PA:155-181: published `choice`; constants `selectedText`, `wholeFieldName`, `primaryModel`, `alternativeModel`, `alternative2Model`). `static width = 440` (PA:212).
```
VStack(alignment leading, spacing 12)
  .padding(16) .frame(width 440) .background(regularMaterial)
  .clipShape(RoundedRectangle(cornerLarge 16 continuous))
  .overlay(RoundedRectangle(16 continuous) strokeBorder primary 0.12, lineWidth 1)

  HStack(alignment firstTextBaseline, default spacing)
    Text "Push-to-Act"         15 bold rounded
    Spacer
    Text (count text)          11 secondary
  Text(selectedText)           12 secondary, lineLimit 3, truncation tail, frame(maxWidth inf, leading),
                               padding 8, background RoundedRectangle(cornerSmall 6 continuous) fill primary 0.06
  section "Model"
    pill "Primary · <model>"
    pill "Alternative · <model>"     only when configured
    pill "Alternative 2 · <model>"   only when configured
    Text "No Alternative LLM configured"  11 secondary   only when neither is
  section "Operators"
    pills: Refine R | Translate T | Ask A | Follow-up F | Screenshot W | Clipboard C
  section "Translation"
    pills: "Greek ↔ English" 1 | "→ English" 2 | "→ Greek" 3     on = translate && policy matches
  Divider
  HStack(default spacing)
    Text hint   11; canRun → secondary, else warnGold
    Spacer
    Button "Cancel"
    Button "Run  ⏎"  borderedProminent, tint accentAmberStrong, disabled when !canRun   (two spaces before ⏎)
```
Hint texts PA:281: `L model · letters toggle · 1–3 translate to · Esc cancel` / `Turn on Refine, Translate or Ask`.
Window shadow: from the panel (`hasShadow = true`); no SwiftUI shadow.

**`section(_:content:)` PA:310-319**: VStack(leading, spacing 6): `Text(title.uppercased())` 10 semibold secondary; `FlowRow(spacing: 6)`.

**`pill(_:key:on:action:)` PA:321-347**
```
Button(plain, focusable false)
  HStack(spacing 5)  padding(h 9, v 4)
      fg:         on → black 0.85 ; off → primary
      background: Capsule(continuous) fill  on → accentAmber ; off → primary 0.06
      overlay:    Capsule(continuous) strokeBorder  on → clear ; off → primary 0.18 ; lineWidth 1
    if key: Text(key) 10 heavy rounded, opacity 0.7
    Text(title) 12, on → semibold, off → regular, lineLimit 1
```
The width of a pill changes when it is switched on (semibold), so a row can re-wrap; the panel's height does not follow.

### 2.9 `FlowRow: Layout` (PA:352-391), exact algorithm

`sizeThatFits`:
```
width = proposal.width ?? infinity;  x = y = rowHeight = maxX = 0
for each child:
  size = child.sizeThatFits(unspecified)            // ideal size
  if x > 0 and x + size.width > width: x = 0; y += rowHeight + spacing; rowHeight = 0
  x += size.width + spacing
  maxX = max(maxX, x - spacing)
  rowHeight = max(rowHeight, size.height)
return (proposal.width ?? maxX, y + rowHeight)
```
`placeSubviews`: the same loop from `bounds.minX / minY`, wrapping when `x > bounds.minX and x + size.width > bounds.maxX`; each child is placed with its **top-left** at (x, y) at its ideal size. Children of a row are top-aligned, never stretched; a child wider than the row stands alone and overflows (a long model name is not truncated). Row spacing = column spacing = 6.

### 2.10 `VideoTalkModel` (VC:9-180): what the view reads

Published: `entry`, `agentLibrary`, `earlier`, `reading`, `earlierDocuments`, `provider` (saved to `~/.tool-agents/untype/.env` on change), `conversation`, `problem`, `level: Float`, `removesEcho` (true), `results`, `contents`, `characters` (0 until loaded), `onDemand` (UserDefaults key `untype.videoTalk.onDemand`, VC:47-52). `title` VC:26 = `Video agent` or the entry's title. `isTalking` VC:61-64 = state connecting or listening. Conversation changes are forwarded (VC:154). `applySearch` VC:171-179 works only with a conversation. The text of `problem` can be `The choice could not be saved: <error>` (35) or `The agent cannot transcribe videos here.` (141).

`VideoConversation` (`Core/VideoConversation.swift:462-`): `state` idle / connecting / listening / ended(String?), `turns`, `notice`, `muted`, `onDemand`, `speaking`. `LiveVoiceProvider` titles (`Core/LiveVoice.swift:22-29`): `Gemini Live`, `OpenAI Realtime`, `Azure OpenAI Realtime`, `OpenAI GPT-Live`.

### 2.11 `VideoConversationView` (VC:182-296)

`@ObservedObject model`.
```
VStack(alignment leading, spacing 12) .padding(16) .frame(minWidth 520, minHeight 440)
  Text(model.title)  .headline, lineLimit 2
  HStack(spacing 12)
    Picker "Model"  frame(maxWidth 300), disabled while talking; "Choose…" only while provider is nil; 4 providers
    Spacer
    talking:  MuteToggle ; Button "End"
    else:     Button "Talk" (or "New conversation" when reading an earlier one), disabled when provider nil
  HStack(spacing 14)  font callout, help (section 3)
    Text "Web search:"  secondary
    number "results"            field width 44
    number "with content"       field width 44
    number "characters a page"  field width 72
    Spacer
  HStack(spacing 12)  font callout
    Toggle "Open the microphone only when I press Speak"   (default macOS style: checkbox)
    Spacer
    if talking && onDemand: SpeakButton
  A) reading an earlier conversation:
    HStack(default): Text "Conversation of <date> · <provider>" callout secondary ; Spacer ;
                     Button "Show in Finder" ; Button "Close" ; Button "Continue"
    VideoConversationTurnList(saved turns)
  B) else a conversation exists (also after it ended): VideoConversationTurns
  C) else: Text intro  callout secondary ; Spacer
  if !talking && not reading && (earlier or documents):
    HStack(default): Menu "Earlier conversations (N)" maxWidth 260 (if any) ; Menu "Documents (N)" maxWidth 200 (if any)
  if problem:
    HStack(alignment top, default spacing) .padding(8) .background(orange 0.1, RoundedRectangle 8)
      Image exclamationmark.triangle.fill orange ; Text callout selectable ; Spacer        (no close button)
```
Intro texts VC:242-244:
- agent: `Ask for the new videos of the channels you follow and of your topics, have one transcribed and talk about it, or ask to follow or mute a channel. Speak when it says “Listening”; you can talk over it to interrupt. Each minute is charged by the model's provider.`
- video: `The model gets this video's whole transcript and a web search. Speak when it says “Listening”; you can talk over it to interrupt. Each minute is charged by the model's provider.`

**`number(_:_:width:)` VC:285-295**: HStack(spacing 4): `TextField("", value:, format: .number.grouping(.never))` roundedBorder, given width, trailing aligned; `Text(label)`.

### 2.12 `SpeakButton` (VC:299-314)

`@ObservedObject conversation`. Button with Label `Speak (Space)` / `Send (Space)`, `.frame(minWidth: 130)`, borderedProminent, tint accentColor / red while speaking, disabled unless `state == .listening`.

### 2.13 `MuteToggle` (VC:316-326)

Toggle in `.button` style bound to `conversation.muted`, Label `Mute`.

### 2.14 `VideoConversationTurns` (VC:328-373)

Inputs `level: Float`, `removesEcho: Bool`; `@ObservedObject conversation`.
```
VStack(alignment leading, spacing 8)
  HStack(spacing 8)
    Circle 9 x 9       listening → green (muted → orange) ; connecting → yellow ; else secondary
    Text(status)       callout
    if listening && !muted: ProgressView(value: min(1, level * 1.6)) linear, frame(width 90)
    Spacer
  if !removesEcho && listening: Text "The loudspeaker's sound cannot be removed from the microphone here: use headphones."  caption orange
  if notice: Text  caption orange selectable
  VideoConversationTurnList(turns, modelName: provider title)
```
`status` VC:353-363: idle → empty; `Connecting…`; `Muted`; on demand: `Listening to you: press Send when done` / `Microphone closed: press Speak`; `Listening`; `Ended: <reason>` or `Ended. The conversation is saved in the video's folder.`
The status text ignores dictation (`dictating` also mutes the microphone).

### 2.15 `VideoConversationTurnList` (VC:376-414)
```
ScrollViewReader > ScrollView
  LazyVStack(alignment leading, spacing 8)
    ForEach(turns with non-empty text)  .id(turn.id)
      VStack(alignment leading, spacing 2) .padding(8) .frame(maxWidth inf, leading)
         .background(RoundedRectangle 8: user → accentColor 0.10 ; tool → secondary 0.04 ; model → secondary 0.08)
        Text(label)      caption secondary        "You" | model name | "Tool"
        Text(turn.text)  body primary (tool: caption secondary), selectable
```

### 2.16 `VideoDigestModel` (VD:9-262): what the view reads

Published: `address`, `language` ("" = as spoken), `docx`, `output` (.digest), `running: String?` (the address), `progress`, `waiting`, `problem`, `entries`. `languages` VD:10 = English, Greek, French, German, Spanish, Italian. `canStart` 141-143 = the address holds a YouTube video id. A 30 s timer refreshes the list (VD:120-129), not visual. Problem texts include `This is not a YouTube address.` (147), `untype is making another video now. Try again when it is done.` (82), `No language model is set for the digest.` (98, 216). A finished item asked for from the window opens its page in the browser (VD:240-245).
Progress texts set here: `Reading the captions` (85), `Starting` (210); others come from the pipeline.

`VideoDigestOutput` titles (`Core/VideoFullTranscript.swift:15-21`): `Digest`, `Full transcript`, `Both`. Entry stages (`Core/VideoDigestPipeline.swift:101-103`): started, transcribed, analyzed, screenshots, done. `transcriptOnly` (`Core/VideoTranscriptPage.swift:138-140`) = stage transcribed, no error, no digest page, no transcript page. `canTalk` = the segments file exists.

### 2.17 `VideoDigestView` (VD:264-420)

`@ObservedObject model`; `@State deleting: VideoDigestEntry?`, `channelsLibrary: LibraryFolder?`. `.onAppear` → `model.refresh()` (404).
```
VStack(alignment leading, spacing 12) .padding(16) .frame(minWidth 560, minHeight 420)
  HStack(default):   TextField "YouTube address" roundedBorder ; Button "Paste"
  HStack(spacing 16): Picker "Make" segmented, frame(maxWidth 360), label visible ; Spacer
  HStack(spacing 16)
    Picker "Language" pop-up, frame(maxWidth 280): "As spoken in the video" + 6 languages
    Toggle "Also a Word document"  (checkbox)
    Spacer
    Button "Digest" ("Transcribe" when output is Full transcript)   default action
  if running:
    HStack(spacing 8): ProgressView small ;
      VStack(leading, spacing 2): Text(running) callout, lineLimit 1, truncation middle ; Text(progress…) caption secondary
  if problem:
    HStack(alignment top, default) .padding(8) .background(orange 0.1, RoundedRectangle 8)
      Image exclamationmark.triangle.fill orange ; Text callout selectable ; Spacer ; Button xmark borderless → clears it
  Divider
  HStack(default): Text "Videos" headline ; Spacer ; Button "Channels…" ; Button Label "Agent" waveform.and.mic
  List(entries) .listStyle(.inset)
    HStack(default)
      VStack(leading, spacing 2)
        Text(title)         body, lineLimit 2
        Text(status)        caption, secondary (orange when error), lineLimit 2
      Spacer
      … row buttons (section 3)
  Text "Requests sent from the iPhone (untype → Videos → On my Mac) are done here while untype runs."  caption secondary
```
No empty state for the list.

### 2.18 `VideoChannelsView` (VD:429-577), the sheet

`@StateObject model: VideoChannelsModel` (`Core/VideoChannels.swift:332-`: `channels.following / muted / topics`, `problem`, `working`, `found`, `chosen`, `standing(_)`); `close`; `@State address`, `topic`, `text`, `fromText = false`.
```
VStack(alignment leading, spacing 12) .padding(16) .frame(width 600, height 620)
  HStack: Text "Channels and topics" headline ; Spacer ; Button "Done" (default action)
  HStack: TextField "A channel's address, its handle (@name) or the address of one of its videos" roundedBorder ;
          if working: ProgressView small ; Button "Follow"
  DisclosureGroup "From a text with YouTube links"  (closed at first)
    VStack(leading, spacing 8) .padding(top 4)
      TextEditor  callout, frame(height 90), overlay RoundedRectangle(6) stroke .quaternary (line width 1)
      HStack: Button "Paste" ; Button "Find the channels" ; Spacer ;
              Text "A newsletter, notes, a list of links: the channels of the videos in it are found." caption secondary
      if found:
        ScrollView .frame(maxHeight 180)
          VStack(leading, spacing 4) .frame(maxWidth inf, leading)
            ForEach: Toggle(checkbox) [ Text(name) + Text("  N in the text · already followed|· muted") caption secondary ]
                     disabled when already followed
        HStack: if any found: Button "All", Button "None"
                Button "Follow the N chosen"
                if none: Text "No channel could be read from it." caption secondary
                if unread > 0:  Text "N could not be read." caption orange
                if skipped > 0: Text "N videos beyond the first 40 were not looked at." caption orange
  if problem: Text callout orange selectable
  List .listStyle(.inset)
    Section "Following": if empty Text "No channel yet." secondary ; rows with "Mute", "Remove"
    Section "Muted":     if empty Text "No channel is muted." secondary ; rows with "Follow", "Unmute"
    Section "Topics":    rows HStack: Text(topic), Spacer, Button "Remove" ;
                         HStack: TextField "A topic to look for, as search terms" roundedBorder ; Button "Add"
  Text (footer) caption secondary
```
Footer VD:546: `The agent lists the new videos of the followed channels and what the web search finds for the topics, never those of a muted channel. You can also ask it to follow or mute the channel of a video. The lists are in the library, shared with the iPhone.`

**`row(_:buttons:)` VD:554-563**: HStack(default): `Text(channel.name)`, Spacer, buttons; context menu "Open on YouTube".

---

## 3. Controls

### 3.1 Transcription window

| Control | Lines | Style / size | Disabled when | Action | Help (exact) |
|---|---|---|---|---|---|
| Picker `Channel` | 442-450 | segmented, labelsHidden, fixedSize | never | sets the stored channel | `Show what the microphone heard, what the system played (the call), or both` |
| Button Pause / Resume | 453-463 | default, small; tint accentAmber when paused, else nil | not recording | `feed.togglePause(side)` | paused: `Resume capturing the microphone` (or `system audio`); running: `Pause capturing the microphone: nothing of it is transcribed or saved until you resume. The other side goes on.` |
| Button End the line at the last full stop | 465-473 | default, small, icon only | not recording | `feed.cutAtLastSentenceEnd()` | `End the lines being spoken at their last full stop: the sentences finished so far go into the transcript now (the assistant can read them), the words after them stay in progress. Asking the assistant does this by itself.` |
| Button Attach | 474-481 | default, small | not recording | `feed.attachClipboard()` | `Attach what the clipboard holds (text, a screenshot or other picture, copied files) to this moment of the meeting. It is saved in the meeting folder.` |
| Button Attach a file | 482-490 | default, small, icon only | not recording | open panel | `Choose files to attach to this moment of the meeting. Files can also be dropped on the transcript.` |
| Button Ask | 492-498 | default, small | never | `openAssistant()` | `Ask the meeting assistant about this meeting: it reads the transcript and the attachments` |
| Button Copy / Copied | 499-507 | default, small, icon only | no finished lines on the channel | copies text | `Copy what the window shows of the chosen side (<channel title>)` |
| Button Clear | 508-516 | default, small, icon only | `rows(for: .both)` empty | `feed.clear()` | `Empty this window. The recording goes on and nothing is removed from the meeting's files.` |
| Toggle Follow | 517-521 | switch, small, fixedSize | never | stored `follow` | `On: the window stays with the recording, the newest text in view. Off: it stays where you scrolled; new text is still added at the end.` |
| Button xmark (banner) | 376-382 | borderless | never | `dismissAccountWarning()` | `Hide this warning` |
| Row trash button | 863-871 | plain | shown only on hover while recording | asks for confirmation | `Delete from the meeting` |
| Attachment row | 747-773 | plain | never | opens the file | `Open the attachment` |

No keyboard shortcuts are defined in this view.

**Scrolling** TW:528-612 (`ScrollViewReader`, target `bottomID`, `anchor: .bottom`, no animation):
- `scrollToBottomIfFollowing` (only when `follow`) on change of `lines.count` (591), `attachments.count` (594), `inProgress` (597), `channelValue` (600), and on appear (609).
- Turning `follow` on jumps to the bottom at once (603-608).
- Scrolling by hand does **not** turn `follow` off: with follow on, the next new word pulls the view back to the bottom.

**Drop** TW:586-590: `.dropDestination(for: URL.self)` on the ScrollView: action `feed.attachFiles(urls)` (non-file URLs dropped; returns false when not recording or no file); `isTargeted` drives the overlay. No `.onDrag`.

**Text selection** on: banner text (374), every transcript text (671). Selection is per text, not across rows.

### 3.2 Meeting assistant

| Control | Lines | Configuration |
|---|---|---|
| Header model button | 841-853 | default, small; help `The model the assistant answers with`; toggles the popover |
| Picker Provider / Model | 744-756 | default pop-up; Model disabled while provider is empty |
| Button Use this model | 758-761 | default; disabled when provider or model is empty or the pair is the current one |
| TextField | 963-972 | plain, `axis: .vertical`, `lineLimit(1...6)`, `.focused($inputFocused)`, `.onSubmit(send)`, disabled when `!hasMeeting` |
| Stop button | 974-979 | plain; `model.stop`; help `Stop the answer` |
| Send button | 981-987 | plain; disabled when the draft is blank or no meeting; help `Ask (Return)` |

Return sends (onSubmit); there is no code for Shift-Return: a vertical-axis TextField takes Option-Return for a new line *(platform behaviour)*. While busy the field stays editable, Return does nothing and the draft is kept.

**Scrolling** 906-908: always to the bottom (`anchor: .bottom`, no animation, no follow switch) on change of `messages.count`, `streaming`, `activity`. No scroll on appear.

### 3.3 Push-to-Act

- Pills PA:321-347: plain, `.focusable(false)`.
- `Cancel` PA:285: default bordered, no `keyboardShortcut` (Esc is handled in `sendEvent`).
- `Run  ⏎` PA:286-289: `.borderedProminent`, `.tint(accentAmberStrong)`, disabled when `!canRun`; no `keyboardShortcut` (Return handled in `sendEvent`).
- No `.help` anywhere in this view.
- Clicking a Model pill calls `choice.select` (ignored if not configured); clicking a Translation pill calls `selectTranslation`, which also turns Translate on.

### 3.4 Video conversation

| Control | Lines | Configuration |
|---|---|---|
| Picker Model | 189-196 | default pop-up, optional tag; `Choose…` item only while nothing is chosen; disabled while talking |
| MuteToggle | 200, 320-324 | `.toggleStyle(.button)`; help `The model hears nothing while this is on` |
| Button End | 202 | default; `model.end()` |
| Button Talk / New conversation | 204-206 | `.keyboardShortcut(model.reading == nil ? .defaultAction : nil)`; disabled when no provider |
| Three number fields | 211-213, 285-295 | roundedBorder, trailing; `applySearch()` on submit and on every value change; row help: `How many results a search lists, for how many of the first ones the page content comes along, and the most characters of one page. Changes apply from the next search.` |
| Toggle Open the microphone only when I press Speak | 219-220 | default (checkbox); help `For a room where other people talk: the model hears nothing until you press Speak, and answers when you press it again.` |
| SpeakButton | 303-312 | `.keyboardShortcut(.space, modifiers: [])`, borderedProminent, tint red/accent, disabled unless listening |
| Show in Finder / Close / Continue | 231-236 | Continue: `.keyboardShortcut(.defaultAction)`, disabled when no provider, help `Go on with this conversation: the model is told what was said, and the new turns are added to it.` |
| Menu Earlier conversations | 252-258 | items: help `Read it; Continue goes on with it` |
| Menu Documents | 261-267 | help `Documents written from conversations; ask for one while talking (“write a document of what we said”)` |
| Level meter | 339 | `ProgressView(value:)` linear, width 90, range 0...1 |

**Scrolling** VC:399-403: on any change of `turns`, `scrollTo(last.id, anchor: .bottom)`, no animation, no follow switch. If the last turn has empty text its row does not exist and the call does nothing. A saved conversation opens at the top.

### 3.5 Video digest

| Control | Lines | Configuration |
|---|---|---|
| TextField YouTube address | 272-274 | roundedBorder; onSubmit → `startFromWindow` |
| Button Paste | 275-277 | replaces the address with the clipboard's text (empty if none) |
| Picker Make | 280-285 | segmented, maxWidth 360; help `Digest: what the video says and how. Full transcript: every word said, punctuated and in sections with notes.` |
| Picker Language | 289-293 | pop-up, maxWidth 280 |
| Toggle Also a Word document | 294 | checkbox |
| Button Digest / Transcribe | 296-298 | default action; disabled when `!canStart` |
| Button xmark | 314 | borderless |
| Button Channels… | 323-324 | help `The YouTube channels you follow, the muted ones and your topics` |
| Button Agent | 325-326 | help `Ask by voice for new videos of your channels and topics, have one transcribed and talk about it` |

Row buttons, in order (VD:335-375), all default style:

| Shown when | Label | Action | Help |
|---|---|---|---|
| `html != nil` | `Open` if there is no transcript page, else `Digest` | opens the digest page | none |
| `transcriptHTML != nil` | `Open` if there is no digest page, else `Transcript` | opens the transcript page | `The full transcript` |
| `transcriptOnly` | `Open` | writes and opens the plain transcript page | `The transcript as it was read, with the conversations about the video` |
| `canTalk` | icon waveform.and.mic | `model.talk(about:)` | `Talk about this video with a voice model that has its transcript and a web search` |
| `transcriptOnly && running == nil` | `+ Digest`, `+ Transcript` | `model.add(…)` | `Make the digest of this video`, `Make the full transcript of this video` |
| else `stage != .done && running == nil` | `Resume` | `model.resume` | none |
| else `stage == .done && running == nil`, no transcript page | `+ Transcript` | add | `Make the full transcript of this video` |
| else same, no digest page | `+ Digest` | add | `Make the digest of this video` |
| always | icon folder | show in Finder | `Show in Finder` |
| always | icon trash | asks for confirmation | `Delete this video (to the Trash)`; disabled while `running != nil && stage != .done` |

### 3.6 Channels sheet

- `Done` VD:442 default action. `Follow` 449: disabled when the address is blank (whitespace) or `working`; the field's onSubmit calls the same `follow()` and does not check that. `follow()` 565-571 empties the field only when `problem == nil`.
- TextEditor 453-456. `Paste` 458 replaces the text. `Find the channels` 459-460: disabled when the text is blank or `working`.
- Found toggles 471-478: bound to membership in `model.chosen`; disabled when `standing == .following`.
- `All` 486-488 chooses all except the already followed (includes muted); `None` 489. `Follow the N chosen` 491-498: disabled when none is chosen; on success clears the results and the text.
- `Mute` 515 help `Its videos are never listed again`; `Remove` 516, `Follow` 524, `Unmute` 525, topic `Remove` 534; `Add` 541 disabled when blank; `addTopic` 573-576 empties the field always.
- Default-action conflict: Return in a text field submits the field; `Done` is the default button *(platform behaviour decides which fires; verify)*.

---

## 4. SF Symbols

No symbol uses `imageScale`, `symbolRenderingMode` or `symbolVariant`. "inherit" = the font of the control or the default body (13 pt on macOS).

| Symbol | Lines | Font | Colour |
|---|---|---|---|
| `exclamationmark.triangle.fill` | TW:369 | inherit | warnGold |
| `exclamationmark.triangle.fill` | VC:273, VD:311 | inherit | `.orange` |
| `exclamationmark.triangle` | MA:922 (Label) | 12 | accentAmber |
| `xmark` | TW:379, VD:314 | inherit, borderless button | button default |
| `play.fill` / `pause.fill` | TW:456 (paused / running) | small control | button default, tint accentAmber when paused |
| `arrow.turn.down.left` | TW:468 | small control | default |
| `paperclip` | TW:477 (Attach) | small control | default |
| `paperclip` | TW:576 (drop hint) | 13 semibold | default |
| `paperclip` | TW:752 (attachment row) | 11 semibold | secondary |
| `doc.badge.plus` | TW:485 | small control | default |
| `sparkles` | TW:495 | small control | default |
| `checkmark` / `doc.on.doc` | TW:502 (copied / not) | small control | default |
| `eraser` | TW:511 | small control | default |
| `trash` | TW:864 | 11 | secondary |
| `trash` | VD:372 | inherit | button default |
| `cpu` | MA:844 | 11 | default |
| `stop.circle.fill` | MA:975 | 22 | plain button default |
| `arrow.up.circle.fill` | MA:982 | 22 | plain button default (dimmed when disabled) |
| `mic.fill` / `mic` | VC:306 (speaking / not) | callout (VC:226) | prominent button's text colour |
| `mic.slash.fill` / `mic.fill` | VC:321 (muted / not) | inherit | toggle default |
| `waveform.and.mic` | VD:325, VD:347 | inherit | button default |
| `folder` | VD:368 | inherit | button default |

No `NSImage(systemSymbolName:)`. The `⏎` in "Run  ⏎" and the arrows in the translation labels are text characters.

---

## 5. Animations

**There is none.** No `withAnimation`, `.animation`, `.transition`, `.contentTransition`, `.symbolEffect`, `repeatForever`, `TimelineView` or `NSAnimationContext` in any of the files (checked by grep and by reading). All state changes, scrolling, hover changes, the pop-up's opening and closing are immediate. What moves:

| What | Line | Timing |
|---|---|---|
| Indeterminate spinners (`ProgressView` small) | MA:773, MA:891, VD:302, VD:448 | system |
| Level meter | VC:339 | on each `level` update from the audio callback (VC:124-126); no smoothing |
| "Copied" checkmark goes back to the copy icon | TW:643-647 | after 1.5 s (`1_500_000_000` ns); not restarted by a second press |
| `attachNote` in the status line goes away | TW:212-217 | after 4 s, restarted by a newer note |
| List refresh timer (data only) | VD:124-127 | every 30 s, `.common` run loop mode |

System controls (switch, disclosure, popover, sheet, segmented picker) keep their own system animations.

---

## 6. Colours, materials, fonts

### 6.1 Colours

| Colour | Lines |
|---|---|
| `.primary` | TW:670, 802, 815; PA:335; VC:389 |
| `primary` 0.06 | PA:237, 338 |
| `primary` 0.12 | PA:298 |
| `primary` 0.18 | PA:342 |
| `.secondary` | TW:533, 670, 698, 704, 760, 870; MA:765, 771, …+5 (778, 837, 877, 895, 949); PA:225, 230, 257, 283, 314; VC:210, 229, 246, 369, 386, 389; VD:305, 332, 400, 462, 476, 499, 512, 521, 548 |
| `secondary` 0.5 | TW:694; MA:833 |
| `secondary` 0.3 | TW:796 |
| `secondary` 0.16 (hover) / 0.08 | TW:767 |
| `secondary` 0.1 | MA:971 |
| `secondary` 0.08 | MA:873; VC:394 (model turn) |
| `secondary` 0.04 | VC:394 (tool turn) |
| `.tertiary` | TW:665, 758 |
| `.quaternary` | VD:456 |
| `Color.accentColor` (the system accent; no app override in these files) | TW:573, 662; VC:310 |
| `accentColor` 0.08 | TW:574 |
| `accentColor` 0.10 | VC:394 |
| `accentColor` 0.18 | MA:939 |
| `Color.red` | TW:694; MA:833; VC:310 |
| `Color.orange` | VC:273, 344, 347, 367; VD:311, 332, 500, 501, 508 |
| `orange` 0.1 | VC:278; VD:317 |
| `Color.green` | VC:367 |
| `Color.yellow` | VC:368 |
| `black` 0.85 | PA:335 |
| `Color.clear` | TW:562; MA:898; PA:342 |
| `NSColor.textBackgroundColor` | TW:569; MA:905 |
| `NSColor.clear` (panel background) | PA:60 |
| `accentAmber` | TW:459, 662, 694, 704; MA:924; PA:338 |
| `accentAmberStrong` | PA:288 |
| `warnGold` | TW:370; PA:283 |
| `warnGold` 0.14 | TW:387 |

No explicit `Color(red:green:blue:)` in these files. Everywhere else the background is the default window background.

### 6.2 Materials

| Material | Lines |
|---|---|
| `.regularMaterial` | PA:294 (the whole pop-up, on a clear panel); TW:580 (capsule of the drop hint); TW:867 (trash button, radius 5) |

No `NSVisualEffectView`, no `.thinMaterial` or `.ultraThinMaterial`.

### 6.3 Fonts

| Font | Lines |
|---|---|
| system 10 semibold | PA:313 |
| system 10 heavy rounded | PA:326 |
| system 10 monospaced | TW:664, 757 |
| system 11 | TW:697, 703, 865; MA:764, 770, 777, 836, 845; PA:224, 256, 282 |
| system 11 semibold | TW:661, 753, 755 |
| system 12 | TW:801, 814; MA:894, 923, 948; PA:229, 330 (off) |
| system 12 semibold | PA:330 (on) |
| system 13 | TW:668 (italic when pending, 669); MA:935, 943, 965 |
| system 13 semibold | TW:577 |
| system 15 bold rounded | PA:220 |
| system 22 (symbols) | MA:976, 983 |
| `.headline` | VC:187; VD:321, 440 |
| `.body` | VC:388; default for all unstyled text |
| `.callout` | TW:372; VC:216, 226, 229, 245, 274, 337; VD:304, 312, 454, 508 |
| `.caption` | VC:344, 347, 386, 388 (tool); VD:305, 332, 399, 462, 476, 499, 500, 501, 547 |

macOS text styles *(platform values)*: headline 13 bold, body 13, callout 12, caption 10.

---

## 7. AppKit and system pieces

| Piece | Lines | Configuration |
|---|---|---|
| NSOpenPanel | TW:618-632 | see 1.6 |
| NSSavePanel, NSAlert, NSSharingService, ShareLink, QuickLook, AVPlayer, WKWebView, NSViewRepresentable, NSCursor, NSEvent monitors | none | |
| NSHostingView | TW:335; MA:725; PA:68; VC:461; VD:605 | as `contentView` |
| NSPasteboard write | TW:641-642 | `clearContents()`, `setString(_, forType: .string)` |
| NSPasteboard write | `WindowScreenshotCapture.swift:87-91` | `clearContents()`, PNG data as `.png`, TIFF as `.tiff` |
| NSPasteboard read | VD:276, VD:458 | `string(forType: .string) ?? ""` |
| NSPasteboard read (Attach) | `MeetingAttachments.swift:100-115` | files first (`NSURL`, `urlReadingFileURLsOnly: true`, existing ones only) and then nothing else; else the picture in the order `.png`, `.tiff`, `public.jpeg`, `public.heic`, `com.compuserve.gif`, `com.microsoft.bmp` (91-98), converted to PNG; plus the text if not blank |
| NSWorkspace.open | TW:833; VC:133, 263; VD:180, 243, 336, 339, 561 | default app. VC:133: a document written during a conversation opens by itself. VD:243: a finished page opens by itself |
| NSWorkspace.activateFileViewerSelecting | TW:778; VC:231; VD:367, 381 | one item |
| NSWorkspace.icon(forFile:) | TW:847 | shown at 32 x 32 |
| NSImage(contentsOf:) | TW:843 | full image loaded on the main actor |
| NSSound.beep | PA:109, 205 | |
| NSEvent | PA:133 (`mouseLocation`), PA:146-151 (`sendEvent`), PA:185-208 | |
| NotificationCenter | PA:83-91 | `didResignKeyNotification` |
| Drop | TW:586-590 | `dropDestination(for: URL.self)` |
| `.onHover` | TW:772, 874 | |
| Keyboard shortcuts | VC:205, 234 (default action), 309 (Space, no modifiers); VD:297, 442 (default action) | |
| Focus | MA:813, 827, 967 (field focused on appear, first showing only); PA:346 `.focusable(false)` | |
| Accessibility labels | none explicit | icon-only buttons built with `Label` keep their title as label (TW:468, 485, 502, 511); buttons with a bare `Image` (TW:379, 864; MA:975, 982; VD:314, 347, 368, 372) have none |
| Dark / light | no `preferredColorScheme`, `colorScheme` or `NSAppearance` in these files | the main window (NL:3746) and the menu-bar panel (`UntypeMenuBarPanel.swift:88`) apply the app's Appearance setting; these five windows always follow the system |
| UserDefaults / AppStorage | TW:351, 355; VC:47-49 | keys `untype.transcriptionWindow.channel`, `untype.transcriptionWindow.follow`, `untype.videoTalk.onDemand`, plus AppKit's `NSWindow Frame <autosave name>` |
| User notifications | `UntypeUserNotifier.swift` | see 1.7 |
| Screen capture | `WindowScreenshotCapture.swift:25-76` | front normal window of the pid (layer 0, at least 50 x 50, 98-117); longest side 1568 px, never enlarged; `showsCursor = false`; `ignoreShadowsSingleWindow = true`; PNG |
| Trash | `Core/VideoDigestLibrary.swift:163` | `FileManager.trashItem` |
| Tooltips | all in section 3 | |

---

## 8. Strings built by formatting

The separator ` · ` is space, U+00B7, space. `…` is U+2026. Quotes `“ ”` are curly.

### Transcription window

| Lines | Format |
|---|---|
| TW:721-734 status | `attachNote` when there is one, else: recording with a pause `Recording · <microphone>[ and <system audio>] paused<attached> · <meetingName>`; recording `Recording<attached> · <meetingName>`; not recording: `Not recording` when there is no name, else `Ended<attached> · <meetingName>`. `<attached>` = `` or ` · N attached` |
| TW:542, `Core/MeetingTranscript.swift:377-380` | time `%02d:%02d:%02d` (h, m, s from the meeting's start) |
| TW:543, `Core/MeetingTranscript.swift:360-374` | speaker `You` / `Person <n>` / `Call` / `Speaker <n>` (prefix `spk:` removed) |
| TW:555-556 | in progress: time `…`, speaker `You` or `Call` |
| TW:293-297, `Core/MeetingTranscript.swift:389-391` | copied line `[HH:MM:SS] <speaker>: <english ?? text>`, joined by newline |
| TW:462-463, 507 | help texts with the side's name or channel title |
| TW:682 | `The <side> is paused. Press Resume to capture it again.` |
| TW:824-827 | `Picture · <w>×<h>` (U+00D7), `Text · <n> characters`, `File`, `Folder` |

With an empty name while recording, the status ends in ` · ` (`Recording · `): the code does not guard it. Seen between `begin(meetingName: "")` and the folder being known.

`attachNote` texts (set in NL, shown in this status line and most also on the overlay):

- NL:3018-3020 `No sentence has ended yet: nothing to put in the transcript` / `Ended at the last full stop: <n> line[s] added`
- NL:3069 `Nothing to attach: the clipboard has no text, picture or file`
- NL:3086 `The line could not be deleted: the recording has ended`; NL:3098 `The attachment could not be deleted: the recording has ended`; NL:3101 `The attachment could not be deleted — see Events`
- NL:3129-3133 `Could not attach — see Events` / `Attached at <time>: <summary>` / `Attached at <time>: <summary> · <n> failed — see Events`
- `<summary>` (`MeetingAttachments.swift:258-267`): `text (<n> characters)`, `image (<w>×<h>)`, `file`, `folder`, joined by `, `

Banner: `Core/SonioxBalance.swift:145-152`.

### Assistant

| Lines | Format |
|---|---|
| MA:857-862 | `No meeting` / `Recording · <name>` / `Ended · <name>` |
| MA:844 | the model id, or `Choose a model` |
| MA:747 | `<name>` or `<name> (no API key)` |
| MA:753 | `<id>` when name equals id, else `<name> (<id>)` |
| MA:763 | `Now: <provider> / <model>` |

### Push-to-Act

| Lines | Format |
|---|---|
| PA:222-223 | `<n> characters selected` or `Nothing selected · <whole field or terminal prompt>, <n> characters` (always plural) |
| PA:241, 245, 250 | `Primary · <model>`, `Alternative · <model>`, `Alternative 2 · <model>` |
| PA:272 | key number `<index + 1>` |
| PA:302-308 | `Greek ↔ English`, `→ English`, `→ Greek` |
| PA:312 | section titles uppercased: `MODEL`, `OPERATORS`, `TRANSLATION` |

### Video windows

| Lines | Format |
|---|---|
| VC:229 | `Conversation of <date> · <provider title>`; date = `formatted(date: .abbreviated, time: .shortened)` in the user's locale (like `Dec 27, 2026 at 6:35 AM`) |
| VC:252, 261 | `Earlier conversations (<n>)`, `Documents (<n>)` |
| VC:254 | `<date> · <n> turns` (always plural; counts every turn, also empty ones and tool turns) |
| VC:263 | file name without extension |
| VC:287 | number without grouping separators |
| VC:361 | `Ended: <reason>` |
| VD:305 | `<progress>` + ` · <n> waiting` when n > 0 |
| VD:388 | `Delete “<title>”?` |
| VD:396 | `Its folder goes to the Trash with everything in it (<size>: audio, transcript, digest, full transcript, screenshots). untype studio no longer lists it.`; size by `ByteCountFormatter.string(fromByteCount:countStyle: .file)` |
| VD:410-419 row status | error: `Stopped: <error>`; transcript only: `Transcript, for talking about it · <date>`; done: `<date>`; else `<stage> · <date>` with the raw stage name (`started`, `transcribed`, `analyzed`, `screenshots`) |
| VD:475-476 | `<name>` + `  <n> in the text` (two leading spaces) + ` · already followed` / ` · muted` |
| VD:491 | `Follow the <n> chosen` |
| VD:500-501 | `<n> could not be read.`; `<n> videos beyond the first 40 were not looked at.` (40 = `YouTubeChannels.videoLimit`, `Core/VideoChannels.swift:241`) |
| VD:561 | `https://www.youtube.com/channel/<id>` |
