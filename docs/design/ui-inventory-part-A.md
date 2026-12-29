# Part A — `NativeUntypeUILauncher.swift` lines 1–4438 (launcher, app delegate, `UntypeUIModel`, `UntypeRootView`)

Conventions
- A bare `:N` or `:N-M` means `Sources/UntypeMac/NativeUntypeUILauncher.swift`. Other files are named (`UntypeMenuBarController.swift:84`).
- "not set" means the code does not set it, so the AppKit/SwiftUI default applies.
- Text marked *(platform note)* is not in the code; it is a statement of macOS default behaviour, to be checked against the running app.
- Deployment target is macOS 14 (`Package.swift:8`).
- Colour tokens (`UntypeDesignSystem.swift:12-22`, sRGB): accentAmber 0.961/0.639/0.259 · accentAmberStrong 0.878/0.522/0.110 · recordingRed 1.000/0.353/0.302 · recordingRedDeep 0.722/0.200/0.169 · successGreen 0.227/0.820/0.478 · warnGold 0.941/0.725/0.310. cornerLarge 16, cornerMedium 10, cornerSmall 6, cornerChip 999.
- Tone colours (`UntypeDesignSystem.swift:32-40`): ok = successGreen, warn = warnGold, recording = recordingRed, accent = accentAmber, off = `Color.secondary.opacity(0.55)`.

Range map

| Lines | What |
|---|---|
| 10-30 | `NativeUntypeUILauncher` (`launchBlockingOnCurrentThread`, `launch`) |
| 32-43 | `NativeUntypeUIApplication.run()`: delegate, activation policy, `app.run()` |
| 45-51 | `dispatchToUI`: `DispatchQueue.main.async` + `MainActor.assumeIsolated` |
| 53-339 | `UntypeAppDelegate`: windows, main menu, compact switch, close/resize |
| 341-378 | `UntypeUISessionOwner`, `HotkeySessionControl` (audio gate + waveform buffer) |
| 380-3692 | `UntypeUIModel` |
| 3694-3712 | `UIEventTextOutput`, `WeakUntypeUIModelBox` |
| 3714-4436 | `UntypeRootView` |
| 4438 | attribute line of `UntypeOverlayController` (Part B) |

---

## 1. Windows / panels / popovers / sheets / menus / alerts / file dialogs

### 1.1 Application launch and activation policy — `:32-43`, `:73-197`
- `NSApplication.shared`, `app.delegate = UntypeAppDelegate()` (`:35-37`).
- `app.setActivationPolicy(.accessory)` (`:39`). Comment `:38`: "Menu-bar app: no Dock icon; the window is opened from the menu-bar icon." It is the only `setActivationPolicy` call in `Sources/UntypeMac`; the policy never changes when windows open. The packaged app also has `LSUIElement` in Info.plist (`scripts/package-macos-app.sh:334`).
- `app.run()`, then returns `delegate.exitCode` (`:40-41`; initial `ExitCode.success.rawValue`, `:55`; not changed in this range).
- `launchBlockingOnCurrentThread` throws `invalidConfiguration("Native UI must be launched from the main thread.")` off the main thread (`:12-14`).

Order in `applicationDidFinishLaunching` (`:73-197`):
1. `configureApplicationMenu()` (`:74`).
2. `UntypeUIModel()`, `UntypeOverlayController(model:)`, `UntypeHotkeyMonitor(model:)` (`:75-82`).
3. Event line `diagnostic.info: [untype] running untype \(UntypeAppVersion.current.label)` (`:83`).
4. `model.configureHotkeyServices()`, `overlay.applyAlwaysVisible()`, `model.startCalendarWatch()`, `model.startBalanceWatch()` (`:84-87`).
5. Main window built (`:89-113`), not shown yet.
6. `UntypeSettingsWindowController(model:)` (`:115`).
7. `UntypeMenuBarController(window:model:openTab:openSettings:)` (`:117-123`): it also restores the main window's frame, see 1.2.
8. Closures `model.showMainWindow`, `model.showSettingsWindow` (`:124-129`).
9. Update window (`:132-143`): `updater.onEvent`, `updater.busyReason = model.updateBusyReason`, `updater.showOffer → updateWindow.show()`, `updater.start()`.
10. Assistant window (`:145-156`): `assistantWindowIsKey`, `showAssistantWindow` = `model.prepareAssistantMeeting()` then `assistantWindow.show()`.
11. Video digest window (`:158-172`): `llmConfig` throws `VideoDigestError.configuration("untype is closing.")` when the model is gone; `model.videoDigest.start()`.
12. Transcription window (`:173-179`): `feed: model.transcriptFeed`, `openAssistant` → `model.showAssistantWindow?()`.
13. `model.$captureState.map { $0 == "recording" }.removeDuplicates().receive(on: RunLoop.main)` → `menuBar.setRecording(recording)` (`:180-186`): the menu-bar symbol becomes `waveform.badge.mic` (recording) or `waveform` (`UntypeMenuBarController.swift:74-80`).
14. `menuBar.presentAtLaunch(needsSetup:)` (`:187`), see 1.2.
15. `model.$settings.map(\.compactWindow).removeDuplicates().receive(on: RunLoop.main)` → `applyCompactWindow` (`:190-196`).

The other windows' own code (settings, update, assistant, video digest, transcription, overlay, menu-bar popover, Push-to-Act panel) is outside this range; this range only creates the controllers and calls `show`.

### 1.2 Main window — `:89-113`, `:200-271`
| Property | Value | Line |
|---|---|---|
| Class | plain `NSWindow` (no subclass), `backing: .buffered`, `defer: false` | 98-103 |
| Content rect | origin 0,0; compact: `miniSize` = 440 × 260; normal: `settings.windowWidth` × `settings.windowHeight` (defaults 1180 × 760, `UntypeUISettings.swift:148-149`) | 70, 92-97 |
| Style mask | `[.titled, .closable, .miniaturizable, .resizable]`, then `.insert(.fullSizeContentView)` | 100, 108 |
| `title` | `"untype"` | 104 |
| `contentMinSize` | compact 440 × 260 (`miniSize`), normal 860 × 620 (`mainMinSize`) | 70-71, 105 |
| max size | not set | |
| `titleVisibility` | `.hidden` | 106 |
| `titlebarAppearsTransparent` | `true` | 107 |
| toolbar / toolbar style | no `NSToolbar` and no `toolbarStyle` in code. The toolbar comes from the SwiftUI `.toolbar` modifiers inside the `NSHostingView` (`:3724`, `:3735`); comment `:263-264` confirms: "the content area excludes the toolbar" | |
| `contentView` | `NSHostingView(rootView: UntypeRootView(model: model))` | 89, 109 |
| `delegate` | the app delegate | 110 |
| `isReleasedWhenClosed` | `false` | 111 |
| Position | `window.center()`, then `UntypeMenuBarController.init`: `setFrameUsingName("untype.detachedWindow")`, `center()` again if there is no saved frame, then `setFrameAutosaveName("untype.detachedWindow")` | 112; `UntypeMenuBarController.swift:17, 47-50` |
| level, `isOpaque`, `backgroundColor`, `hasShadow`, `ignoresMouseEvents`, `isMovableByWindowBackground`, `hidesOnDeactivate` | not set | |
| `collectionBehavior` | `.insert(.moveToActiveSpace)` each time it is shown | `UntypeMenuBarController.swift:159` |

The restored autosaved frame wins over the content rect made from settings.

**Showing** — `showMainWindow(tab:)` (`:200-207`): if compact, `updateLayout(compactWindow: false)`; then `updateLayout(selectedMonitorTab: tab)`; then `menuBar.showWindow()`, which sets UserDefaults `untype.windowDetached` = true and calls `window.showOnActiveDesktop()` (`UntypeMenuBarController.swift:82-85`):
1. `collectionBehavior.insert(.moveToActiveSpace)`
2. `NSApp.activate(ignoringOtherApps: true)`
3. `makeKeyAndOrderFront(nil)` (`UntypeMenuBarController.swift:156-162`)

**At launch** — `presentAtLaunch` shows the window only when UserDefaults `untype.windowDetached` is true or `needsSetup` (`UntypeMenuBarController.swift:68-72`). `needsSetup` (`:219-227`) is false in compact mode or when onboarding was skipped less than 24 h ago (`UntypeOnboardingView.recentlySkipped()`, `:6591-6595`); otherwise it is `!(micOK && axOK && credOK)`, each tested by tone == `.ok`.

**Close** — `windowShouldClose` (`:249-255`): for the main window returns `false` and calls `menuBar.handleCloseRequest()`, which sets `untype.windowDetached` = false and `window.orderOut(nil)` (`UntypeMenuBarController.swift:88-91`). Other senders: `true`.

**Resize** — `windowDidResize` (`:257-271`): ignored in compact mode. Takes `window.contentLayoutRect.size` (not the frame), and only when width >= 860 and height >= 620 saves it with `model.updateLayout(windowWidth:windowHeight:)`. Not debounced: every resize step saves settings.

**Compact switch** — `applyCompactWindow` (`:229-247`), skipped when unchanged (`wasCompactWindow`):
- To compact: `contentMinSize` = 440 × 260; `frame.origin.y += frame.size.height - miniSize.height`; size = `frameRect(forContentRect: 440 × 260)`; `setFrame(frame, display: true, animate: true)`. The top edge stays in place.
- To normal: `contentMinSize` = 860 × 620; target = `settings.windowWidth × settings.windowHeight`; `frame.origin.y -= target.height - frame.size.height`; `setFrame(…, display: true, animate: true)`. The top edge stays in place.
- The compact window stays resizable (style mask unchanged, only a minimum), although the comment at `:261` says "compact-window size is fixed".

### 1.3 Main menu — `configureApplicationMenu()` `:285-338`
Modifier is ⌘ (the `NSMenuItem` default) unless stated. Target nil = responder chain.

| Menu (title) | Item | Action | Key | Target | Line |
|---|---|---|---|---|---|
| App (`NSMenu()`, no title) | About untype | `orderFrontStandardAboutPanel:` | none | nil | 291 |
| | separator | | | | 292 |
| | Settings… | `showSettingsFromMenu` → `settingsWindow?.show(tab: nil)` (213-215) | ⌘, | delegate | 293-295 |
| | separator | | | | 296 |
| | Hide untype | `hide:` | ⌘H | nil | 297 |
| | Hide Others | `hideOtherApplications:` | ⌥⌘H (`[.command, .option]`) | nil | 298-300 |
| | Show All | `unhideAllApplications:` | none | nil | 301 |
| | separator | | | | 302 |
| | Quit untype | `terminate:` | ⌘Q | nil | 303 |
| File | Close Window | `performClose:` | ⌘W | nil | 308-310 |
| Edit | Undo | `undo:` | ⌘Z | nil | 315 |
| | Redo | `redo:` | ⇧⌘Z (`[.command, .shift]`) | nil | 316-318 |
| | separator | | | | 319 |
| | Cut | `cut:` | ⌘X | nil | 320 |
| | Copy | `copy:` | ⌘C | nil | 321 |
| | Paste | `paste:` | ⌘V | nil | 322 |
| | Select All | `selectAll:` | ⌘A | nil | 323 |
| Window | History | `showHistoryFromMenu` → `showMainWindow(tab: "history")` (209-211) | ⌘2 | delegate | 329-331 |
| | separator | | | | 332 |
| | Minimize | `performMiniaturize:` | ⌘M | nil | 333 |

`NSApplication.shared.windowsMenu = windowMenu` (`:335`), so AppKit adds its window list to it. No View, Services or Help menu. `NSApplication.shared.mainMenu = mainMenu` (`:337`). The four top-level items are `NSMenuItem()` without titles (`:288, 306, 312, 326`).

### 1.4 Reopen, Dock, termination
- `applicationShouldHandleReopen` is not implemented anywhere in `Sources/UntypeMac`. No Dock menu, no Dock tile or badge code.
- `applicationShouldTerminateAfterLastWindowClosed` → `false` (`:281-283`).
- `applicationWillTerminate` (`:273-279`): `hotkeyMonitor.stop()`, `overlay.destroy()`, `assistant.shutDown()`, `restoreOutputVolume()`, `stopFromApplicationQuit()` (event `session.state: quitting`, log flush, runtime stop, `:2313-2323`).

### 1.5 Onboarding sheet — `:3751-3755`
- SwiftUI `.sheet(isPresented: $showOnboarding) { UntypeOnboardingView(model: model) { showOnboarding = false } }` on the root `Group`. `UntypeOnboardingView` is at `:6200` (another part); no size is given here.
- Opens: `evaluateOnboarding()` (`:3766-3780`) in `.onAppear` and on change of `apiKeyStatus`, `microphoneStatus`, `accessibilityStatus` (`:3747-3750`); `presentPermissionSetup()` (`:3782-3785`: `refreshCredentials()` then `showOnboarding = true`), which ignores `recentlySkipped`.
- Closes: the completion closure, or `evaluateOnboarding()` while compact (`:3767-3769`). It is **not** closed automatically when all three statuses become ok: that function only ever sets `true` for the normal window.

### 1.6 Save panel — `writeExportDocumentWithSavePanel` `:2361-2372`
| Setting | Value |
|---|---|
| Class | `NSSavePanel()` |
| `title` | `"Save \(document.kind.displayName.capitalized)"` → "Save Transcript" / "Save Events" |
| `nameFieldStringValue` | `suggestedFileName` → `untype-transcript-yyyyMMdd-HHmmss.txt` / `untype-events-yyyyMMdd-HHmmss.txt` (`UntypeUIExport.swift:16-23, 73, 98-103`; locale en_US_POSIX) |
| `canCreateDirectories` | `true` |
| `allowedContentTypes` | `[.plainText]` |
| directory, prompt, message | not set |
| Presentation | `panel.runModal()` (app-modal, not a window sheet) |

On `.OK` writes UTF-8 atomically. Event `export.saved: <kind>` on success; `diagnostic.warning: Could not save <kind>: …` on failure (`:2348-2359`). Cancel: nothing.

### 1.7 Appearance menu — `:3871-3884`
SwiftUI `Menu` with an inline `Picker`; details in section 3.

### 1.8 Alerts, popovers, open panels, confirmation dialogs, context menus
**None in this range**: no `NSAlert`, `.alert`, `.confirmationDialog`, `.popover`, `NSPopover`, `NSOpenPanel`, `.fileImporter`, `.contextMenu`. In particular "Clear" in History clears without asking. What the model wants to tell the user goes to (a) the overlay notice, (b) an issue row in History, (c) a macOS notification.

### 1.9 Push-to-Act panel (opened here, defined in `PushToActPanel.swift`) — `:1933-1981`
- One `PushToActPanelController`, created on first use and kept (`:1951-1952`).
- `show(choice:selectedText:wholeFieldName:primaryModel:alternativeModel:alternative2Model:onRun:onCancel:)`. `wholeFieldName` = `"whole field"`, `"terminal prompt"` or nil (`:1956`). An alternative model is nil when its provider or model is empty (`:1940-1945`).
- `onCancel` (`:1963-1971`): `wholeField?.restore()`, event, and when the target app is not in front `target.activate(options: [.activateAllWindows])`.
- A push-to-talk press closes an open panel (`cancelPushToActPanel`, `:1744`, `:1976-1981`).

### 1.10 Overlay calls made by the model
The overlay (`UntypeOverlayController`, `:4439` on) is Part B. Signature: `showNotice(_ text, detail: nil, seconds: 2.5, action: nil, renameAction: nil, renameLabel: "Name")` (`:4657-4664`). `hideAfterDelay` default is `1_200_000_000` ns (`:4787`).

| Line | Call | Trigger |
|---|---|---|
| 85, 1105 | `applyAlwaysVisible()` | launch; `overlayAlwaysVisible` changed |
| 1072, 1124, 1627 | `refreshOperators()` | settings update; pin toggled; meeting preferences |
| 1103 | `refreshTheme()` | every `updateLayout` |
| 1653 | `resetPosition()` | Settings → Reset |
| 946 | notice "Edited by hand: left as it is", 3 s | the field's edited text could not be replaced |
| 1597 | notice "Voice learned", 2 s | voice sample saved |
| 1788-1790 | `setHandsFreeHint("Enter send · tap again type · Esc cancel")`, or `"Tap again to finish"` when the key tap is refused | hotkey tapped |
| 1830 | `setHandsFreeHint(nil)` | hands-free ends |
| 1858 | notice "Discarded", 1 s | Esc in hands-free |
| 1881 | notice "Select text in another app first", 2.5 s | Push-to-Act with no external app |
| 1924 | notice "No selected text or field text found", 2.5 s | Push-to-Act with nothing to read |
| 1996, 2223, 2498 | `show(phase: "finalizing")` | Push-to-Act run; hotkey release; each streamed LLM token |
| 2008 | notice "Screenshot failed — see the event log", 2.5 s | Push-to-Act screenshot failed |
| 2189 | `show(phase: "recording")` | hotkey press |
| 2271, 2798 | `hideAfterDelay()` | transcript cleared; turn ended |
| 2621, 2970, 3476, 3574, 3581, 3586, 3599 | `hideNow()` | session reset; reminder card taken away |
| 2765, 2802 | notice `alert.short`, detail `alert.detail`, 6 s | provider / language-model alert |
| 2949 | notice "Saving the meeting transcript…", 2.5 s | meeting stop pressed |
| 2974, 3049 / 3053, 3371 | `setMeeting(start: date)` / `setMeeting(start: nil)` | meeting starts / fails or ends |
| 2985-2987 | notice "Live transcript \(which): connection lost. Still recording; connecting again…" (6 s) / "Live transcript \(which): connected again" (3 s); `which` = "of the microphone" / "of the call" | live transcription lost / back |
| 3064, 3112 | notice "No meeting is being recorded", 2.5 s | attach without a meeting |
| 3071, 3136 | notice `note` (strings in 8.4), 2.5 s | attach result |
| 3192 | notice "Voice not learned: the microphone's transcript is not filtered", 2.5 s | Only my voice without a sample |
| 3227, 3244 | notice "Naming could not start — see Events", 2.5 s | naming failed |
| 3236, 3238, 3265 | `setNamingHeard(text)`, `showNaming()`, `showNamingWorking(heard:)` | naming by voice |
| 3281 | notice "Could not rename the meeting — see Events", 2.5 s | rename failed |
| 3294-3303 | **saved card**: notice headline, detail = title (with `-` shown as spaces) or friendly date or folder name, 12 s; action = Finder with the transcript selected, or open the folder; rename button "Name" (no title yet) / "Rename" | meeting saved |
| 3329 | notice "Not saved to Apple Notes — see Events", 2.5 s | Notes failed |
| 3357, 3359 | notice "Allow Screen & System Audio Recording for untype, then try again" / "Meeting recording could not start — see Events", 2.5 s | meeting start failed |
| 3393 | notice headline only, 2.5 s | meeting ended with no transcript file |
| 3402 | notice "Naming it from your calendar…", 30 s | calendar naming |
| 3563, 3565-3570 | `updateReminderCaption(caption)`, `showReminder(id:caption:title:detail:)` | calendar reminder, only while the overlay phase is `idle` and the hotkey is up |

Saved-card headlines: "Not renamed" (3262), "Renamed" (3278), "Meeting saved" (3375), "Ended · \(minutes) min silence" (3378), "Stopped by an error" (3380).

### 1.11 Windows opened through closures
`showMainWindow(tab)` (`:406`), `showSettingsWindow(tab?)` (`:408`), `showTranscriptionWindow` (`:428`), `showAssistantWindow` (`:432`), `showVideoDigestWindow` (`:435`).

---

## 2. View structs and view-building members

### 2.1 `UntypeRootView` — `:3714-4436` (private struct)
State: `@ObservedObject var model: UntypeUIModel` (`:3716`); `@State private var showOnboarding = false` (`:3717`). No `@AppStorage`, `@Environment`, `@FocusState`, `@StateObject`. `titlebarControlHeight: CGFloat = 54` (`:3718`) is declared and never used.

Model fields read: `settings` (compactWindow, monitorSidebarExpanded, appearance, provider, protocolMode, clipboard, focusedInput, microphoneStatus, accessibilityStatus, apiKeyName, apiKeyStatus, hotkeyEnabled, hotkey, selectedMonitorTab, selectedEventsFilter), `isRunning`, `hotkeyPressed`, `sessionState`, `audioStatus`, `events`, `timeline`, `primarySessionButtonTitle`, `canExportEvents`, `canExportTranscript`.

#### `body` — `:3720-3756`
```
Group
├─ if settings.compactWindow
│   └─ UntypeMiniView(model:)            (defined :6601, another part)
│       .toolbar { compactToolbarContent }
└─ else
    NavigationSplitView(columnVisibility: monitorSidebarVisibility)
    ├─ sidebar: sidebarPane .navigationSplitViewColumnWidth(min: 200, ideal: 220, max: 260)
    └─ detail:  contentPane .frame(maxWidth: .infinity, maxHeight: .infinity)
    .navigationSplitViewStyle(.balanced)
    .frame(minWidth: 860, minHeight: 620)
    .toolbar { toolbarBrandContent }
    .overlay(alignment: .topTrailing)
      titlebarControls .padding(.top, 8) .padding(.trailing, 18)
                       .ignoresSafeArea(.container, edges: .top)   // drawn in the title-bar band
.animation(.easeInOut(duration: 0.16), value: settings.monitorSidebarExpanded)
.animation(.easeInOut(duration: 0.18), value: settings.compactWindow)
.preferredColorScheme(light | dark | nil)
.onAppear(evaluateOnboarding)
.onChange ×3 (apiKeyStatus, microphoneStatus, accessibilityStatus) → evaluateOnboarding
.sheet(showOnboarding) → UntypeOnboardingView
```

#### `settingsButton` — `:3788-3795`
Button → `model.showSettingsWindow?(nil)`; `Image("gearshape")`; help "Settings and prompts (⌘,)". Used in the compact toolbar and the title-bar capsule.

#### `compactToolbarContent` — `:3797-3811` (ToolbarContent)
```
ToolbarItem(.primaryAction): settingsButton
ToolbarItem(.primaryAction): Button → updateLayout(compactWindow: false)
    Image("rectangle.expand.vertical")   help "Exit Compact Mode"   ⌥⌘M
```

#### `toolbarBrandContent` — `:3815-3831` (ToolbarContent)
```
ToolbarItem(.navigation)
└─ Button .plain → toggle monitorSidebarExpanded
   └─ HStack(spacing: 6) .contentShape(Rectangle())
      ├─ UntypeBrandMark(size: 20)
      └─ Text "untype"  .system(size: 13, weight: .semibold)
   help: "Hide Monitor Sidebar" / "Show Monitor Sidebar"
```

#### `monitorSidebarVisibility` — `:3833-3843` (Binding)
get: expanded ? `.all` : `.detailOnly`. set: `expanded = visibility != .detailOnly`, saved only when it changed. The system sidebar toggle is not removed in code (no `.toolbar(removing: .sidebarToggle)`), so the standard toggle can appear beside the brand button *(platform note)*.

#### `titlebarControls` — `:3845-3904`
```
HStack(spacing: 10)                       // default vertical alignment: centre
├─ UntypeRecordButton(isRecording: model.isRunning, titleIdle = titleRecording = primarySessionButtonTitle)   ⌘R
├─ Button Image("arrow.clockwise")
├─ Button Image("lock.shield")            ⌥⌘P
├─ Menu { Picker inline: System / Light / Dark }  label Image(appearanceIcon)
│     .menuStyle(.borderlessButton) .menuIndicator(.hidden) .fixedSize()
├─ settingsButton
└─ Button Image("rectangle.compress.vertical")   ⌥⌘M
.controlSize(.small)
.padding(.horizontal, 10) .padding(.vertical, 7)
.background(.thinMaterial, in: Capsule(.continuous))
.overlay(Capsule(.continuous).strokeBorder(Color.primary.opacity(0.08)))   // default line width (1)
```

#### `appearanceBinding` `:3906-3911`, `appearanceIcon` `:3913-3919`
Binding on `settings.appearance` through `updateLayout(appearance:)`. Icon: light → `sun.max`, dark → `moon.fill`, else `circle.lefthalf.filled`.

#### `statusStrip` — `:3921-3969`
```
ScrollView(.horizontal, showsIndicators: false)
└─ HStack(spacing: 8) .padding(.vertical, 2)
   ├─ HStack(spacing: 6)
   │  ├─ Text(settings.provider)      .system(size: 11, weight: .semibold, design: .monospaced)  accentAmber
   │  ├─ Text "·"                     inherited font  .secondary
   │  └─ Text(settings.protocolMode)  .system(size: 11, design: .monospaced)  .secondary
   │  .padding(.horizontal, 10) .padding(.vertical, 5)
   │  .background(.thinMaterial, Capsule(.continuous))
   │  .overlay(Capsule.strokeBorder(Color.primary.opacity(0.06)))
   ├─ UntypeStatusPill "Session"      symbol record.circle.fill | circle;  value sessionState
   ├─ UntypeStatusPill "Audio"        symbol waveform;                     value audioStatus
   ├─ UntypeStatusPill "Output"       symbol outputSymbol;                 value outputLabel
   └─ UntypeStatusPill "Permissions"  symbol lock.shield;                  value permissionLabel
```
Pill data:

| Pill | Values | Tone |
|---|---|---|
| Session | `sessionState`: "idle", "starting", "stopping", or `TranscriptionSessionState.rawValue` | hotkeyPressed → recording; isRunning → accent; else off (`UntypeDesignSystem.swift:352-356`) |
| Audio | "idle", "waiting", or `active N%` / `silent N%` / `muted by push-to-talk N%` (`UntypeUISettings.swift:655-666`; silent when N <= 1) | contains "active" → recording; "muted" → warn; else off |
| Output (`:3971-3991`) | clipboard + input / clipboard / focused input / off | either on → accent, else off |
| Permissions (`:3993-4003`) | "needs mic" when the microphone status has none of "grant", "ok", "authorized"; "needs ax" when the accessibility status has none of "trust", "grant", "ok"; else "ok" | ok → ok, else warn |

#### `sidebarPane` — `:4007-4032`
```
VStack(alignment: .leading, spacing: 12)  .padding(.vertical, 8)
├─ UntypeSectionHeader("Monitor")  .padding(.horizontal, 12) .padding(.top, 6)
├─ sidebarRow("History", "clock.arrow.circlepath", tag "history", liveTone: isRunning ? .recording : nil)
├─ sidebarRow("Events", "list.bullet.indent", tag "events")
├─ UntypeSectionHeader("Status")   .padding(.horizontal, 12) .padding(.top, 8)
├─ VStack(alignment: .leading, spacing: 6)
│  ├─ statusLine "Microphone"                 value microphoneStatus
│  ├─ statusLine accessibilityPaneName        value accessibilityStatus
│  ├─ statusLine settings.apiKeyName          value apiKeyStatus
│  └─ statusLine "Hotkey"                     value hotkey | "disabled";  tone accent | off
│  .padding(10) .background(.thinMaterial, RoundedRectangle(10, .continuous)) .padding(.horizontal, 8)
└─ Spacer()
```
`accessibilityPaneName` = "Device Control and Data Access" on macOS 27 and later, "Accessibility" before (`UntypeCore/SettingsDeepLinks.swift:33, 57-59`). `apiKeyName` example: `SONIOX_API_KEY`.

#### `sidebarRow(_:systemImage:tag:liveTone:)` — `:4034-4064`
```
Button .plain → updateLayout(selectedMonitorTab: tag)     .padding(.horizontal, 8) outside
└─ HStack(spacing: 10) .padding(.horizontal, 10) .padding(.vertical, 6)
   ├─ Image(systemImage) .frame(width: 18)   selected accentAmber | Color.secondary
   ├─ Text(title) .system(size: 13, weight: selected .semibold | .medium)   selected Color.primary | Color.secondary
   ├─ Spacer()
   └─ if liveTone: Text "LIVE" .system(size: 9, weight: .bold, design: .monospaced)  liveTone.color
        .padding(.horizontal, 5) .padding(.vertical, 1)
        .background(liveTone.color.opacity(0.18), RoundedRectangle(4, .continuous))
   .background(RoundedRectangle(8, .continuous).fill(selected accentAmber.opacity(0.14) | clear))
```
No `.contentShape`, no hover style. An unselected row has a `Color.clear` fill, so whether its empty middle (the `Spacer`) takes clicks should be checked in the app.

#### `statusLine(_:value:tone:)` — `:4066-4079`
```
HStack(spacing: 6)
├─ UntypeStatusDot(tone, size: 6)
├─ Text(key)   .system(size: 11)  .secondary
├─ Spacer(minLength: 6)
└─ Text(value) .system(size: 10.5, design: .monospaced)  tone == .warn ? warnGold : Color.primary
     .lineLimit(1) .truncationMode(.middle)
```

#### `contentPane` — `:4083-4095`
```
VStack(alignment: .leading, spacing: 12)  .padding(.horizontal, 18) .padding(.vertical, 14)
├─ statusStrip
└─ selectedMonitorTab == "events" ? eventsPane : historyPane
```

#### `eventsPane` — `:4097-4166`
```
VStack(alignment: .leading, spacing: 10)
├─ HStack(alignment: .center)                      // default spacing
│  ├─ VStack(alignment: .leading, spacing: 2)
│  │  ├─ Text "Events"  .system(size: 15, weight: .semibold)
│  │  └─ Text "No events yet" | "<filtered> of <total> shown"   .caption  .secondary
│  ├─ Spacer()
│  ├─ Button Label("Copy", doc.on.doc)               disabled(!canExportEvents)
│  └─ Button Label("Save", square.and.arrow.down)    disabled(!canExportEvents)
├─ HStack(spacing: 6): eventsFilterChip × 6
└─ ScrollViewReader > ScrollView
   └─ LazyVStack(alignment: .leading, spacing: 4)  .frame(maxWidth: .infinity, alignment: .leading) .padding(10)
      ├─ empty: Text .callout .secondary .frame(maxWidth: .infinity, minHeight: 120, alignment: .center)
      │     "No events yet." | "No events match the <filter value> filter."
      └─ ForEach(enumerated, id: \.offset): Text(line)
            .system(size: 11.5, design: .monospaced)  eventLineColor(line)
            .textSelection(.enabled) .frame(maxWidth: .infinity, alignment: .leading) .id(index)
   .onChange(of: filtered.count): if count > 0 scrollTo(count - 1, anchor: .bottom)
   .background(.thinMaterial, RoundedRectangle(10, .continuous))
   .overlay(RoundedRectangle(10, .continuous).strokeBorder(Color.primary.opacity(0.06)))
```
`eventLineColor` (`:4220-4225`): contains "error" → recordingRed; contains "warning" → warnGold; else primary (error is tested first, case-insensitive).

Filter choices (`:4168-4175`): All/all, Warnings/warnings, Provider/provider, Audio/audio, Hotkey/hotkey, Protocol/protocol. Matching (`:4200-4218`), case-insensitive "contains any":

| Value | Substrings |
|---|---|
| warnings | warning, error |
| provider | soniox, elevenlabs, google, llm, provider, stt |
| audio | audio, capture, mic |
| hotkey | hotkey, ptt, push |
| protocol | protocol, operator, section |
| anything else | no filter |

#### `eventsFilterChip(label:value:)` — `:4177-4198`
```
Button .plain → updateLayout(selectedEventsFilter: value)     a11y "Filter events by <label>"
└─ Text(label) .system(size: 11, weight: .semibold)  on Color.primary | off Color.secondary
     .padding(.horizontal, 10) .padding(.vertical, 4)
     .background(Capsule(.continuous).fill(on accentAmber.opacity(0.18) | off Color.primary.opacity(0.05)))
     .overlay(Capsule(.continuous).strokeBorder(on accentAmber.opacity(0.45) | off Color.primary.opacity(0.10)))
```

#### `historyPane` — `:4227-4288`
```
VStack(alignment: .leading, spacing: 10)
├─ HStack(alignment: .center)
│  ├─ VStack(alignment: .leading, spacing: 2)
│  │  ├─ Text "History"  .system(size: 15, weight: .semibold)
│  │  └─ Text "No conversation history yet" | "<n> retained conversations"  .caption .secondary
│  ├─ Spacer()
│  ├─ Button Label("Copy", doc.on.doc)              disabled(!canExportTranscript)
│  ├─ Button Label("Save", square.and.arrow.down)   disabled(!canExportTranscript)
│  └─ Button Label("Clear", trash)                  disabled(timeline.visibleItemCount == 0)
└─ ScrollViewReader > ScrollView
   └─ LazyVStack(alignment: .leading, spacing: 14)  .frame(maxWidth: .infinity, alignment: .leading) .padding(12)
      ├─ empty: Text "No conversations recorded in this session."  .callout .secondary
      │     .frame(maxWidth: .infinity, minHeight: 140, alignment: .center)
      └─ ForEach(history): conversationHistoryTurnView(turn).id(turn.id)
   .onChange(of: conversationHistoryItemCount): scrollTo(last.id, anchor: .bottom)
   .background(.thinMaterial, RoundedRectangle(10, .continuous))
   .overlay(RoundedRectangle(10, .continuous).strokeBorder(Color.primary.opacity(0.06)))
```
Order: oldest first, live turn last.

#### `conversationHistoryTurnView(_:)` — `:4290-4341`
```
HStack(alignment: .top, spacing: 12)  .padding(10)
├─ VStack(alignment: .trailing, spacing: 3)  .frame(width: 56, alignment: .trailing)
│  ├─ Text(turn.time)    .system(size: 10.5, weight: .medium, design: .monospaced)  .secondary
│  └─ Text(turn.status)  .system(size: 9, weight: .semibold, design: .monospaced)  historyStatusColor  uppercase
└─ VStack(alignment: .leading, spacing: 6)  .frame(maxWidth: .infinity, alignment: .leading)
   ├─ Text(turn.title)   .system(size: 11, weight: .semibold)  .secondary  uppercase  tracking 0.5
   ├─ if userText: section "User said" / status "recorded" / copy .raw / accent .secondary / bg Color.primary.opacity(0.04)
   └─ ForEach(records): section(record.label, record.status, record.text)
        issue:  copy nil         accent warnGold     bg warnGold.opacity(0.12)
        output: copy .processed  accent accentAmber  bg accentAmber.opacity(0.08)
.background(.regularMaterial, RoundedRectangle(10, .continuous))
.overlay(RoundedRectangle(10, .continuous).strokeBorder(Color.primary.opacity(0.05)))
```
`historyStatusColor` (`:4410-4415`): warn/issue/error → warnGold; closed/done/recorded → accentAmber; else `.secondary`.

Data (`UntypeCore/UntypeUITimeline.swift:76-116, 293-308`): title `Conversation N` (1-based index in `turns`) or `Live conversation`; time `HH:mm:ss` or `Live`; status `closed` / `open`, or the partial's `streaming`; record labels `Refine / Translate record` (output) and `Session record` (issue); record status from `processedTranscriptStatus()` (`:2892-2906`): answered + translated, answered, refined + translated, refined, translated, processed; or `error`.

#### `conversationHistorySection(title:status:text:copyKind:accent:background:)` — `:4343-4377`
`isLong = text.count > 280`.
```
long:  DisclosureGroup (starts collapsed, no binding)
         label:   historyRowHeader(preview: first 120 characters)
         content: Text(text) .system(size: 13) .frame(maxWidth: .infinity, alignment: .leading) .textSelection(.enabled) .padding(.top, 4)
       .padding(8) .background(background, RoundedRectangle(6, .continuous))
short: VStack(alignment: .leading, spacing: 4)
         historyRowHeader(preview: nil)
         Text(text) .system(size: 13) .frame(maxWidth: .infinity, alignment: .leading) .textSelection(.enabled)
       .padding(8) .background(background, RoundedRectangle(6, .continuous))
```

#### `historyRowHeader(title:status:accent:preview:copyText:copyKind:)` — `:4379-4408`
```
HStack(spacing: 8)
├─ Text(title)  .system(size: 10.5, weight: .bold, design: .monospaced)  accent  uppercase  tracking 0.5
├─ if preview: Text "· <preview>" .system(size: 11) .secondary .lineLimit(1) .truncationMode(.tail)
├─ Spacer()
├─ if copyKind: transcriptSectionCopyButton
└─ Text(status) .system(size: 9.5, weight: .medium, design: .monospaced) .secondary      // not uppercased
```

#### `transcriptSectionCopyButton(text:kind:)` — `:4417-4435` (`@ViewBuilder`)
Only when the text is not blank. Button `.borderless`, `Image("doc.on.doc")` `.system(size: 11.5, weight: .semibold)`, frame 22 × 22, `.secondary`; help and a11y label "Copy raw" / "Copy processed output".

### 2.2 Shared components used here (defined in `UntypeDesignSystem.swift`)
`UntypeBrandMark(size: 20)` `:3822`; `UntypeRecordButton` `:3847`; `UntypeStatusPill` `:3942, 3948, 3954, 3960`; `UntypeSectionHeader` `:4009, 4015`; `UntypeStatusDot(size: 6)` `:4068`. Not used in this range: `UntypeOperatorChip`, `UntypeWaveformView`, `UntypeKbd`.

---

## 3. Controls and their configuration

### 3.1 Buttons
"automatic" = no `.buttonStyle` in code. No button in this range has a `role` or a `tint`.

| Line | Label | Style | Size | Shortcut | Disabled | Help | Action |
|---|---|---|---|---|---|---|---|
| 3789 | gearshape | automatic | `.small` in the capsule; not set in the toolbar | none (⌘, is the menu item) | | Settings and prompts (⌘,) | `showSettingsWindow?(nil)` |
| 3803 | rectangle.expand.vertical | automatic (toolbar) | | ⌥⌘M | | Exit Compact Mode | `updateLayout(compactWindow: false)` |
| 3818 | brand mark + "untype" | `.plain` | | | | Hide / Show Monitor Sidebar | toggle sidebar |
| 3847 | `UntypeRecordButton` | `.plain` inside | `.small` inherited | ⌘R | never | none | isRunning ? `stopPrimarySession()` : `startManualSession()` |
| 3856 | arrow.clockwise | automatic | `.small` | | | Refresh credentials and permission status | `refreshCredentials()` |
| 3863 | lock.shield | automatic | `.small` | ⌥⌘P | | Open permission setup | `presentPermissionSetup()` |
| 3888 | rectangle.compress.vertical | automatic | `.small` | ⌥⌘M | | Enter Compact Mode | `updateLayout(compactWindow: true)` |
| 4035 | sidebar row | `.plain` | | | | | select tab |
| 4112 | Copy, doc.on.doc | automatic | | | `!canExportEvents` | | `copyEventsExport()` |
| 4118 | Save, square.and.arrow.down | automatic | | | `!canExportEvents` | | `saveEventsExport()` |
| 4179 | filter chip | `.plain` | | | | | set filter |
| 4239 | Copy, doc.on.doc | automatic | | | `!canExportTranscript` | | `copyTranscriptExport()` |
| 4245 | Save, square.and.arrow.down | automatic | | | `!canExportTranscript` | | `saveTranscriptExport()` |
| 4251 | Clear, trash | automatic | | | `visibleItemCount == 0` | | `clearTranscriptTimeline()` |
| 4423 | doc.on.doc (22 × 22) | `.borderless` | | | | Copy raw / Copy processed output | `copyTranscriptSection` |

Record button titles (`:1728-1739`): not running "Start Listening"; captureState "recording" "Stop Recording"; "warm" "Stop Warm Session"; else "Stop Listening". It is red whenever `isRunning`, also for a warm session.

Copy and Save export the **whole** log (`events`, up to 300 lines) or the whole timeline, not the filtered view (`:2325-2331`).

### 3.2 Menu and Picker — `:3871-3884`
`Menu` `.menuStyle(.borderlessButton)`, `.menuIndicator(.hidden)`, `.fixedSize()`, help `"Appearance: \(settings.appearance.capitalized)"`. Inside: `Picker("Appearance", selection: appearanceBinding)` `.pickerStyle(.inline)` with `Label`s: System `circle.lefthalf.filled` tag "system"; Light `sun.max` tag "light"; Dark `moon.fill` tag "dark".

### 3.3 Scrolling
| Line | Container | Behaviour |
|---|---|---|
| 3922 | `ScrollView(.horizontal, showsIndicators: false)` | status strip |
| 4132-4159 | `ScrollViewReader` + `ScrollView` + `LazyVStack` (events) | on change of `filtered.count`, `scrollTo(count - 1, anchor: .bottom)`, no animation; not on first appearance |
| 4258-4281 | same (history) | on change of `conversationHistoryItemCount`, `scrollTo(last.id, anchor: .bottom)`, no animation; not on first appearance |

It scrolls even when the user has scrolled up: there is no "at the bottom" test.

### 3.4 Other
- `DisclosureGroup` `:4354` (texts over 280 characters).
- `.textSelection(.enabled)` `:4145, 4358, 4371`.
- `.contentShape(Rectangle())` `:3826`.
- Not used in this range: `Toggle`, `TextField`, `SecureField`, `TextEditor`, `Slider`, `Stepper`, `ProgressView`, `List`, `Divider`, `.contextMenu`, `.onHover`, `.onTapGesture`, gestures, `.onDrop`, `.onDrag`, `.focusable`, `.onKeyPress`, `.onExitCommand`, `.layoutPriority`.

---

## 4. SF Symbols
No use sets `imageScale`, `symbolRenderingMode` or `symbolVariant`. "inherited" = no `.font` in this range.

| Symbol | Line | Font | Colour |
|---|---|---|---|
| `gearshape` | 3792 | inherited; `.small` control in the capsule | control default |
| `rectangle.expand.vertical` | 3806 | inherited (toolbar) | control default |
| `arrow.clockwise` | 3859 | inherited, `.small` | control default |
| `lock.shield` | 3866 | inherited, `.small` | control default |
| `circle.lefthalf.filled` | 3873 (menu), 3917 (label when system) | inherited | control default |
| `sun.max` | 3874 (menu), 3915 (label when light) | inherited | control default |
| `moon.fill` | 3875 (menu), 3916 (label when dark) | inherited | control default |
| `rectangle.compress.vertical` | 3891 | inherited, `.small` | control default |
| `record.circle.fill` / `circle` | 3943 (running / not) | pill: `.caption2.weight(.semibold)` | pill tone colour |
| `waveform` | 3949 | pill, as above | tone |
| `doc.on.clipboard` / `doc.on.doc` / `keyboard` / `circle.slash` | 3955, computed 3971-3978 (both / clipboard / input / none) | pill, as above | tone |
| `lock.shield` | 3961 | pill, as above | tone |
| `clock.arrow.circlepath` | 4012 → 4039 | inherited, frame width 18 | selected accentAmber, else `Color.secondary` |
| `list.bullet.indent` | 4013 → 4039 | inherited, frame width 18 | same |
| `doc.on.doc` | 4115, 4242 | inherited (Label in button) | control default |
| `square.and.arrow.down` | 4121, 4248 | inherited | control default |
| `trash` | 4254 | inherited | control default |
| `doc.on.doc` | 4426 | `.system(size: 11.5, weight: .semibold)`, frame 22 × 22 | `.secondary` |

Pill symbol font and colour: `UntypeDesignSystem.swift:107-109`. No `NSImage(systemSymbolName:)` in this range; the menu-bar icon (`waveform` / `waveform.badge.mic`, template) is in `UntypeMenuBarController.swift:74-80`.

---

## 5. Animations

| Line | Kind | Curve / duration | What moves | Trigger |
|---|---|---|---|---|
| 3744 | `.animation(value:)` on the root | easeInOut 0.16 s | split view column, content | `monitorSidebarExpanded` |
| 3745 | `.animation(value:)` on the root | easeInOut 0.18 s | swap of the compact and full layouts | `compactWindow` |
| 238, 245 | `NSWindow.setFrame(display: true, animate: true)` | AppKit default resize time | window frame, top edge fixed | `compactWindow` |
| `UntypeDesignSystem.swift:254` | in `UntypeRecordButton` | easeInOut 0.18 s | glyph, gradient, shadow | `isRecording` |

No delay or repeat. No `withAnimation`, `.transition`, `.contentTransition`, `.symbolEffect`, `TimelineView`, `NSAnimationContext` or `CABasicAnimation`.

Timers with a visible effect:

| Line | Timer | Effect |
|---|---|---|
| 1163-1169, 1147 | every `15 * 60` s, plus once at start | Soniox balance status, History warning |
| 3481-3488 | every 15 s, run-loop mode `.common`, plus once at start | calendar refresh when older than `5 * 60` s (`:473`) or on a new day; reminder card and caption |
| 1429-1432 | 1 s steps, from 4 (`:1316`) | dictionary countdown text |
| 1524-1527 | 1 s steps, from 8 (`:1478`) | voice-learning countdown text |

---

## 6. System colours, materials and fonts

### 6.1 Colours
| Colour | Lines |
|---|---|
| `Color.primary` (full) | 4044, 4075, 4184, 4224 |
| `Color.primary.opacity(0.04)` | 4319 |
| `Color.primary.opacity(0.05)` | 4189 (fill), 4339 (stroke) |
| `Color.primary.opacity(0.06)` | 3939, 4163, 4285 (strokes) |
| `Color.primary.opacity(0.08)` | 3902 (stroke) |
| `Color.primary.opacity(0.10)` | 4193 (stroke) |
| `.secondary` / `Color.secondary` | 3929, 3932, 4041, 4044, 4071, 4109, 4138, 4184 …+9 (4236, 4264, 4296, 4308, 4318, 4396, 4406, 4414, 4431) |
| `Color.clear` | 4059 |
| accentAmber | 3927, 4041, 4328, 4413 |
| accentAmber 0.08 / 0.14 / 0.18 / 0.45 | 4329 / 4059 / 4189 / 4193 |
| warnGold | 4075, 4223, 4328, 4412 |
| warnGold 0.12 | 4329 |
| recordingRed | 4222 |
| `liveTone.color` (always `.recording` = recordingRed here) and its 0.18 | 4049, 4052 |

No `.tertiary`, `.accentColor`, `Color(nsColor:)`, `.red` or other system colours in this range.

### 6.2 Materials
| Material | Lines |
|---|---|
| `.thinMaterial` | 3899 (capsule), 3936 (capsule), 4026 (radius 10), 4160 (radius 10), 4282 (radius 10) |
| `.regularMaterial` | 4336 (radius 10) |

No `NSVisualEffectView`. The sidebar's own background is the one `NavigationSplitView` gives; none is set in code.

### 6.3 Fonts
| Font | Lines |
|---|---|
| `.system(size: 15, weight: .semibold)` | 4104, 4233 |
| `.system(size: 13)` | 4356, 4369 |
| `.system(size: 13, weight: .semibold)` | 3824, 4043 (selected) |
| `.system(size: 13, weight: .medium)` | 4043 (not selected) |
| `.system(size: 11)` | 4070, 4395 |
| `.system(size: 11, weight: .semibold)` | 4183, 4307 |
| `.system(size: 11, weight: .semibold, design: .monospaced)` | 3926 |
| `.system(size: 11, design: .monospaced)` | 3931 |
| `.system(size: 11.5, design: .monospaced)` | 4143 |
| `.system(size: 11.5, weight: .semibold)` | 4427 (symbol) |
| `.system(size: 10.5, design: .monospaced)` | 4074 |
| `.system(size: 10.5, weight: .medium, design: .monospaced)` | 4295 |
| `.system(size: 10.5, weight: .bold, design: .monospaced)` | 4389 |
| `.system(size: 9.5, weight: .medium, design: .monospaced)` | 4405 |
| `.system(size: 9, weight: .bold, design: .monospaced)` | 4048 |
| `.system(size: 9, weight: .semibold, design: .monospaced)` | 4298 |
| `.caption` | 4108, 4235 |
| `.callout` | 4137, 4263 |

*(platform note)* macOS text styles: body 13, callout 12, caption 10, caption2 10.
Tracking 0.5: 4310, 4392. `.textCase(.uppercase)`: 4300, 4309, 4391.

---

## 7. AppKit / system pieces

| Piece | Lines | Configuration |
|---|---|---|
| Main menu, `windowsMenu` | 285-338 | see 1.3 |
| `NSHostingView` | 109 | content view of the main window |
| `NSSavePanel` | 2361-2372 | see 1.6 |
| `NSPasteboard` | 2125, 2294, 2335 | through `MacOSClipboardWriter.writeToSystemPasteboard`: general pasteboard, `clearContents()`, `setString(_, forType: .string)` (`MacOSClipboardWriter.swift:16-25`). The screenshot goes through `WindowScreenshotCapture.copyToClipboard` (767-774); meeting attachments are read by `MeetingClipboardContent.read()` (3067) |
| `NSWorkspace.shared.open` | 3299, 3337 | meeting folder. 3337 opens the last meeting's folder, or else the configured one |
| `NSWorkspace.activateFileViewerSelecting` | 3297 | selects the transcript in Finder |
| `NSWorkspace` observer | 624-638 | `didActivateApplicationNotification`, queue `.main`: remembers the last external app for focused-input delivery. Never removed |
| `NSRunningApplication.activate` | 988, 1044 (`[]`); 1007, 1969, 2082, 2111 (`[.activateAllWindows]`) | brings the target app back |
| macOS notifications | 1299-1303, 2775, 3384 | `UntypeUserNotifier.shared.post(title:body:identifier:)`. Balance used up: title "untype can't transcribe", identifier `soniox_billing`; alerts: title, body and key of the alert |
| Key tap | 496-500, 1770-1803 | `UntypeReturnEscapeKeyTap`: while hands-free, Enter = type and send, Esc = discard |
| Synthetic keys | 1031, 2115 | `LiveKeyboardPoster.postReturn()`, `SelectedTextReader.pressBackspace(times:)` |
| System volume | 3143-3174 | lowered while dictating into the assistant window, then put back |
| Appearance | 3746, 3758-3764 | `.preferredColorScheme`: light / dark / nil. No `NSApp.appearance` in `Sources/UntypeMac`; the overlay is told with `refreshTheme()` (1103) |
| Tooltips `.help` | 3794, 3808, 3829, 3861, 3868, 3884, 3893, 4432 | texts in 3.1 and 3.2 |
| SwiftUI shortcuts | 3809, 3854, 3869, 3894 | ⌥⌘M, ⌘R, ⌥⌘P, ⌥⌘M |
| Accessibility labels | 4197, 4433 | "Filter events by \(label)", "Copy \(kind.displayName)". No identifiers. The icon-only title-bar buttons have only `.help` |

UserDefaults that affect this window: `untype.windowDetached`, the frame autosave `untype.detachedWindow`, `untype.onboardingSkippedAt` (skip lasts 24 h). Layout settings are in `~/.tool-agents/untype/ui-state.json` (`UntypeUISettings.swift:679-684`).

Not in this range: `NSStatusItem`, `NSPopover`, `NSAlert`, `NSOpenPanel`, `NSSharingService` / `ShareLink`, `NSCursor`, `NSEvent` monitors, `NSViewRepresentable`, `NSHostingController`, drag and drop.

---

## 8. Strings built by formatting

### 8.1 In the views
| Line | Format |
|---|---|
| 3884 | `Appearance: \(appearance.capitalized)` → System / Light / Dark |
| 4107 | `\(filtered.count) of \(model.events.count) shown` |
| 4136 | `No events match the \(filter) filter.` (the value, lower case) |
| 4197 | `Filter events by \(label)` |
| 4234 | `\(history.count) retained conversations` (no singular form: "1 retained conversations") |
| 4394 | `· \(preview)`, preview = `text.prefix(120)`, no ellipsis added |
| 4432, 4433 | `Copy \(kind.displayName)` → "Copy raw" / "Copy processed output" |
| 2363 | `Save \(kind.displayName.capitalized)` (save panel title) |

### 8.2 Status texts of the model, shown in Settings and elsewhere
| Line | Format |
|---|---|
| 1193 | `The balance needs a Soniox organization API key; the transcription key cannot read it. \(SonioxBalanceClient.howToGetKey)` |
| 1275 | `\(identity.model) (from AZURE_OPENAI_DEPLOYMENT)` |
| 1289 | `\(usd) left · checked at \(time)`; usd = `$%.2f` (`SonioxBalance.swift:155-157`), time = localized short time |
| 1308 | `Balance not read (\(time)): \(message)` |
| 1341 | `The dictionary could not be saved: \(error)` |
| 1430 | `Listening: say “\(term)” now… \(left)` |
| 1458 | `More than the word was heard. Press Teach and say only “\(term)”.` |
| 1467 | `“\(term)” was heard correctly.` |
| 1469 | `Heard as “\(form)”. From now on untype writes “\(term)” for it.` |
| 1471 | `Heard as “\(form)”, which untype already writes as “\(term)”.` |
| 1473 | `Heard as “\(cleaned)”, which already stands for “\(other)”.` |
| 1525 | `Listening: read a sentence aloud now… \(left)` |
| 1591 | `The voice sample could not be saved: \(error)` |
| 1595-1598 | `Learned: a \(seconds) s sample of your voice is saved.`, seconds = `%.1f` |
| 1604 | `Too little speech was heard (\(words) pieces). Read a full sentence and try again.` |
| 3540 | `1 meeting today` / `\(n) meetings today` |
| 3544 | `\(count) · next: \(subject) at \(HH:mm)` |

### 8.3 Overlay cards
| Line | Format |
|---|---|
| 2985-2987 | `Live transcript \(which): connection lost. Still recording; connecting again…` / `Live transcript \(which): connected again` |
| 3293 | detail: title with `-` → space, else `Today HH:mm` / `Yesterday HH:mm` / `d MMM HH:mm` (`MeetingTranscript.swift:643-662`), else the folder name |
| 3378 | `Ended · \(minutes) min silence` |
| 3561 | caption: `Starting now` (< 2 min) / `Started \(minutes) min ago` (`MeetingCalendar.swift:333-336`) |
| 3569 | detail: `Teams` or `In person`, ` · `, `1 person` or `\(n) people` (`MeetingCalendar.swift:339-343`) |

### 8.4 Transcription window notes (also shown as overlay notices where noted in 1.10)
| Line | Format |
|---|---|
| 3018-3020 | `No sentence has ended yet: nothing to put in the transcript` / `Ended at the last full stop: \(lines) line` + `s` unless 1 + ` added` |
| 3069 | `Nothing to attach: the clipboard has no text, picture or file` |
| 3086, 3098, 3101 | `The line could not be deleted: the recording has ended` / `The attachment could not be deleted: the recording has ended` / `The attachment could not be deleted — see Events` |
| 3129-3133 | `Could not attach — see Events` / `Attached at \(time): \(summary)` / `Attached at \(time): \(summary) · \(n) failed — see Events` |
| 3321 | Apple Notes title: `Meeting · \(date)` or `\(title) · \(date)` |

### 8.5 Event lines
Every string given to `appendEvent` is a row in the Events pane. `appendEvent` (`:3624-3633`) drops a line equal to the previous one, writes to the log file, and keeps the last 300. The full verbatim list is the appendix at the end of this file.

---

## 9. Behaviour to keep or decide on
Read from the code; not run.

1. **"not trusted" counts as trusted.** The accessibility status is `"trusted"` or `"not trusted"` (`MacOSPermissionStatus.swift:17`), and both `UntypeStatusToneMap.accessibility` (`UntypeDesignSystem.swift:338-343`) and `permissionLabel` (`:3995`) test `contains("trust")`. So a missing Accessibility grant shows a green dot, never "needs ax", and never opens the onboarding by itself.
2. **Microphone "not determined" and "restricted"** give tone off (grey dot), but the Permissions pill shows "needs mic" and the onboarding opens.
3. **LIVE and the red record button mean "session running", not "recording"**: `isRunning` is also true for the idle warm push-to-talk session (`:2384`, `:2640-2650`).
4. **The saved window size loses the title-bar/toolbar height.** The size is saved from `contentLayoutRect` (`:265`) but used as the full content size (`:95-96`, `:241-244`) of a `.fullSizeContentView` window. Compact and back therefore gives a slightly shorter window, down to the point where the 620 minimum stops the saving. At launch the autosaved frame hides this.
5. **The compact and normal window share one frame autosave name**, and the frame is restored after the size from settings is applied.
6. **Events stop following the end at 300 rows.** With the "all" filter `filtered.count` stays 300 once the cap is reached, so the scroll `onChange` (`:4154`) no longer fires. Row ids are offsets, so rows shift under a fixed id.
7. **The live turn does not keep the view at the end while it grows**: `conversationHistoryItemCount` does not change when the partial text gets longer.
8. **`updateLayout` does real work each call**: it saves the settings file and refreshes the overlay (`:1090-1106`), also for every resize step.
9. **Two controls share ⌥⌘M**, never on screen together: enter compact (`:3894`) and exit compact (`:3809`).
10. **Settings with a width under 860 or a height under 620 are refused** by `normalized()` (`UntypeUISettings.swift:179-184`).

---

## Appendix — every `appendEvent` argument, verbatim Swift, by line

```
83: "diagnostic.info: [untype] running untype \(UntypeAppVersion.current.label)"
135: line
148: line
161: line
582: "diagnostic.warning: \(errorMessage)"
610: "prompts.reloaded: \(names.joined(separator: ", "))"
612: "diagnostic.info: [untype] restarting warm push-to-talk session to apply the prompts"
615: "diagnostic.info: [untype] the running session keeps its prompts; they apply from the next session"
660: "diagnostic.info: [untype] focused-input target captured: \(name) (\(reason))"
703: "diagnostic.warning: [untype] screenshot: no app window in front to capture"
728: "diagnostic.warning: [untype] window text: no app window in front to read"
740: "diagnostic.info: [untype] window text captured (\(name), \(captured.text.count) characters\(captured.truncated ? ", cut at the limit" : ""), \(milliseconds) ms)"
746: "diagnostic.warning: [untype] window text: \(message)"
759: "diagnostic.info: [untype] screenshot captured (\(name), \(image.pixelWidth)×\(image.pixelHeight), \(image.data.count / 1024) KB)"
762: "diagnostic.warning: [untype] screenshot: \(error.localizedDescription)"
770: "diagnostic.info: [untype] screenshot copied to the clipboard"
772: "diagnostic.warning: [untype] screenshot: \(error.localizedDescription)"
779: "diagnostic.info: [untype] selected text captured (\(text.count) characters, \(method), \(settings.selectionRole))"
785: "diagnostic.info: [untype] no selected text found"
802: "diagnostic.info: [untype] sentence around the cursor not captured: \(reason)"
807: "diagnostic.info: [untype] sentence around the cursor captured (\(anchor.span.before.count) characters before, \(anchor.span.after.count) after)"
828: "diagnostic.info: [untype] the edited text in the field is replaced with the processed text (selected with \(method))"
831: "diagnostic.info: [untype] the edited text in the \(anchor.name) was erased and the processed text typed"
834: "diagnostic.info: [untype] the edited text in the \(anchor.name) was erased; the processed text has a line break and is pasted"
861: "diagnostic.info: [untype] the sentence around the cursor is replaced with the refined sentence (selected with \(method))"
864: "diagnostic.info: [untype] sentence not selected: \(reason)"
868: "diagnostic.warning: [untype] the sentence around the cursor could not be selected in the field; only the dictated part is delivered"
871: "diagnostic.warning: [untype] the sentence around the cursor could not be selected in the field; the dictation is delivered as spoken"
889: "diagnostic.info: [untype] a virtual machine or remote desktop is in front: the text is pasted at release, not typed live"
894: "diagnostic.info: [untype] the dictated text can\(turnFieldAnchor.map { " be read back from the field (\($0.name))" } ?? "not be read back from the field")"
928: "diagnostic.info: [untype] the text was edited in the field during the dictation: the field's text is processed (\(anchor.name), \(text.count) characters; \(typer.typedText.count) were dictated)"
931: "diagnostic.info: [untype] the dictated text was not read back from the field: \(reason)"
936: "diagnostic.info: [untype] the text was typed over during the dictation: the text as typed is processed (\(text.count) characters; \(typer.typedText.count) were dictated)"
945: "diagnostic.warning: [untype] the text edited during the dictation was left as it is in the field: \(reason)"
960: "diagnostic.info: [untype] the text was edited by hand during the dictation and nothing processes it: the field is left as it is"
989: "diagnostic.warning: [untype] could not bring back the app the dictation started in: \(name)"
995: "diagnostic.info: [untype] focused-input target brought back (dictation started there): \(name)"
1004: "diagnostic.warning: [untype] focused-input target unavailable; focus the target edit control before releasing push-to-talk"
1009: "diagnostic.info: [untype] focused-input target restored: \(target.localizedName ?? "external app")"
1011: "diagnostic.warning: [untype] could not restore focused-input target: \(target.localizedName ?? "external app")"
1032: "diagnostic.info: [untype] Return pressed after delivery (turn finished with Enter)"
1034: "diagnostic.warning: [untype] Return not pressed: the text was not delivered to the app the dictation started in"
1045: "diagnostic.info: [untype] focus returned to \(application.localizedName ?? "the app in use")"
1073: "config.saved: settings updated"
1075: "diagnostic.warning: \(error.localizedDescription)"
1108: "diagnostic.warning: \(error.localizedDescription)"
1126: "diagnostic.warning: \(error.localizedDescription)"
1136: "config.saved: only my voice \(voiceFilter.isOn ? "on" : "off")"
1139: "diagnostic.warning: \(error.localizedDescription)"
1154: "config.saved: low balance warning \(settings.balanceAlert.isOn ? "below \(BalanceWarningPolicy.formatUsd(thresholdUsd ?? 0))" : "off")"
1158: "diagnostic.warning: \(error.localizedDescription)"
1256: "diagnostic.info: [untype] language model check (\(slot.rawValue)): \(LLMConnectionCheck.summary(outcome))"
1258: "diagnostic.info: [untype] language model check (\(slot.rawValue)) answer: \(detail)"
1290: "diagnostic.info: [untype] soniox balance \(BalanceWarningPolicy.formatUsd(balance.availableUsd))"
1294: "diagnostic.warning: \(warning)"
1304: "diagnostic.info: [untype] user alerted: soniox balance used up"
1309: "diagnostic.warning: \(message)"
1338: "config.saved: dictionary (\(changed.entries.count) words, \(changed.entries.reduce(0) { $0 + $1.heardAs.count }) heard forms)"
1342: "diagnostic.warning: [untype] dictionary: \(error.localizedDescription)"
1405: "diagnostic.info: [untype] dictionary: listening to a word"
1452: "diagnostic.info: [untype] dictionary: nothing was heard"
1457: "diagnostic.info: [untype] dictionary: more than a word was heard (\(words) words)"
1466: "diagnostic.info: [untype] dictionary: the word was heard correctly"
1501: "diagnostic.info: [untype] only my voice: learning your voice"
1543: "diagnostic.info: [untype] only my voice: \(status)"
1583: "diagnostic.info: [untype] \(text)"
1596: "diagnostic.info: [untype] only my voice: a \(seconds) s sample of your voice was saved (from \(words) pieces of words)"
1615: "config.saved: hands-free settings"
1617: "diagnostic.warning: \(error.localizedDescription)"
1629: "config.saved: meeting recording settings"
1631: "diagnostic.warning: \(error.localizedDescription)"
1644: "config.saved: overlay position \(position.map { "set to \(Int($0.x)),\(Int($0.y))" } ?? "reset")"
1646: "diagnostic.warning: \(error.localizedDescription)"
1667: "config.saved: push-to-act choices remembered"
1669: "diagnostic.warning: \(error.localizedDescription)"
1704: "credentials.saved: \(parts.joined(separator: "; ")) -> ~/.tool-agents/untype/.env"
1791: "diagnostic.info: [untype] push-to-talk tapped: recording hands-free until Enter (type and send), \(settings.hotkey) (type only) or Esc (discard) (\(source))"
1793: "diagnostic.warning: [untype] Enter and Esc cannot be caught (macOS did not allow the key tap); press \(settings.hotkey) to finish the turn"
1798: "diagnostic.info: [untype] hands-free: \(answer)"
1801: "diagnostic.info: [untype] hands-free: you end the sentences (no full stop at a pause\(pause == nil ? "" : " shorter than \(Int(HandsFreePreferences.pausePeriodSeconds)) s"), a capital only after one)"
1811: "diagnostic.info: [untype] hands-free turn finished: \(finish.rawValue) (\(source))"
1839: "diagnostic.info: [untype] push-to-talk discarded before it started (\(source))"
1855: "diagnostic.info: [untype] push-to-talk discarded (\(source))"
1871: "diagnostic.info: [untype] push-to-act ignored: the previous one is still open or running"
1875: "diagnostic.warning: [untype] push-to-act ignored while a dictation turn is in progress"
1880: "diagnostic.warning: [untype] push-to-act: select text in another app first"
1885: "diagnostic.info: [untype] push-to-act (\(source))"
1922: "diagnostic.warning: [untype] push-to-act: no selected text and no text in the active field (\(method))"
1927: "diagnostic.info: [untype] selected text captured (\(selected.count) characters, \(method), push-to-act, \(target.localizedName ?? "unknown app")\(anchor == nil ? "" : ", anchored"))"
1966: "diagnostic.info: [untype] push-to-act cancelled"
1994: "diagnostic.info: [untype] push-to-act run (\(Self.pushToActModelLabel(choice.model)) LLM, translation \(choice.translationPolicy.rawValue)\(choice.screenshot ? ", screenshot" : ""))"
2036: "diagnostic.info: [untype] push-to-act: the selection could not be replaced in place; using focused-input delivery"
2064: "protocol.event: \(line.trimmingCharacters(in: .whitespacesAndNewlines))"
2070: "\(warning ? "diagnostic.warning" : "diagnostic.info"): \(text)"
2089: "session.error: \(uiDiagnosticLine(error))"
2120: "diagnostic.info: [untype] push-to-act: terminal prompt cleared (\(prompt.text.count) characters)"
2150: "diagnostic.warning: [untype] push-to-talk ignored because the hotkey is disabled"
2154: "diagnostic.warning: [untype] push-to-talk ignored while a manual session is running"
2164: "diagnostic.info: [untype] push-to-talk queued until the previous turn is delivered (\(source))"
2193: "diagnostic.warning: [untype] push-to-talk found a stopped session; starting a new one"
2201: "diagnostic.info: [untype] push-to-talk started (\(source))"
2208: "diagnostic.warning: [untype] push-to-talk released before the previous turn was delivered; nothing was recorded (\(source))"
2218: "diagnostic.info: [untype] push-to-talk stopped (\(source))"
2253: "diagnostic.info: [untype] per-turn operators switched off: \(names.joined(separator: ", "))"
2260: "diagnostic.info: [untype] new Ask conversation"
2270: "transcript.cleared"
2295: "transcript.\(payload.kind.eventName).copied"
2297: "diagnostic.warning: \(error.localizedDescription)"
2316: "session.state: quitting"
2340: "export.copied: \(copied.kind.displayName)"
2344: "diagnostic.warning: \(error.localizedDescription)"
2354: "export.saved: \(document.kind.displayName)"
2357: "diagnostic.warning: Could not save \(document.kind.displayName): \(error.localizedDescription)"
2389: "session.state: starting"
2402: settings.provider == STTProvider.soniox.rawValue … ? "diagnostic.warning: [untype] only my voice is on but your voice is not learned yet (Settings → Speech → Learn); all voices are transcribed" : "diagnostic.warning: [untype] only my voice works with Soniox only; all voices are transcribed")
2409: "diagnostic.info: [untype] preparing UI session arguments"
2412: "diagnostic.info: [untype] resolving UI session configuration"
2425: "diagnostic.warning: \(warning)"
2430: "diagnostic.info: [untype] creating UI runtime"
2442: "protocol.event: \(line.trimmingCharacters(in: .whitespacesAndNewlines))"
2471: "diagnostic.warning: [untype] the app the dictation started in did not come to the front; the text goes to the app in front"
2513: "diagnostic.info: [untype] starting UI runtime"
2528: "session.error: \(uiDiagnosticLine(error))"
2568: "session.error: \(uiDiagnosticLine(failure))"
2571: "diagnostic.warning: [untype] warm push-to-talk restart skipped after runtime failure"
2622: "session.state: idle (\(reason))"
2648: "diagnostic.info: [untype] push-to-talk warmed"
2708: "diagnostic.info: [untype] recycling warm push-to-talk session"
2722: "diagnostic.warning: [untype] push-to-talk session ended unexpectedly (\(failure.map(uiDiagnosticLine) ?? reason))"
2733: "diagnostic.warning: [untype] push-to-talk not re-warmed: fix the provider account or configuration, then press the hotkey again"
2749: "diagnostic.warning: [untype] push-to-talk not re-warmed: fix the configuration, then toggle the hotkey"
2776: "diagnostic.info: [untype] user alerted: \(alert.key)"
2788: "diagnostic.info: [untype] language model step not run: \(failure.cause.tag) (\(failure.llm.map { "\($0.provider.rawValue)/\($0.model)" } ?? "no model"))"
2812: "diagnostic.warning: [untype] \(problem.provider) is not set up correctly; the \(problem.slot.label) is left out of the session: \(problem.reason)"
2823: "diagnostic.info: [untype] re-warming push-to-talk in \(seconds) s"
2857: "diagnostic.warning: \(error.localizedDescription)"
2869: "transcript.partial: \(text)"
2877: "transcript.final: \(text)"
2884: "transcript.turn_boundary"
2888: "transcript.processed: \(text)"
2924: "session.state: \(state.rawValue)\(reason.map { " (\($0))" } ?? "")"
2929: "ready: \(message)"
2931: "\(warning ? "diagnostic.warning" : "diagnostic.info"): \(message)"
2976: line
3021: "diagnostic.info: [untype] meeting lines ended at the last full stop on request: \(lines)"
3031: "diagnostic.info: [untype] meeting lines ended at the last full stop for the assistant: \(lines)"
3084: "diagnostic.info: [untype] meeting line deleted from the transcript on request (\(line.segment.text.count) characters, at \(MeetingTranscriptFormat.timestamp(line.segment.startMs)))"
3096: "diagnostic.info: [untype] meeting attachment #\(shown.id) deleted on request"
3102: "diagnostic.warning: [untype] meeting attachment could not be deleted: \(error.localizedDescription)"
3122: "diagnostic.info: [untype] meeting attachment saved at \(time) (\(source)): \(result.summary); \(bytes) bytes"
3125: "diagnostic.warning: [untype] meeting attachment could not be saved: \(failure)"
3153: "diagnostic.info: [untype] sound lowered while dictating to the assistant (\(Int(((current ?? 0) * 100).rounded()))% → \(Int((quiet * 100).rounded()))%)"
3156: "diagnostic.warning: [untype] the sound could not be lowered while dictating to the assistant: this output has no volume untype can set"
3170: "diagnostic.info: [untype] sound back to \(Int((volume * 100).rounded()))%"
3172: "diagnostic.info: [untype] sound left as it is: it was changed during the dictation"
3191: "diagnostic.warning: [untype] meeting: only my voice is on but your voice is not learned yet (Settings → Speech → Learn); everything the microphone hears is transcribed"
3202: "diagnostic.info: [untype] meeting: no usable voice sample (Settings → Speech → Learn), so the people at the microphone are numbered and nobody is marked as you"
3226: "diagnostic.warning: [untype] meeting naming could not start: \(error.localizedDescription)"
3243: "diagnostic.warning: [untype] meeting naming could not start: \(error.localizedDescription)"
3277: "diagnostic.info: [untype] meeting named: \(renamed.lastPathComponent)"
3280: "diagnostic.warning: [untype] meeting could not be renamed: \(error.localizedDescription)"
3315: "diagnostic.warning: [untype] meeting transcript not saved to Apple Notes: the transcript file is empty or cannot be read"
3326: "diagnostic.info: [untype] meeting transcript saved to Apple Notes (folder “\(AppleNotesWriter.folderName)”, \(characters) characters)"
3328: "diagnostic.warning: [untype] meeting transcript not saved to Apple Notes: \(error.localizedDescription)"
3355: "diagnostic.warning: [untype] meeting recording could not start: \(message)"
3385: "diagnostic.info: [untype] user alerted: \(alert.key)"
3438: "diagnostic.info: [untype] meeting named from the calendar: \(renamed.lastPathComponent)"
3442: "diagnostic.warning: [untype] meeting could not be named from the calendar: \(error.localizedDescription)"
3456: "diagnostic.warning: [untype] the calendar title model did not answer; using the calendar subject"
3526: "diagnostic.warning: [untype] calendar: \(message)"
3571: "diagnostic.info: [untype] meeting reminder: \(due.subject)"
3585: "diagnostic.info: [untype] meeting reminder: Record (\(meeting.subject))"
3597: "diagnostic.info: [untype] meeting reminder: dismissed (\(meeting.subject))"
3615: "diagnostic.warning: [untype] calendar: \(calendarStatus)"
3680: "audio.input: \(label); mic bytes \(snapshot.byteCount); \(route)"
```
