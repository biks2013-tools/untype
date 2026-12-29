# UI inventory, part B: overlay, caret indicator, credentials editor, onboarding, mini view, hotkey monitors

Sources (all under `Sources/UntypeMac/` of https://github.com/BikS2013-tools-history/untype-s):

- `NUL` = `NativeUntypeUILauncher.swift` lines 4439–7773 (read in full). References outside that range are marked "(outside range)" and given only where a view here depends on them.
- `OL` = `UntypeOverlayLayout.swift` (whole file, 184 lines)
- `CI` = `CaretIndicator.swift` (whole file, 334 lines)
- `DS` = `UntypeDesignSystem.swift` (named only; token values repeated where needed)

Text marked **Derived** is arithmetic or inference from the code, not a literal in it.

Conventions: font shorthand `sys 11 semibold rounded` = `.system(size: 11, weight: .semibold, design: .rounded)`. All `RoundedRectangle`/`Capsule` below are `style: .continuous` unless noted. `strokeBorder(x)` without `lineWidth` = SwiftUI default 1. AppKit y goes up; SwiftUI y goes down.

---

## 1. Windows / panels / popovers / sheets / menus / alerts / file dialogs

Summary: this range creates **two NSPanels** (overlay, caret indicator) and **one SwiftUI `.sheet`** (credentials, from onboarding). There is **no** NSAlert, `.alert`, `.confirmationDialog`, `.popover`, `Menu`, `.contextMenu`, `.fileImporter`, NSOpenPanel or NSSavePanel in the range. `UntypeCredentialsEditorView`, `UntypeOnboardingView` and `UntypeMiniView` are contents hosted by others.

### 1.1 Overlay panel (`UntypeOverlayController.createPanel`, NUL:4970-4998)

| Property | Value | Line |
|---|---|---|
| Class | plain `NSPanel` (no subclass, so `canBecomeKey`/`canBecomeMain` are not overridden; **Derived**: a borderless panel answers false to both) | 4971 |
| contentRect | `NSRect(x: 0, y: 0, width: layout.width, height: layout.height)` = 0,0,**274×84** (OL:15-16) | 4972 |
| styleMask | `[.borderless, .nonactivatingPanel]` | 4973 |
| backing / defer | `.buffered` / `false` | 4974-4975 |
| level | `.statusBar` | 4977 |
| collectionBehavior | `[.canJoinAllSpaces, .fullScreenAuxiliary, .stationary, .ignoresCycle]` | 4978 |
| isOpaque | `false` | 4979 |
| backgroundColor | `.clear` | 4980 |
| ignoresMouseEvents | initially `true`, then toggled 30×/s by the mouse follower | 4984, 4964-4967 |
| becomesKeyOnlyIfNeeded | `true` | 4985 |
| hidesOnDeactivate | `false` | 4986 |
| isReleasedWhenClosed | `false` | 4987 |
| hasShadow | `false` | 4988 |
| animationBehavior | `.utilityWindow` (AppKit's own order-in/out animation) | 4989 |
| contentView | `UntypeOverlayHostingView(rootView: UntypeOverlayView(controller: self))`, frame 0,0,274×84, `autoresizingMask = [.width, .height]`, `wantsLayer = true`, `layer?.masksToBounds = true` (anything outside 274×84 is clipped) | 4990-4996 |

Not set anywhere (AppKit defaults): `isMovableByWindowBackground`, `titleVisibility`, `titlebarAppearsTransparent`, min/max size, autosave name, delegate, `appearance`. No delegate callbacks.

**Position**
- Default frame (OL:24-31): `x = visibleFrame.midX - width / 2`, `y = visibleFrame.minY + bottomOffset`, width 274, height 84, `bottomOffset` **46** (OL:17). `visibleFrame` is that of `overlayScreen()`.
- `overlayScreen()` (NUL:5000-5003): first screen whose `frame` contains `NSEvent.mouseLocation`, else `NSScreen.main`.
- Saved place `savedFrame()` (NUL:4894-4904): `settings.overlayPosition` (x, y = panel origin, bottom-left, global AppKit coordinates) with size 274×84, used only if some screen's `frame` contains the frame's **centre** point; otherwise nil (falls back to default).
- On creation: `savedFrame() ?? layout.panelFrame(in: overlayScreen.visibleFrame)`, `setFrame(_, display: true)` (NUL:4602-4604), not animated.
- When `show(phase:)` is called while already visible: if there is no saved frame and `panel.screen != overlayScreen()`, it jumps to the default frame on the screen under the mouse (NUL:4584-4591). Nothing re-centres it between `show` calls.
- Content never changes the size: fixed 274×84. Frames are **never animated**.
- Reset (`resetPosition`, NUL:4937-4943): clears `dragStart`, saves nil position, `setFrame(default, display: true)`.

**Show / hide**
- `show(phase:)` NUL:4570-4607: cancels hide task; sets phase; clears `notice`, `noticeAction`, `noticeRenameAction`, `noticeDetail`, `reminderMeetingID`; if phase ≠ "idle" and a drag is in progress, `endDrag()`; if not visible: **closes the old panel and makes a fresh one** (window-server pinning to one Space, comment 4592-4596), resets `displayedGain = 1`, `lastTraceUpdate = nil`, positions, `orderFrontRegardless()` (4605), starts the mouse follower. Does **not** activate the app, never key.
- `hideNow()` NUL:4809-4826: phase = "idle"; clears notice/reminder fields; updates caret indicator; if `overlayAlwaysVisible == true || meetingStart != nil` stays (or is shown idle) and returns; else stops the mouse follower and `orderOut(nil)`.
- `hideAfterDelay(nanoseconds:)` NUL:4787-4807: default **1_200_000_000 ns** (1.2 s); a newer timer cancels the older. When it fires: if `noticeAction != nil && pointerInside`, re-arm for **2_000_000_000 ns** (2 s) and stay; else `hideNow()`.
- `applyAlwaysVisible()` NUL:4611-4620: only when phase is "idle": show idle if always-visible or a meeting runs, else `hideNow()`.
- `setMeeting(start:)` NUL:4635-4649: sets `meetingStart`; non-nil closes the tray; resets meeting gain (1) and clock; shows idle if not visible; nil + idle + not always visible → `hideNow()`.
- `destroy()` NUL:4828-4835: cancels timers and taps, closes the panel.
- `applyPanelVisibility()` NUL:4551-4557: `alphaValue` 0 when `phase == "finalizing" && processingShownAtCaret && overlayAlwaysVisible != true`, else 1. Instant, no animation. (It does not look at `meetingStart`, see "Surprises".)

**Mouse handling**
- Timer `1.0 / 30.0` s, repeating, `RunLoop.main` `.common` mode (NUL:4844-4850), plus an immediate first call. It polls because a mouse-ignoring panel gets no events (comment 4837-4841).
- `followMouse()` NUL:4861-4890:
  1. If no panel / not visible / `alphaValue <= 0`: hoveredChip nil, pointerInside false.
  2. `pointerInside = frame.contains(mouse)`. Outside: hoveredChip nil.
  3. `location = (mouse.x - frame.minX, frame.maxY - mouse.y)` (top-left origin).
  4. Candidates: every reported `chipFrames` entry whose rect expanded by **3 pt** on each side (`insetBy(dx: -3, dy: -3)`) contains `location`, skipping, **while the tray is closed**, keys: prefix `translate:`, `settings`, `transcription`, `attach`, prefix `pin:`.
  5. Winner: any `pin:` key first, else the alphabetically first key (`touched.sorted().first`).
  6. Tray opens (`trayOpen = true`) if `phase == "idle"`, tray closed, and the winner is a one-character key (an operator chip) or is `meeting` with no meeting running.
  7. `hoveredChip = winner ?? (phase == "idle" && trayOpen ? "tray" : nil)`.
- `setHoveredChip` NUL:4956-4968: no-op during a drag; `panel.ignoresMouseEvents = (chip == nil)`. So the panel is click-through everywhere except over a control's rect +3 pt, and over the whole 274×84 when the idle tray is open.
- `setPointerInside` NUL:4945-4954: no-op during a drag; leaving sets `trayOpen = false`.
- `stopFollowingMouse` NUL:4854-4859 clears hoveredChip and pointerInside.

**Hosting view** `UntypeOverlayHostingView` NUL:5160-5197 (subclass of `NSHostingView`):
- `acceptsFirstMouse` → `true` (5164-5166).
- `mouseDown`: if `hoveredChip == "tray"`: `clickCount == 2` → `resetPosition()`; else start drag. Otherwise `super`.
- `mouseDragged` → `continueDrag()`; `mouseUp` → `endDrag()`; else `super`.
- Drag maths NUL:4906-4934: `dragStart = (NSEvent.mouseLocation, panel.frame.origin)`; new origin = `start.origin + (mouse - start.mouse)` for x and y via `setFrameOrigin`; no clamping to the screen. On end, if the origin changed, `model.setOverlayPosition(x, y)` persists it; then `followMouse()`.

**Hit keys** NUL:4525-4539: `"tray"`, `"settings"`, `"transcription"`, `"attach"`, `"meeting"`, `"notice"`, `"rename"`, `"naming.done"`, `"naming.cancel"`, `"reminder.record"`, `"reminder.dismiss"`, prefix `"translate:"` + policy raw value (`opposite`, `to-en`, `to-el`), prefix `"pin:"` + letter; operator chips use their letter.

### 1.2 Caret indicator panel (`CaretIndicatorController.makePanel`, CI:273-294)

| Property | Value |
|---|---|
| Class | plain `NSPanel` |
| contentRect | origin zero, size **44×14** (CI:163) |
| styleMask | `[.borderless, .nonactivatingPanel]`, `.buffered`, defer `false` |
| level | `.statusBar` (281) |
| collectionBehavior | `[.canJoinAllSpaces, .fullScreenAuxiliary, .stationary, .ignoresCycle]` (282) |
| isOpaque / backgroundColor | `false` / `.clear` (283-284) |
| ignoresMouseEvents | `true`, always (285) |
| hidesOnDeactivate / isReleasedWhenClosed / hasShadow | `false` / `false` / `false` (286-288) |
| contentView | `NSHostingView(rootView: CaretIndicatorView())`, autoresizing `[.width, .height]` (289-292) |

`animationBehavior` and `becomesKeyOnlyIfNeeded` are not set here. The panel is created lazily and reused (CI:254-255).

**Position** `CaretIndicatorLayout.frame` CI:175-188, gap **3**:
- `caretBottom = primaryHeight - caret.maxY`; `caretTop = primaryHeight - caret.minY` (caret is in top-left-origin AX coordinates; primaryHeight = `NSScreen.screens.first.frame.height`).
- `anchor = (caret.minX, (caretBottom + caretTop) / 2)`; screen = first **visibleFrame** that, grown by 1 pt (`insetBy(dx: -1, dy: -1)`), contains the anchor; none → hidden.
- `y = caretBottom - 3 - 14`; if `y < screen.minY`, `y = caretTop + 3` (above).
- `x = min(max(caret.minX, screen.minX), screen.maxX - 44)`.
- `setFrame(frame, display: true)` only when changed; no animation (CI:256-258). `orderFrontRegardless()` if not visible (CI:259-261).

**Refresh**: `DispatchSourceTimer` on queue `untype.caret-indicator` (qos `.userInitiated`), first tick now, repeating **200 ms** (CI:213-214). A generation counter drops late results. No caret → `orderOut(nil)` and `onVisibilityChange(false)`, which makes the overlay draw the processing trace itself.

**When**: runs exactly while the overlay phase is `"finalizing"` (NUL:4559-4566).

**Caret lookup** `CaretLocator` CI:8-159: AX messaging timeout **0.25 s** (10); excludes untype's own PID; tries, in order: bounds of the 1 character after the caret (left edge); bounds of the character before (right edge, or, after a newline, the next line at `y = previous.maxY`, `x = empty?.minX ?? element origin x ?? previous.minX`); bounds of the empty range (moved down by its height if above the control's top by more than 1). Usable rect (154-158): `height >= 4 && height <= 400`, finite origin, not (0,0 with width 0). Focused element: system-wide first, then the frontmost application.

### 1.3 Sheet: provider credentials (NUL:6223-6227)

`.sheet(isPresented: $showCredentials)` on `UntypeOnboardingView`, content `UntypeCredentialsEditorView(model:onDismiss:)` with fixed size **620×560** (NUL:6115). Closed by its Cancel/Save (sets `showCredentials = false`). Also presented as a sheet from the Settings window (`UntypeSettingsWindow.swift:274-278`, outside range).

### 1.4 Onboarding (content of a sheet)

`UntypeOnboardingView` is a fixed **760×640** view (NUL:6221) in `.sheet(isPresented: $showOnboarding)` of the main window root (NUL:3751-3755, outside range) and of Settings (`UntypeSettingsWindow.swift:279-283`, outside range). No close button other than its own footer. Auto-presentation rule (NUL:3766-3780, outside range): not in compact mode, not `recentlySkipped()`, and any of microphone / accessibility / credential tone ≠ `.ok`.

### 1.5 Mini view window (hosted by the main NSWindow, outside range)

`UntypeMiniView` fills the main window while `settings.compactWindow` (NUL:3722-3724). For the rebuild: `miniSize = 440×260` (NUL:70), `contentMinSize` = that; main minimum `860×620` (NUL:71); window mask `[.titled, .closable, .miniaturizable, .resizable]` + `.fullSizeContentView`, `titleVisibility = .hidden`, `titlebarAppearsTransparent = true`, `isReleasedWhenClosed = false`, centred (NUL:98-112). Switching compact on/off: `setFrame(frame, display: true, animate: true)`, keeping the top edge approximately fixed: `origin.y += frame.height - 260` then size = `frameRect(forContentRect: 440×260)` (NUL:229-248). Part A should own the details. The view itself only asks for `minWidth: 440, minHeight: 220` (NUL:6698).

---

## 2. Views

### 2.1 Overlay constants and geometry

| Constant | Value | Line |
|---|---|---|
| `width` | 274 | OL:15 |
| `height` | 84 | OL:16 |
| `bottomOffset` | 46 | OL:17 |
| `visibleSeconds` | 0.35 | NUL:5215 |
| `pointsPerSecond` | 2_000.0 | OL:101 |
| points per trace | `Int(0.35 * 2000)` = 700 (**Derived**) | NUL:5500, 5664, 5884 |
| `restingChipOpacity` | 0.9 | NUL:5220 |
| `traceColor` | sRGB 0.23, 0.44, 0.90 | NUL:5216 |
| `meetingColor` | sRGB 0.92, 0.26, 0.24 | NUL:5275 |
| `savedColor` | sRGB 0.30, 0.80, 0.46 | NUL:5413 |
| `quietFill` | `Color.white.opacity(0.14)` | NUL:5592 |
| coordinate space name | `"untype-overlay"` | NUL:5218 |

**Derived vertical layout** (top-left origin, height 84): top padding 2; content area y 2–57 (55 pt high, full 274 width); gap 6; chip row y 63–79 (16 pt); bottom padding 5. Chip row width: n×20 + (n−1)×6, centred: 10 chips = 254, 6 chips = 150.

### 2.2 Overlay state machine

`phase` values used: `"idle"`, `"recording"`, `"finalizing"`, `"notice"`, `"reminder"`, `"naming"`. Leaving `"naming"` stops the Return/Esc tap (NUL:4444-4453).

Derived booleans (NUL):
- `isRecording` 5224: phase lowercased == "recording".
- `isIdle` 5229: phase "idle", **or** "finalizing" while the processing line is at the caret.
- `isMeeting` 5277: `meetingStart != nil`.
- `showsTray` 5319: phase == "idle" && `trayOpen`.
- `showsCard` 5324: phase "naming" or "reminder", or `notice != nil`.
- `chipsRest` 5330: `(isIdle && !trayOpen) || showsCard`.
- `chipOpacity` 5334: 0.9 when `chipsRest`, else 1.
- `chipsCollapsed` 5341: `(isIdle || showsCard) && !trayOpen && !pointerInside`.
- `shownOperators` 5345: if collapsed and something is pinned: only pinned **or enabled** chips; otherwise all.

What the 55 pt content area shows, **first match wins** (`body`, NUL:5841-5904):

| # | Condition | Shows |
|---|---|---|
| 1 | phase == "naming" | `namingView` |
| 2 | phase == "reminder" | `reminderCard` |
| 3 | `notice` set and `noticeAction` set | `savedCard(notice)` |
| 4 | `notice` set | plain notice pill (1–2 lines) |
| 5 | `showsTray` | `trayControls` (+ `trayBackground` behind everything), transition opacity |
| 6 | `isIdle && isMeeting` | `meetingCard` |
| 7 | `isIdle` | `trayControls` laid out invisibly: `.opacity(0)`, `.allowsHitTesting(false)`, accessibility hidden. Its frames are still reported, so the Record spot is a hidden hover target that opens the tray |
| 8 | otherwise (recording, or finalizing without a caret line) | oscilloscope trace; while recording with `handsFreeHint`, a hint pill on top |

The operator chip row is under it in **every** state.

State entry points:
- `showNotice(_, detail:, seconds: 2.5, action:, renameAction:, renameLabel: "Name")` NUL:4657-4672: phase "notice", hides after `seconds`.
- `showReminder` 4680-4687: closes the tray, no hide timer (stays until hidden by the model).
- `showNaming` 4705-4713: clears `namingHeard`, flags; resets gain; starts the Return/Esc tap; `namingKeysActive` = whether the tap started. No hide timer.
- `setNamingHeard` 4716: ignored unless phase is "naming" and not working.
- `showNamingWorking(heard:)` 4725-4733: enters working state, hides after **30 s**.
- `finishNaming` / `cancelNaming` 4743-4758: ignored when already working; switch to the working look at once, stop the key tap; cancel also sets `namingCancelling`.
- `performNoticeAction` 4781-4785: `hideNow()` first, then the action. `performRenameAction` 4674 does not hide.

### 2.3 `UntypeOverlayView` (NUL:5209-6025)

Observes `@ObservedObject controller: UntypeOverlayController`; `@State frames: [String: CGRect]` (5222).

**body** NUL:5839-5974
```
VStack(spacing: 6)                                             5840
  [content area, see table above]
    plain notice (5851-5869):
      VStack(spacing: 1)
        Text(notice)  sys 11 semibold rounded, white, lineLimit(detail == nil ? 2 : 1)
        Text(detail)? sys 9.5 medium rounded, white 0.8, lineLimit 1, truncation .tail
      .multilineTextAlignment(.center)
      .padding(h 8, v 4)
      .background Capsule fill black 0.7
      .frame(maxWidth: inf, maxHeight: inf)         (centred)
      a11y: combine
    trace (5883-5903):
      TimelineView(.animation(minimumInterval: 1/60))
        Canvas -> drawTrace(color: traceColor.opacity(isRecording ? 1 : 0.7))
      .frame(maxWidth: inf, maxHeight: inf), a11y hidden
      .overlay(alignment: .top)  only if isRecording && handsFreeHint
        Text(hint) sys 9.5 semibold rounded, white, lineLimit 1
          .padding(h 7, v 2), background Capsule black 0.7
  HStack(spacing: 6)                                           5906
    ForEach(shownOperators, id: label)
      Button(.plain) { operatorChip }  contentShape Capsule
        .background(hitFrame(letter))
        .overlay(alignment: .topTrailing) pinBadge  if showsTray && hoveredChip is this letter or its "pin:" key
  .opacity(chipOpacity)
  .animation(.easeOut(0.15), value: chipsCollapsed)
.padding(.top, 2) .padding(.bottom, 5)                         5927-5928
.frame(width: 274, height: 84)                                 5929
.background { if showsTray: trayBackground .transition(.opacity) }
.overlay(alignment: .topLeading) { tooltip }                   5937
.animation(.easeOut(0.15), value: controller.trayOpen)         5967
.coordinateSpace(name: "untype-overlay")
.onPreferenceChange(UntypeOverlayChipFrames) -> controller.chipFrames and frames
```

**Tooltip** NUL:5937-5966. Shown only when `!showsTray`, `tooltip != nil` and the hovered key has a frame.
```
VStack(spacing: 1)
  Text(title)   sys 10 semibold rounded (white)
  Text(detail)? sys 9.5 regular rounded, white 0.85
.foregroundStyle(white) .lineLimit(1) .minimumScaleFactor(0.8)
.padding(h 8, v 3)
.background RoundedRectangle 7 fill black 0.75
placed at x = min(max(2, anchor.midX - w/2), 274 - 2 - w)      5392-5394
          y = anchor.minY - 3 - h, or anchor.maxY + 3 if that is < 0   5396-5399
.frame(274x84, topLeading) .allowsHitTesting(false)
```
In practice (**Derived**): hovering a chip in phase "idle" opens the tray in the same tick, so the floating tooltip appears while recording/processing/on a card (chips), and on the Stop button of the meeting card. Card buttons have no tooltip (comment 5293).

**`tooltip` texts** NUL:5283-5315

| Hovered | Title | Detail |
|---|---|---|
| settings | `Settings` | none |
| transcription | `Transcription window` | `The meeting's transcript, live` |
| attach | `Attach clipboard` | `Text, a screenshot or copied files, at this moment of the meeting` |
| meeting (recording) | `Stop meeting recording` | `Saves the transcript` |
| meeting (idle) | `Record meeting` | `Both sides of the call · stops after \(N) min of silence` (default N = 3) |
| translate:opposite | `Opposite language` | `Greek becomes English, English becomes Greek` |
| translate:to-en | `To English` | `Translate turns the text into English` |
| translate:to-el | `To Greek` | `Translate turns the text into Greek` |
| pin (pinned) | `Unpin \(name)` | `Shown only when the mouse is on the overlay` |
| pin (not pinned) | `Pin \(name)` | `Always shown, also at rest` |
| chip | operator name | operator hint below |

**Operators** (order NUL:5075-5086; hints NUL:5243-5254; F, S, W, X only with `experimentalOperators`)

| Letter | Name | Hint |
|---|---|---|
| R | Refine | Cleans up grammar, punctuation, wording |
| T | Translate | Translates into the target language |
| A | Ask | Inserts the answer to your question |
| F | Follow-up | Ask continues the last conversation |
| S | Selection | Uses the text selected in the app |
| L | Alt LLM | Uses your alternative model |
| W | Screenshot | Adds a screenshot of the front window |
| X | Window text | Adds the whole text of the front window |
| C | Clipboard | Also copies the result to the clipboard |
| I | Focused input | Types the result where your cursor is |

**`operatorChip`** NUL:5979-5998
```
Text(letter) sys 10 heavy rounded, on: black 0.85 / off: white 0.95
.frame(20x16)
.background Capsule: on accentAmber / off Color(white: 0.12).opacity(0.72)
.overlay Capsule strokeBorder: on clear / off white 0.45, lineWidth 1
.overlay Capsule strokeBorder: white (hovered ? 0.95 : 0), lineWidth 1.5
.shadow(black 0.3, radius 1.5, x 0, y 0.5)
```

**`pinBadge`** NUL:5355-5374
```
Button(.plain): Image(pinned ? "pin.fill" : "pin") sys 6.5 bold, pinned: black 0.85 / else white
  .frame(13x13)
  .background Circle: pinned white / else Color(white: 0.08)
  .overlay Circle strokeBorder white (hovered ? 0.95 : 0.5), lineWidth 1
contentShape Circle, hitFrame("pin:X"), .offset(x: 8, y: -9)
```
`.background(hitFrame)` is applied before `.offset`. **Derived**: the reported frame follows the offset, because the geometry reader is inside the offset content.

**`hitFrame(key)`** NUL:5402-5409: `GeometryReader` + `Color.clear.preference` reporting the frame in the overlay space. `UntypeOverlayChipFrames` NUL:5201-5207 merges dictionaries, later value wins.

**`trayBackground`** NUL:5713-5722: RoundedRectangle 14, fill `Color(white: 0.08).opacity(0.94)`, strokeBorder white 0.10 lineWidth 1, `.padding(1)` (**Derived**: 272×82). Behind the whole overlay including the chips.

**`trayControls`** NUL:5726-5748
```
VStack(spacing: 0)
  trayControlRow
  Spacer(minLength: 0)
  if trayStatus: VStack(spacing: 1)
      Text(title)          sys 10.5 semibold rounded, white
      Text(detail ?? " ")  sys 9.5 medium rounded, white 0.6
    .lineLimit(1) .minimumScaleFactor(0.75) .padding(h 10) .frame(maxWidth: inf); a11y combine
.padding(.top, 7) .frame(maxWidth: inf, maxHeight: inf, alignment: .top)
```
`trayStatus` NUL:5378-5387: hovered chip → (name + `" · pinned"` if pinned, hint); else `tooltip`; else `summary` (see section 8).

**`trayControlRow`** NUL:5752-5837
```
HStack(spacing: 4)
  Text("Translate") sys 9 semibold rounded, white 0.6, .padding(.trailing, 2)
  ForEach(offeredTranslationChoices)
    Button(.plain): Text(label) sys 9.5 bold rounded, selected black 0.85 / else white 0.8
      .frame(24x15) .background Capsule fill selected white 0.9 / else white 0.08
  Spacer(minLength: 0)
  Button(.plain) Record/Stop:
    HStack(spacing: 3)
      Image(isMeeting ? "stop.fill" : "circle.fill") sys 7 bold
      Text(isMeeting ? "Stop" : "Record") sys 10 bold rounded
    white; .padding(h 8) .frame(height: 17)
    .background Capsule meetingColor.opacity(hovered ? 1 : 0.85)
  if isMeeting: Button(.plain) "paperclip"      sys 10 semibold, white (hover 0.95 / 0.7), frame 18x15
  Button(.plain) "captions.bubble.fill"          same styling
  Button(.plain) "gearshape.fill"                same styling
.padding(h 12)
```
Labels: `⇄` (opposite), `EN`, `EL` (NUL:5257-5261). `offeredTranslationChoices` NUL:5264-5273: opposite needs `auto` or both `el` and `en` in `settings.languages`; EN needs `auto` or `en`; EL needs `auto` or `el`.

**`card`** (short pill, used only by the meeting card) NUL:5416-5427
```
HStack(spacing: 7) { content }
.padding(.leading, 12) .padding(.trailing, 6) .frame(height: 36)
.background Capsule Color(white: 0.08).opacity(0.94)
.overlay Capsule strokeBorder white 0.10, lineWidth 1
.shadow(black 0.35, radius 6, x 0, y 2)
.frame(maxWidth: inf, maxHeight: inf)
```

**`tallCard`** (saved, reminder, naming) NUL:5520-5531
```
HStack(spacing: 8) { content }
.padding(.leading, 11) .padding(.trailing, 5) .frame(height: 51)
.background RoundedRectangle 14 Color(white: 0.08).opacity(0.94)
.overlay RoundedRectangle 14 strokeBorder white 0.10, lineWidth 1
.padding(h 3)
.frame(maxWidth: inf, maxHeight: inf)      no shadow
```

**Small parts**
- `pulsingDot` 5430-5436: circle 7×7, opacity `0.55 + 0.45 * (0.5 + 0.5 * sin(time * 4))`, shadow colour 0.7 radius 3. `time` = `systemUptime`.
- `levelBars` 5439-5455: Canvas; default 16 bars; bar width 2.5; `gap = (w - bars*2.5) / (bars-1)`; `bucket = trace.count / bars`; level = max |v| of the bucket; `height = max(3, level * h)`; vertically centred; corner radius 1.25 (`width / 2`). Nothing drawn if `trace.count < bars`.
- `cardText` 5458-5471: VStack(leading, 1); headline sys 11 semibold rounded + `.monospacedDigit()` white; detail sys 9.5 medium rounded white 0.6; lineLimit 1, `.tail`.
- `cardCaption` 5534-5539: sys 9.5 semibold rounded, given colour, lineLimit 1.
- `cardBody` 5543-5552: sys 11 semibold rounded, colour (default white), lineLimit 2, minimumScaleFactor 0.82, truncation (default `.tail`), leading, `fixedSize(horizontal: false, vertical: true)`.
- `roundButton` 5473-5487: plain button; symbol sys 9.5 heavy white; frame 24×24; Circle fill; overlay Circle white (hovered ? 0.18 : 0); contentShape Circle.
- `pillButton` 5556-5590: plain button; HStack(spacing 3): title sys 10 bold rounded white; key symbol sys 7.5 heavy white 0.7; key text sys 8 semibold rounded white 0.6; frame 62×19; Capsule fill; overlay Capsule white (hovered ? 0.16 : 0); contentShape Capsule.

**`meetingCard`** 5496-5516
```
card
  TimelineView(.animation(minimumInterval: 1/30))
    HStack(spacing: 7)
      pulsingDot(meetingColor)
      cardText(elapsed, "Recording") .frame(width: 52, leading)
      levelBars(meetingTrace(700), meetingColor) .frame(76x18)
  roundButton("stop.fill", key "meeting", fill meetingColor, "Stop recording the meeting") -> toggleMeeting
```
**`savedCard(headline)`** 5596-5624
```
tallCard
  VStack(leading, 2)
    HStack(4): Image "checkmark.circle.fill" sys 9.5 semibold savedColor; cardCaption(headline, savedColor)
    if noticeDetail: cardBody(name)
  .frame(maxWidth: inf, leading)
  VStack(4)
    pillButton "Open"  key "notice", quietFill -> performNoticeAction
    if noticeRenameAction: pillButton noticeRenameLabel ("Name"/"Rename") key "rename", quietFill -> performRenameAction
```
**`reminderCard`** 5629-5652
```
tallCard
  VStack(leading, 2)
    TimelineView(1/30): HStack(5): pulsingDot(meetingColor); cardCaption("caption · detail", white 0.75)
    cardBody(reminderTitle)
  .frame(maxWidth: inf, leading)
  VStack(4)
    pillButton "Record"  key "reminder.record", meetingColor 0.9 -> recordReminder
    pillButton "Dismiss" key "reminder.dismiss", quietFill -> dismissReminder
```
**`namingView`** 5657-5709
```
tallCard
  VStack(leading, 2)
    TimelineView(1/30): HStack(5)
      pulsingDot(busy ? accentAmber : traceColor)
      busy:  cardCaption(cancelling ? "Cancelling…" : "Making the name…", white 0.75)
      else:  cardCaption("Listening", white 0.75); levelBars(namingTrace(700), traceColor, bars: 12) .frame(44x10)
    heard empty: cardBody(busy ? "…" : "Say the topic and who was there", white 0.55)
    else:        cardBody(heard, truncation: .head)       (newest words stay)
  .frame(maxWidth: inf, leading)
  if !busy: VStack(4)
    pillButton "Done"   keySymbol "return" (only if namingKeysActive), key "naming.done", savedColor 0.85 -> finishNaming
    pillButton "Cancel" keyText "esc" (only if namingKeysActive), key "naming.cancel", quietFill -> cancelNaming
```

**`drawTrace`** 6002-6024: needs > 1 point; `midY = h/2`; `halfHeight = h/2 - 2`; `step = w / (count-1)`; `y = midY - value*halfHeight`; shadow filter black 0.35 radius 1.5; stroke lineWidth 1.2, round cap and join.

### 2.4 Trace signal maths

- Recording (`oscilloscopeTrace`, NUL:5018-5037): `window(count, at: systemUptime)` of the microphone ring; peak = max |v|; gain smoothed toward target; output `clamp(v*gain, -1...1)`.
- Not recording (or no buffer) NUL:5021-5027: `amplitude = 0.28 + 0.10*sin(t*2.4)`; for x in 0…1: `amplitude * sin(x*π) * sin(x*2π*4 - t*6)` (4 cycles travelling right).
- Meeting (NUL:5041-5059): sample-wise sum of mic + call windows (shorter padded with 0), own gain.
- Naming (NUL:4760-4773): naming recorder's waveform, own gain.
- `gain(forPeak:target:maxGain:)` OL:173-175: `min(14, 0.92 / max(peak, 0.92/14))`.
- `smoothed` OL:179-183: `dt = clamp(elapsed, 0…0.1)`; rate 25 when target < previous, else 4; `previous + (target - previous) * (1 - exp(-rate*dt))`.
- Ring OL:100-167: duration default 1.0 s, at least 64 slots; decimation default 8, `max(1, round(sampleRate/2000))`, average of each group of PCM16-LE samples / 32_768. `window`: delayed by one chunk and advanced by `min(lastChunkPoints, max(0, time - lastAppend) * 2000)`; count capped at `ring.count - lastChunkPoints - 1`; positions before 0 read 0.

### 2.5 `CaretIndicatorView` (CI:299-334)

```
TimelineView(.animation(minimumInterval: 1/60)) using context.date.timeIntervalSinceReferenceDate
  Canvas (44x14):
    inset 6; width = w - 12; midY = h/2
    amplitude = (h/2 - 3) * (0.75 + 0.25*sin(t*2.4))
    41 points (steps = 40): y = amplitude * sin(x*π) * sin(x*2π*2 - t*6)
    stroke lineColor sRGB(0.45, 0.66, 1.0), lineWidth 1.4, round cap/join
.background Capsule black 0.72
.overlay Capsule strokeBorder white 0.18, lineWidth 0.5
a11y hidden
```

### 2.6 `UntypeCredentialsEditorView` (NUL:6029-6197)

`@ObservedObject model`; `onDismiss`; `@State values, original: [String: String]`, `errorMessage: String?`, `revealSecrets = false`. Loads on appear (6117, 6175-6179) from `model.loadCredentialValues()`.

```
VStack(leading, 18)                                                   6064
  HStack(top, 12)
    Image "key.fill" sys 20 semibold, accentAmber, frame 36x36,
          background accentAmber 0.14 in RoundedRectangle 9
    VStack(leading, 4)
      Text "Provider credentials" sys 18 semibold
      Text "Saved to ~/.tool-agents/untype/.env (readable only by you). Empty fields leave the key unset." sys 12 .secondary
    Spacer()
    Toggle "Show" .switch .small
  ScrollView
    VStack(leading, 18) .padding(.trailing, 4)
      section "Speech-to-text (at least one)"
      section "LLM refinement and translation (optional)"
  if errorMessage: Text sys 12, warn colour, fixedSize(h false, v true)
  HStack(10)
    Text(changedSummary) sys 12 .secondary
    Spacer()
    Button "Cancel"
    Button "Save"
.padding(28) .frame(620x560) .background(.regularMaterial)
```
`section` 6120-6152:
```
VStack(leading, 10)
  UntypeSectionHeader(title)
  ForEach field: VStack(leading, 4)
    HStack(8)
      Text(label) sys 12 semibold
      Text(key)   sys 10 monospaced .secondary
      Spacer()
      if original value non-empty: Text "set" sys 10 bold monospaced, ok colour, uppercase
    SecureField(hint) if secret && !revealSecrets, else TextField(hint)
      .roundedBorder, sys 12 monospaced, autocorrectionDisabled
```
Fields, in order (6045-6061):

| Key | Label | Secret | Hint (placeholder) |
|---|---|---|---|
| SONIOX_API_KEY | Soniox API key | yes | Required when the provider is Soniox (default). |
| SONIOX_ORGANIZATION_API_KEY | Soniox organization key | yes | Optional; reads the balance for the low-balance warning. |
| ELEVENLABS_API_KEY | ElevenLabs API key | yes | Required when the provider is ElevenLabs. |
| GOOGLE_API_KEY | Google Gemini API key | yes | Required when the provider is Google; also used for refinement with the google LLM provider. |
| AZURE_OPENAI_API_KEY | Azure OpenAI API key | yes | Required for refinement with the azure-openai provider. |
| AZURE_OPENAI_ENDPOINT | Azure OpenAI endpoint | no | `https://<resource>.openai.azure.com` |
| AZURE_OPENAI_DEPLOYMENT | Azure OpenAI deployment | no | Deployment name, e.g. gpt-5.4 |
| AZURE_OPENAI_API_VERSION | Azure OpenAI API version | no | Leave empty to use the built-in default. |
| ANTHROPIC_FOUNDRY_API_KEY | Claude on Azure Foundry key | yes | Foundry resource key; required with the azure-anthropic provider. |
| ANTHROPIC_FOUNDRY_RESOURCE | Foundry resource name | no | e.g. my-resource (https://my-resource.services.ai.azure.com) |
| ANTHROPIC_API_KEY | Anthropic API key | yes | Required with the anthropic provider (api.anthropic.com). |
| DEEPSEEK_API_KEY | DeepSeek API key | yes | Required with the deepseek provider (api.deepseek.com). |

Save (6181-6196): only changed keys; none → dismiss; error → `errorMessage = error.localizedDescription`, stays open.

### 2.7 `UntypeOnboardingView` (NUL:6199-6596)

`@ObservedObject model`; `onDismiss`; `@State showCredentials = false`, `showPermissionGuide = false`. On appear: `showPermissionGuide = needsMic || needsAccessibility` (6229). `UserDefaults` key `untype.onboardingSkippedAt` (6585), Unix seconds; `recentlySkipped()` = less than `24 * 60 * 60` s ago (6591-6595).

```
VStack(0)                                                             6211
  ScrollView
    VStack(22) { onboardingContent } .padding(.bottom, 8)
  footer
.padding(32) .frame(760x640) .background(.regularMaterial)
```
`onboardingContent` 6234-6329:
```
HStack(top, 14)
  UntypeBrandMark(size: 52)
  VStack(leading, 6)
    Text "WELCOME" sys 11 bold monospaced, accentAmber, tracking 1.2
    Text "Hold a key. Speak.\nType with your voice." sys 26 semibold .primary, fixedSize(v)
    Text "untype is a Swift-native dictation companion for macOS. Push-to-talk in any app, with optional LLM refinement, translation, and clipboard or focused-input delivery."
         sys 13 .secondary, frame(maxWidth: 520, leading)
  Spacer()
HStack(12): three onboardingStep cards
permissionGuide
HStack(top, 18)                                                       6285
  VStack(leading, 8) .frame(maxWidth: inf, leading)
    UntypeSectionHeader "Push-to-talk hotkey"
    HStack(8)
      ForEach hotkeyTokens: UntypeKbd(token) .scaleEffect(1.15, anchor: .leading) .padding(.trailing, 4)
      Button "Change…" .borderless
    Text "Hold to record, release to submit; or tap, then Enter sends, the hotkey types only, Esc discards. Auto-warms a new provider session after each turn."
         sys 11 monospaced .secondary, frame(maxWidth: inf, leading)
  Divider().frame(maxHeight: 88)
  VStack(leading, 8) .frame(maxWidth: inf, leading)
    UntypeSectionHeader "Config search path"
    VStack(leading, 2), sys 11.5 monospaced
      "CLI flag" .secondary / "./.env" .secondary / "~/.tool-agents/untype/.env" accentAmber / "shell environment" .secondary
    .padding(10) .frame(maxWidth: inf, leading) .background primary 0.04 in RoundedRectangle 8
.padding(16) .background(.thinMaterial, RoundedRectangle 14) .overlay strokeBorder primary 0.06
```
`onboardingStep` 6525-6582:
```
VStack(leading, 10)
  HStack(center, default spacing)
    Text(number) sys 12 bold monospaced, accentAmber, frame 22x22, background accentAmber 0.14 RoundedRectangle 6
    Spacer()
    HStack(5): UntypeStatusDot(size 6); Text ok "ready" / warn "action" / else "set up"
                sys 10 bold monospaced, tone colour, uppercase, tracking 0.4
      .padding(h 8, v 3) .background tone 0.14 Capsule
  Text(title) sys 15 semibold
  Text(body)  sys 12 .secondary fixedSize(v)
  if actionLabel: Button .bordered .small
  Spacer(minLength: 0)
.padding(14) .frame(maxWidth: inf, minHeight: 168, topLeading)
.background(.thinMaterial, RoundedRectangle 14) .overlay strokeBorder primary 0.06
```
Cards (6256-6280):
1. `Microphone access` / `Required for AVAudioEngine to capture input.` / `Grant` when needed → opens the Microphone pane.
2. `UntypeSettingsDeepLink.accessibilityCardTitle` (macOS < 27 `Accessibility trust`; ≥ 27 `Device Control and Data Access`) / `Lets untype listen for the push-to-talk hotkey and insert text into the focused field.` / `Grant`.
3. `Provider credentials` / `At least one STT key (Soniox, ElevenLabs or Google) and an LLM key if you want refinement.` / `Set keys…` → credentials sheet.

`footer` 6331-6354: `HStack(10)`: summary sys 12 .secondary; Spacer; `Skip for now`; primary button (borderedProminent, tint accentAmber); `.padding(.top, 14)`. The footer is outside the ScrollView (always visible).

`permissionGuide` 6358-6443:
```
DisclosureGroup(isExpanded: $showPermissionGuide)
  VStack(leading, 14) .padding(.top, 10)
    Text "macOS grants these per app. After changing any of them, quit untype and open it again. Each pane lists untype only after it has been added there once."
         sys 12 .secondary fixedSize(v)
    permissionGuideBlock x3
    HStack(8)
      Button Label("Re-check status", "arrow.clockwise") .bordered .small -> refreshCredentials
      Text "Status is read live from macOS; if it still disagrees with what untype reports during dictation, use the remove-and-add-again step above."
           sys 11 .secondary fixedSize(v)
label: HStack(8)
    Image "lock.shield" accentAmber (no font set)
    Text "How to enable Microphone, \(accessibilityPaneName) and Input Monitoring" sys 13 semibold
    Spacer()
    if needsMic || needsAccessibility: Text "action needed" sys 10 bold monospaced, warn colour, uppercase, tracking 0.4
.padding(16) .frame(maxWidth: inf, leading) .background(.thinMaterial, RoundedRectangle 14) .overlay strokeBorder primary 0.06
```
`permissionGuideBlock` 6445-6485:
```
VStack(leading, 6)
  HStack(8)
    Text(title) sys 12 semibold
    if status: UntypeStatusDot(size 6); Text(status) sys 10.5 monospaced, tone colour
    Spacer()
    Button(settingsLabel) .bordered .small -> opens the pane
  ForEach steps: HStack(top, 8)
    Text "\(i+1)." sys 11.5 semibold monospaced .secondary, frame(width: 18, trailing)
    Text(step) sys 11.5 .primary fixedSize(v)
```
Blocks (6366-6403), step texts verbatim:

- **`Microphone`** (shows status), button `Open Microphone settings`
  1. `Click Start Listening (or hold the hotkey) once. macOS asks "untype would like to access the microphone": click Allow.`
  2. `If there was no prompt, or you clicked Don't Allow earlier: System Settings › Privacy & Security › Microphone, switch untype on. untype appears in that list only after it has asked once, so do the first step first.`
- **`\(accessibilityPaneName) (push-to-talk hotkey and text insertion)`** (shows status), button `Open \(accessibilityPaneName) settings`
  1. `\(accessibilityPanePath).` (= `System Settings › Privacy & Security › <pane>.`)
  2. `Click the + button below the list, pick Applications › untype, click Open, then make sure the switch next to untype is on. macOS may ask for your password or Touch ID.`
  3. `Quit untype and open it again.`
  4. `If the switch is already on but untype still reports "not trusted" (typical after an update changed the app's signature): select untype in the list, click −, add it again with +, then quit and reopen untype.`
- **`Input Monitoring (only if the hotkey does not fire while another app is in front)`** (no status), button `Open Input Monitoring settings`
  1. `System Settings › Privacy & Security › Input Monitoring.`
  2. `Click +, pick Applications › untype, click Open, switch it on. If an older untype entry is already there, remove it with − first.`
  3. `Quit untype and open it again.`

Primary button (6512-6523), first match: accessibility needed → `Grant \(accessibilityPaneName)`, opens pane; microphone → `Grant Microphone`, opens pane; credentials → `Set keys`, opens sheet; else `Get started`, dismisses. Pane names and URLs come from `UntypeCore/SettingsDeepLinks.swift:18-81`: prefix `x-apple.systempreferences:com.apple.preference.security?` (macOS < 27) or `x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?` (≥ 27) + `Privacy_Microphone` / `Privacy_Accessibility` / `Privacy_ListenEvent`.

### 2.8 `UntypeMiniView` (NUL:6600-6701)

`@ObservedObject model`. `isRecording = model.isRunning`; `liveText = model.timeline.partial?.text ?? ""`.
```
VStack(leading, 10)
  HStack(10)
    UntypeBrandMark(size: 32)
    VStack(leading, 2)
      HStack(6)
        UntypeStatusDot(recording/accent, size 6)
        Text "RECORDING"/"WARM" sys 10 bold monospaced, recordingRed/accentAmber, tracking 0.7
        Text "· \(provider)" sys 10.5 monospaced .secondary
      Text(model.sessionState) sys 14 semibold
    Spacer()
    UntypeRecordButton(titleIdle "Listen", titleRecording "Stop")
  VStack(leading, 4)
    Text "LIVE · PARTIAL"/"IDLE" sys 9.5 bold monospaced, recordingRed/.secondary, tracking 0.7
    Text(live text or "press \(hotkey)") sys 13, italic when empty, secondary/primary,
         textSelection enabled, frame(maxWidth: inf, leading)
  .padding(10) .frame(maxWidth: inf, leading) .background(.thinMaterial, RoundedRectangle 10)
  HStack(6)
    UntypeOperatorChip x6-10, isCompact: true, isRecording passed
    Spacer()
    UntypeWaveformView(isActive: isRecording, barCount: 18, height: 20)
    Text "live"/"silent" sys 10 semibold monospaced, recordingRed/.secondary
.padding(14) .frame(minWidth: 440, minHeight: 220) .background(.regularMaterial)
```
Chips in order: R Refine, T Translate, A Ask, F Follow-up*, S Selection*, L Alt LLM, W Screenshot*, X Window text*, C Clipboard, I **Input** (the overlay says "Focused input"). * only with `experimentalOperators`. There is no overflow handling in the row.

### 2.9 Hotkey classes (NUL:6703-7766): UI-relevant parts only

- `UntypeHotkeyMonitor` 6704-6926 writes the UI-visible `model.hotkeyMonitorStatus`:
  `disabled` (6725); `global event tap + carbon hotkey ready` / `global event tap ready` (6767); `carbon global hotkey ready; event tap unavailable` / `fallback monitor active; press again if release is blocked` (6770); `invalid hotkey` (6794); `event tap warning` (6919).
- Event-log lines: 6737, 6752, 6771, 6782, 6795, 6818-6819, 6914, 6920, 6922, 7210.
- While the hotkey is held, letters R/T/A/F/S/L/W/X/C/I toggle operators (6866-6868, 7225-7231; map 7422-7449), which repaints the overlay chips.
- Without a release hook the hotkey is press-to-toggle (6875-6879).
- With a virtual machine / remote desktop app in front the hotkey passes through (6803-6821).
- `UntypeReturnEscapeKeyTap` 7262-7398 serves the naming card's Return/Esc and the hands-free turn: Return 36, keypad Enter 76, Esc 53, only without Command/Control/Option/Shift; press and matching release swallowed; auto-repeat swallowed without a second action. If `start()` returns false the card's key hints disappear and only the buttons work.
- `UntypeHotkeyDescriptor` 7451-7766 parses the hotkey string shown as key caps. Error texts: 7467, 7479-7499, 7504, 7510, 7513, 7740.

---

## 3. Controls

### 3.1 Buttons

| Line | Label | Style | Notes |
|---|---|---|---|
| 5359 | pin / pin.fill | `.plain` | toggles the pin |
| 5475 | round (stop.fill) | `.plain` | stop meeting |
| 5566 | pill: Open, Name/Rename, Record, Dismiss, Done, Cancel | `.plain` | card buttons |
| 5760 | ⇄ / EN / EL | `.plain` | `setTranslationPolicy`; ignored unless `model.canReshapeSession` and changed (5137-5142) |
| 5778 | Record / Stop | `.plain`, contentShape Rectangle | `toggleMeeting` |
| 5798 | paperclip | `.plain`, contentShape Rectangle | `attachClipboard` |
| 5811 | captions.bubble.fill | `.plain`, contentShape Rectangle | `openTranscriptionWindow` |
| 5823 | gearshape.fill | `.plain`, contentShape Rectangle | `openSettings` |
| 5908 | operator chip | `.plain`, contentShape Capsule | `toggleOperator` |
| 6105 | Cancel | default | `.keyboardShortcut(.cancelAction)` |
| 6107 | Save | `.borderedProminent`, tint accentAmber | `.keyboardShortcut(.defaultAction)`, `.disabled(!hasChanges)` |
| 6294 | Change… | `.borderless` | `showSettingsWindow?("push-to-talk")` |
| 6337 | Skip for now | default | `markSkipped()`, dismiss |
| 6341 | primary action | `.borderedProminent`, tint accentAmber | no keyboard shortcut |
| 6406 | Re-check status | `.bordered`, `.small` | `refreshCredentials` |
| 6464 | Open … settings | `.bordered`, `.small` | opens the pane |
| 6561 | Grant / Set keys… | `.bordered`, `.small` | action, else deep link, else `refreshCredentials` |
| 6626 | `UntypeRecordButton` | shared | `isRunning ? stopPrimarySession() : startManualSession()` |
| 6652-6689 | `UntypeOperatorChip` | shared | `toggleOperator` |

No button has a `role`. None in the overlay is ever disabled.

### 3.2 Others

- Toggle: only `Show` (6079), `.switch`, `.small`, `.help("Reveal secret values while editing")`: the **only `.help` in the range**.
- Text input: `SecureField`/`TextField` 6141-6146, `.roundedBorder`, placeholder = hint, no `onSubmit`, no `@FocusState`. Toggling Show swaps the control type (**Derived**: focus is lost).
- ScrollView: 6085, 6212; vertical, no ScrollViewReader or scroll-to.
- DisclosureGroup: 6359. Divider: 6306 (vertical, inside an HStack).
- TimelineView + Canvas: 5440, 5498, 5632, 5662, 5883-5886, CI:303-304.
- Not used in the range: Picker, Slider, Stepper, ProgressView, List, Menu, TextEditor, `.contextMenu`, `.onHover`, `.onTapGesture`, SwiftUI gestures, `.onDrop`/`.onDrag`, `.focusable`, `.onKeyPress`. Overlay hover comes from the 30 Hz polling, dragging from the hosting view (section 1.1).

---

## 4. SF Symbols

| Symbol | Line | Font | Colour |
|---|---|---|---|
| `pin.fill` / `pin` | 5362 | sys 6.5 bold | pinned black 0.85 / white |
| `stop.fill` (via `roundButton`) | 5476, 5510 | sys 9.5 heavy | white |
| `return` (via `pillButton`) | 5572, 5688 | sys 7.5 heavy | white 0.7 |
| `checkmark.circle.fill` | 5600 | sys 9.5 semibold | savedColor |
| `stop.fill` / `circle.fill` | 5783 | sys 7 bold | white (inherited, 5788) |
| `paperclip` | 5801 | sys 10 semibold | white 0.95 hovered / 0.7 |
| `captions.bubble.fill` | 5814 | sys 10 semibold | white 0.95 hovered / 0.7 |
| `gearshape.fill` | 5826 | sys 10 semibold | white 0.95 hovered / 0.7 |
| `key.fill` | 6066 | sys 20 semibold | accentAmber |
| `arrow.clockwise` (Label) | 6409 | small bordered button default | control default |
| `lock.shield` | 6422 | inherited (body default) | accentAmber |

No `imageScale`, `symbolRenderingMode`, `symbolVariant`, `symbolEffect` or `NSImage(systemSymbolName:)` in the range. `⇄` is text, not a symbol.

---

## 5. Animations

| Line | Kind | Curve / rate | What | Trigger |
|---|---|---|---|---|
| 5925 | `.animation(value:)` | easeOut 0.15 s | chip row (chips appearing/leaving, opacity 0.9↔1) | `chipsCollapsed` |
| 5967 | `.animation(value:)` | easeOut 0.15 s | whole overlay: tray in/out | `controller.trayOpen` |
| 5872 | `.transition(.opacity)` | from 5967 | tray controls | tray opens/closes |
| 5933 | `.transition(.opacity)` | from 5967 | tray background | tray opens/closes |
| 5498 | TimelineView | ≤ 30 fps | meeting card: dot, clock, bars | while shown |
| 5632 | TimelineView | ≤ 30 fps | reminder dot | while shown |
| 5662 | TimelineView | ≤ 30 fps | naming dot and bars | while shown |
| 5883 | TimelineView | ≤ 60 fps | oscilloscope / processing wave | recording, finalizing |
| 5434 | maths | `sin(time*4)` (**Derived**: period ≈ 1.57 s) | dot opacity 0.55–1.0 | continuous |
| 5022-5026 | maths | breathing `sin(t*2.4)`, travel `t*6` | processing wave | continuous |
| CI:303 | TimelineView | ≤ 60 fps | caret wave, breathing `sin(t*2.4)`, travel `t*6` | while finalizing |
| 4844 | Timer | 1/30 s | mouse follower (hover, tray, click-through) | panel visible |
| CI:214 | DispatchSourceTimer | 200 ms | caret position | finalizing |
| 4989 | `animationBehavior` | AppKit `.utilityWindow` | panel order in/out | show/hide |

Hover fills, card changes, `alphaValue`, and all `setFrame` calls are **not** animated. No `withAnimation`, `contentTransition`, `symbolEffect`, `repeatForever`, `NSAnimationContext` or `CABasicAnimation`. `DisclosureGroup` uses its built-in animation; `UntypeRecordButton` has its own easeInOut 0.18 (DS:254).

---

## 6. Colours, materials, fonts

### 6.1 Explicit colours

| Colour | Hex (**Derived**) | Lines |
|---|---|---|
| traceColor sRGB 0.23, 0.44, 0.90 | #3B70E6 | 5216; used 5666, 5671, 5887 (×1 / 0.7) |
| meetingColor sRGB 0.92, 0.26, 0.24 | #EB423D | 5275; used 5503, 5506, 5510, 5634, 5642 (0.9), 5791 (1 / 0.85) |
| savedColor sRGB 0.30, 0.80, 0.46 | #4DCC75 | 5413; used 5602, 5603, 5690 (0.85) |
| caret line sRGB 0.45, 0.66, 1.0 | #73A8FF | CI:300 |
| `Color(white: 0.08)` | | 5366; opacity 0.94: 5423, 5527, 5715 |
| `Color(white: 0.12).opacity(0.72)` | | 5986 |

Tokens (DS:12-17): accentAmber 0.961/0.639/0.259; accentAmberStrong 0.878/0.522/0.110; recordingRed 1.000/0.353/0.302; recordingRedDeep 0.722/0.200/0.169; successGreen 0.227/0.820/0.478; warnGold 0.941/0.725/0.310.

| Token | Lines |
|---|---|
| accentAmber | 5666, 5986, 6068, 6109, 6241, 6313, 6351, 6423, …+2 (6538, 6616) |
| accentAmber 0.14 | 6070, 6540 |
| recordingRed | 6616, 6638, 6694 |
| `UntypeStatusTone.warn.color` | 6096, 6430 |
| `UntypeStatusTone.ok.color` | 6135 |
| tone colour (computed) | 6461, 6546; 0.14: 6552 |

### 6.2 White, black and semantic

| Colour | Lines |
|---|---|
| white | 5364, 5366, 5462, 5478, 5570, 5734, 5788, 5854, …+2 (5896, 5950) |
| white 0.95 | 5982; hover 5367, 5803, 5816, 5828, 5994 |
| white 0.9 | 5769 |
| white 0.85 | 5947 |
| white 0.8 | 5765, 5859 |
| white 0.75 | 5635, 5668, 5670 |
| white 0.7 | 5574, 5803, 5816, 5828 |
| white 0.6 | 5466, 5579, 5737, 5756 |
| white 0.55 | 5677 |
| white 0.5 | 5367 |
| white 0.45 | 5990 |
| white 0.18 | 5481 (hover), CI:331 |
| white 0.16 | 5584 (hover) |
| white 0.14 | 5592 |
| white 0.10 | 5424, 5528, 5718 |
| white 0.08 | 5769 |
| black 0.85 | 5364, 5765, 5982 |
| black 0.75 | 5955 |
| black 0.72 | CI:330 |
| black 0.7 | 5867, 5900 |
| black 0.35 (shadow) | 5425, 6018 |
| black 0.3 (shadow) | 5996 |
| `.clear` | 4980, 5404, 5990, CI:284 |
| `.primary` | 6245, 6480, 6643 |
| `.primary` 0.06 (borders) | 6327, 6441, 6580 |
| `.primary` 0.04 | 6319 |
| `.secondary` | 6076, 6103, 6130, 6249, 6301, 6311, 6312, 6314, …+8 (6335, 6363, 6415, 6476, 6558, 6620, 6638, 6643), +6694 |

No `Color(nsColor:)`, `.accentColor` or `.tertiary` in the range.

### 6.3 Materials

| Material | Lines |
|---|---|
| `.regularMaterial` | 6116 (credentials), 6222 (onboarding), 6699 (mini) |
| `.thinMaterial` | 6324, 6438, 6577 (radius 14), 6649 (radius 10) |

No `NSVisualEffectView`. The overlay and caret indicator use solid translucent colours, no blur.

### 6.4 Shadows

| Line | Shadow |
|---|---|
| 5425 | black 0.35, radius 6, y 2 (meeting card) |
| 5435 | dot colour 0.7, radius 3 |
| 5996 | black 0.3, radius 1.5, y 0.5 (chips) |
| 6018 | black 0.35, radius 1.5 (trace, Canvas filter) |

### 6.5 Fonts (all `.system`)

| Font | Lines |
|---|---|
| 11 semibold rounded monospacedDigit | 5461 |
| 11 semibold rounded | 5545, 5853 |
| 10.5 semibold rounded | 5733 |
| 10 heavy rounded | 5981 |
| 10 bold rounded | 5569, 5786 |
| 10 semibold rounded | 5943 |
| 9.5 bold rounded | 5764 |
| 9.5 semibold rounded | 5536, 5895 |
| 9.5 medium rounded | 5465, 5736, 5858 |
| 9.5 regular rounded | 5946 |
| 9 semibold rounded | 5755 |
| 8 semibold rounded | 5578 |
| 26 semibold | 6244 |
| 18 semibold | 6073 |
| 15 semibold | 6555 |
| 14 semibold | 6623 |
| 13 semibold | 6425 |
| 13 | 6248, 6641 |
| 12 semibold | 6127, 6456 |
| 12 | 6075, 6095, 6102, 6334, 6362, 6557 |
| 11.5 | 6479 |
| 11 | 6414 |
| 12 bold monospaced | 6537 |
| 12 monospaced | 6147 |
| 11.5 semibold monospaced | 6475 |
| 11.5 monospaced | 6316 |
| 11 bold monospaced | 6240 |
| 11 monospaced | 6300 |
| 10.5 monospaced | 6460, 6619 |
| 10 bold monospaced | 6134, 6429, 6545, 6615 |
| 10 semibold monospaced | 6693 |
| 10 monospaced | 6129 |
| 9.5 bold monospaced | 6637 |

Symbol fonts are in section 4. Tracking: 1.2 (6242), 0.4 (6432, 6548), 0.7 (6617, 6639).

---

## 7. AppKit / system pieces

- **NSPanel**: 4971, CI:275. **NSHostingView**: subclass 5160, plain CI:289. No NSViewRepresentable or NSHostingController.
- **NSScreen**: 4900 (screens containing the saved centre), 5002 (screen under the mouse, else main), CI:243-247 (primary height, visible frames).
- **NSEvent.mouseLocation**: 4867, 4910, 4917, 5001.
- **NSEvent monitors**: global 6772 (only when the Quartz tap could not start), local 6776 (always, swallows handled events); both `[.keyDown, .keyUp, .flagsChanged]`; removed 6831-6836.
- **CGEvent taps**: hotkey 7173 and Return/Esc 7319, both `.cgSessionEventTap`, `.headInsertEventTap`, `.defaultTap`, main run loop common modes, re-enabled on timeout. The second also watches `.leftMouseDown` when `onUserKeystroke` is set (7316-7318).
- **Carbon hotkey**: 6967-7016, signature `0x554E5450` ("UNTP").
- **NSWorkspace.shared.open**: 6343, 6466, 6565 (System Settings panes). **didActivateApplicationNotification**: 6783. **frontmostApplication**: 6804, CI:112.
- **AXIsProcessTrusted**: 6736. AX queries: CI:16-150.
- **UserDefaults**: `untype.onboardingSkippedAt`, 6588, 6592.
- **Keyboard shortcuts**: 6106 (Esc), 6110 (Return). Overlay Return/Esc only through the event tap.
- **Focus**: the overlay never becomes key (comment 4981-4983). No focus code in the SwiftUI views.
- **Tooltips**: one `.help` (6082). Overlay tooltips are drawn (5937-5966).
- **Appearance**: no `colorScheme`/`NSAppearance` handling in the range. The overlay and caret colours are fixed (same in light and dark). Mini and the onboarding sheet follow the root's `preferredColorScheme` from `settings.appearance` (NUL:3746, outside range). `refreshTheme()` (4651) only bumps `operatorVersion` to redraw.
- **Not used**: NSStatusItem, NSMenu, NSPopover, NSAlert, open/save panels, NSSharingService, NSPasteboard, NSCursor (no cursor change on the drag area), drag and drop.

**Accessibility labels**

| Line | Label |
|---|---|
| 5373 | `Unpin` / `Pin` |
| 5510 | `Stop recording the meeting` |
| 5515 | `Recording a meeting` |
| 5611 | `Show the meeting's files in Finder` |
| 5616 | `\(word) the meeting by voice` |
| 5623 | headline and name joined by `: ` |
| 5642, 5645 | `Record this meeting`, `Dismiss the reminder` |
| 5651 | `\(caption): \(title), \(detail)` |
| 5691, 5700 | `Use this name`, `Cancel, keep the current name` |
| 5708 | `Making the meeting's name` / `Listening to the meeting's name` |
| 5721 | `Drag to move the overlay, double-click to reset its place` |
| 5775 | `Translate: \(title)` + `, selected` |
| 5796 | `Stop meeting recording` / `Record meeting` |
| 5809, 5822, 5834 | `Attach the clipboard to the meeting`, `Open the transcription window`, `Open Settings` |
| 5901 | the hands-free hint |
| 5973 | `untype operators` / `Push to talk, listening` / `Push to talk, processing` |
| 5997 | `\(name) on` / `\(name) off` |

Grouping: `.contain` 5514, 5622, 5650, 5707, 5936, 6231; `.combine` 5743, 5869; hidden 5881, 5891, CI:332.

---

## 8. Formatted strings

| Line | Format |
|---|---|
| 5489-5493 | elapsed: `%d:%02d:%02d` (h:mm:ss) from 3600 s, else `%d:%02d` (m:ss) |
| 5298 | `Both sides of the call · stops after \(N) min of silence` |
| 5308-5309 | `Unpin \(name)` / `Pin \(name)` |
| 5380-5381 | name + ` · pinned` |
| 5635 | `\(reminderCaption) · \(reminderDetail)` |
| 6167-6168 | `No changes`, else `\(n) change` + `s` unless 1 + ` pending` |
| 6379, 6383, 6389 | pane name/path texts, section 2.7 |
| 6424 | `How to enable Microphone, \(pane) and Input Monitoring` |
| 6474 | `\(index + 1).` |
| 6487-6490 | hotkey split on `+` if it contains one, else `-`; one key cap per part, raw text (`Control`, `` ` ``) |
| 6509 | `\(readyCount) of 3 ready · macOS 14+ · Swift 6 · untype` |
| 6513 | `Grant \(pane)` |
| 6618 | `· \(provider)` (raw provider id, e.g. `soniox`) |
| 6640 | `press \(hotkey)` |

**Tray summary** `UntypeOverlaySummary` OL:43-93

`language`: to-en `English`, to-el `Greek`, otherwise `the other language`.

Action, first match:
1. ask: `Answers your question` + (translate: ` in \(language)`) + (followup: `, continuing the chat`)
2. refine and translate: `Refines and translates to \(language)`
3. refine: `Refines your words`
4. translate: `Translates to \(language)`
5. none: `Types exactly what you say`

then ` · alt model` if alternative is on and any of ask/refine/translate is.

Detail: inputs `selection`, `screenshot` joined by ` + `; outputs `typed at cursor`, `copied` joined by `, `, or `shown in the untype window only`. No inputs: the output with a capital first letter. Otherwise `With \(inputs) → \(output)`. Window text (X) is **not** part of the summary (it is not passed, NUL:5098-5109).

**Strings passed in from outside the range**, for reference:
- Hands-free hint NUL:1788-1790: `Enter send · tap again type · Esc cancel` / `Tap again to finish`.
- Reminder `MeetingCalendar.swift:333-343`: `Starting now` (< 2 min) or `Started \(m) min ago`; detail `Teams`/`In person` + ` · ` + `1 person`/`\(n) people`.
- Saved card NUL:3288-3303: 12 s; detail = title with `-` shown as spaces, or a friendly date; button `Name` without a title, else `Rename`. Headlines include `Meeting saved`, `Ended · \(m) min silence`, `Stopped by an error`, `Renamed`, `Not renamed`.
- Other notice durations: default 2.5 s; `Discarded` 1 s (1858); `Voice learned` 2 s (1597); `Edited by hand: left as it is` 3 s (946); provider alerts 6 s (2765, 2802); `Naming it from your calendar…` 30 s (3402).

---

## 9. Surprises and points to decide in the rebuild

1. **"not trusted" counts as OK.** `UntypeStatusToneMap.accessibility` (DS:338-343) returns `.ok` if the status contains `trust`, and the only two values are `trusted` / `not trusted` (`MacOSPermissionStatus.swift:17`). So `needsAccessibility` (NUL:6496) is always false with live values: step 2 always reads "ready", `Grant Accessibility` never appears, and a missing grant does not trigger onboarding. Looks like a bug; an exact port would copy it.
2. **Overlay during a meeting while finalizing.** `applyPanelVisibility` (4552) checks only `overlayAlwaysVisible`, not `meetingStart`. **Derived**: with always-visible off, the meeting card disappears while a dictation is processed at the caret.
3. **Hidden hover target.** The closed idle overlay lays out the tray row at opacity 0 so that the invisible Record spot opens the tray (4885-4888, 5875-5881). The rest of the empty area stays click-through.
4. **Hover is polled, not evented**: 30 Hz position polling flips `ignoresMouseEvents`. A GPUI port needs the same, or an equivalent per-region hit test.
5. **A fresh panel on every appearance** (4592-4598), to avoid being pinned to one Space.
6. **No alerts, menus or file dialogs** exist in this range.
7. The chip I is "Focused input" in the overlay and "Input" in the mini view.
