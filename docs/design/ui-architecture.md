# UI architecture: the decisions of the windows stage

This document settles the eleven open decisions of Part 3 of `ui-inventory.md`. Each one was
decided by building both options and measuring them against the Swift app, not by preference. The
criterion is fidelity to the Swift app first, robustness second. Where no option is exact, the
section says so and gives the size of what is left.

Everything here was measured on one machine: macOS 27.3.1, one display at scale 2, legacy scroll
bars, the app's own appearance forced to light or dark. "Mean" and "max" are differences of 8-bit
colour channels between two captures of the same region (0 to 255); ">8" is the share of pixels
that differ by more than 8.

## How it was measured

| Tool | What it does |
|---|---|
| `test_scripts/reference-ui/` | Shows any real view of the Swift app in its real window, with a scripted model state, without starting the app, and captures it by window id. Also writes the AppKit view tree of the window (`.views.txt`: class, frame, alignment insets, control size, bezel style of every view). See its `README.md`. |
| `crates/untype/examples/drawn_fields_probe.rs` | Behaviour of the drawn text fields (typing, dead keys, undo, Edit menu, Tab, Return, wheel, secrets) and what Accessibility tells of them, asked from another process. |
| `crates/untype/examples/shell_blocks_probe.rs` | One probe per shell building block: menus, sheets, the popover, the file panels, the non-activating panels, multi-line text. |
| `test_scripts/design-gallery/run_fields_probe.sh`, `run_shell_probe.sh` | Run a probe; the second also captures its windows by id. |
| `test_scripts/design-gallery/regions.py` | Compares two captures region by region (`settings-speech.regions`), finds the best shift, writes side-by-side pictures. |

No probe sends keyboard or mouse events. Behaviour is driven from inside the process: focus through
GPUI's own focus calls, values through `performClick`, `sendAction` and `insertText:`, menus and
modal panels through `shell::after_delay_in_common_modes`.

```sh
export CARGO_TARGET_DIR=~/.cache/untype-2/target DESIGN_GALLERY_WORK=~/.cache/untype-2/design-gallery
export REFERENCE_UI_WORK=~/.cache/untype-2/reference-ui
cargo build -p untype --examples                       # from the repository folder
test_scripts/with-screen.sh test_scripts/design-gallery/run_fields_probe.sh light
test_scripts/design-gallery/run_shell_probe.sh sheet-own light
```

The reference harness and the probes both need the key window: the scripts wait for each other.

---

## 1. System controls: drawn, from the user's library `gpui-lib`

**Decision (the user's, 2026-12-27; a trial first, kept the same day).** Every control comes from `gpui-lib` (drawn with
GPUI, the look of macOS 26), not from AppKit. It replaces the first decision of the same day (real
AppKit controls, fidelity to the Swift app); that decision, its measurements and its code are in
`~/untype-2-before-gpui-lib`. For the controls the Swift pictures no longer decide; for everything
else they still do. A control the library lacks is added to the library.

**One seam.** The stateful controls are the library's module `gpui_lib::kept` (moved there from this app on
2026-12-27); `crates/untype/src/design/controls.rs` hands them on and gives the library the colours of a window
and the fonts. Windows call only these and never write a size or a colour of a control:

| Module | What |
|---|---|
| `kept/mod.rs` | `init`, `control_ink(window)`: the library's colours for this window (its own appearance, accent only as the key window, clear greys that stand out on every ground); `CONTROL_HEIGHT` 24, `SMALL_CONTROL_HEIGHT` 20, `FOCUS_RING` 3 |
| `buttons.rs` | `labelled_button`, `labelled_toggle` with a `ButtonLabel` (text, symbol, both) and a `ButtonTint` |
| `values.rs` | `switch`, `checkbox`, `pop_up`, `pull_down`, `segmented` (regular or small), `stepper`, `spinner`, `progress_bar` |
| `fields.rs` | `text_field`, `secure_field`, `growing_field`, `text_editor` over the kit's text engine |
| `focus.rs` | Tab and Shift-Tab through the fields |
| `scroll.rs` | the scroll bars |
| `accessibility.rs` | the field with the keyboard is found by other programs (below) |

Rules built into it: a control tells its change one turn of GPUI's executor later, never from inside
an event or a drawing; a press on a control does not take the keyboard from a field; `follow(text)`
in every `render` brings a field in step with the model and never puts back a text that is only
behind what the user types.

`gpui_lib::looks::init` is **not** called: it would change the kit's theme (font sizes) for the whole
app, and nothing here reads the theme.

**What stays AppKit's.** The menus of the pop-ups (decision 2), panels, alerts, sheets' windows, and
selectable text (`native_selectable_text`). Since 2026-12-29 this, the plain button (`PlainButton`) and the popover are the
library's too (`gpui_lib::kept`), with the AppKit calls under them (`gpui_lib::appkit`).

**Accessibility.** GPUI 0.3.0 keeps its tree on the content view, but the first responder is the
`GPUIView` inside it, so the focused element was reported as the window and a field could not be
read. `accessibility.rs` gives `GPUIView` the missing `accessibilityFocusedUIElement` and wakes the
tree when a field gets the keyboard. Measured from another process
(`test_scripts/design-gallery/run_fields_probe.sh`):

| | AppKit field | drawn field |
|---|---|---|
| found as the focused element, role, value, selected text and range | yes | yes (after the correction) |
| a secure field says so and gives no value | yes | yes |
| `AXSelectedTextRange` set | taken | answered with success, **ignored** |
| `AXSelectedText` settable | yes | **no** |

So a dictation into one of untype's own fields is pasted instead of being set through Accessibility,
and a sentence is selected with the arrow keys. Setting needs `SetTextSelection` in gpui-base and
`setAccessibilitySelectedText:` in accesskit_macos.

**The Edit menu** goes to AppKit text through the responder chain and to a drawn field as the kit's
actions, never to GPUI's application delegate: its `handle_menu_item` waits for its own lock for ever
when the app has no GPUI menu.

**What differs from the system.** No sliding switch and no unfolding group; the stepper is 15 x 22
(the system's 20 x 24).

---

## 2. Menus: the system's, placed by AppKit

**Decision.** Every menu is an `NSMenu` (`shell::menu`). A picker's menu and a pull-down are placed
by `NSPopUpButtonCell.performClickWithFrame:inView:`, the call an `NSPopUpButton` itself makes, so
the selected item lands over the face as for SwiftUI's `Picker`. gpui-component's `NativeMenu` is
not used: it has only the context position, no SF Symbols, no section headers, and it takes
actions rather than callbacks.

**Evidence** (`run_shell_probe.sh menu-popup|menu-context|menu-pulldown`).

| Check | Result |
|---|---|
| Pop-up over a 73 x 20 face, item 1 selected | A real `NSPopupMenuWindow` at level 101, 165 x 141; the selected item is highlighted when it opens; the menu starts 13 points left of the face (the check-mark column) |
| Context menu at a point | Menu window 151 x 141 with its top-left corner at the point |
| Pull-down below a face | Opens below; the first (title) item is left out |
| Choice | `performActionForItemAtIndex` runs the item's callback after the menu closed, with the window and the app free to update |
| GPUI while the menu is open | Tasks and timers wait and resume afterwards; the window is refreshed |

**What remains inexact.** Nothing in the menu itself. The exact offset of a SwiftUI picker's menu
could not be compared: the Swift app's picker cannot be opened without an input event. While a menu
is open GPUI does not run tasks; SwiftUI does not either.

**Building block.** `gpui_lib::kept::menu` (here `crate::shell::menu`):

```rust
let menu = Menu::new()
    .item(MenuItem::new("Soniox").on_select(|window, cx| …))
    .item(MenuItem::new("Google").symbol("globe").checked(true).disabled(false))
    .item(MenuItem::separator())
    .item(MenuItem::header("Section"))
    .item(MenuItem::submenu("More", Menu::new().item(…)));
show_menu(menu, MenuAnchor::PopUp { bounds, selected }, window, cx);   // a Picker
show_menu(menu, MenuAnchor::PullDown { bounds }, window, cx);          // Menu { }
show_menu(menu, MenuAnchor::Context(position), window, cx);            // .contextMenu
open_menu() -> Option<Retained<NSMenu>>                                // for probes and tests
```

`bounds` and `position` are GPUI window coordinates. The status item's right-click menu and the
main menu are plain `NSMenu` set on AppKit objects and need no GPUI part.

---

## 3. The menu-bar dropdown: a real `NSPopover` with a GPUI child window

**Decision.** The dropdown is a real `NSPopover` (`gpui_lib::kept::Popover`; `shell/popover.rs` holds only the app's 55 % veil). Its content view is
empty; a borderless, transparent GPUI window is a child window of the popover's window and is kept
over the content rectangle.

**Evidence** (`run_shell_probe.sh popover`).

| Check | Result |
|---|---|
| Shown under a status item | `_NSPopoverWindow` 346 x 206 for a 320 x 180 content, with the arrow; level 25 |
| Content placement | Popover content rectangle `[1990, 1088, 320, 180]`; GPUI window frame `[1990, 1088, 320, 180]`: equal |
| Content size change to 320 x 260 | Popover and GPUI window both follow: `[1990, 1008, 320, 260]` |
| Key window | The GPUI content window is key (the Swift code makes the popover's window key) |
| Close, and show again | `isShown` false, the close callback ran once; a second show works |
| Swift reference (`menubar-controls`) | `_NSPopoverWindow` 346 x 576 for 320 x 549.5: the same 13-point margin |

The other option, a GPUI `PopUp` window with drawn chrome, was built at stage U0
(`examples/shell_probe.rs`) and opens and closes correctly, but everything the popover gives would
have to be drawn and animated by hand: the arrow, the popover material and its border, the open and
close animation, transient closing, staying on screen. None of that can be made exact from
captures. Moving GPUI's view into the popover is not possible: GPUI ties its renderer, input and
resize handling to the `NSWindow` it made.

**What remains inexact.**

- `performClose` alone does not close the popover while the child window is attached and key
  (measured: `isShown` stayed true, the delegate was not told). `Popover::close` detaches the child
  first and falls back to `close()`.
- Transient closing by a click outside, and Escape, need input events and were not exercised.
  A click inside the GPUI child window is a click in another window of the same app; whether
  AppKit treats it as "outside" must be checked by hand in the first window stage. If it does,
  set the behaviour to application-defined and close on the child's resign-key.
- The GPUI content appears with the popover's final frame, not scaled with its opening animation.
- The popover's material is behind a transparent GPUI window, so the content is drawn on the real
  material; text that SwiftUI draws vibrantly uses `Palette::on_material` (design system).

**Building block.** `crates/untype/src/shell/popover.rs`:

```rust
Popover::new(size, cx, || on_close(), |window, cx| cx.new(…)) -> Task<Result<Popover>>
popover.show(&status_button);  popover.close();  popover.is_shown();
popover.set_content_size(size);            // the Swift popover follows its content's height
popover.popover / popover.window           // the NSPopover and the GPUI window
```

It covers `MenuBarItem::{is_popover_shown, show_popover, make_popover_key, close_popover}` of
`untype_menu_bar_controller`; the close callback is where `popover_did_close` is called.

---

## 4. Sheets: an own `beginSheet` on the chosen parent

**Decision.** `shell::sheet::present_sheet(parent, size, cx, build)`: an ordinary GPUI window that
is never shown by itself and is presented with `NSWindow.beginSheet` of the chosen parent. GPUI's
`WindowKind::Dialog` is not used.

**Evidence** (`run_shell_probe.sh sheet-own|sheet-dialog`): two windows, A main and key, the sheet
asked for on B.

| | Own `beginSheet` | GPUI `Dialog` |
|---|---|---|
| Sheet's parent | B, as asked | **A** (the main window) |
| `isSheet`, key | true, true | true, true |
| Style mask | 32833 (titled, sheet, full-size content) | 32833 |
| Placement | Centred on B: `[740, 783, 440, 280]` in `[700, 699, 520, 448]` | Centred on A |
| After close | B has no attached sheet and is key and main again | A key and main |

Against the Swift sheets (reference scenes `credentials`, `main-onboarding`, `digest-channels`):
the Swift sheet is centred on its parent in the same way (620 x 560 on 860 x 640: offset 120, 40),
and the corner of the sheet in the two captures has the same profile row by row (edge at 27, 22,
19, 15, 9, 6, 2, 0 device pixels from the left on rows 1, 2, 3, 5, 9, 13, 21, 29). The dimming of
the parent, the animation and the key handling are AppKit's in both.

**What remains inexact.** SwiftUI's sheet window has style mask 73 (titled, resizable, sheet); the
GPUI one 32833. No visible difference was found in the captures. A sheet on a sheet (credentials on
onboarding) is `present_sheet` with the first sheet's GPUI window as the parent; it follows from
the same call but was not run. Return and Escape of a sheet's default and cancel buttons are key
bindings of the sheet's GPUI content. `confirmationDialog` is an `NSAlert` begun as a sheet on the
window; it needs no GPUI part and has no building block yet.

**Building block.** `crates/untype/src/shell/sheet.rs`:

```rust
present_sheet(parent_window, size, cx, |window, cx| cx.new(…)) -> Task<Result<Sheet>>
sheet.close(cx);  sheet.is_attached();  sheet.ns_window();  sheet.window   // AnyWindowHandle
```

---

## 5. Overlay, caret indicator and Push-to-Act panels: GPUI `PopUp`, corrected through AppKit

**Decision.** The three panels are GPUI `WindowKind::PopUp` windows opened hidden with
`shell::panel::panel_options` and then set up by `make_overlay_panel` or `make_key_panel`.

**Evidence** (`run_shell_probe.sh overlay|key-panel`, against the reference scenes `overlay-idle`,
`caret-indicator`, `push-to-act`).

| | Swift overlay and caret | after `make_overlay_panel` | Swift Push-to-Act | after `make_key_panel` | GPUI `PopUp` as opened |
|---|---|---|---|---|---|
| Style mask | 128 | 128 | 128 | 128 | 32897 |
| Level | 25 | 25 | 8 | 8 | 101 |
| Collection behaviour | 337 | 337 | 329 | 329 | 257 |
| Shadow | no | no | yes | yes | yes |
| Key / main when shown | no / no | no / no | yes / no | yes / no | (can become both) |
| Frontmost app after showing | unchanged | unchanged | unchanged | unchanged | |

After the style and class change GPUI still draws and follows a frame change (viewport 274 x 124
after `setFrame` to 274 x 124), and the content reaches the window's corner pixel: the titled
window GPUI opens would clip it to the window corner radius.

GPUI's window classes answer YES to `canBecomeKeyWindow` and `canBecomeMainWindow` and cannot be
subclassed from outside. The two methods of GPUI's own class are replaced once by ones that answer
NO for a window `make_overlay_panel` or `make_key_panel` marked, and YES for every other. (At first
the window was given a subclass at run time. That took away the class AppKit's own key-value
observing had given it, and freeing such a window ended the process: "Cannot remove an observer …
`_windowLayerContext`". Never change the class of a window. Corrected 2026-12-27.) The panels also
stay on screen when untype is not the active app (`hidesOnDeactivate` false), as the Swift ones do.

**What remains.** This proves the windows, not push-to-talk. The overlay's 30 Hz mouse poll that
switches `ignoresMouseEvents`, its fade, and the full press and release path must be checked with
the real `UntypeOverlayController` when the overlay is built: that is a guardrail of the Swift
project and holds here. `becomesKeyOnlyIfNeeded` and `animationBehavior` are one AppKit call each on
the returned `NSWindow`. With the key panel shown, `NSApp.isActive` reads true while the frontmost
app is unchanged.

**Building block.** `crates/untype/src/shell/panel.rs`:

```rust
gpui_kit::open_window(panel_options(bounds), cx, |window, cx| …)
make_overlay_panel(window, ignores_mouse) -> Option<Retained<NSWindow>>   // then orderFrontRegardless()
make_key_panel(window) -> Option<Retained<NSWindow>>                      // then makeKeyAndOrderFront(nil)
LEVEL_STATUS_BAR, LEVEL_MODAL_PANEL, LEVEL_FLOATING
```

The returned `NSWindow` is what the traits `OverlayPanel`, `CaretIndicatorPanel` and
`PushToActPanel` of `untype-mac` are implemented on (frame, alpha, order front and out, close,
`ignoresMouseEvents`).

---

## 6. The "not trusted" accessibility tone

**Decision.** Unchanged: the port keeps the Swift behaviour ("not trusted" maps to the green tone),
as `untype_design_system.rs` does with its `PORT-NOTE` and test. It is a defect of the Swift app,
not an architecture question; fix it in both apps or in neither. Nothing was measured here.

---

## 7. Multi-line text

**Decision.** Three forms, by what the Swift view is:

| Swift | Rust |
|---|---|
| `Text` on several lines | `swift_text_block`: lines broken by TextKit, each drawn by `swift_text` |
| `Text(…).textSelection(.enabled)` | `native_selectable_text`: a wrapping, selectable `NSTextField` label |
| `TextEditor` | `native_text_editor`: an `NSTextView` in an `NSScrollView` |

**Evidence.**

- Line breaks: the three wrapped texts of the Speech pane (2 to 6 lines, 10 pt, 593.5 wide) break
  at the same places as in the Swift capture (same bounding box, 590 x 75 at the same origin).
  GPUI's own line wrapper was not used at all.
- Glyphs: a leading-aligned block and the native label of the same text and width, side by side in
  one window (`run_shell_probe.sh text`): same breaks (5 lines), largest difference 1 of 255, mean
  0.09, at no shift. The one-line leading footer against the Swift capture: mean 1.2.
- The editor: made first responder through GPUI focus (`NSTextView` is first responder), typed
  text reaches the callback, the text view's undo manager undoes it. Its set-up is the Swift
  editor's from the view dump: plain text, no background, text inset 0, line padding 5, vertical
  scroller.

**What remains inexact.** A trailing- or centre-aligned block: SwiftUI places each line at a
fractional x and GPUI at a whole device pixel, so glyph edges differ (the six-line trailing footer:
mean 7.0, 15 % of pixels over 8, same bounding box). The largest text residue in the pane.
`lineLimit` with truncation and mixed styles in one text are not built. The editor was not compared
pixel by pixel with the Swift Prompts pane. A selectable text of one line that stands beside other
content (the "16000 Hz" of the stepper row) is drawn text in the Swift app with a selection overlay;
the probe draws it with `swift_text` and it is not selectable there.

**Building blocks.** `design/multiline_text.rs`: `textkit_lines(text, &font, width) -> Vec<String>`,
`swift_text_block(text, font, colour, width, TextAlignment::{Leading, Center, Trailing}) -> Div`.
`gpui_lib::kept::native_selectable_text`. The editor is `design::text_editor` (decision 1).

---

## 8. Blur under materials

**Decision.** Not settled by a new measurement. What this task adds: where the material is a
window's own backdrop, use the real thing. The dropdown stands on the real popover material
(decision 3), and the Push-to-Act panel is a clear window that can hold an `NSVisualEffectView`
(`design::visual_effect_view`) behind its GPUI content. For a material inside a window that GPUI
content scrolls beneath (the sheets' header and footer bars), a native view cannot help: native
views are below GPUI's content, so a within-window blur would blur nothing that GPUI draws. Those
surfaces use the design system's measured material colours without blur. The size of that
difference was not measured: the reference scenes show the sheets at rest, with nothing scrolled
under the bars.

---

## 9. The SDK stamp

**Decision (the user's, 2026-12-27).** Every binary of the crate `untype` (the app, every example and test) is linked
with `-platform_version macos 14.0 26.0`: AppKit then draws title bars, window buttons, toolbars, menus, alerts and
panels in the look of macOS 26, which the controls of `gpui-lib` have. `crates/untype/build.rs` does it and the
packaging script checks it. It replaces the stamp 14.0 (the Swift app's, for the look before); the state with it is in
`~/untype-2-before-title-bars`. The helper has no window and keeps 14.0.

**Why 26.0 and not the SDK of the machine.** With 27 AppKit hides the pictures of menu lines, and a newer Xcode would
change the look by itself.

**What came with it.**

- The main window's title bar with its toolbar is 40 points high (38 before); a plain title bar 32 (28 before), its
  title at the leading side.
- `windowBackgroundColor` is 255 / 30 (236 / 50 before); the placeholder and the dark separator are stronger
  (`system_colors.rs`).
- A popover is clear glass: drawn texts could not be read over a mixed background. `shell/popover.rs` puts the window
  colour under the content (55 %, the user's choice after 88 and 70 %), and Push-to-Act has a veil of the same kind (`app/push_to_act.rs`). A picture of the window alone (`screencapture -l`) does not show this, because it
  leaves out what is behind: look at a region of the real screen.
- The compact toolbar's symbols have the toolbar's own colour, not the Swift app's pale one.

The pictures of the Swift app no longer decide for the grounds and title bars. The linker prints "passed two min
versions (11.0, 14.0) … Using 14.0": harmless.

---

## 10. Small text

**Decision.** Unchanged: accepted as it is. No new measurement at 8 pt and below. What this task
adds for 10 pt: GPUI's glyphs and AppKit's (`NSTextField`) differ by at most 1 of 255 (decision 7),
so a native label is not a way to improve small text.

---

## 11. Inconsistencies of the Swift UI

**Decision.** Unchanged: copy them. The reference harness shows them as they are (each scene sets
the Theme setting together with the appearance, so the surfaces that ignore the setting are not
visible as a difference in the captures).

---

## The collaborator traits of `untype-mac`

The UI model and the controllers are ported in `untype-mac` and reach the UI through traits. All
are `Send + Sync`; AppKit and GPUI objects are main-thread only, so an implementation holds its
objects in `MainThreadBound` (or dispatches to the main queue) as `untype-mac`'s own do.

| Trait (module) | Implemented with |
|---|---|
| `AppWindow`, `AppActivation` (`untype_menu_bar_controller`) | `shell::ns_window(window)` of a GPUI window and `NSApplication`: plain AppKit calls |
| `MenuBarItem` | `NSStatusItem`, `shell::popover::Popover`, and an `NSMenu` set on the status item for `show_menu` (as the Swift code does: set, `performClick`, remove) |
| `OverlayPanel`, `OverlaySystem::make_panel`, `CaretIndicatorPanel`, `CaretIndicatorSystem` (`untype_overlay_controller`) | `shell::panel::panel_options` + `make_overlay_panel`; the GPUI view reads the controller's published state |
| `PushToActPanel`, `PushToActPanelSystem` (`push_to_act_panel`) | `make_key_panel`; `fitting_size` is the measured height of the GPUI content; `on_key_down` is the panel content's key handler; `on_resign_key` is `NSWindowDidResignKeyNotification` of the returned window |
| `UntypeUIOverlay`, `UntypeUIPushToActPanel`, `UntypeUIVideoDigest` (`untype_ui_model::collaborators`) | The controllers of `untype-mac` over the panels above |
| `PaneScrollView`, `SettingsTabModel` (`pane_scroll_memory`) | The Settings form's GPUI `ScrollHandle`: `offset`, `set_offset`, and the document height GPUI reports |
| `UntypeUIHotkeyMonitor`, `UntypeUIReturnEscapeKeys`, `UntypeUIRunningApplication`, `UntypeUIMeetingRecorder`, `UntypeUIMeetingNamer`, `VideoDigestMaker`, `VideoTalkAudio` | Not UI: implemented in `untype-mac` |

Model to view: the model's observers call back on any thread; a GPUI view subscribes once and
turns each callback into `cx.notify()` on the main thread through a channel drained by
`window.spawn`, the pattern `NativeControl` uses for control events.

---

## What a window agent must know

1. Build and run from the repository folder with the project's cargo config. Never drop the SDK
   stamp; never judge the look of anything from a binary without it.
2. Start from the reference: `run_scene.sh <scene> light` with `DUMP_VIEWS=1`. The `.views.txt`
   gives every frame, alignment inset, control size and bezel style; take frames from it, not from
   SwiftUI source.
3. Chrome and text are GPUI; controls come from `design::controls` (decision 1), and no size or
   colour of a control is written in a window. Colours of a grouped form are `GroupedFormColors::of`.
4. Leave `FOCUS_RING` points round a field where something cuts its surroundings off (a scroll view).
5. Position by `left`, never by `right`: GPUI rounds a box's size before it resolves `right`, which
   moves a box of half-point width by half a point. A SwiftUI text is as wide as its glyphs rounded
   up to half a point; a trailing stack fixes its right edge.
6. A form's section header is 13 pt semibold, not the `.headline` style's bold.
7. Put `with_focus_traversal` on the window's root and call `bind_focus_traversal_keys` once.
   A GPUI element joins the tab order with `FocusHandle::tab_stop(true)` and `track_focus`.
8. Menus, modal panels and sheets run AppKit's nested run loop: GPUI tasks wait meanwhile. Start
   them through the `shell` functions, never from inside a GPUI update. To drive them in a test use
   `shell::after_delay_in_common_modes`.
9. File panels: `shell::panels::open_panel` / `save_panel` (`runModal`, as the Swift app), not
   `cx.prompt_for_paths`.
10. Compare by regions (`regions.py compare … --shift`), per control and per state, in both
    appearances, with the window key in both captures: a switch that is on is accent-coloured in a
    key window and grey otherwise, and that alone is a mean of 50 to 70 on its region.
11. Captures need the key window. The reference harness and the probes wait for each other; do not
    run two capturing scripts of the same kind at once.

## File panels (table of Part 4, rows 23 and 24)

`shell::panels` runs `NSOpenPanel` and `NSSavePanel` with `runModal()`, as the Swift call sites do.
Measured (`run_shell_probe.sh panel-open|panel-save`): the panel is the app's modal window; title,
prompt, message, file name and allowed type are set as given; cancelling returns `None` to the
callback with the window and the app free to update. GPUI's own prompts use
`beginWithCompletionHandler` (the app's windows stay usable) and cannot set the message, the types
or the file name.

```rust
open_panel(OpenPanelOptions { can_choose_directories: true, prompt: Some("Use Folder".into()), ..Default::default() },
           window, cx, |paths: Option<Vec<PathBuf>>, window, cx| …);
save_panel(SavePanelOptions { name_field: Some("transcript.txt".into()), allowed_extensions: vec!["txt".into()],
           can_create_directories: true, ..Default::default() }, window, cx, |path: Option<PathBuf>, window, cx| …);
open_modal_panel() -> Option<Retained<NSSavePanel>>     // for probes and tests
```
