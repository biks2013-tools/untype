# Part C: Settings window, Prompts pane, menu-bar icon and dropdown, update window

Source folder: `Sources/UntypeMac/` of https://github.com/BikS2013-tools-history/untype-s. Abbreviations used for `file:line`:

| Abbr. | File |
|---|---|
| `S:` | `UntypeSettingsWindow.swift` (1432 lines) |
| `P:` | `UntypePromptSettingsView.swift` (259) |
| `C:` | `UntypeMenuBarController.swift` (163) |
| `M:` | `UntypeMenuBarPanel.swift` (472) |
| `X:` | `PaneScrollMemory.swift` (141) |
| `U:` | `UntypeUpdater.swift` (694; UI from 548) |
| `L:` | `NativeUntypeUILauncher.swift` (context only, not part C) |
| `DS:` | `UntypeDesignSystem.swift` (shared components, not part C) |

Conventions: "system default" means the code gives no value (SwiftUI/AppKit decides); it is never a number from the code. Long texts are referred to as `[text S:436]`; Appendix A has every one verbatim, by line. `model` is `UntypeUIModel`, `settings` is `model.settings`.

---

## 1. Windows, panels, popovers, sheets, menus, alerts, file dialogs

### 1.1 Settings window: `UntypeSettingsWindowController` (S:8-61, delegate S:1420-1432)

- Created lazily by `makeWindow()` (S:30-60), kept and reused. Class: plain `NSWindow` (S:31), one instance.
- `contentRect` (0, 0, **860 x 640**) S:32; `backing: .buffered`, `defer: false` S:34-35.
- Style mask: `[.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView]` S:33.
- `title = "untype Settings"` S:39; `titleVisibility = .hidden` S:40; `titlebarAppearsTransparent = true` S:41. No toolbar.
- `contentMinSize` **760 x 520** S:42 (the root view repeats `minWidth: 760, minHeight: 520`, S:263). No max size.
- `isReleasedWhenClosed = false` S:43. `delegate = self` S:44.
- Not set, so AppKit defaults: `level` (normal), `isOpaque`, `backgroundColor`, `hasShadow`, `isMovableByWindowBackground`, `hidesOnDeactivate`, tabbing.
- Content view: `UntypeOpaqueHostingView(rootView: UntypeSettingsView(model:, scrollMemory:))` S:45, `sizingOptions = []` S:53, `window.contentView = hostingView` S:54.
- Position: `setFrameUsingName("untype.settingsWindow.v2")`; if it returns false `window.center()` S:55-57; then `setFrameAutosaveName("untype.settingsWindow.v2")` S:58 (name S:10).
- Show: `show(tab: String?)` S:21-28. A non-nil tab sets `model.settingsTab` first (S:22-24); then `window.showOnActiveDesktop()` S:27.
- `NSWindow.showOnActiveDesktop()` (C:151-163), in this order: `collectionBehavior.insert(.moveToActiveSpace)` C:159; `NSApp.activate(ignoringOtherApps: true)` C:160; `makeKeyAndOrderFront(nil)` C:161. So showing it **activates the app** and takes the keyboard.
- Delegate: `windowWillClose` S:1427-1431: `scrollMemory.reset()`; `UntypePaneScrollMemory.Coordinator.scrollToTop(in: window?.contentView)`; `model.settingsTab = "general"`. So a closed window always reopens at General, each pane at the top, unless opened with a tab.
- Appearance: `window.appearance` is set by `UntypeWindowAppearance` (S:264, S:71-105), see 7.
- Callers: `show(tab: nil)` from the dropdown and the right-click menu (L:117-122), from the app menu `Settings… ⌘,` (L:213-215); `show(tab:)` from `model.showSettingsWindow` (L:127-129).

### 1.2 Sheets on the Settings window

| Lines | Trigger | Content | Dismissal |
|---|---|---|---|
| S:274-278 | `.sheet(isPresented: $showCredentialsEditor)`; set true by "Edit Keys…" S:1230-1232 | `UntypeCredentialsEditorView(model:)` (defined L:6030) | its closure sets the flag to false S:276 |
| S:279-283 | `.sheet(isPresented: $showOnboarding)`; set true by "Open Permission Setup…" S:1210-1213, after `model.refreshCredentials()` | `UntypeOnboardingView(model:)` (defined L:6200) | its closure sets the flag to false S:281 |

No sheet size is given here; it comes from the presented views.

### 1.3 File dialog: meeting folder (S:399-413)

`NSOpenPanel()`, run with `runModal()` (app-modal, not a sheet) S:407. `canChooseDirectories = true`, `canChooseFiles = false`, `canCreateDirectories = true`, `allowsMultipleSelection = false` S:401-404; `directoryURL = settings.meeting.folderURL` S:405; `prompt = "Use Folder"` S:406. No title or message. On `.OK`: `meeting.folder = url.path`, `model.setMeetingPreferences(meeting)` S:410-412. Opened by "Choose…" S:611.

### 1.4 Status item (C:20, C:37-45, C:74-80)

- `NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)` C:37. Image only, no title.
- Button: `target = self`, `action = #selector(statusItemClicked(_:))`, `sendAction(on: [.leftMouseUp, .rightMouseUp])`, `toolTip = "untype"` C:39-44.
- Image, `setRecording(_:)` C:74-80: recording `"waveform.badge.mic"`, otherwise `"waveform"`; accessibility description `"untype, recording"` / `"untype"`; falls back to `"waveform"` if the symbol is missing; `isTemplate = true`. No symbol configuration (size/weight are the system's), no tint, no animation: a plain image swap.
- `setRecording(false)` at init C:45; then driven by `model.$captureState` mapped to `== "recording"`, `removeDuplicates`, on the main run loop (L:180-186). "listening" (manual session) and meeting recording do **not** change the icon.
- Click, `statusItemClicked` C:93-106:
  - right mouse up, or any click with Control held: `showMenu()` C:95-98.
  - left click, popover shown: `popover.performClose(nil)` C:99-100.
  - left click, popover hidden: `NSApp.activate(ignoringOtherApps: true)` C:102; `popover.show(relativeTo: sender.bounds, of: sender, preferredEdge: .minY)` C:103 (opens below the icon); `popover.contentViewController?.view.window?.makeKey()` C:104.

### 1.5 Dropdown popover (C:21, C:52-63)

- `NSPopover()`; `behavior = .transient` C:52; `animates = true` C:53; `delegate = self` C:54.
- Content: `NSHostingController(rootView: UntypeMenuBarPanel(...))` with `sizingOptions = .preferredContentSize` C:61-63. Width is **320** (M:87); height follows the content, so the popover resizes when rows appear or the tab changes. `contentSize` is not set.
- Appearance: no `popover.appearance`; the panel uses `.preferredColorScheme` (M:88, M:412-418).
- Closures passed: `openHistory` = `choose { $0.openTab("history") }` C:57; `openSettings` = `choose { $0.openSettings() }` C:58; `quit` = `NSApp.terminate(nil)` C:59.
- `choose` C:110-113 opens the destination **first**, then `popover.performClose(nil)`, so that `popoverDidClose` sees a visible window. Only History and Settings go through `choose`; the other rows (Transcription window, Meeting assistant, Video digest, New conversation, update row) do not close the popover in code (it is transient, so it closes when another window takes over).
- `popoverDidClose` C:118-123: if `NSApp.isActive` and there is no window with `isVisible && styleMask.contains(.titled)`, `NSApp.hide(nil)` (gives the focus back to the previous app).

### 1.6 Right-click menu (C:125-140)

`NSMenu()` built at every click; shown by setting `statusItem.menu = menu`, `button?.performClick(nil)`, then `statusItem.menu = nil` C:131-133. Items in order:

| Title | Key equivalent (⌘) | Action | Line |
|---|---|---|---|
| `History` | `2` | `openTab("history")` | C:127, 142-144 |
| `Settings…` | `,` | `openSettings()` | C:128, 146-148 |
| separator | | | C:129 |
| `Quit untype` | `q` | `NSApplication.terminate(_:)`, no target (responder chain) | C:130 |

Items have no images. The first two have `target = self` (C:138).

### 1.7 Main window handling by the menu-bar controller (C:15-17, C:47-50, C:66-91)

The window itself is created in L:99-112; here only:
- frame autosave name `"untype.detachedWindow"` C:17: `setFrameUsingName`, else `center()`, then `setFrameAutosaveName` C:47-50.
- UserDefaults key `"untype.windowDetached"` C:16: true in `showWindow()` C:83, false in `handleCloseRequest()` C:89.
- `presentAtLaunch(needsSetup:)` C:68-72 shows the window if the key is true or setup is needed.
- `showWindow()` uses `showOnActiveDesktop()` C:84; `handleCloseRequest()` does `window.orderOut(nil)` C:90 (called from `windowShouldClose`, which returns false, L:249-255).

### 1.8 Update window: `UntypeUpdateWindowController` (U:549-584)

- Plain `NSWindow`, lazily made and reused. `contentRect` (0, 0, **460 x 420**) U:572; style mask `[.titled, .closable]` U:573; `.buffered`, `defer: false`.
- `title = "untype update"` U:577 (visible, ordinary titlebar); `isReleasedWhenClosed = false` U:578; `level = .floating` U:579.
- Content: `NSHostingView(rootView: UntypeUpdateView(model:, close:))` U:580 with **default** sizing options; then `window.center()` U:581. The view has a fixed width of 460 and no height (U:632), so the real height follows the content rather than 420 (inference from the default hosting-view sizing, not stated in code).
- No autosave name, no min/max size, no delegate; not resizable.
- `show()` U:558-564: `collectionBehavior.insert(.moveToActiveSpace)` U:562; `orderFrontRegardless()` U:563. **Does not activate the app and does not become key**: "In front, without taking the keyboard from the app in use." Centred only when made; a reopened window stays where the user left it.
- `close()` U:566-568 calls `window?.close()`.
- Appearance: nothing applies the untype theme here, so it follows the system even when Settings → Theme is Light or Dark.
- Shown by `model.updater.showOffer` (L:140-142).

### 1.9 Not present in these files

No `NSPanel`, `NSAlert`, `NSSavePanel`, SwiftUI `.popover`, `.alert`, `.confirmationDialog`, `.fileImporter`, `Menu {}`, or `.contextMenu`.

---

## 2. Views

### 2.1 `UntypeSettingsPane` (S:136-226)

Order of `allCases` equals the sidebar order. `formPanes` S:150 = all but `.prompts`.

| # | Case (raw value) | Title S:153-165 | Symbol S:167-179 | Tile colour S:181-193 | Summary S:196-208 | Locks S:211-216 |
|---|---|---|---|---|---|---|
| 1 | `general` | General | `gearshape.fill` | `.gray` | Appearance, the dictation overlay and the state of the session | no |
| 2 | `push-to-talk` | Push-to-Talk | `mic.fill` | `.red` | The hotkey you hold or tap to dictate | yes |
| 3 | `push-to-act` | Push-to-Act | `wand.and.stars` | `.purple` | The hotkey that works on the text you selected | yes |
| 4 | `meetings` | Meetings | `person.2.wave.2.fill` | `.pink` | Recording both sides of a call: transcript, audio, files and calendar | no |
| 5 | `speech` | Speech | `waveform` | `.blue` | The speech recogniser and how what you say is understood | yes |
| 6 | `operators` | Operators | `switch.2` | `.orange` | What happens to the dictated text and where it goes | yes |
| 7 | `models` | Language Models | `brain` | `.indigo` | The models behind Refine, Translate and Ask | yes |
| 8 | `prompts` | Prompts | `text.bubble.fill` | `.teal` | The instructions the language model gets | no |
| 9 | `permissions` | Permissions & Keys | `lock.shield.fill` | `.green` | What macOS lets untype do, and the provider keys | no |

Sidebar groups S:220-225: `[general]`, `[push-to-talk, push-to-act, meetings]`, `[speech, operators, models, prompts]`, `[permissions]`.

### 2.2 `UntypeSettingsView` (S:229-1419)

State: `@ObservedObject model: UntypeUIModel` S:230; `@State showCredentialsEditor=false` S:231, `newDictionaryWord=""` S:232, `calendarCommandDraft=""` S:233, `showOnboarding=false` S:234, `screenRecordingGranted=false` S:245; `let scrollMemory` S:237. Constants: `sidebarWidth` **215** S:247, `headerHeight` **52** S:248. `pane` = `UntypeSettingsPane(rawValue: model.settingsTab) ?? .general` S:250-252.

```
body S:254-284
HStack(spacing 0)
  sidebar                       .frame(width 215)                       S:256-257
  Divider()                     .ignoresSafeArea()                      S:258-259   (full window height)
  detail                        .frame(maxWidth inf, maxHeight inf)     S:260-261
.frame(minWidth 760, minHeight 520)                                     S:263
.background(UntypeWindowAppearance(appearance: settings.appearance))    S:264
.onAppear refreshScreenRecordingGrant                                   S:265
.onChange(of: pane) -> refresh if opened is .meetings or .permissions   S:266-270
.onReceive(NSApplication.didBecomeActiveNotification) -> refresh        S:271-273
.sheet x2                                                               S:274-283
```

```
sidebar S:288-322
List(selection: pane <-> model.settingsTab)                             S:289-292
  ForEach groups -> Section (no header)                                 S:293-294
    Label
      title: Text(item.title)            default sidebar font           S:297
      icon:  Image(systemName: item.symbol)                             S:299
             .font(.system(size 11, weight .semibold)), white           S:300-301
             .frame(22 x 22)                                            S:302
             .background(item.color.gradient, RoundedRectangle(cornerRadius 5.5, .continuous))  S:303
    .tag(item)                                                          S:305
.listStyle(.sidebar)                                                    S:310
.scrollContentBackground(.hidden)                                       S:311
.safeAreaInset(edge .bottom, spacing 0)                                 S:312
  Text("untype \(UntypeAppVersion.current.label)")                      S:313
    .font(.caption) .secondary                                          S:314-315
    .frame(maxWidth inf, alignment .leading)                            S:316
    .padding(.horizontal 16) .padding(.vertical 10)                     S:317-318
    .help("The version and build of the untype that is running")        S:319
.background(.regularMaterial)                                           S:321
```
The list itself keeps the top safe area, so the first row starts below the traffic lights while the material runs to the top.

```
detail S:326-374
VStack(spacing 0)
  HStack(spacing 8)                      header                         S:328
    VStack(alignment .leading, spacing 1)                               S:329
      Text(pane.title)    .font(.system(size 15, weight .semibold))     S:330-331
      Text(pane.summary)  .font(.caption) .secondary lineLimit 1 truncation .tail   S:332-336
    Spacer(minLength 8)                                                 S:338
    if pane.locksWhileSessionActive && !model.canReshapeSession         S:339
      Label("Locked while a session is active", "lock.fill")            S:340
        .font(.caption) .secondary .fixedSize()  .help(...)             S:341-344
  .padding(.horizontal 20)  .frame(height 52)                           S:347-348
  Divider()                                                             S:349
  ZStack                                                                S:350
    UntypePromptSettingsView(model)      ALWAYS mounted                 S:358
      .opacity(prompts ? 1 : 0) .allowsHitTesting(prompts) .accessibilityHidden(!prompts)   S:359-361
    if pane != .prompts                                                 S:362
      Form { paneContent(for: pane) }    ONE form, one scroll view for all panes   S:363-365
        .formStyle(.grouped)                                            S:366
        .background(Color(nsColor: .windowBackgroundColor))             S:367
        .background(UntypePaneScrollMemory(pane:, memory:))             S:368
.background(Color(nsColor: .windowBackgroundColor))                     S:372
.ignoresSafeArea(.container, edges .top)                                S:373   (header starts at the very top of the window)
```

Disable flags: `sessionShapingDisabled` S:376-378 = `!model.canReshapeSession`. `operatorControlsDisabled` S:380-382 is **always false** (`protocolOperatorControlsEnabled = true` whatever the argument, `UntypeUISettings.swift:649-652`). `canReshapeSession` (L:592-594) = `!isRunning || (sessionOwner == .hotkey && captureState == "warm" && !hotkeyPressed)`.

`paneContent(for:)` S:385-397 switches to the pane builders below; `.prompts` gives `EmptyView()`.

In the pane trees: `Section "X"` = grouped-form section with a text header; `footer` = `caption(...)`. All rows are standard grouped-form rows (label left, control right). `LabeledContent` rows are written `LC "label": control`.

#### Row helpers

```
caption(text)      S:1259-1265  Text .font(.caption) .secondary .fixedSize(horizontal false, vertical true)
                                .frame(maxWidth inf, alignment .leading)
status(value,tone) S:1267-1274  HStack(spacing 6){ UntypeStatusDot(tone, size 7); Text lineLimit 1, truncation .middle }
mono(value)        S:1276-1283  Text .font(.system(size 12, design .monospaced)) .secondary lineLimit 1 truncation .middle textSelection enabled
permissionRow      S:1241-1255  LC label: HStack(spacing 8){ status(value,tone);
                                if tone == .warn  Button "Open System Settings" .controlSize(.small) -> NSWorkspace.open(deepLink) }
operatorRow        S:1040-1067  HStack(spacing 10)
                                  UntypeKbd(key)
                                  VStack(leading, spacing 1){ Text(label); Text(detail) .caption .secondary }
                                  Spacer(minLength 6)
                                  Picker "Lasts" labelsHidden .controlSize(.small) .fixedSize()  .help(S:1060)
                                      false "Until changed" | true "This turn"
                                      <-> settings.isPerTurn(key) / model.setOperatorPerTurn(key, _)
                                  Toggle(label) labelsHidden <-> settings.value(of: key) / model.update(UntypeUISettings.operatorPatch(key, _))
```

`binding(\.x)` (S:1340-1347) reads `settings.x` and writes `model.update(patch(...))`, one patch field per key (S:1349-1418).

#### General (S:417-475)

| Section | Row | Control | Bound to | Line |
|---|---|---|---|---|
| Appearance | Theme | `Picker` `.pickerStyle(.segmented)`: System `system`, Light `light`, Dark `dark` | `settings.appearance` / `model.updateLayout(appearance:)` | S:420-428 |
| Updates | (rows of `UntypeUpdateSettingsRows`, see 2.7) | | `model.updater` | S:432 |
| | footer | `[text S:436]` | | |
| Dictation overlay | Keep overlay visible | `Toggle` | `settings.overlayAlwaysVisible` / `updateLayout(overlayAlwaysVisible:)` | S:440-443 |
| | Position | HStack(8): Text `"Bottom centre"` (position nil) or `"Custom"`, `.secondary`; `Button("Reset")` disabled when nil, `model.resetOverlayPosition()` | `settings.overlayPosition` | S:444-453 |
| | footer | `[text S:457]` | | |
| Current session | State | `status(model.sessionState, tone: session(isRunning, hotkeyPressed))` | read only | S:461-463 |
| | Audio | `LabeledContent(_, value: model.audioStatus)` | read only | S:464 |
| | Speech | `mono("provider · model")` | read only | S:465-467 |
| | Languages | `mono(languages joined " · ")` | read only | S:468-470 |
| | Mode | `mono(settings.protocolMode)` (the raw value, e.g. `agent-protocol`) | read only | S:471-473 |

#### Push-to-Talk (S:701-748)

| Section | Row | Control | Bound to | Disabled | Line |
|---|---|---|---|---|---|
| (no header) | Enable push-to-talk | Toggle | `hotkeyEnabled` | session shaping | S:704 |
| | Hotkey | HStack(8): `TextField("Hotkey")` labelsHidden, `.roundedBorder`, `maxWidth 180`; `UntypeKbd(settings.hotkey)` | `hotkey` | session shaping | S:706-715 |
| | footer | `[text S:717]` | | | |
| Hands-free (after a tap) | I end the sentences | Toggle | `handsFree.userPunctuates` (`?? false`) / `setHandsFreePreferences` | | S:721 |
| | Full stop after a long pause | Toggle | `handsFree.periodAfterPause` (`?? false`) | when `!handsFree.leavesPunctuationToUser` | S:722-723 |
| | footer | `[text S:727]` | | | |
| (no header) | Quick Close | Toggle | `quickClose` | session shaping | S:731-732 |
| | footer | `[text S:734]` | | | |
| Test | Listener | value `hotkeyStatus` (S:1292-1300): `"Disabled"` when the hotkey is off; else `model.hotkeyMonitorStatus`; else (when that is `"disabled"`) `[text S:1299]` | read only | | S:738 |
| | Try it without the hotkey | Button `"Release Hotkey"` if `hotkeyPressed` else `"Press Hotkey"`; `stop/startHotkeySession(source: "ui-button")` | | when `!hotkeyEnabled` | S:739-746 |

There is no key recorder: the hotkey is typed as text.

#### Push-to-Act (S:752-770), one section without header, all of it disabled by session shaping (S:769)

| Row | Control | Bound to | Line |
|---|---|---|---|
| Enable Push-to-Act | Toggle | `selectionHotkeyEnabled` | S:755 |
| Hotkey | HStack(8): TextField `.roundedBorder`, `maxWidth 180`, labelsHidden; `UntypeKbd` | `selectionHotkey`; disabled when `!selectionHotkeyEnabled` | S:756-765 |
| footer | `selectionHotkeyCaption` S:1285-1290: `[text S:1287]` when `!hotkeyEnabled`, else `[text S:1289]` | | S:767 |

#### Meetings (S:505-686)

`meetingBinding(\.x)` (S:490-499) copies `settings.meeting`, changes one field, `model.setMeetingPreferences`.

| Section | Row | Control | Bound to | Line |
|---|---|---|---|---|
| Transcript | Language | Picker: English `en`, As spoken `original` | `meeting.language` | S:508-512 |
| | Transcription window | Button "Open" -> `model.showTranscriptionWindow?()` | | S:513-517 |
| | footer | `[text S:521]` | | |
| Assistant | `MeetingAssistantModelPicker(model: model.assistant)` (defined `MeetingAssistant.swift:736`; other part) | | | S:525 |
| | Assistant window | Button "Open" -> `model.showAssistantWindow?()` | | S:526-530 |
| | footer | `[text S:534]` | | |
| Audio | Save audio | Picker: Off `none`, Microphone and system audio `both`, Microphone only `microphone`, System audio only `system` | `meeting.audioSources`; nil shows `both` (S:501-503) | S:538-549 |
| | Audio files (only while Save audio is `both`) | Picker: Separate files `separate`, One mixed file `mixed` | `meeting.audioLayout ?? separate` | S:550-563 |
| | Remove speaker sound from the microphone | Toggle | `removesSpeakerSound` / `echoCancellation` (nil = false) | S:564-571 |
| | Only my voice in the microphone's transcript | Toggle; disabled when `voiceSample == nil && !keepsOnlyMyVoice` | `keepsOnlyMyVoice` / `onlyMyVoice` (nil = false) | S:572-580 |
| | footer | `[text S:584]` | | |
| Dictation during a meeting | Mute the microphone while dictating | Toggle | `mutesMicrophoneWhileDictating` / `muteWhileDictating` (nil = **true**) | S:588-595 |
| | footer | on `[text S:600]`, off `[text S:601]` | | S:599 |
| Files | Folder | HStack(8): Text(path, home as `~`) `.secondary` lineLimit 1 truncation `.middle`; Button "Choose…" -> 1.3; Button "Open" -> `model.openMeetingsFolder()` | `meeting.folder` | S:605-618 |
| | Also save the transcript to Apple Notes | Toggle | `savesToAppleNotes` / `appleNotes` (nil = false) | S:619-626 |
| | footer | `[text S:630]` | | |
| Ending | Stop after silence | HStack(8): Text `"Off"` when 0 else `"N min"`, `.secondary`; `Stepper` in **0...60**, step default 1, labelsHidden | `meeting.silenceMinutes` | S:634-641 |
| | footer | `[text S:645]` | | |
| Calendar | Calendar command | TextField, prompt `[text S:650]`; `onSubmit` -> `model.setCalendarCommand(draft)`; `onAppear` loads `meeting.calendarCommand ?? ""` | `calendarCommandDraft` | S:649-652 |
| | (buttons) | HStack (default spacing): Spacer; "Clear" (empties the draft, `setCalendarCommand("")`); "Use" (`setCalendarCommand(draft)`) | | S:653-663 |
| | Status (only if `calendarStatus` is not empty) | Text `.secondary` lineLimit 2 truncation `.tail` | `model.calendarStatus` | S:664-671 |
| | footer | `[text S:675]` | | |
| Permission | Screen & System Audio Recording | `permissionRow`: `"Granted"` tone `.ok` / `"Not granted"` tone `.warn` (shows the button), pane `.screenCapture` | `screenRecordingGranted` | S:678-685 |

Clear is disabled when `calendarCommandLine == nil && draft.isEmpty` (S:659); Use when the trimmed draft equals `calendarCommandLine ?? ""` (S:661-662).

#### Speech (S:795-983)

| Section | Row | Control | Bound to | Line |
|---|---|---|---|---|
| Speech recognition (whole section disabled by session shaping S:829) | Provider | Picker: Soniox `soniox`, ElevenLabs `elevenlabs`, Google `google` | `provider`; the model follows through `STTProvider.model(_:movingTo:)` S:1351-1360 | S:798-802 |
| | Model | HStack(8): TextField labelsHidden (default style, no width); Button "Latest" -> provider's default model; disabled when already it; `.help` S:811 | `model` | S:803-813 |
| | Languages | TextField, prompt `el, en`; get: joined `", "`; set: split on `,` | `languages` S:1302-1309 | S:814 |
| | Sample rate | HStack(8): Text `"N Hz"` `.secondary`; Stepper **8_000...48_000**, step **1_000**, labelsHidden | `sampleRate` S:1333-1338 | S:815-822 |
| | Endpoint detection | Toggle | `endpointDetection` | S:823 |
| | footer | by provider: `[text S:781]`, `[text S:783]`, `[text S:785]` | | S:827 |
| Soniox balance | Warn when the balance is low | Toggle | `balanceAlert.isOn` / `setBalanceAlertThreshold(on ? 5.0 : nil)` | S:832-837 |
| | Warn below (disabled when off S:859) | HStack(8): Text `$` `.secondary`; TextField "Amount", number format 0...2 fraction digits, labelsHidden, `.roundedBorder`, `maxWidth 90`; Button `"Checking…"`/`"Check now"` disabled while checking, `checkSonioxBalance(force: true)` | `thresholdUsd ?? 5.0`; written only if > 0 and changed | S:838-859 |
| | (balance text, if on and not empty) | Text `.callout` `.secondary` selectable | `model.balanceStatus` | S:860-865 |
| | footer | `[text S:869]` (contains the price, "0.12" today) | | |
| Dictionary | (add row) | HStack(8): TextField "New word" labelsHidden, prompt `A name, an abbreviation, a term`, onSubmit adds; Button "Add" disabled when blank | `newDictionaryWord`; cleared only when the add succeeds S:789-793 | S:873-879 |
| | one row per entry | tree below | `model.dictionary.entries` | S:880-926 |
| | (status, if not empty) | Text `.callout`, `.semibold` while teaching else `.regular`; `accentAmberStrong` while teaching else secondary | `model.dictionaryStatus` | S:927-931 |
| | footer | `[text S:935]` (`dictionaryTeachSeconds` = 4, L:1316) | | |
| Other voices | Only my voice | Toggle; disabled unless Soniox | `voiceFilter.isOn` / `.enabled` | S:939-947 |
| | My voice (disabled unless Soniox) | HStack(8): Text `"Learned (N.N s sample)"` / `"Not learned"` `.secondary`; Button `"Learn"` / `"Learn again"` disabled while `voiceLearnPending` | `model.voiceSample` / `learnVoiceLevel()` | S:948-956 |
| | (status, if not empty) | as the dictionary status, on `voiceLearnPending` | `model.voiceLearnStatus` | S:957-961 |
| | footer | `[text S:965]` (`voiceLearnSeconds` = 8, L:1478) | | |
| Protocol (disabled by session shaping S:982) | Mode | Picker (default style): Dictation `dictation`, Agent `agent-protocol`, Hybrid `hybrid` | `protocolMode` | S:969-973 |
| | Voice commands | Toggle | `voiceCommands` | S:974 |
| | footer | on `[text S:979]`, off `[text S:980]` | | S:978 |

```
dictionary entry S:881-925
VStack(alignment .leading, spacing 4)
  HStack(spacing 8)
    Text(entry.term) .fontWeight(.semibold) selectable                  S:883-885
    Spacer()
    Button "Teach" / "Listening…" (when dictionaryTeaching == term)     S:887-891
      disabled: dictionaryTeaching != nil || voiceLearnPending
    Button { Image "trash" } .buttonStyle(.borderless)                  S:892-899
      disabled: dictionaryTeaching != nil
  if !entry.heardAs.isEmpty
    HStack(spacing 6)                       (does not wrap)             S:902
      Text("Heard as") .caption .secondary
      ForEach heardAs: HStack(spacing 3)                                S:907
        Text(heard) .caption
        Button { Image "xmark.circle.fill" .font(.caption) } .borderless
      .padding(.horizontal 6) .padding(.vertical 2)                     S:919-920
      .background(Color.secondary.opacity(0.12), Capsule())             S:921
```

#### Operators (S:987-1036)

| Section | Rows (`operatorRow`: label, detail, key letter) | Line |
|---|---|---|
| Processing | Refine, "Clean up the dictated text", R; Translate, "Translate the text", T; Ask, "Treat the dictation as a request and insert the answer", A; Alternative LLM, "Refine, translate and Ask use the alternative model", L; footer `[text S:997]` | S:989-999 |
| Delivery | Clipboard, "Copy the result to the clipboard", C; Focused input, "Type the result where the cursor is", I | S:1001-1005 |
| Translation | Picker "Direction": Opposite `opposite`, To English `to-en`, To Greek `to-el` <-> `translationPolicy`; disabled by session shaping | S:1007-1014 |
| Experimental | Toggle "Experimental operators" <-> `experimentalOperators` | S:1017 |
| | only when on: Follow-up, "Ask continues the conversation", F; Selection, "Include the text selected in the active app", S; Screenshot, "Send the app's window; also copied to the clipboard", W; Window text, "Send the text of the app's window, also what is scrolled out of view", X | S:1019-1022 |
| | only when on: Picker "Selected text is": "Material — processed and replaced" `material`, "Context — reference only" `context` <-> `selectionRole` | S:1023-1026 |
| | footer on `[text S:1032]`, off `[text S:1033]` | S:1031 |

The per-operator toggles stay usable during a session (`operatorControlsDisabled` is always false) although the header says "Locked while a session is active".

#### Language Models (S:1071-1132)

| Section | Row | Control | Bound to | Line |
|---|---|---|---|---|
| Primary | Use a language model | Toggle | `llmEnabled` | S:1075 |
| | Provider | Picker, `providerOptions` | `llmProvider` | S:1076-1078 |
| | Model | TextField | `llmModel` | S:1079 |
| | Deployment in use (if `primaryDeploymentNote` is not nil) | `mono(note)` | read only | S:1082-1086 |
| | Connection | check row `.primary` | | S:1087 |
| | footer | `[text S:1091]` | | |
| Alternative | Provider | Picker: None `""` + `providerOptions` | `altLlmProvider` | S:1099-1102 |
| | Model | TextField | `altLlmModel` | S:1103 |
| | Connection (if a provider is set) | check row `.alternative` | | S:1106-1108 |
| | footer | `alternativeLLMCaption` S:1311-1320: `[text S:1314]`, `[text S:1317]`, `[text S:1319]` | | S:1112 |
| Alternative 2 (Push-to-Act) | Provider | Picker: None `""` + `providerOptions` | `alt2LlmProvider` | S:1117-1120 |
| | Model | TextField | `alt2LlmModel` | S:1121 |
| | Connection (if a provider is set) | check row `.alternative2` | | S:1124-1126 |
| | footer | `alternative2LLMCaption` S:1322-1331: `[text S:1325]`, `[text S:1328]`, `[text S:1330]` | | S:1130 |

- The toggle/picker/field groups are disabled by session shaping (S:1081, S:1105, S:1123); the check rows are not.
- `.task(id: "provider|model")` on the first section calls `refreshPrimaryDeploymentNote()` S:1093-1095.
- `providerOptions` S:1136-1142: raw names in the order `azure-openai`, `anthropic`, `azure-anthropic`, `google`, `deepseek` (the implemented ones, `UntypeCore/LLMFailureNotice.swift:28-46`), plus the current value when it is another one, shown as `"<name> (not available)"`.

```
languageModelCheckRow S:1144-1170
LC "Connection"
  HStack(spacing 8)
    if a check exists
      with outcome: status(summary, tone) .help(summary)    tone: works .ok, notConfigured .off, failed/notSetUp .warn  S:1172-1178
      running:      ProgressView .controlSize(.small); Text "Checking…" .secondary
    Button "Check"  disabled while running
if outcome has advice: caption(advice) as its own row       S:1167-1169
```

#### Permissions & Keys (S:1182-1239)

| Section | Row | Control | Line |
|---|---|---|---|
| macOS permissions | Microphone | `permissionRow(settings.microphoneStatus, toneMap.microphone, .microphone)` | S:1185-1190 |
| | `UntypeSettingsDeepLink.accessibilityPaneName` (macOS 27+: "Device Control and Data Access"; before: "Accessibility") | `permissionRow(settings.accessibilityStatus, toneMap.accessibility, .accessibility)` | S:1191-1196 |
| | Input Monitoring | `permissionRow(settings.inputStatus` ("Ready"/"Off"), tone `focusedInput ? .accent : .off`, `.inputMonitoring)`: never `.warn`, so never a button | S:1197-1202 |
| | Screen & System Audio Recording | `"Granted"` `.ok` / `"Not granted (meetings, Screenshot)"` `.off`: no button here, unlike the Meetings pane | S:1203-1208 |
| | Step-by-step guide | Button "Open Permission Setup…" -> 1.2 | S:1209-1214 |
| API keys | label = `settings.apiKeyName` (e.g. `SONIOX_API_KEY`) | `status(settings.apiKeyStatus, toneMap.credential)` | S:1220-1222 |
| | Source | `mono(settings.storageStatus)` | S:1223-1225 |
| | Expiry | `mono(settings.expiryStatus)` | S:1226-1228 |
| | Provider keys | Button "Edit Keys…" -> sheet | S:1229-1233 |
| | footer | `[text S:1237]` | |

### 2.3 `UntypePromptSettingsView` (P:11-259)

State: `@ObservedObject model` P:12; `@State selection` = first descriptor's name (`001-refinement-system.txt`) P:13; `saved`, `drafts` `[String: String]` P:15, P:17; `loadError`, `saveError`, `lastSavedName` P:18-20. `.onAppear(loadAll)` P:30; `.onChange(of: model.promptRevision)` -> `reloadFromDisk` P:31-33.

```
body P:22-34
HStack(spacing 0)
  fileList   .frame(width 230)                                          P:24-25
  Divider()                                                             P:26
  editor     .frame(maxWidth inf, maxHeight inf)                        P:27-28

fileList P:44-67
List(selection: $selection)  .listStyle(.inset)
  Section(group.rawValue) per group                                     P:46-47
    HStack(spacing 6)                                                   P:49
      Text(shortTitle) .font(.system(size 12)) lineLimit 1              P:50-52
      Spacer(minLength 4)
      if dirty: Circle fill accentAmber 6 x 6  .help("Unsaved changes") P:54-59
    .tag(file.name)

editor P:75-150
VStack(alignment .leading, spacing 10)  .padding(16)                    P:79, 149
  VStack(alignment .leading, spacing 4)                                 P:80
    Text(file.title)   .font(.system(size 15, weight .semibold))        P:81-82
    Text(file.summary) .font(.caption) .secondary                       P:83-85
    HStack(spacing 6)                                                   P:86
      Text(path, home as "~") .font(.system(size 11, monospaced)) .secondary selectable lineLimit 1 truncation .middle  P:87-92
      Button { Image "folder" } .borderless .help("Reveal in Finder")   P:93-99
  if placeholders not empty || !required || maxCharacters != nil || maxLines != nil    P:103
    HStack(spacing 6)
      ForEach placeholder: UntypeKbd(placeholder) .opacity(draft contains it ? 1 : 0.45)   P:105-108
      Text(constraintNote) .font(.caption) .secondary                   P:109-111
  TextEditor(draft)                                                     P:115
    .font(.system(size 12.5, design .monospaced))                       P:116
    .scrollContentBackground(.hidden)  .padding(6)                      P:117-118
    .background(Color(nsColor: .textBackgroundColor), RoundedRectangle(cornerRadius 6, .continuous))   P:119
    .overlay(RoundedRectangle(6, .continuous).strokeBorder(             P:120-123   (line width default 1)
        valid ? Color.primary.opacity(0.1) : warnGold.opacity(0.8)))
  HStack(spacing 8)  .controlSize(.small)                               P:125, 147
    statusText
    Spacer(minLength 8)
    Button "Reset to Default"   Button "Revert"   Button "Save"         P:128-145
```

`statusText` P:152-179, first match wins, all `.font(.caption)`:

| Condition | Content | Colour |
|---|---|---|
| `loadError` | Label `exclamationmark.triangle.fill` | warnGold |
| `saveError` | Label `exclamationmark.triangle.fill` | warnGold |
| validation problem | Label `exclamationmark.triangle` | warnGold |
| dirty | `"Unsaved changes · N characters"` | `.secondary` |
| just saved this file | Label `checkmark.circle.fill`, "Saved — the next push-to-talk turn uses it" | successGreen |
| otherwise | `"N characters · hot-reloaded on save"` | `.secondary` |

Behaviour: typing clears `saveError` and `lastSavedName` P:203-209; dirty = draft differs from saved P:213-215; load keeps unsaved edits P:229-231; disk changes refresh only clean files P:242-244; Save writes, updates `saved`, sets `lastSavedName` P:248-258. Edits survive a pane change because the view stays mounted.

List groups and files (from `UntypeCore/PromptFileStore.swift`; `shortTitle` = the part after " — "):

| Section header | Rows (short title, file) |
|---|---|
| Refinement | system prompt (001) |
| Translation | system prompt (002); user message template (003) |
| Refine + translate (one call) | system prompt (007); refinement instruction (008); translation instruction (009) |
| Ask (request to the model) | system prompt (010); request template (011); request template (answer in the target language) (012); conversation so far (Follow-up) (015) |
| Selected text | selected text (014); selection as context (013) |
| Screenshot | screenshot (017); screenshot as context (016) |
| Window text | window text (019); window text as context (018) |
| Transcription context | transcription context (004, optional, max 10000 characters); previous text (005, optional, max 50 characters); keyterms (006, optional, max 50 lines of 20 characters) |

### 2.4 `UntypeMenuBarPanel` (M:12-419)

State: `@ObservedObject model` M:13; closures `openHistory`, `openSettings`, `quit` M:14-16; `@State selectedTab: Tab = .controls` M:23. `showsOperatorsTab` = `!settings.overlayAlwaysVisible` M:26; `tab` is forced to `.controls` when the tab bar is hidden M:27. `labelWidth` **52** M:139.

```
body M:29-89
VStack(alignment .leading, spacing 0)   .frame(width 320)  .preferredColorScheme(...)       M:30, 87-88
  header   .padding(.horizontal 14) .padding(.top 12) .padding(.bottom 10)                  M:31-34
  if showsOperatorsTab                                                                      M:35
    Picker "Section" .segmented labelsHidden  .frame(maxWidth inf)                          M:36-42
      "Controls" | operatorsTabTitle
      .padding(.horizontal 14) .padding(.bottom 10)                                         M:43-44
  Divider()                                                                                 M:46
  Group { controlsSection | operatorsSection } .padding(.horizontal 14) .padding(.vertical 12)   M:47-54
  Divider()                                                                                 M:55
  VStack(spacing 0)  .padding(6)                                                            M:56, 77
    row "History"               clock.arrow.circlepath          ⌘2                          M:57
    row "Transcription window"  captions.bubble                 ⌘3                          M:59
    row "Meeting assistant"     sparkles                        ⌘4                          M:62
    row "Video digest"          play.rectangle                  ⌘5                          M:65
    row "New conversation"      bubble.left.and.bubble.right    ""   (no shortcut)          M:68
    row "Settings…"             gearshape                       ⌘,                          M:70
    Divider() .padding(.vertical 4)                                                         M:72-73
    row "Quit untype"           power                           ⌘Q                          M:74
  Divider()                                                                                 M:78
  UntypeUpdateMenuRow(model.updater)          (nothing unless an update is available)       M:79
  Text("untype <version label>") .font(.caption2) .tertiary                                 M:80-82
    .frame(maxWidth inf, alignment .center) .padding(.vertical 6) .help(...)                M:83-85

header M:93-116
HStack(spacing 10)
  UntypeBrandMark(size 26)                                                                  M:95
  VStack(alignment .leading, spacing 1)                                                     M:96
    Text "untype" .font(.system(size 13, weight .semibold))                                 M:97-98
    Text "provider · llmProvider|no LLM" .font(.system(size 10.5, monospaced)) .secondary lineLimit 1   M:99-102
  Spacer(minLength 8)                                                                       M:104
  HStack(spacing 5)                                   state pill                            M:105
    UntypeStatusDot(stateTone, size 7)                                                      M:106
    Text(stateLabel) .font(.system(size 10, weight .bold, monospaced)) tone colour .tracking(0.6)       M:107-110
  .padding(.horizontal 8) .padding(.vertical 3)                                             M:112-113
  .background(stateTone.color.opacity(0.14), Capsule(.continuous))                          M:114
```

State pill M:118-135:

| `captureState` | Label | Tone |
|---|---|---|
| `recording` | RECORDING | `.recording` |
| `listening` | LISTENING | `.recording` |
| `finalizing` | FINALIZING | `.warn` |
| `warm` | READY | `.ok` |
| other | STARTING if `isRunning`, else IDLE | `.off` |

```
controlsSection M:141-187
VStack(alignment .leading, spacing 10)
  HStack(spacing 8)                                          .help depends on canReshapeSession M:154
    rowLabel "Hotkey";  UntypeKbd(settings.hotkey);  Spacer(minLength 6)                    M:144-146
    Toggle .switch labelsHidden .small tint accentAmber  <-> hotkeyEnabled  disabled !canReshapeSession  M:147-152
  HStack(spacing 8)                                          disabled !canReshapeSession M:167
    rowLabel "Mode"
    Picker .segmented labelsHidden .frame(maxWidth inf, .leading)  <-> protocolMode         M:158-165
      Dictation "dictation" | Agent "agent-protocol" | Hybrid "hybrid"
  Text(hotkeyHint) .font(.system(size 11))  hotkey on: .secondary, off: warnGold  fixedSize(h false, v true)   M:169-172
      off [text M:273], on [text M:275]
  if selectionHotkeyEnabled                                                                 M:174
    HStack(spacing 8): UntypeKbd(selectionHotkey); Text "Push-to-Act on the selected text" size 11 .secondary lineLimit 1  M:175-181
  Divider()                                                                                 M:184
  overlaySection

rowLabel M:278-282:  Text .font(.system(size 12, weight .medium)) .frame(width 52, alignment .leading)

overlaySection M:191-269
VStack(alignment .leading, spacing 8)
  HStack(spacing 8)                                          .help M:208
    rowLabel "Overlay"; Text "Keep on screen" size 12 .secondary; Spacer(minLength 6)       M:194-198
    Toggle .switch labelsHidden .small tint accentAmber <-> overlayAlwaysVisible / updateLayout   M:199-206
  HStack(spacing 8)                                          .help M:228
    Text "Experimental" size 12 .medium .fixedSize()         (not a rowLabel: wider than 52)  M:211-213
    Text "Operators F, S, W, X" size 12 .secondary lineLimit 1; Spacer(minLength 6)         M:214-218
    Toggle .switch labelsHidden .small tint accentAmber <-> experimentalOperators           M:219-226
  HStack(spacing 8)                                          .help M:258
    rowLabel "Meeting"                                                                      M:231
    Button Label: "Record meeting" record.circle | "Stop recording" stop.circle.fill        M:232-239
      .small .tint(.red) disabled meetingBusy                                               M:240-242
    if meetingRecording: Button Label "Attach" paperclip .small .help(...)                  M:243-251
    Spacer(minLength 6)
    Button "Open folder" .small -> openMeetingsFolder()                                     M:253-256
  if !showsOperatorsTab: operatorsSummary                                                   M:260-262
  Text .font(.system(size 10.5)) .tertiary                                                  M:263-267
    tab shown: "The overlay appears only while you dictate."  hidden: "Switch operators on the screen overlay."

operatorsSection M:320-334
VStack(alignment .leading, spacing 6)
  ForEach operatorEntries: operatorRow
    if translate and it is on: translationTargetRow .padding(.leading 26)                   M:324-327
  Text "Or hold the hotkey and press the letter." size 10.5 .tertiary .padding(.top 2)      M:329-332

operatorRow M:369-395
HStack(spacing 8)                                            .help("<detail> (hotkey + <letter>)")
  Text(letter) .font(.system(size 10, weight .bold, monospaced))  on: black 0.8, off: secondary   M:371-373
    .frame(18 x 18) .background(RoundedRectangle(cornerRadius 5, .continuous) on: accentAmber, off: primary 0.07)   M:374-378
  Text(title) size 12                                                                       M:379-380
  if isPerTurn: Text "1×" .font(.system(size 9.5, weight .semibold, design .rounded)) .secondary .help(...)   M:381-386
  Spacer(minLength 6)
  Toggle .switch labelsHidden .small tint accentAmber -> model.toggleOperator(key) if changed   M:388-392

operatorsSummary M:337-356   (overlay kept on screen)
VStack(alignment .leading, spacing 8)
  HStack(alignment .firstTextBaseline, spacing 8)
    rowLabel "On now"
    Text: "No operators" (.secondary) or titles joined ", " (.primary), size 12, fixedSize(h false, v true)   M:342-345
  if settings.translate
    HStack(spacing 8): Text "Translate to" size 12 .medium; translationTargetRow; Spacer(minLength 0)   M:347-353

translationTargetRow M:358-367
Picker "Translate to" (default style, a pop-up) labelsHidden .small  disabled !canReshapeSession
  English "to-en" | Greek "to-el"   <-> translationPolicy
```

`translationPolicy` can also be `opposite` (Settings → Operators → Direction); this picker has **no tag for it**, so with `opposite` it has no matching selection.

Operator entries, in order (M:299-313; experimental ones F, S, W, X are filtered out unless `experimentalOperators`, M:294-297):

| Letter | Title | Detail (tooltip) |
|---|---|---|
| R | Refine | Clean up what was said |
| T | Translate | Translate the text |
| A | Ask | Send what was said to the model as a question |
| F | Follow-up | Continue the Ask conversation |
| S | Selection | Include the selected text |
| L | Alternative LLM | Use the alternative language model |
| W | Screenshot | Send a screenshot of the app's window |
| X | Window text | Send the text of the app's window |
| C | Clipboard | Copy the result to the clipboard |
| I | Input | Type the result into the focused input |

Titles and details differ from the Settings pane's (e.g. "Input" here, "Focused input" there).

### 2.5 `UntypeMenuBarActionRow` (M:422-453)

`@State hovering=false` M:427.
```
Button(action) .buttonStyle(.plain) .onHover { hovering = $0 }                              M:430, 450-451
  HStack(spacing 10)                                                                        M:431
    Image(systemName) .frame(width 16)  hover: Color.primary, else Color.secondary          M:432-434
    Text(title) .font(.system(size 12.5))                                                   M:435-436
    Spacer()
    Text(shortcut) .font(.system(size 11.5)) .secondary                                     M:438-440
  .padding(.horizontal 8) .padding(.vertical 5) .contentShape(Rectangle())                  M:442-444
  .background(RoundedRectangle(cornerRadius 6, .continuous)  hover: accentAmber 0.18, else clear)   M:445-448
```

### 2.6 `UntypeUpdateMenuRow` (M:455-472)

`@ObservedObject model: UntypeUpdateModel`. Only if `isUpdateAvailable` and `release` is set: plain Button -> `showOffer()`; Label `arrow.down.circle.fill`, `"Build N is available — update…"`; `.font(.caption)`, `.frame(maxWidth inf, alignment .center)`, accentAmber, `.padding(.vertical 2)`.

### 2.7 Updater views

`UntypeUpdateView` (U:586-661): `@ObservedObject model: UntypeUpdateModel`, `close` closure.
```
VStack(alignment .leading, spacing 12)   .padding(18)  .frame(width 460)                    U:591, 631-632
  if release
    Text "untype V · build N is available" .font(.system(size 15, weight .semibold))        U:593-594
    Text "You have <label>." size 12 .secondary                                             U:595-597
    ScrollView  .frame(height 220)                                                          U:598, 605
      Text(UntypeAssistantView.rendered(release.changes)) size 12 selectable
        .frame(maxWidth inf, alignment .leading) .padding(8)                                U:599-603
      .background(RoundedRectangle(cornerRadius 8, .continuous) fill Color.secondary 0.08)  U:606
    status                                                                                  U:607
    HStack (default spacing)                                                                U:608
      Button "Skip this version" -> model.skip(); close()        disabled while installing  U:609-613
      Button "Release page" -> NSWorkspace.open(release.page)    never disabled             U:614-616
      Spacer()
      Button "Later" -> close()                                  disabled while installing  U:618-619
      Button "Install and restart" -> model.install()  .keyboardShortcut(.defaultAction)  disabled while installing  U:620-624
  else
    Text "untype is up to date." (default font)                                             U:627
    Button "Close" -> close()                                                               U:628

status U:642-660
  .installing(msg): HStack(spacing 6){ ProgressView .small; Text(msg) size 12 .secondary }
  .failed(msg):     Label(msg, "exclamationmark.triangle") size 12 accentAmber fixedSize(h false, v true)
  otherwise:        Text [text U:655] size 11 .secondary fixedSize(h false, v true)
```
`UntypeAssistantView.rendered` (`MeetingAssistant.swift:956-959`) parses **inline Markdown only** with whitespace preserved: headings and list markers stay as text.

`UntypeUpdateSettingsRows` (U:664-694), two form rows:
- Toggle "Look for new versions automatically" <-> `$model.checksAutomatically`, disabled when `!canUpdate` U:668-669.
- `LabeledContent(statusText)`: HStack (default spacing): Button "Show…" (only if `isUpdateAvailable`) -> `showOffer()`; Button "Check now" -> `check(userAsked: true)`, disabled when `!canUpdate || phase == .checking` U:670-678.

`statusText` U:681-693: see 8.

Model state the views read (`UntypeUpdateModel`, U:367-546): `@Published phase` (`idle, checking, upToDate, available, installing(String), failed(String)`) U:368-380; `@Published release: UntypeRelease?` U:381; `lastChecked` U:382 (not shown anywhere here); `@Published checksAutomatically`, UserDefaults `untype.updates.automatic`, default true U:384-388, U:408; `skippedBuild` in `untype.updates.skippedBuild` U:378; `canUpdate` = has a build number and the bundle is `.app` U:413-415; `isUpdateAvailable` = release newer than this build U:417-419.
- Installing messages in order: "Starting…" U:520, "Downloading build N…" U:233, "Checking the download…" U:245, "Restarting untype…" U:535. No percentage.
- `failed` messages: `UntypeUpdateError` texts U:110-129; "Could not look for updates: …" U:484.
- Timing: first look 30 s after start U:432, timer every 15 min U:426, a GitHub look at most every 6 h U:325. An automatic offer is made once per build and app start, not for a skipped build, not while busy U:357-362.
- `release.changes` U:77-86: the notes' part under `## Changes in build N`, else all of them.

---

## 3. Controls and their configuration

### 3.1 Buttons

| Line | Title / image | Style, size, tint | Shortcut | Disabled when | Help |
|---|---|---|---|---|---|
| S:448 | Reset | default | | `overlayPosition == nil` | |
| S:514, S:527 | Open | default | | | |
| S:611, S:614 | Choose… / Open | default | | | |
| S:655 | Clear | default | | no saved command and empty draft | |
| S:660 | Use | default | | trimmed draft equals the saved command | |
| S:740 | Press Hotkey / Release Hotkey | default | | `!hotkeyEnabled` | |
| S:807 | Latest | default | | model is already the default | "Use <title>'s current realtime model (<model>)" S:811 |
| S:853 | Check now / Checking… | default | | `balanceChecking` | |
| S:877 | Add | default | | blank word | |
| S:887 | Teach / Listening… | default | | teaching or voice learning | Say the word: untype learns how speech recognition writes it |
| S:892 | `trash` | `.borderless` | | teaching | Remove the word |
| S:910 | `xmark.circle.fill` | `.borderless` | | | Stop writing “<term>” for “<heard>” |
| S:952 | Learn / Learn again | default | | `voiceLearnPending` | |
| S:1161 | Check | default | | check running | |
| S:1210 | Open Permission Setup… | default | | | |
| S:1230 | Edit Keys… | default | | | |
| S:1246 | Open System Settings | default, `.small` | | | |
| P:93 | `folder` | `.borderless` | | | Reveal in Finder |
| P:128 | Reset to Default | default, `.small` (P:147) | | draft is the default | Put the built-in prompt in the editor; Save to apply it |
| P:134 | Revert | default, `.small` | | not dirty | |
| P:139 | Save | `.borderedProminent`, `.small`, tint accentAmber | ⌘S P:142 | not dirty or invalid | |
| M:232 | Record meeting / Stop recording | default, `.small`, tint `.red` | | `meetingBusy` | (row) M:258 |
| M:244 | Attach | default, `.small` | | | `[text M:250]` |
| M:253 | Open folder | default, `.small` | | | (row) M:258 |
| M:430 | action rows | `.plain` | below | | below |
| M:460 | Build N is available — update… | `.plain` | | | |
| U:609 | Skip this version | default | | installing | |
| U:614 | Release page | default | | | |
| U:618 | Later | default | | installing | |
| U:620 | Install and restart | default (prominent as default button) | Return `.defaultAction` U:623 | installing | |
| U:628 | Close | default | | | |
| U:673 | Show… | default | | | |
| U:675 | Check now | default | | `!canUpdate` or checking | |

No button has a role. Action-row shortcuts and help: History ⌘2 M:58; Transcription window ⌘3 M:60 "The transcript of the meeting being recorded, live" M:61; Meeting assistant ⌘4 M:63 `[text M:64]`; Video digest ⌘5 M:66 `[text M:67]`; New conversation none, `[text M:69]`; Settings… ⌘, M:71; Quit untype ⌘Q M:75.

### 3.2 Toggles

- Settings form: no `toggleStyle`, no tint, so the grouped form's default switch in the system accent colour: S:440, 564, 572, 588, 619, 704, 721, 722, 731, 755, 823, 832, 939, 974, 1017, 1061 (labelsHidden), 1075, U:668.
- Dropdown: `.toggleStyle(.switch)`, `.labelsHidden()`, `.controlSize(.small)`, `.tint(accentAmber)`: M:147, 199, 219, 388.

### 3.3 Pickers

- `.segmented`: S:420 (Theme), M:36 (Section), M:158 (Mode).
- Default style (pop-up in a grouped form): S:508, 538, 551, 798, 969, 1008, 1023, 1050 (labelsHidden, `.small`, `.fixedSize()`), 1076, 1099, 1117; M:359 (labelsHidden, `.small`).

### 3.4 Text input

| Line | Kind | Style | Prompt | Submit |
|---|---|---|---|---|
| S:649 | TextField "Calendar command" | default | `[text S:650]` | `setCalendarCommand` |
| S:708, S:758 | TextField "Hotkey" | `.roundedBorder`, maxWidth 180, labelsHidden | | every keystroke writes the setting |
| S:805 | TextField "Model" | default, labelsHidden | | every keystroke |
| S:814 | TextField "Languages" | default | `el, en` | every keystroke |
| S:842 | TextField "Amount" (value + number format) | `.roundedBorder`, maxWidth 90, labelsHidden | | on commit |
| S:874 | TextField "New word" | default, labelsHidden | `A name, an abbreviation, a term` | `addDictionaryWord` |
| S:1079, 1103, 1121 | TextField "Model" | default | | every keystroke |
| P:115 | TextEditor | monospaced 12.5, see 2.3 | | |

No `SecureField` here (keys are in the credentials sheet). No `@FocusState`.

### 3.5 Other controls

- `Stepper`: S:638 (0...60, step 1 by default), S:819 (8_000...48_000, step 1_000); both labelsHidden.
- `ProgressView`: indeterminate, `.small`: S:1155, U:646.
- `List`: S:289 (`.sidebar`, single selection), P:45 (`.inset`, single selection).
- `Form`: S:363 (`.grouped`).
- `ScrollView`: U:598 (vertical, default indicators, height 220). No `ScrollViewReader`.
- `Divider`: S:258 (vertical), S:349, P:26 (vertical), M:46, 55, 72, 78, 184.
- `.onHover`: M:451 only.
- Absent: `Slider`, `NavigationSplitView`, `Menu`, `.contextMenu`, `.onTapGesture`, gestures, `.onDrop`/`.onDrag`, `.focusable`, `.onKeyPress`, `.searchable`.

---

## 4. SF Symbols

| Symbol | Line | Font / size / weight | Colour |
|---|---|---|---|
| `gearshape.fill`, `mic.fill`, `wand.and.stars`, `person.2.wave.2.fill`, `waveform`, `switch.2`, `brain`, `text.bubble.fill`, `lock.shield.fill` | S:299 (names S:167-179) | system 11 `.semibold`, in a 22 x 22 tile | white on `item.color.gradient` |
| `lock.fill` | S:340 | inherits `.caption` | `.secondary` |
| `trash` | S:895 | default body | borderless button default |
| `xmark.circle.fill` | S:913 | `.caption` | borderless button default |
| `folder` | P:96 | default body | borderless button default |
| `exclamationmark.triangle.fill` | P:155, P:159 | inherits `.caption` | warnGold |
| `exclamationmark.triangle` | P:163 | inherits `.caption` | warnGold |
| `checkmark.circle.fill` | P:171 | inherits `.caption` | successGreen |
| `waveform` / `waveform.badge.mic` | C:75-77 | status-bar default, template image | menu-bar colour |
| `clock.arrow.circlepath` | M:57 via M:432 | default body, frame width 16 | secondary; primary on hover |
| `captions.bubble` | M:59 | same | same |
| `sparkles` | M:62 | same | same |
| `play.rectangle` | M:65 | same | same |
| `bubble.left.and.bubble.right` | M:68 | same | same |
| `gearshape` | M:70 | same | same |
| `power` | M:74 | same | same |
| `record.circle` / `stop.circle.fill` | M:237 | default, `.small` control | button default, tint `.red` |
| `paperclip` | M:247 | default, `.small` control | button default |
| `arrow.down.circle.fill` | M:463 | inherits `.caption` | accentAmber |
| `exclamationmark.triangle` | U:650 | inherits system 12 | accentAmber |

No `imageScale`, `symbolRenderingMode` or `symbolVariant` anywhere in these files.

---

## 5. Animations

| Line | What | Curve / duration | Trigger |
|---|---|---|---|
| C:53 | `popover.animates = true`: the system's popover open/close animation | system | click on the icon |

Nothing else: no `withAnimation`, `.animation`, `.transition`, `.contentTransition`, `.symbolEffect`, `TimelineView` or `NSAnimationContext` in these files. Hover highlight (M:434, M:447), pane changes, tab changes, rows that appear and the status icon all change instantly, apart from what AppKit controls (switch, segmented control, popover resize) animate by themselves.

Timers that change visible text: `dictionaryStatus` countdown "Listening: say “…” now… N" (L:1430), `voiceLearnStatus` countdown "Listening: read a sentence aloud now… N" (L:1525).

---

## 6. Colours, materials, fonts

### 6.1 Colours

| Colour | Lines |
|---|---|
| `.secondary` / `Color.secondary` (text) | S:315, 334, 342, 447, 608, 637, 667, 818 …+13 (841, 863, 905, 930, 951, 960, 1047, 1158, 1262, 1279); P:85, 89, 111, 169, 177; M:101, 171, 179, 197, 216, 344, 373, 384 …+2 (434, 440); U:597, 647, 657 |
| `Color.secondary.opacity(0.12)` | S:921 (heard-as capsule) |
| `Color.secondary.opacity(0.08)` | U:606 (release notes box) |
| `.tertiary` | M:82, 267, 331 |
| `.primary` / `Color.primary` | M:344, 434 |
| `Color.primary.opacity(0.1)` | P:122 (editor border) |
| `Color.primary.opacity(0.07)` | M:377 (letter tile, off) |
| `Color.black.opacity(0.8)` | M:373 (letter, on) |
| `.white` | S:301 |
| `Color.clear` | M:447 |
| `.red` (tint) | M:241 |
| `.gray .red .purple .pink .blue .orange .indigo .teal .green`, each `.gradient` | S:183-191, S:303 |
| `Color(nsColor: .windowBackgroundColor)` | S:367, 372 |
| `Color(nsColor: .textBackgroundColor)` | P:119 |
| `accentAmber` | P:56, 144; M:151, 206, 226, 377, 392, 468; U:652 |
| `accentAmber.opacity(0.18)` | M:447 (row hover) |
| `accentAmberStrong` | S:930, 960 |
| `warnGold` | P:156, 160, 164; M:171 |
| `warnGold.opacity(0.8)` | P:122 |
| `successGreen` | P:172 |
| `stateTone.color`, and at 0.14 | M:109, M:114 |

No explicit `Color(red:green:blue:)` in these files. Token values (DS:12-17, sRGB): accentAmber 0.961/0.639/0.259; accentAmberStrong 0.878/0.522/0.110; recordingRed 1.000/0.353/0.302; recordingRedDeep 0.722/0.200/0.169; successGreen 0.227/0.820/0.478; warnGold 0.941/0.725/0.310. Tone colours DS:32-40: ok successGreen, warn warnGold, recording recordingRed, accent accentAmber, off `secondary` 0.55.

### 6.2 Materials

| Material | Line |
|---|---|
| `.regularMaterial` | S:321 (whole sidebar) |
| popover's own system background | C:52-63 (nothing set) |

No `NSVisualEffectView`.

### 6.3 Fonts

| Font | Lines |
|---|---|
| system 15 semibold | S:331, P:82, U:594 |
| system 13 semibold | M:98 |
| system 12.5 | M:436 |
| system 12.5 monospaced | P:116 |
| system 12 | P:51; M:196, 215, 343, 380; U:596, 600, 647 …+1 (651) |
| system 12 medium | M:212, 280, 350 |
| system 12 monospaced | S:1278 |
| system 11.5 | M:439 |
| system 11 | M:170, 178; U:656 |
| system 11 semibold | S:300 |
| system 11 monospaced | P:88 |
| system 10.5 | M:266, 330 |
| system 10.5 monospaced | M:100 |
| system 10 bold monospaced | M:108 (tracking 0.6), M:372 |
| system 9.5 semibold rounded | M:383 |
| `.callout` | S:862 |
| `.callout` regular/semibold | S:929, 959 |
| `.caption` | S:314, 333, 341, 904, 909, 914, 1046, 1261; P:84, 110, 157, 161, 165, 168, 173, 176; M:464 |
| `.caption2` | M:81 |
| default body, semibold | S:884 |

---

## 7. AppKit and system pieces

- **NSStatusItem, NSMenu, NSPopover**: 1.4-1.6. **NSOpenPanel**: 1.3.
- **NSWorkspace**: `open(url)` for System Settings S:1248; `activateFileViewerSelecting([file])` P:94; `open(release.page)` U:615.
- **Deep links** (`UntypeCore/SettingsDeepLinks.swift:21-49`): prefix on macOS 27+ `x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?`, before `x-apple.systempreferences:com.apple.preference.security?`; anchors `Privacy_Microphone`, `Privacy_Accessibility`, `Privacy_ListenEvent`, `Privacy_ScreenCapture`.
- **`CGPreflightScreenCaptureAccess()`** S:692-697: in `Task.detached`, result set on the main actor (it takes about 10 ms). Run on appear, on opening Meetings or Permissions, and when the app becomes active.
- **`UntypeWindowAppearance`** (`NSViewRepresentable`, S:71-105): an empty `NSView`; sets `view.window.appearance` to `.aqua` for `light`, `.darkAqua` for `dark`, `nil` for anything else, only when it differs. Applied on the next main-queue turn after creation S:76; at every update both at once S:81 and again on the next turn S:85. The Settings window does not use `preferredColorScheme`, because that never clears an earlier choice.
- **`UntypeOpaqueHostingView`** (S:121-132): `NSHostingView` subclass with `isOpaque` = true, only to stop AppKit from walking the view tree for the draggable titlebar area. Must be the content view itself.
- **`UntypePaneScrollMemory`** (`NSViewRepresentable`, X:41-141) with `UntypePaneScrollStore` (X:9-28, offsets by pane id, in memory only): on a pane change reads the shared scroll view's `contentView.bounds.origin.y`, files it under the pane being left X:78-80, and on the next main-queue turn scrolls to the new pane's stored offset, or 0, clamped to `0...max(0, documentHeight - visibleHeight)` X:90-97. Same pane: nothing X:77. `scrollToTop` X:103-109 is used on close. Finds the scroll view with `enclosingScrollView`, else the frontmost one in the nearest ancestor X:115-139.
- **Hosting**: `NSHostingController` with `.preferredContentSize` C:61-62; `UntypeOpaqueHostingView` with `sizingOptions = []` S:45-53; `NSHostingView` with defaults U:580.
- **Colour scheme**: Settings via `window.appearance`; dropdown via `.preferredColorScheme(.light / .dark / nil)` M:412-418; update window: none.
- **App activation**: activation policy is `.accessory` (L:39), so no Dock icon. `showOnActiveDesktop` and the left click on the icon activate the app; the update window does not.
- **Accessibility**: `.accessibilityHidden(pane != .prompts)` S:361; status image descriptions C:76-77. Controls with hidden labels still carry a label: "Hotkey", "Stop after silence", "Sample rate", "Model", "Amount", "New word", "Lasts", operator names, "Section", "Protocol mode", "Keep overlay visible", "Experimental operators", "Translate to". The icon-only buttons (`trash`, `xmark.circle.fill`, `folder`) have only `.help`.
- **Keyboard shortcuts**: ⌘S P:142; Return U:623; ⌘2 ⌘3 ⌘4 ⌘5 ⌘, ⌘Q in the dropdown M:58-75 (they work while the popover is open); status menu C:127-130. The Save button stays mounted at opacity 0 while other panes show, so whether ⌘S also fires from another Settings pane is decided by SwiftUI, not by this code.
- **Tooltips without a button**: S:319, S:344, S:1060 (picker), S:1153 (check result), P:58, M:85, M:154, M:208, M:228, M:258, M:366, M:385, M:394, C:43.
- **NotificationCenter**: `NSApplication.didBecomeActiveNotification` S:271.
- **UserDefaults**: `untype.windowDetached` C:16; `untype.updates.automatic`, `untype.updates.skippedBuild` U:377-378; window frames under the two autosave names.
- Not used: `NSPasteboard` (the "Attach" button calls the model), `NSSharingService`, `NSCursor`, `NSEvent` monitors, drag and drop, focus state.

---

## 8. Strings built by formatting

`<label>` = `UntypeAppVersion.current.label` (`UntypeCore/UntypeAppVersion.swift:25-32`): `"0.1.0 · build 50"`; only one of the two: `"0.1.0"` or `"build 50"`; neither: `"not an app bundle"`.

| Line | Format |
|---|---|
| S:313, M:80 | `untype <label>` |
| S:466 | `<provider> · <model>` |
| S:469 | languages joined with ` · ` |
| S:607, P:87 | path with the home folder replaced by `~` |
| S:636 | `Off` or `<n> min` |
| S:811 | `Use <provider title>'s current realtime model (<default model>)` |
| S:817 | `<n> Hz` (verbatim: no thousands separator) |
| S:849 | number with 0 to 2 fraction digits, in the user's locale |
| S:869 | `$` + price with `%.2f` inside the footer |
| S:917 | `Stop writing “<term>” for “<heard>”` |
| S:935, S:965 | footers with the seconds (4 and 8) |
| S:950 | `Learned (%.1f s sample)` or `Not learned` |
| S:1093 | task id `<provider>\|<model>` (not shown) |
| S:1140 | `<provider> (not available)` |
| S:1304 / S:1306 | languages joined with `, ` / split on `,` |
| S:1319, S:1330 | captions with `<provider> / <model>` |
| P:70 | title part after ` — ` |
| P:167 | `Unsaved changes · <n> characters` |
| P:175 | `<n> characters · hot-reloaded on save` |
| P:181-196 | parts joined with ` · `: `required placeholders`; `optional — leave empty to send nothing`; `max <n> characters`; `max <n> lines of <m> characters` |
| M:99 | `<provider> · <llmProvider>`, or `no LLM` when the language model is off |
| M:317 | `Operators` or `Operators · <count on>` |
| M:342 | titles of the operators that are on, joined with `, `, or `No operators` |
| M:394 | `<detail> (hotkey + <letter>)` |
| M:463 | `Build <n> is available — update…` |
| U:593 | `untype <version> · build <n> is available` |
| U:595 | `You have <label>.` |
| U:681-693 | row label: `This copy of untype is not an installed app`; checking `Looking…`; available `Build <n> is available` (or `A new version is available`); installing/failed: the message; up to date `untype is up to date (<label>)`; idle `untype <label>` |
| `LLMSetup.swift:193-204` | check result: `Works · <provider>/<model> · %.1f s`; a cause phrase (`ProviderAccountAlert.swift:168-192`); `<provider> is not set up correctly: <reason>`; `No provider set` |
| L:1289, L:1308 | balance: `<usd> left · checked at <time>`; `Balance not read (<time>): <message>` |
| L:3532-3545 | calendar: `1 meeting today` / `<n> meetings today`, then ` · next: <subject> at HH:mm` |

---

## Appendix A. Long texts, verbatim

Copied by script from the source: every string literal of 60 characters or more in the UI code of the six files. `\(…)` is Swift interpolation.

- **S:198** Appearance, the dictation overlay and the state of the session
- **S:201** Recording both sides of a call: transcript, audio, files and calendar
- **S:344** Some settings of this pane cannot change while a session is active
- **S:436** untype asks GitHub for its latest release a little after it starts and every six hours, and offers a newer build when there is one (never during a meeting recording or a dictation). Installing downloads the release, checks it against its published checksum and this app's own signature, replaces the app and restarts it. Nothing about you or this Mac is sent.
- **S:457** The overlay shows the waveform and the operator chips. Kept visible, the chips can be clicked at any time. Hover it for the tray: drag the tray to move the overlay; double-click it to reset.
- **S:521** Hover the overlay and click ⏺ to record both sides of a call: your microphone and the call's sound. The transcript always covers both sides; the transcription window shows it live.
- **S:534** The meeting assistant answers your questions about the meeting while it is recorded and after it: it reads the transcript and what you attached. It has its own model, apart from Refine and Translate, and uses that provider's API key from Settings → API keys. It only reads; what you ask and the parts of the meeting it reads go to that provider.
- **S:584** Saved next to the transcript as .mic.m4a and .system.m4a, or one .m4a when mixed (AAC, speech quality). Without headphones the microphone also hears the call from the loudspeakers: “Remove speaker sound” takes it out of the microphone's audio and transcript: untype removes what the Mac plays from what the microphone hears, so the microphone itself is not changed and the app you are calling with hears you as usual. Your side of the live transcript can lag by up to a few seconds while the Mac's sound reaches untype late; loudspeakers with a long delay (AirPlay) are not covered. It applies from the next recording. “Only my voice” leaves the microphone's audio alone: it sends your saved voice sample (Settings → Speech → Other voices → Learn) to Soniox at the start of the recording and keeps only your words in the microphone's side of the transcript, so the call heard from the loudspeakers and other people in the room are not written as yours. The saved microphone audio still contains them. Words you say while the loudspeakers are talking can be lost. Without “Only my voice” everyone the microphone hears is written and told apart, so a meeting around one microphone reads as a conversation: “You” (recognised by your saved voice sample; without one nobody is marked as you and you are “Person 1” when alone) and “Person 2”, “Person 3”, … for the others. Soniox tells the voices apart, so people who sound alike or talk at the same moment can be mixed up, and a call heard from the loudspeakers counts as a person too (use headphones or “Remove speaker sound”).
- **S:600** Push-to-talk and Push-to-Act work while a meeting is recorded. On: during a push-to-talk turn the meeting gets silence from your microphone, so what you dictate stays out of the transcript, the transcription window and the saved audio. The call's side is still recorded. This does not mute you in the call itself: do that in Teams or Zoom.
- **S:601** Push-to-talk and Push-to-Act work while a meeting is recorded. Off: what you dictate is also recorded in the meeting, as your side of the conversation.
- **S:630** Each meeting gets its own folder, recording-<date>-<time>, with the meeting's name in front once it has one. Its files are named as the ntakker recorder names them and are written while the meeting runs. “Also save the transcript to Apple Notes” writes the finished transcript as a note in the folder “untype” of Notes when the recording ends, with the meeting's name as its title; the files are saved as always. The first time, macOS asks whether untype may control Notes. A meeting renamed later keeps the note's first title.
- **S:645** The recording stops by itself when neither side has spoken for this long. Off: it runs until you stop it.
- **S:650** /full/path/m365mail calendar export --from {from} --to {to} --no-description
- **S:675** A command that prints your calendar as JSON (the format of m365mail calendar export); {from} and {to} become the first and last day (YYYY-MM-DD). Give the program's full path: apps started from the Dock do not see your shell's PATH. Empty: no calendar. With it, the overlay says when an online meeting you accepted starts, with a Record button; a recording made during a meeting is named after it, its required participants listed at the top of the transcript.
- **S:717** Hold the hotkey to record and release to submit. Tap it to keep recording hands-free, then press Enter to type the text and send it, the hotkey to type it only, or Esc to discard.
- **S:727** On: while untype listens hands-free it writes no full stop when you pause, starts with a capital only after a full stop (or at the start of the text), and puts a space before its words when the cursor stands right after text. You type the full stops; between phrases you can also move the cursor and the next words go there. A name at the start of a phrase is written in lower case. “Full stop after a long pause” closes the sentence after about four seconds of silence, when the cursor is still at the end of what was dictated. Needs Focused input, and a field that reports its text (not terminals). Held push-to-talk is not changed.
- **S:734** On release, submit the text heard so far without waiting for the speech provider's final transcript. Faster, but the last words can be less accurate.
- **S:781** Uses SONIOX_API_KEY. Meeting recording always uses Soniox.
- **S:783** Uses ELEVENLABS_API_KEY. One language or “auto”. Meeting recording needs Soniox as the provider.
- **S:785** Uses GOOGLE_API_KEY (the same key as the Google LLM provider). Sample rate must be 16000 Hz. Meeting recording needs Soniox as the provider.
- **S:811** Use \(speechProvider.title)'s current realtime model (\(speechProvider.defaultModel))
- **S:869** When your Soniox credit drops below this amount, a warning appears in History (in the untype window) and above the meeting Transcription window: once in History, and again a day later if it is still low. A macOS notification is sent only when the balance is used up. untype reads the balance every 15 minutes and after each meeting. Soniox shows the balance only to an organization API key, not to the transcription key: an organization admin creates one at console.soniox.com (Settings → Organization API keys → Create API key), and you paste it as Soniox organization key in Permissions & Keys. Real-time transcription costs about $\(String(format: "%.2f", SonioxPricing.realtimeUsdPerHour)) per hour.
- **S:891** Say the word: untype learns how speech recognition writes it
- **S:935** Names, abbreviations and terms that are not heard right. Type the word exactly as it must be written and press Add: speech recognition is told to expect it (Soniox and ElevenLabs; ElevenLabs takes words of up to 20 characters). Then press Teach and say only that word, for \(UntypeUIModel.dictionaryTeachSeconds) seconds; nothing is typed. If it is still written differently, untype remembers that form (“Heard as”) and writes your word in its place in every dictation. Remove a heard form that is also an ordinary word you use. The dictionary is kept on this Mac (~/.tool-agents/untype/dictionary.json); the words are sent to the speech provider at the start of every dictation.
- **S:965** On: when other people talk around you, only your words are written. Press Learn in a quiet moment and read a sentence aloud for \(UntypeUIModel.voiceLearnSeconds) seconds; nothing is typed. untype saves a few seconds of your voice on this Mac (~/.tool-agents/untype/voice-sample.wav) and sends them to Soniox at the start of every dictation, so Soniox can tell which speaker is you. While two people talk at the same moment some words can still be mixed up, and the first words after a cold start can arrive a little later. Works with Soniox.
- **S:979** Spoken commands such as “command translate on” or “command send” are recognised.
- **S:980** Spoken commands are ignored: everything you say is dictated text. Use the hotkey letters or the menu to change operators.
- **S:997** “This turn” switches an operator off again after each push-to-talk turn; “Until changed” keeps it as you set it.
- **S:1022** Send the text of the app's window, also what is scrolled out of view
- **S:1032** Follow-up, Selection, Screenshot and Window text are still being worked on and may change.
- **S:1033** Off: Follow-up (F), Selection (S), Screenshot (W) and Window text (X) are switched off and not shown in the overlay, the menu or the hotkey letters.
- **S:1060** “This turn”: switched off again after each push-to-talk turn
- **S:1091** Used by refine, translate and Ask. API keys are set in Permissions & Keys.
- **S:1237** Keys are stored in ~/.tool-agents/untype/.env, readable only by you.
- **S:1287** Needs the push-to-talk hotkey listener: enable Push to talk.
- **S:1289** Select text in any app and press the hotkey: a pop-up shows the model (primary, Alternative, Alternative 2), the operators and the translation direction (L switches model, letters toggle, 1–3 translate to a language and turn Translate on). Enter runs and the result replaces the selection; Esc cancels. Push-to-Act remembers its own choices for next time, separately from the push-to-talk operators. No recording.
- **S:1299** Accessibility/Input Monitoring may be required for release detection
- **S:1314** Not configured. With the Alternative operator (L) on, refine, translate and Ask then do not call any LLM.
- **S:1317** Set the model to use the alternative LLM (for azure-openai, the deployment name).
- **S:1319** With the Alternative operator (L) on, refine, translate and Ask use \(settings.altLlmProvider) / \(settings.altLlmModel), with the same prompts and the provider's keys from Permissions & Keys.
- **S:1325** Not configured. A second model the Push-to-Act pop-up can pick (L cycles the models).
- **S:1328** Set the model to use the second alternative LLM (for azure-openai, the deployment name).
- **S:1330** The Push-to-Act pop-up can run refine, translate and Ask with \(settings.alt2LlmProvider) / \(settings.alt2LlmModel), with the same prompts and the provider's keys from Permissions & Keys.
- **P:167** Unsaved changes · \(drafts[file.name]?.count ?? 0) characters
- **P:175** \(drafts[file.name]?.count ?? 0) characters · hot-reloaded on save
- **M:64** Ask about the meeting being recorded: the assistant reads its transcript and attachments
- **M:67** A YouTube video as key points, how it is said and screenshots (HTML, Word)
- **M:69** Forget the Ask conversation that Follow-up sends along
- **M:99** \(model.settings.provider) · \(model.settings.llmEnabled ? model.settings.llmProvider : "no LLM")
- **M:208** Keep the dictation overlay on screen when you are not dictating. Also in Settings → General.
- **M:228** Offer the experimental operators: Follow-up (F), Selection (S), Screenshot (W) and Window text (X). Off: they are switched off and hidden. Also in Settings → Operators.
- **M:250** Attach what the clipboard holds (text, a screenshot, copied files) to this moment of the meeting
- **M:258** Record both sides of a call into a transcript. Also from the overlay's tray (⏺).
- **M:273** The hotkey is off — switch it on to dictate.
- **M:275** Hold the hotkey and release to submit, or tap it and finish with Enter (send) or the hotkey (type only).
- **M:385** This turn only: switched off again after each push-to-talk turn
- **U:113** This copy of untype is not an installed app, so it cannot update itself.
- **U:115** untype cannot write in \(folder). Download the new version from the release page and replace the app by hand.
- **U:119** The downloaded file does not match the checksum published with the release. Nothing was installed.
- **U:123** The downloaded app is not signed as this untype is (\(message)). Nothing was installed.
- **U:125** The downloaded app is not newer than the one running. Nothing was installed.
- **U:593** untype \(release.version) · build \(release.build) is available
- **U:655** The download is checked against the release's checksum and this app's own signature before anything is replaced. untype restarts; your settings and permissions stay.
