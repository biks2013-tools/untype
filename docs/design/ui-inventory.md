# UI inventory of the Swift macOS app, and how the GPUI rebuild reproduces it

This document is the base for rebuilding the untype windows with GPUI (`crates/untype`). It has five parts:

1. **The design system in Rust**: what `crates/untype/src/design/` provides, the rules it follows, and the measured values behind them.
2. **AppKit and SwiftUI pieces GPUI does not have**: the proposed approach for each.
3. **Open design decisions** for the windows stage.
4. **Consolidated tables**: every window, panel, popover, sheet, menu and dialog; every SF Symbol; every animation; the system controls; the view structs; tooltips, shortcuts and the rest.
5. **Per-file detail** (parts A to D): every view with its line range, layout values and observed model.

Swift sources are in `Sources/UntypeMac/` of https://github.com/BikS2013-tools-history/untype-s; a reference `File.swift:123` is a line of a file in that folder. All measurements were taken on macOS 27.3.1, on a display of scale 2, with the blue system accent.

---

# Part 1. The design system in Rust

## 1.1 Modules

`crates/untype/src/lib.rs` declares `pub mod design;`. `use untype::design::*;` brings in everything below.

| Module | Swift origin | What it holds |
|---|---|---|
| `untype_design_system.rs` | `UntypeDesignSystem.swift` (whole file, line references in the code) | `UntypeDesignTokens`, `UntypeStatusTone`, `UntypeBrandMark`, `UntypeStatusDot`, `UntypeStatusPill`, `UntypeOperatorChip`, `UntypeRecordButton`, `UntypeWaveformView`, `UntypeKbd`, `UntypeSectionHeader`, `UntypeStatusToneMap` |
| `system_colors.rs` | `Color.primary`, `.secondary`, `Color(nsColor:)`, `.accentColor`, `.red`, `.orange` | `SystemColor` (22 colours, read from `NSColor` at run time, cached per appearance), `Palette` (the colours a view needs, `Palette::of(window)`, `Palette::on_material()`), `srgb`, `with_opacity`, `WHITE`, `BLACK`, `CLEAR` |
| `system_fonts.rs` | `Font.system(size:weight:design:)`, text styles | `SystemFont`, `Weight`, `Design`, `SwiftTextStyle`, line heights, first baselines |
| `swift_text.rs` | `Text` | `swift_text(text, font, color)`: one line of text placed as SwiftUI places it; `.tracking(pt)`, `.uppercase()`; `swift_text_width` |
| `sf_symbols.rs` | `Image(systemName:)`, `Label` | `sf_symbol(name, font, color)`, `swift_label(title, symbol, font, color)`, `symbol_bitmap`, `measured_symbol_frame` |
| `sf_symbol_table.rs` | (generated) | SwiftUI frame sizes of 80 symbols at 16 sizes and 5 weights |
| `shapes.rs` | `RoundedRectangle(style: .continuous)`, `Capsule`, `.shadow`, `LinearGradient` | `continuous_rounded_rect`, `circular_rounded_rect`, `continuous_rounded_rectangle(radius).fill(..).stroke_border(..)`, `swift_shadow`, `swift_shadow_spread`, `outside_shadow`, `swift_linear_gradient`, `UnitPoint`, `mix`, `to_hsla`, `swiftui_pixel_rounding()` |
| `gpui_lib::kept::PlainButton` (here until 2026-12-29) | `.buttonStyle(.plain)` | `PlainButton`, `PlainButtonState` (normal 1.0, pressed 0.75, disabled 0.5) |
| `materials.rs` | `.thinMaterial`, `.regularMaterial`, `.ultraThinMaterial` | `Material`, `Material::fill`, `Material::measured_over_amber`, `visual_effect_view` |
| `native.rs` | AppKit views | `native_view`: an AppKit view inside a GPUI window (controls: `controls/`, from `gpui-lib`, since 2026-12-27) |
| `animations.rs` | `.animation`, `withAnimation`, `TimelineView` | `Curve`, `SwiftAnimation`, the named animation sites, `Transition` |
| `appearance.rs` | `colorScheme` | `Appearance::of(window)`, `ns_appearance()` |
| `bitmap.rs` | | `render_image`: BGRA pixels to a GPUI image |

Build and tests: `cargo build -p untype`, `cargo test -p untype` (13 tests: curves, transitions, colours against the measured table, line heights, baselines, text styles against AppKit, symbol frames against AppKit, tone map, waveform bars, tokens, gradients).

## 1.2 Rules every window must follow

These were found by comparing captures; each removes a visible difference.

1. **SDK stamp.** AppKit chooses the look of a process by the SDK version in its `LC_BUILD_VERSION`. The Swift app is built with `swift build` for macOS 14 and carries `sdk 14.0`: 28-pt title bars with centred titles, grey window background (236 light, 50 dark), classic controls. A binary from `rustc` carries the SDK of the installed toolchain (27.2) and gets the new look: title bar 4 pt taller, other window background, other values for `separatorColor` and `placeholderTextColor`. `crates/untype/build.rs` links every target of the crate with `-Wl,-platform_version,macos,14.0,14.0`. The linker prints "passed two min versions (11.0, 14.0)"; that is harmless. **The packaged app must carry the same stamp** (check: `vtool -show-build <binary>` or `otool -l <binary> | grep -A4 LC_BUILD_VERSION`).
2. **Pixel rounding.** SwiftUI rounds a layout edge that falls on half a device pixel away from zero (right and down). GPUI's layout engine rounds it toward zero. Wrap the content of every window in `swiftui_pixel_rounding()` (a root offset of one millionth of the window size); without it centred content sits one device pixel off.
3. **Text.** Use `swift_text`, not GPUI text elements: (a) the frame is the measured line height of the size (table below), width rounded up to 0.5 pt; (b) the baseline is the font's ascent (size x 0.966796875) rounded to a whole **point**, measured from the top of the frame, whatever the line height; (c) glyph positions are rounded down to a fraction of a device pixel: quarters below 17 device px of font size (6.5 to 8 pt), halves below 35 (9 to 17 pt), whole pixels above (18 pt and up).
4. **Shadows.** `.shadow(color:radius:x:y:)` is a Gaussian blur with sigma = radius in points; GPUI's `blur_radius` is also sigma, so `swift_shadow` passes the radius unchanged. SwiftUI gives each drawn shape of a view its own shadow. When an opacity applies to the view (`.opacity`, or the dim of a pressed or disabled plain button), shape and shadow are composed first, so the shadow does not show through the shape that casts it; `outside_shadow` draws that case (a shadow with the shape cut out). A fill colour with alpha does let its own shadow through.
5. **Corners.** Every rounded rectangle and capsule in the Swift UI is `style: .continuous`. GPUI's corner radii are circular arcs. Use `continuous_rounded_rectangle(radius)` (a path layer that fills its `relative()` parent) or `continuous_rounded_rect` in a `canvas`. The curve is SwiftUI's own: three cubic segments per corner starting 1.528665 r from the corner; the radius is limited to half the shorter side, and on such a side the curve tightens (constants in `shapes.rs`, checked against `RoundedRectangle.path(in:)` in five cases). For radii of 3 pt and less the difference to a circular corner is below one grey level and a GPUI radius is acceptable.
6. **Shapes with fractional frames** (the waveform bars) are drawn by SwiftUI without snapping to pixels: paint them as paths, not as `div`s.
7. **Plain buttons.** `.buttonStyle(.plain)` dims the whole label: 0.75 while pressed, 0.5 when disabled, no hover change. The dim applies per drawn layer (colour alpha multiplied), with rule 4 for shadows.
8. **Symbols.** `sf_symbol` draws the symbol with AppKit into a bitmap (cached by name, size, weight, colour and scale) and shows it as an image. The frame width is `NSImage.alignmentRect.width`; the frame height comes from the generated table (it depends on the symbol's class, not on its ink); the bitmap is bottom-aligned and shifted left by the alignment rectangle's origin; the baseline is the alignment origin above the frame's bottom. A symbol and size that is not in the table still draws, with the frame computed from the alignment rectangle and `frame_is_measured = false`: add the symbol to the table before relying on its height.
9. **Labels.** `Label(title, systemImage:)` is a row aligned on the first baseline with 8 pt between symbol and title: `swift_label`.
10. **Materials.** See 1.6.

## 1.3 Colours

Semantic colours are read from `NSColor` under the window's appearance (`SystemColor::resolve`), so they follow the user's accent colour and contrast settings; the table is what they resolved to during the comparison (and what the unit test checks, except the accent-following ones). Values are sRGB; "a" is alpha.

| SwiftUI | NSColor | Light | Dark | Follows accent |
|---|---|---|---|---|
| `.primary` | `labelColor` | black a 0.8471 | white a 0.8471 | no |
| `.secondary` | `secondaryLabelColor` | black a 0.4980 | white a 0.5490 | no |
| `.tertiary` | `tertiaryLabelColor` | black a 0.2588 | white a 0.2471 | no |
| `.quaternary` | `quaternaryLabelColor` | black a 0.0980 | white a 0.0980 | no |
| `Color(nsColor: .windowBackgroundColor)` | `windowBackgroundColor` | 236, 236, 236 | 50, 50, 50 | no |
| `Color(nsColor: .textBackgroundColor)` | `textBackgroundColor` | 255, 255, 255 | 30, 30, 30 | no |
| `Color(nsColor: .controlBackgroundColor)` | `controlBackgroundColor` | 255, 255, 255 | 30, 30, 30 | no |
| `Color(nsColor: .separatorColor)`, `Divider` | `separatorColor` | black a 0.0980 | white a 0.0980 | no |
| `.accentColor`, `.tint` | `controlAccentColor` | 0, 122, 255 | 0, 122, 255 | yes |
| selection (emphasised) | `selectedContentBackgroundColor` | 0, 100, 225 | 0, 89, 209 | yes |
| selection (window not key) | `unemphasizedSelectedContentBackgroundColor` | 220, 220, 220 | 70, 70, 70 | no |
| text selection | `selectedTextBackgroundColor` | 179, 215, 255 | 63, 99, 139 | yes |
| placeholder | `placeholderTextColor` | black a 0.2471 | white a 0.2471 | no |
| disabled control text | `disabledControlTextColor` | black a 0.2471 | white a 0.2471 | no |
| focus ring | `keyboardFocusIndicatorColor` | 0, 103, 244 a 0.4980 | 26, 169, 255 a 0.4980 | yes |
| link | `linkColor` | 0, 104, 218 | 65, 156, 255 | no |
| `.red` | `systemRedColor` | 255, 56, 60 | 255, 66, 69 | no |
| `.orange` | `systemOrangeColor` | 255, 141, 40 | 255, 146, 48 | no |
| `.yellow` | `systemYellowColor` | 255, 204, 0 | 255, 214, 0 | no |
| `.green` | `systemGreenColor` | 52, 199, 89 | 48, 209, 88 | no |
| `.blue` | `systemBlueColor` | 0, 136, 255 | 0, 145, 255 | no |
| `.gray` | `systemGrayColor` | 142, 142, 147 | 152, 152, 157 | no |

The Swift gallery and the Rust gallery print these 44 values at run time; the two lists are identical. `invalidate_system_colors()` clears the cache: call it when the system accent or contrast changes (observe `NSSystemColorsDidChangeNotification`).

Brand tokens (fixed in both appearances, `UntypeDesignSystem.swift:12-22`): accentAmber 0.961, 0.639, 0.259; accentAmberStrong 0.878, 0.522, 0.110; recordingRed 1.000, 0.353, 0.302; recordingRedDeep 0.722, 0.200, 0.169; successGreen 0.227, 0.820, 0.478; warnGold 0.941, 0.725, 0.310; corners 16, 10, 6, 999. `UntypeStatusTone::Off` is `.secondary` at opacity 0.55.

**Hierarchical styles on a material.** `.primary`, `.secondary`, `.tertiary` and `.quaternary` drawn on top of a material are "vibrant" and are not the label colours. Measured as black (light) or white (dark) alpha over the window background: light 0.699, 0.542, 0.275, 0.110; dark 0.898, 0.612, 0.322, 0.176. Use `Palette::on_material()` for every foreground that sits on a `.thinMaterial` or `.regularMaterial` background (the status pill does).

## 1.4 Fonts

GPUI loads the system font by these family names (they select San Francisco with the design asked for): default `.SystemUIFont`, rounded `.AppleSystemUIFontRounded`, monospaced `.AppleSystemUIFontMonospaced`. `.monospacedDigit()` is the OpenType feature `tnum`.

| SwiftUI weight | GPUI `FontWeight` | 
|---|---|
| regular | 400 |
| medium | 530 |
| semibold | 600 |
| bold | 700 |
| heavy | 780 |

Medium and heavy are not 500 and 800: with those values CoreText returns a different instance of the variable font and the text is wider or narrower than AppKit's. The gallery's measure mode (`GALLERY_MEASURE=1`) compared the width GPUI lays out with `NSAttributedString.size()` for 525 combinations of size, weight and design: no difference.

Line heights of one line of `Text` (points), by font size:

| Size | 6.5 | 7 | 7.5 | 8 | 9 | 9.5 | 10 | 10.5 | 11 | 11.5 | 12 | 12.5 | 13 | 14 | 15 | 16 | 17 | 18 | 20 | 22 | 24 | 26 | 28 | 32 |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| Height | 8 | 9 | 9 | 10 | 11 | 12 | 13 | 13 | 14 | 14 | 15 | 15 | 16 | 17 | 19 | 19 | 20 | 21 | 24 | 26 | 28 | 30 | 33 | 38 |

`line_height(size)` asks AppKit at run time (the height of an `NSAttributedString` in the system font of that size), so any size works; the table is what the unit test checks. The height does not depend on weight or design.

Text styles on macOS (they do not follow a Dynamic Type setting):

| Style | Size | Weight | Line height | First baseline |
|---|---|---|---|---|
| `.largeTitle` | 26 | regular | 31 (the style's font has extra leading; `.system(size: 26)` is 30) | 25 |
| `.title` | 22 | regular | 26 | 21 |
| `.title2` | 17 | regular | 21 (`.system(size: 17)` is 20) | 16 |
| `.title3` | 15 | regular | 19 | 15 |
| `.headline` | 13 | bold | 16 | 13 |
| `.subheadline` | 11 | regular | 14 | 11 |
| `.body` | 13 | regular | 16 | 13 |
| `.callout` | 12 | regular | 15 | 12 |
| `.footnote` | 10 | regular | 13 | 10 |
| `.caption` | 10 | regular | 13 | 10 |
| `.caption2` | 10 | medium | 13 | 10 |

Not yet in the design system, to add when a window needs them: multi-line text with wrapping and `lineLimit`/truncation, `lineSpacing`, `multilineTextAlignment`, `Text` concatenation with mixed styles, `.italic()`, `.underline()`, markdown in `Text`, and text selection (`.textSelection(.enabled)`). `swift_text` is one line. The rules of 1.2 (baseline, glyph rounding) apply to each line of a wrapped text; the gap between lines is the line height of the table.

## 1.5 SF Symbols

The 93 symbols the app uses, with size, weight, colour and line of each use, are in Part 4 ("SF Symbols"). The generated table covers 80 symbols at the sizes 6.5, 7, 7.5, 9, 9.5, 10, 11, 11.5, 12, 13, 14, 15, 16, 18, 20, 22 and the five weights. Symbols or sizes of Part 4 that are missing from it must be added when their window is built: add the name to `test_scripts/design-gallery/symbol_names.txt` (or the size to `tableSizes` in the Swift gallery's `main.swift`) and run the Swift gallery once with `GALLERY_SYMBOL_NAMES=<that file> GALLERY_SYMBOL_TABLE=<path of sf_symbol_table.rs>`; it measures the frames with SwiftUI and writes the file.

A symbol with no font in code takes the font of its context (body 13 regular, or the control's font); symbols inside system controls (`.controlSize(.small)` buttons, toolbar items, menus) are sized by the control: those need a capture of the real control (listed as open points at the end of Part 4).

Symbol rendering mode is monochrome everywhere (no `.symbolRenderingMode`), no variable values, no symbol effects.

## 1.6 Materials and blur

| Use | What SwiftUI draws | In GPUI |
|---|---|---|
| A material over the plain window background (the status pill, onboarding and credential sheets, the Push-to-Act panel's inner surfaces) | Within 3 grey levels of the backdrop itself, plus a fine noise | `Material::fill` is clear: draw nothing. Foregrounds use `Palette::on_material()` |
| A material over a flat coloured backdrop | Not a tint with an alpha. Measured over amber (245, 163, 66): thin light 241, 194, 101; regular light 237, 206, 130; thin dark 171, 100, 29; regular dark 152, 87, 33 | No general formula. `Material::measured_over_amber` holds the measured case; a new backdrop needs a new measurement |
| A material over detailed content (text, stripes) | The content blurred, then tinted | **Not reproducible inside a GPUI window**: GPUI has no backdrop blur for its own content. In the gallery the striped cells differ by mean 17 to 19 grey levels. The Swift UI has no such case today except what scrolls under a sheet's material; check each when its window is built |
| A material that shows what is behind the window (`NSVisualEffectView`, behind-window blending) | Not used by the Swift UI today (`NSVisualEffectView` appears nowhere); the Push-to-Act panel uses `.regularMaterial` in a clear panel, which is within-window blending over nothing: test it with the real panel | `visual_effect_view(material, blending, state, window, cx)` embeds a real `NSVisualEffectView` as a GPUI `NativeView`; tried in the gallery (`GALLERY_EFFECT=1`): GPUI text draws over it. The view is rectangular: round it with `NSVisualEffectView.maskImage` |

## 1.7 Animations

SwiftUI `easeInOut` is cubic-bezier(0.42, 0, 0.58, 1), `easeOut` (0, 0, 0.58, 1), `easeIn` (0.42, 0, 1, 1), all with the given duration; the default duration is 0.35 s. `Curve::value` computes them (checked against Core Animation's control points). `SwiftAnimation::gpui()` gives a GPUI `Animation` for `with_animation`; `Transition` is a value that moves to a new target from wherever it is, as SwiftUI does when the state changes mid-animation.

| Constant | Swift | Curve and duration | What moves |
|---|---|---|---|
| `SwiftAnimation::RECORD_BUTTON` | `UntypeDesignSystem.swift:254` | easeInOut 0.18 s | Record button: gradient, title, icon, shadow, when `isRecording` changes |
| `MONITOR_SIDEBAR` | `NativeUntypeUILauncher.swift:3744` | easeInOut 0.16 s | Monitor sidebar appears or leaves |
| `COMPACT_WINDOW` | `NativeUntypeUILauncher.swift:3745` | easeInOut 0.18 s | Normal and compact layout switch |
| `OVERLAY_CHIPS` | `NativeUntypeUILauncher.swift:5925` | easeOut 0.15 s | Overlay operator chips |
| `OVERLAY_TRAY` | `NativeUntypeUILauncher.swift:5967` | easeOut 0.15 s | Overlay tray opens or closes |
| (opacity transitions) | `NativeUntypeUILauncher.swift:5872`, `5933` | `.transition(.opacity)` under the animation that changes the state | Fade in and out |
| `TIMELINE_30` | `NativeUntypeUILauncher.swift:5498`, `5632`, `5662` | redraw every 1/30 s | Overlay waveform and timers |
| `TIMELINE_60` | `NativeUntypeUILauncher.swift:5883`, `CaretIndicator.swift:303` | redraw every 1/60 s | Overlay level meter, caret indicator |

The full list of 37 animated or timed updates, with what each one drives, is in Part 4 ("Animations and timed updates"). For a `TimelineView`, request a frame from the render (`window.request_animation_frame()`) only while the view is visible and compute the drawing from the current time, as the Swift code does.

The record button's `progress` (0 idle, 1 recording) is exposed so that the windows stage can drive it from a `Transition`; the gallery shows the two end states. An animation in progress was not compared frame by frame.

## 1.8 Measured comparison of the two galleries

Both galleries draw the same specification (`crates/untype/examples/design_gallery.spec`: 263 cells in 24 rows, content 1280 x 1284 pt) and are captured by window id (`screencapture -x -o -l <id>`), 2560 x 2624 pixels. The comparison is per cell; a value is the largest difference of any colour channel of a pixel (0 to 255). "Same extent" counts cells whose drawn area (pixels that differ from the background by more than 48) has the same bounding box in both captures.

| Kind | Cells | Same extent | Max, light | Mean, light | Pixels over 8, light | Max, dark | Mean, dark | Remaining difference |
|---|---|---|---|---|---|---|---|---|
| colour swatches | 23 | 23 | 0 | 0.000 | 0 % | 1 | 0.011 | none |
| rounded shapes | 11 | 11 | 34 | 0.105 | 0.51 % | 30 | 0.092 | edge anti-aliasing of paths |
| brand mark | 5 | 4 (3 dark) | 48 | 0.825 | 0.59 % | 46 | 0.796 | edge anti-aliasing; faint end of the shadow |
| status dot | 15 | 7 | 28 | 0.247 | 0.28 % | 31 | 0.239 | circle edge; shadow halo ends 1 px earlier or later |
| status pill | 5 | 4 | 84 | 0.417 | 0.05 % | 93 | 0.391 | one glyph in one pill sits a quarter pixel off |
| operator chip | 9 | 9 | 25 | 0.173 | 0.24 % | 29 | 0.173 | edge anti-aliasing |
| record button | 4 | 2 | 35 | 1.308 | 0.40 % | 43 | 1.440 | shadow: up to 3 levels inside the halo, 1 to 2 px of extent |
| waveform | 4 | 3 | 67 | 0.297 | 1.00 % | 87 | 0.338 | bar ends (rounded caps 1.5 pt wide) |
| key cap | 4 | 3 (4 dark) | 5 | 0.060 | 0 % | 31 | 0.045 | none visible |
| section header | 3 | 3 | 1 | 0.027 | 0 % | 1 | 0.045 | none |
| text styles | 8 | 8 | 1 | 0.016 | 0 % | 1 | 0.014 | none |
| text, 58 sizes, weights, designs | 58 | 57 | 52 | 0.030 | 0.06 % | 55 | 0.026 | sizes of 8 pt and below only |
| symbols | 86 | 84 | 54 | 0.047 | 0.15 % | 47 | 0.063 | sub-pixel offset of some symbols |
| symbols in text styles | 5 | 5 | 30 | 0.033 | 0.12 % | 36 | 0.035 | same |
| labels | 3 | 2 (3 dark) | 37 | 0.021 | 0.04 % | 32 | 0.018 | same |
| text on materials | 8 | 8 (7 dark) | 5 | 0.424 | 0 % | 6 | 0.569 | material noise |
| materials | 8 | 8 | 132 | 4.648 | 4.21 % | 164 | 5.285 | window backdrop: max 2 to 4; amber: max 11 to 22; stripes: mean 17 to 19 (blur, see 1.6) |

Pressed state (the Swift gallery presses its own button in process, one capture per cell): chips max 20 and 9 (light), 22 and 7 (dark); record button max 32, mean 0.88 and 1.07 (light), max 36, mean 1.29 and 1.52 (dark). One pressed-chip capture out of four runs came out with max 31, mean 1.55: the capture caught the press mid-way; repeat a run that looks off.

Window frame: both windows are 2560 x 2624 pixels with the same 28-pt title bar and the same background.

What does not match, and why:

- **Text of 8 pt and below** (6.5, 7, 7.5, 8 pt: used in the overlay and key caps): max difference about 50 on a few edge pixels. SwiftUI and GPUI rasterise small glyphs with different sub-pixel positions (quarter pixels) and GPUI's glyph cache has fewer sub-pixel variants. Position and width are equal.
- **Edges of paths and circles**: GPUI's path anti-aliasing differs from Core Graphics by up to 30 to 50 levels on single edge pixels (means below 0.3).
- **Shadow halos**: the same sigma, but the faint outer end differs by 1 to 3 levels, which moves the measured extent by 1 to 2 pixels.
- **Some symbols**: Core Graphics draws the symbol at a fractional offset inside SwiftUI's frame; the bitmap is placed on whole pixels.
- **One glyph tie**: where a glyph position falls exactly on a rounding boundary, float arithmetic can pick the other side (one glyph in 263 cells).
- **Blur of detailed content under a material**: not available in GPUI.

Reproduce (the scripts are in `test_scripts/design-gallery/`; Python runs with `-I`, standard library and `sips` only):

```sh
export DESIGN_GALLERY_WORK=<a folder on the local disk>
export UNTYPE_SWIFT_REPO=<a clone of https://github.com/BikS2013-tools-history/untype-s>
export CARGO_TARGET_DIR=<the target-dir of .cargo/config.toml>
test_scripts/design-gallery/build.sh                 # copies UntypeDesignSystem.swift, builds both galleries
test_scripts/design-gallery/run_swift.sh light       # also: dark
test_scripts/design-gallery/run_rust.sh light
test_scripts/design-gallery/compare.sh light         # per cell and per kind; --only <cell> for one cell
test_scripts/design-gallery/compare_pressed.sh light
GALLERY_MEASURE=1 GALLERY_SECONDS=8 "$CARGO_TARGET_DIR/debug/examples/design_gallery"   # text widths and colours against AppKit
rm -rf "$DESIGN_GALLERY_WORK/swift-gallery/.build"   # when done
```

The gallery windows are ordinary windows that close by themselves after `GALLERY_SECONDS`; nothing sends keyboard or mouse events to the system. To change the cells, edit `test_scripts/design-gallery/genspec.py` and run `python3 -I test_scripts/design-gallery/genspec.py crates/untype/examples/design_gallery.spec`; both galleries read the same file.

---

# Part 2. AppKit and SwiftUI pieces GPUI does not have

GPUI API names below were checked in the sources of `gpui 0.3.0`, `gpui-component 1.1.0` and `gpui-kit 1.1.0`. "objc2" means calling AppKit directly through `objc2-app-kit` (already a workspace dependency), on the main thread, next to GPUI.

| Piece | Where the Swift app uses it | GPUI has | Proposed approach |
|---|---|---|---|
| `NSStatusItem` (menu-bar icon) | `UntypeMenuBarController.swift:37-45`, image 74-80 | Nothing | objc2: `NSStatusBar.systemStatusBar().statusItemWithLength(NSSquareStatusItemLength)`, template symbol image, a small Objective-C target class (`define_class!`) for the button's action, `sendActionOn` left and right mouse up. The Swift logic (left click toggles the dropdown, right click or Control-click shows the menu) is ported as is |
| `NSPopover` (menu-bar dropdown) | `UntypeMenuBarController.swift:52-63`, 93-106 | No popover attached to a status item | Keep the real `NSPopover` (objc2) for the arrow, the material and the placement under the status item, and give it a content view controller whose view hosts GPUI. GPUI cannot render into an arbitrary `NSView`, so the choice is: (a) a borderless GPUI window (`WindowKind::PopUp`) placed under the status item's button frame, drawing its own arrow and rounded background: no system arrow or material; or (b) `NSPopover` with the content rebuilt in AppKit. Recommended: (a), with the arrow and chrome measured from a capture of the real popover. **Open decision 3** |
| `NSMenu`: main menu | `NativeUntypeUILauncher.swift:285-338` | `cx.set_menus(Vec<Menu>)` with `MenuItem::action`, `MenuItem::separator`, `MenuItem::submenu`, `MenuItem::os_action` | `cx.set_menus`; key equivalents come from `cx.bind_keys`, and the keys must be bound before the menu bar is built (coding-guides.md: "Bind keys before building the menu bar"). Items GPUI cannot express (the standard About panel, `windowsMenu`, Services) through objc2 on `NSApp.mainMenu` after GPUI built it |
| `NSMenu`: status-item right-click menu | `UntypeMenuBarController.swift:125-140` | Nothing native for a pop-up menu at a point | objc2 `NSMenu` with items whose target is an Objective-C helper object, shown the way Swift does it (set on the status item, `performClick`, remove). It must be the native menu: it appears in the menu bar |
| SwiftUI `Menu`, `Picker(.menu)`, `.contextMenu` | Rows 26 to 32 of the windows table | `gpui-component`'s `menu` module (drawn in the window, not the system menu) | The system menu looks and behaves differently from any drawn menu (it leaves the window, has its own blur, type-select, scroll arrows). For exactness: objc2 `NSMenu.popUpMenuPositioningItem(_:atLocation:inView:)` on the GPUI window's content view (`ns_view(window)`), with the same helper target class as above. **Open decision 2** |
| `NSOpenPanel`, `NSSavePanel` | Save transcript `NativeUntypeUILauncher.swift:2361-2372` (modal); meeting folder `UntypeSettingsWindow.swift:399-413` (modal); attach `TranscriptionWindow.swift:617-633` (`begin`) | `cx.prompt_for_paths(PathPromptOptions { files, directories, multiple, prompt })`, `cx.prompt_for_new_path(directory, suggested_name)`: both asynchronous | Use the GPUI calls where their options are enough (attach: files and folders, several, prompt "Attach"; folder: one directory, prompt "Use Folder"). The save panel needs `allowedContentTypes = [.plainText]`, `canCreateDirectories` and a suggested name, and the Swift code runs it modally: objc2 `NSSavePanel` with `runModal()` to keep the same blocking behaviour |
| `NSAlert`, `.alert` | Not used by the app | `window.prompt(level, message, detail, answers, cx)` | Nothing to port |
| `.confirmationDialog` | `TranscriptionWindow.swift:407-423`, `VideoDigestWindow.swift:387-397` | `window.prompt(PromptLevel, message, detail, answers, cx)`: a native `NSAlert` sheet on macOS | On macOS a confirmation dialog is shown as an alert: `window.prompt(PromptLevel::Warning, title, message, &["Delete", "Cancel"], cx)`. Check against the real dialog: button order, the destructive style of the first button, and the app icon |
| `.sheet` | Rows 15 to 19 of the windows table | `WindowOptions { kind: WindowKind::Dialog, .. }`: on macOS GPUI creates an `NSPanel` and calls `beginSheet` on the app's main window, or on that window's attached sheet when it has one (`gpui_platform_macos/src/window.rs`), so a sheet on a sheet (the credentials sheet on onboarding) is covered. `gpui-component` also has `sheet` and `dialog` drawn inside the window; those do not look like a system sheet | Open each sheet as a GPUI window of kind `Dialog` with the fixed size of the Swift sheet. To check when the first one is built: that the parent is the window that asked (GPUI attaches to `NSApp.mainWindow`, which is wrong when Settings asks while the main window is main), the sheet's corner radius and material, and how it is ended (`endSheet`). **Open decision 4** |
| SwiftUI `.popover` | `MeetingAssistant.swift:849-853` | `gpui-component` `Popover` (in-window), `anchored()`, `deferred()` | The system popover leaves the window bounds and has an arrow and a material. Same choice as the menu-bar dropdown; decide once for both |
| `NSSharingService`, share sheet | Not used (no `NSSharingService`, no `ShareLink` in the sources) | Nothing | Nothing to port |
| Pasteboard | Copy buttons, dictation copy, focused-input delivery, selection reading (Part 4, "Clipboard") | `cx.write_to_clipboard(ClipboardItem)`, `cx.read_from_clipboard()` | GPUI for the UI's copy buttons. The delivery and selection code that saves and restores the pasteboard belongs to `untype-mac` and keeps using `NSPasteboard` |
| Drag and drop | Files dropped on the transcription window, `TranscriptionWindow.swift:586` (the only drop target; nothing is dragged out) | `.on_drop::<ExternalPaths>(..)`, `.can_drop(..)`, `.drag_over::<ExternalPaths>(..)` for files from Finder; `.on_drag(..)` for drags that start in the app | `on_drop::<ExternalPaths>` (the Swift code takes file URLs: `.dropDestination(for: URL.self)`, `TranscriptionWindow.swift:586`); the highlight while a drag is over the target through `drag_over`. Dragging something OUT of the app to Finder is not supported by GPUI (not used by the Swift app) |
| Text fields: `TextField`, `SecureField`, `TextEditor` | Part 4, "System controls census" | `gpui-component` `input` (drawn by GPUI: own caret, selection, undo; IME through GPUI's input handler; no spell check, no system focus ring, no system context menu, no secure-entry protections) | For exactness use the real controls through `native_control`: `NSTextField` (rounded bezel, placeholder, focus ring, undo, IME, spell check, the Edit menu and its shortcuts work because the field editor is the first responder), `NSSecureTextField` (bullets, no copy, secure event input), `NSTextView` in an `NSScrollView` for `TextEditor`. A helper Objective-C delegate reports text changes to GPUI. Tried in the gallery (`GALLERY_EFFECT=1`): the controls draw and take the mouse. **Open decision 1** |
| Focus ring | Every focusable system control | Nothing | Comes with the native controls. For a custom GPUI control that must show one: the colour is `keyboardFocusIndicatorColor`, 3 pt wide, outside the control; measure the real ring before drawing it |
| Tooltips (`.help`, `NSStatusItem.button.toolTip`) | 67 `.help` texts (Part 4, "Tooltips") | `.tooltip(|window, cx| -> AnyView)` on a stateful element, `tooltip_show_delay`; drawn inside the window, clipped by it | A system tooltip is its own small window: it can extend past the window edge, and its delay, font and panel are the system's (not measured). Proposed: objc2 `NSView.addToolTipRect(_:owner:userData:)` on the GPUI content view for the element's bounds, refreshed when the layout changes, so that the system draws it. Fallback: GPUI `.tooltip` styled from a capture; it cannot leave the window. For elements shown by a native control, set `toolTip` on the control |
| Keyboard shortcuts (`.keyboardShortcut`, menu key equivalents) | 26 rows (Part 4, "Keyboard shortcuts") | `cx.bind_keys([KeyBinding::new("cmd-s", Action, context)])`, `.on_action`, `.key_context` | GPUI key bindings with one action per shortcut; default (`Return`) and cancel (`Esc`) buttons of sheets as bindings in the sheet's key context. While a native text field has the keyboard, GPUI sees only the keys the field leaves, plus actions reserved with `NativeView::reserve_action` |
| Global hotkeys | Push-to-talk | Nothing | Already in `untype-mac` (event tap); not a UI matter. **Do not break push-to-talk** (project guardrail) |
| Scrolling (`ScrollView`, `List`, `ScrollViewReader`) | Part 4 and Part 5 | `.overflow_y_scroll()`, `.track_scroll(&ScrollHandle)`, `uniform_list`, `list`; `gpui-component` `scroll` (scrollbars) | GPUI scrolling has no rubber-band bounce and no system overlay scrollers. Scroll position memory and `scrollTo` map to `ScrollHandle`. For exactness of the scroller and the bounce the alternative is an `NSScrollView` hosting native content, which only suits text (`NSTextView`). Proposed: GPUI scrolling with scrollbars styled from captures of the system's overlay scroller (to be measured); accept the missing bounce and report it. Guide rule (coding-guides.md, "Layout, measurement, and scrolling"): a percentage-sized direct child of a scroll pane resolves to the pane's own size and cannot scroll |
| Text selection (`.textSelection(.enabled)`) | Transcript and assistant texts (Part 4) | `gpui-component` `text` views with selection; GPUI `StyledText`/`InteractiveText` have none | Either a read-only `NSTextView` through `native_view` for long selectable text (exact selection colour, double-click word selection, Look Up, Services, the context menu), or `gpui-component`'s selectable text. The native view is exact but opaque and rectangular; decide per surface in the windows stage |
| System controls: `Toggle` (switch and checkbox), `Picker` (menu, segmented, inline), `Button` with `.bordered`/`.borderedProminent`/`.borderless`, `Stepper`, `Slider`, `ProgressView`, `Form`, `GroupBox`, `List`, `Divider`, `DisclosureGroup`, `Link` | 49 rows in Part 4, "System controls census" | `gpui-component` equivalents with their own look | **Open decision 1.** The design system does not reproduce them yet |
| Window chrome: hidden title, transparent title bar, full-size content, SwiftUI `.toolbar` | Main window and Settings | `TitlebarOptions { title, appears_transparent, traffic_light_position }`, `WindowOptions { window_min_size, is_resizable, is_minimizable, kind, window_background, .. }` | `appears_transparent: true` gives the full-size content view with a transparent title bar; the title is hidden by not setting one. Toolbar items are drawn by GPUI in the title-bar area (measure the real toolbar: item height, spacing, the capsule). Frame memory (`setFrameAutosaveName`) through objc2 on the window, with the same names, so the app keeps the frames the Swift app saved |
| Window levels, collection behaviour, non-activating panels (overlay, caret indicator, Push-to-Act) | Rows 8 to 10 of the windows table | `WindowKind::PopUp`: on macOS an `NSPanel` subclass with the non-activating style bit, level `NSPopUpWindowLevel`, animation behaviour utility window, collection behaviour "can join all Spaces" and "full-screen auxiliary" (`gpui_platform_macos/src/window.rs`). `WindowKind::Floating`: an `NSPanel` without the non-activating bit. `WindowBackgroundAppearance::Transparent` for a clear window. No API for the exact level, the other collection bits, `ignoresMouseEvents`, `hasShadow`, `becomesKeyOnlyIfNeeded` | Open the window with `WindowKind::PopUp`, `titlebar: None`, transparent background, then set what differs through objc2 on its `NSWindow` (`ns_view(window).window()`): `setLevel` (`.statusBar` for the overlay and the caret indicator, `.modalPanel` for Push-to-Act), the remaining collection bits (stationary, ignores cycle, transient), `setIgnoresMouseEvents`, `setHasShadow`, `setBecomesKeyOnlyIfNeeded`. Push-to-Act must become key without activating the app: its Swift panel overrides `canBecomeKey`; check what GPUI's panel class answers. **Open decision 5**: these are the surfaces push-to-talk shows, so prove them first |
| Activation policy `.accessory`, `NSApp.activate`, hide when no window | `NativeUntypeUILauncher.swift:39`, `UntypeMenuBarController.swift` | `cx.activate(ignoring_other_apps)`, `cx.hide()` | `setActivationPolicy` through objc2 at start; the rest with the GPUI calls |
| Per-window appearance (Theme setting) | Main window, Settings, dropdown (Part 4) | `window.appearance()`, `cx.observe_window_appearance` | objc2 `NSWindow.setAppearance` (aqua, darkAqua or nil) as the Swift code does; `Palette::of(window)` then follows it, and native controls inside follow it too |
| User notifications, About panel, permission prompts | Rows 35 to 37 | Nothing | Already AppKit or `untype-mac` calls; no GPUI part |
| `NSCursor` | Not used | `.cursor_pointer()` and others | Do not add cursors: SwiftUI buttons keep the arrow |
| Accessibility (VoiceOver labels, `.accessibilityLabel`) | Part 5 lists the labels in code | `gpui-kit`'s base components carry roles and accessibility labels; the design-system elements here do not yet | Carry each label over; native controls bring their own. `PlainButton` has no keyboard activation yet (see `plain_button.rs`) |

## 2.1 What the gallery proved about native views

`GALLERY_EFFECT=1 cargo run -p untype --example design_gallery` opens a second small window with an `NSButton`, `NSSwitch`, `NSTextField`, `NSPopUpButton` and an `NSVisualEffectView` inside GPUI content:

- They draw at their `fittingSize` (button 64 x 32 including its shadow margins, switch 42 x 25, pop-up 83 x 25, text field height 21) where the GPUI element is.
- GPUI shows a native view through a hole in its own content. What the control does not paint (the corners around a button, the area around a switch) is black unless the control sits on a filled backing: `native_control` puts it in a borderless `NSBox` filled with a colour given by the caller. Pass the exact colour of the GPUI surface under the control as a fixed sRGB `NSColor`: in the trial the box filled with `windowBackgroundColor` came out visibly lighter than GPUI's 236 around it.
- A native view is rectangular and opaque for GPUI: no rounded clipping, no opacity, no transform; GPUI content painted after it covers it, so GPUI popovers and tooltips can overlap native controls.
- Not yet tried: keyboard focus moving between GPUI elements and native controls with Tab, text change callbacks, a native control inside a scrolling GPUI container (GPUI moves the view, a frame late according to its documentation), and the control sizes of `.controlSize(.small)` and `.large`.

---

## 2.2 Rules from the GPUI guides and sources that the windows must keep

- Never take a signature from the `element-*.md` samples of the guides without checking the source: they use names that `gpui 0.3.0` does not have (for example `HitboxBehavior::Transparent`; the variants are `Normal`, `BlockMouse`, `BlockMouseExceptScroll`).
- A view that draws with `Palette::of(window)` must be redrawn when the appearance changes: observe it (`cx.observe_window_appearance(window, |_, _, cx| cx.notify())`), and call `invalidate_system_colors()` plus a notify when the system colours change (accent, contrast). The design system does not do this by itself.
- GPUI reports no hover to an element that has a pending click, so a pressed look cannot be driven by `on_hover`; `PlainButton` follows the pointer with a window mouse listener while it is held. This path could not be exercised in the gallery, which may not send mouse events: the gallery shows the pressed and disabled looks through `force_state`. Check a real press by hand in the first window.
- The bitmap caches (symbols, knocked-out shadows) are keyed by exact colour and are emptied when they reach their limit; an animation that changes a symbol's colour every frame redraws the symbol every frame.
- SwiftUI does not shorten these animations under "Reduce motion", so the port does not either.

---

# Part 3. Open design decisions for the windows stage

1. **System controls: native or drawn.** The Swift UI is mostly system controls (49 kinds of use: switches, pop-up pickers, segmented pickers, bordered buttons, text fields, secure fields, forms, lists). Exactness asks for the real AppKit controls through `native_control` (exact look in both appearances, focus ring, IME, undo, spell check, accessibility, and they follow future macOS changes as the Swift app does). The cost: each control is an opaque rectangle that needs a backing colour, GPUI overlays must be checked against them, scrolling containers move them one frame late, and state flows through Objective-C target and delegate objects. The alternative, drawing each control with GPUI from captures, gives full control of layout and layering but must reproduce every state (hover, pressed, disabled, focused, key and non-key window, both appearances, accent colour) by measurement. Recommended: native for text input (`NSTextField`, `NSSecureTextField`, `NSTextView`) without exception, because of IME, undo, secure entry and spell check; decide switches, pickers and bordered buttons after one Settings pane has been built both ways and compared.
2. **Menus.** Native `NSMenu` through objc2 for every menu (status item, pickers, context menus), or `gpui-component` menus. Recommended: native; a drawn menu cannot leave the window or match the system's material.
3. **The menu-bar dropdown** (`NSPopover` under the status item): borderless GPUI window with drawn chrome, or a real `NSPopover`. See Part 2.
4. **Sheets**: GPUI windows of kind `Dialog` (real sheets). Open point: GPUI attaches them to the app's main window, not to a window of the caller's choice. See Part 2.
5. **Overlay, caret indicator and Push-to-Act panels**: GPUI's `WindowKind::PopUp` is a non-activating `NSPanel`, which is the right base; level, mouse transparency and key behaviour are set through objc2 afterwards. This touches push-to-talk and must be proven with the real overlay before anything else is built on it.
6. **The "not trusted" accessibility tone.** `UntypeStatusToneMap.accessibility` (`UntypeDesignSystem.swift:336-344`) tests for "trust" before anything else, so "not trusted" maps to the green tone. The port keeps this behaviour (`// PORT-NOTE` in `untype_design_system.rs`, covered by a test). Fix it in both apps or in neither.
7. **Multi-line text.** `swift_text` is one line. Wrapping, truncation and selection need an extension with the same baseline and glyph rules; line breaking must match CoreText's (GPUI's line wrapper is its own): compare long texts early.
8. **Blur under materials** where content scrolls beneath a material (sheets): not reproducible in GPUI; accept, or put the material surface in a native `NSVisualEffectView` with within-window blending (it would blur only what AppKit draws below it, which is not the GPUI content).
9. **The SDK stamp in the packaged app**: the release build and the packaging script kept `-platform_version macos 14.0 14.0` until 2026-12-27; since then it is `14.0 26.0`, by the user's decision (`ui-architecture.md`, 9).
10. **Small text** (8 pt and below) rasterises slightly differently (Part 1.8). Accept, or draw these few texts with CoreText into bitmaps as the symbols are drawn.
11. Inconsistencies in the Swift UI that an exact copy would carry over (theme setting followed by only three surfaces, operator names that differ between surfaces, a translation picker without the "opposite" option, minimum sizes that exist only as SwiftUI frames): listed in Part 4, "Gaps and contradictions". Copy them unless told otherwise.

---

# Part 4. Consolidated tables

Built from the four per-file parts (Part 5) and checked against the sources in `Sources/UntypeMac/` there. A reference `File.swift:123` is a line of a file in that folder; after a comma, a bare number is another line of the same file. "Default" means the code sets nothing and SwiftUI or AppKit decides. *(platform)* marks macOS behaviour that is not in the code and should be checked in the running app. Detail pointers: "A 1.2" is section 1.2 of part A. The parts give a type's range from its attribute line (`@MainActor`); this file gives the line of the declaration itself, so a start can differ by one.

Deployment target: macOS 14. The app is an accessory (`setActivationPolicy(.accessory)`, NativeUntypeUILauncher.swift:39): no Dock icon.

Colour tokens (UntypeDesignSystem.swift:12-17, sRGB): accentAmber 0.961, 0.639, 0.259; accentAmberStrong 0.878, 0.522, 0.110; recordingRed 1.000, 0.353, 0.302; recordingRedDeep 0.722, 0.200, 0.169; successGreen 0.227, 0.820, 0.478; warnGold 0.941, 0.725, 0.310. Tones (UntypeDesignSystem.swift:25-41): ok = successGreen, warn = warnGold, recording = recordingRed, accent = accentAmber, off = secondary at 0.55. Corner radii (UntypeDesignSystem.swift:19-22): 16, 10, 6, 999. Overlay-only colours: traceColor 0.23, 0.44, 0.90 (NativeUntypeUILauncher.swift:5216); meetingColor 0.92, 0.26, 0.24 (NativeUntypeUILauncher.swift:5275); savedColor 0.30, 0.80, 0.46 (NativeUntypeUILauncher.swift:5413); caret line 0.45, 0.66, 1.0 (CaretIndicator.swift:300).

## Windows, panels, popovers, sheets, menus, alerts, file dialogs

"Show rule" = `NSWindow.showOnActiveDesktop()` (UntypeMenuBarController.swift:151-163): insert `.moveToActiveSpace` in `collectionBehavior`, `NSApp.activate(ignoringOtherApps: true)`, `makeKeyAndOrderFront(nil)`. "Frame memory" = `setFrameUsingName`, else `center()`, then `setFrameAutosaveName`. Every NSWindow and NSPanel uses `backing: .buffered`, `defer: false`, `isReleasedWhenClosed = false`. No surface has a maximum size.

| # | Kind | Name | File and lines | Size (initial, min) | Style, level, behaviour, other details | Appearance | Detail |
|---|---|---|---|---|---|---|---|
| 1 | NSWindow | Main window "untype" (normal and compact layouts share it) | NativeUntypeUILauncher.swift:98-113; minimum sizes 70-71; compact switch 229-247; close and resize 249-271 | Normal: settings width x height, default 1180 x 760, min 860 x 620. Compact: 440 x 260, min 440 x 260. `contentMinSize` | Titled, closable, miniaturizable, resizable, full-size content view; title hidden, title bar transparent; toolbar comes from SwiftUI `.toolbar`; normal level; frame memory `untype.detachedWindow` (UntypeMenuBarController.swift:47-50); show rule; closing hides it (`orderOut`, UntypeMenuBarController.swift:88-91); the compact window is still resizable | `preferredColorScheme` from Settings (NativeUntypeUILauncher.swift:3746, 3758-3764) | A 1.2, B 1.5 |
| 2 | NSWindow | Settings "untype Settings" | UntypeSettingsWindow.swift:30-60; delegate 1420-1432 | 860 x 640, min 760 x 520 | Titled, closable, miniaturizable, resizable, full-size content view; title hidden, title bar transparent; no toolbar; `UntypeOpaqueHostingView` with `sizingOptions = []`; frame memory `untype.settingsWindow.v2`; show rule; closing resets to General and scrolls all panes to the top | `window.appearance` set to aqua, darkAqua or nil by `UntypeWindowAppearance` (UntypeSettingsWindow.swift:71-105, used at 264) | C 1.1 |
| 3 | NSWindow | Transcription | TranscriptionWindow.swift:325-341; show 319-323 | 540 x 620, min 500 x 260 | Titled, closable, miniaturizable, resizable; visible title; frame memory `untype.transcriptionWindow.v1`; show rule; no delegate | Follows the system, ignores the Theme setting | D 1.0 |
| 4 | NSWindow | Meeting assistant | MeetingAssistant.swift:715-731; show 708-713 | 460 x 620, min 380 x 300 | Same style as 3; frame memory `untype.assistantWindow.v1`; show also starts the helper process | Follows the system | D 1.0 |
| 5 | NSWindow | Video conversation, title "Talk about a video" or "Video agent" | VideoConversationWindow.swift:452-467; present 439-444 | 600 x 560; min 520 x 440 only from the SwiftUI frame (VideoConversationWindow.swift:282) | Same style as 3; frame memory `untype.videoConversationWindow.v1`; delegate self: closing ends the conversation (VideoConversationWindow.swift:447-449) | Follows the system | D 1.0 |
| 6 | NSWindow | Video digest | VideoDigestWindow.swift:596-611; show 589-593 | 640 x 560; min 560 x 420 only from the SwiftUI frame (VideoDigestWindow.swift:403) | Same style as 3; frame memory `untype.videoDigestWindow.v1`; show rule | Follows the system | D 1.0 |
| 7 | NSWindow | Update "untype update" | UntypeUpdater.swift:570-583; show 558-564 | Content rect 460 x 420; view fixed to width 460, height from content | Titled, closable only; level `.floating`; centred once, no frame memory; `orderFrontRegardless()`: does not activate the app or take the keyboard | Follows the system | C 1.8 |
| 8 | NSPanel | Dictation overlay | NativeUntypeUILauncher.swift:4970-4998; show 4570-4607; frame UntypeOverlayLayout.swift:24-31 | 274 x 84, fixed | Borderless, non-activating; level `.statusBar`; all Spaces, full-screen auxiliary, stationary, ignores cycle; clear, no shadow; `ignoresMouseEvents` switched by a 30 Hz mouse poll; `becomesKeyOnlyIfNeeded`; never key; `animationBehavior = .utilityWindow`; layer clips to bounds; bottom centre, 46 above the visible frame's bottom, or the saved place; a fresh panel on every appearance | Fixed dark colours in both appearances | B 1.1 |
| 9 | NSPanel | Caret indicator | CaretIndicator.swift:273-294; placement 162-189 | 44 x 14, fixed | Borderless, non-activating; level `.statusBar`; same collection behaviour as 8; clear, no shadow; always ignores the mouse; 3 pt below the text caret, or above it when there is no room; `orderFrontRegardless()` | Fixed dark colours | B 1.2 |
| 10 | NSPanel subclass `PushToActKeyPanel` | Push-to-Act pop-up | PushToActPanel.swift:45-94; class 140-152 | Width 440, height from `fittingSize`, measured once | Borderless, non-activating; level `.modalPanel`; all Spaces, full-screen auxiliary, transient, ignores cycle; clear with shadow; `canBecomeKey` true, `canBecomeMain` false; `makeKeyAndOrderFront` without activating the app; centred on the screen under the mouse, 12 % of the visible height above centre; closes when it stops being key | Follows the system; `.regularMaterial` | D 1.1 |
| 11 | NSStatusItem | Menu-bar icon | UntypeMenuBarController.swift:37-45; image 74-80 | Square length | Template symbol, no title; `sendAction(on: [.leftMouseUp, .rightMouseUp])`; tool tip "untype"; left click toggles 12, right click or Control-click opens 13 | Menu bar | C 1.4 |
| 12 | NSPopover | Menu-bar dropdown | UntypeMenuBarController.swift:21, 52-63; shown 93-106 | Width 320 (UntypeMenuBarPanel.swift:87), height from content (`sizingOptions = .preferredContentSize`) | `.transient`, `animates = true`, preferred edge `.minY`; activates the app and makes its window key; on close hides the app when no titled window is visible (UntypeMenuBarController.swift:118-123) | `preferredColorScheme` (UntypeMenuBarPanel.swift:88) | C 1.5 |
| 13 | NSMenu | Status-item right-click menu | UntypeMenuBarController.swift:125-140 | System | Built at each click; set on the status item, `performClick`, then removed | System | C 1.6 |
| 14 | NSMenu (main menu) | App, File, Edit, Window | NativeUntypeUILauncher.swift:285-338 | System | Set as `mainMenu`; Window is also `windowsMenu` | System | A 1.3 |
| 15 | Sheet | Onboarding on the main window | NativeUntypeUILauncher.swift:3751-3755 | 760 x 640 fixed (NativeUntypeUILauncher.swift:6221) | Opens by itself through `evaluateOnboarding()` (NativeUntypeUILauncher.swift:3766-3780) or from the lock.shield button; closed by its footer button | Inherits the main window; `.regularMaterial` | A 1.5, B 2.7 |
| 16 | Sheet | Onboarding on Settings | UntypeSettingsWindow.swift:279-283 | 760 x 640 fixed | Opened by "Open Permission Setup…" (UntypeSettingsWindow.swift:1210) | Inherits Settings | C 1.2 |
| 17 | Sheet | Provider credentials on Onboarding | NativeUntypeUILauncher.swift:6223-6227 | 620 x 560 fixed (NativeUntypeUILauncher.swift:6115) | A sheet on a sheet; Cancel is Esc, Save is Return | Inherits; `.regularMaterial` | B 1.3, 2.6 |
| 18 | Sheet | Provider credentials on Settings | UntypeSettingsWindow.swift:274-278 | 620 x 560 fixed | Opened by "Edit Keys…" (UntypeSettingsWindow.swift:1230) | Inherits Settings | C 1.2 |
| 19 | Sheet (`item:`) | Channels and topics on Video digest | VideoDigestWindow.swift:405-407 | 600 x 620 fixed (VideoDigestWindow.swift:551) | Opened by "Channels…" (VideoDigestWindow.swift:323); "Done" closes it | Follows the system | D 1.3 |
| 20 | SwiftUI popover | Assistant's model | MeetingAssistant.swift:849-853 | Width 340, height from content; padding 14 | `arrowEdge: .bottom` on the header button; does not close itself after "Use this model" | Follows the system | D 1.2 |
| 21 | confirmationDialog | Delete a transcript line or attachment | TranscriptionWindow.swift:407-423; texts 426-438 | System | Title visible; Delete (destructive), Cancel (cancel) | System | D 1.4 |
| 22 | confirmationDialog | Delete a video | VideoDigestWindow.swift:387-397 | System | Title visible, `presenting:`; Move to Trash (destructive), Cancel (cancel) | System | D 1.4 |
| 23 | NSSavePanel | Save Transcript or Save Events | NativeUntypeUILauncher.swift:2361-2372 | System | `runModal()`, plain text only, may create folders | System | A 1.6 |
| 24 | NSOpenPanel | Meeting folder | UntypeSettingsWindow.swift:399-413 | System | `runModal()`, one folder, prompt "Use Folder" | System | C 1.3 |
| 25 | NSOpenPanel | Attach to the meeting | TranscriptionWindow.swift:617-633 | System | `begin {}` (not modal, not a sheet), several files or folders, prompt "Attach" | System | D 1.6 |
| 26 | SwiftUI Menu | Appearance (title-bar capsule) | NativeUntypeUILauncher.swift:3871-3884 | Icon size, `.fixedSize()` | Borderless button menu, no indicator, inline Picker: System, Light, Dark | System | A 3.2 |
| 27 | SwiftUI Menu | Earlier conversations (N) | VideoConversationWindow.swift:252-258 | Max width 260 | One button per saved conversation | System | D 1.5 |
| 28 | SwiftUI Menu | Documents (N) | VideoConversationWindow.swift:261-267 | Max width 200 | One button per document | System | D 1.5 |
| 29 | contextMenu | Attachment row | TranscriptionWindow.swift:774-781 | System | Open, Show in Finder | System | D 1.5 |
| 30 | contextMenu | Transcript row | TranscriptionWindow.swift:875-879 | System | Delete from the meeting; only while recording; nested around 29 | System | D 1.5 |
| 31 | contextMenu | Video row | VideoDigestWindow.swift:377-384 | System | Talk about it…, Show in Finder, Delete… | System | D 1.5 |
| 32 | contextMenu | Channel row | VideoDigestWindow.swift:560-562 | System | Open on YouTube | System | D 1.5 |
| 33 | Drawn tooltip (not a window) | Overlay tooltip | NativeUntypeUILauncher.swift:5937-5966; texts 5283-5315 | From the text, inside 274 x 84 | White text on black 0.75, radius 7; takes no clicks; shown when the tray is closed | Fixed dark | B 2.3 |
| 34 | System tooltips | `.help` (67 calls) and the status item's `toolTip` (UntypeMenuBarController.swift:43) | Listed under Tooltips below | System | | System | all |
| 35 | User notification | Banner through `UNUserNotificationCenter` | UntypeUserNotifier.swift:10-48; posted at NativeUntypeUILauncher.swift:1299-1303, 2775, 3384 | System | Title, body, default sound; same identifier replaces the earlier one; asks for permission at the first post; no delegate, so a click has no app action | System | D 1.7 |
| 36 | System panel | About untype | NativeUntypeUILauncher.swift:291 (`orderFrontStandardAboutPanel:`) | System | Standard About panel, no options | System | A 1.3 |
| 37 | System permission prompt | Screen and system audio recording | `MeetingRecorder.swift:217-220`, WindowScreenshotCapture.swift:28-35 | System | `CGPreflightScreenCaptureAccess`, then `CGRequestScreenCaptureAccess` | System | D 1.8 |

Not used anywhere: NSAlert, SwiftUI `.alert`, `.fileImporter`, `.fileExporter`, `NSWindowController`, `NSToolbar` in code, `NSVisualEffectView`, `NSCursor`, WKWebView, AVPlayer.

## SF Symbols

No use sets `.imageScale`, `.symbolRenderingMode`, `.symbolVariant` or a symbol effect, so those columns would be empty and are left out. "Body" = no font in code: the macOS body size (13 pt, regular) *(platform)*, or the control's own font. "Small control" = the system sizes the symbol for `.controlSize(.small)`.

| Symbol | Size or text style | Weight | Colour | Where used | Line |
|---|---|---|---|---|---|
| `arrow.clockwise` | Body, small control | default | Control default | Title-bar button, refresh status | NativeUntypeUILauncher.swift:3859 |
| `arrow.clockwise` | Body, small bordered button (Label) | default | Control default | Onboarding "Re-check status" | NativeUntypeUILauncher.swift:6409 |
| `arrow.down.circle.fill` | `.caption` (Label) | regular | accentAmber | Dropdown "Build N is available" | UntypeMenuBarPanel.swift:463 |
| `arrow.turn.down.left` | Small control (Label, icon only) | default | Control default | Transcription: end the line | TranscriptionWindow.swift:468 |
| `arrow.up.circle.fill` | 22 | regular | Plain-button label colour, dimmed when disabled | Assistant: send | MeetingAssistant.swift:982 |
| `brain` | 11 in a 22 x 22 tile | semibold | White on the indigo gradient | Settings sidebar, Language Models | UntypeSettingsWindow.swift:299 (name 167-179) |
| `bubble.left.and.bubble.right` | Body, frame width 16 | regular | Secondary, primary on hover | Dropdown "New conversation" | UntypeMenuBarPanel.swift:68 (drawn 432) |
| `captions.bubble` | Body, frame width 16 | regular | Secondary, primary on hover | Dropdown "Transcription window" | UntypeMenuBarPanel.swift:59 (drawn 432) |
| `captions.bubble.fill` | 10 in 18 x 15 | semibold | White 0.7, hovered 0.95 | Overlay tray | NativeUntypeUILauncher.swift:5814 |
| `checkmark` | Small control (Label, icon only) | default | Control default | Transcription Copy, for 1.5 s after copying | TranscriptionWindow.swift:502 |
| `checkmark.circle.fill` | 9.5 | semibold | savedColor | Overlay saved card | NativeUntypeUILauncher.swift:5600 |
| `checkmark.circle.fill` | `.caption` (Label) | regular | successGreen | Prompts: saved | UntypePromptSettingsView.swift:171 |
| `circle` | `.caption2` | semibold | Tone colour | Main window Session pill, not running | NativeUntypeUILauncher.swift:3943 (drawn UntypeDesignSystem.swift:107) |
| `circle.fill` | 7 | bold | White | Overlay tray "Record" | NativeUntypeUILauncher.swift:5783 |
| `circle.lefthalf.filled` | Menu item (Label) | default | Menu default | Appearance menu, System | NativeUntypeUILauncher.swift:3873 |
| `circle.lefthalf.filled` | Body, small control | default | Control default | Appearance menu label when System | NativeUntypeUILauncher.swift:3879 (name 3917) |
| `circle.slash` | `.caption2` | semibold | Tone colour | Output pill, none | NativeUntypeUILauncher.swift:3955 (name 3971-3978) |
| `clock.arrow.circlepath` | Body, frame width 18 | regular | accentAmber selected, else secondary | Main sidebar "History" | NativeUntypeUILauncher.swift:4012 (drawn 4039) |
| `clock.arrow.circlepath` | Body, frame width 16 | regular | Secondary, primary on hover | Dropdown "History" | UntypeMenuBarPanel.swift:57 (drawn 432) |
| `cpu` | 11, small button (Label) | regular | Control default | Assistant header: model | MeetingAssistant.swift:844 |
| `doc.badge.plus` | Small control (Label, icon only) | default | Control default | Transcription: attach a file | TranscriptionWindow.swift:485 |
| `doc.on.clipboard` | `.caption2` | semibold | Tone colour | Output pill, clipboard and input | NativeUntypeUILauncher.swift:3955 (name 3971-3978) |
| `doc.on.doc` | `.caption2` | semibold | Tone colour | Output pill, clipboard only | NativeUntypeUILauncher.swift:3955 (name 3971-3978) |
| `doc.on.doc` | Body (Label in a button) | default | Control default | Events "Copy", History "Copy" | NativeUntypeUILauncher.swift:4115, 4242 |
| `doc.on.doc` | 11.5 in 22 x 22 | semibold | Secondary | History section copy button | NativeUntypeUILauncher.swift:4426 |
| `doc.on.doc` | Small control (Label, icon only) | default | Control default | Transcription Copy | TranscriptionWindow.swift:502 |
| `eraser` | Small control (Label, icon only) | default | Control default | Transcription Clear | TranscriptionWindow.swift:511 |
| `exclamationmark.triangle` | `.caption` (Label) | regular | warnGold | Prompts: validation problem | UntypePromptSettingsView.swift:163 |
| `exclamationmark.triangle` | 12 (Label) | regular | accentAmber | Update failed; assistant notice | UntypeUpdater.swift:650, MeetingAssistant.swift:922 |
| `exclamationmark.triangle.fill` | `.caption` (Label) | regular | warnGold | Prompts: load and save errors | UntypePromptSettingsView.swift:155, 159 |
| `exclamationmark.triangle.fill` | Body | regular | warnGold | Transcription account banner | TranscriptionWindow.swift:369 |
| `exclamationmark.triangle.fill` | Body | regular | `.orange` | Problem box of the video windows | VideoConversationWindow.swift:273, VideoDigestWindow.swift:311 |
| `folder` | Body, borderless button | regular | Button default | Prompts: Reveal in Finder | UntypePromptSettingsView.swift:96 |
| `folder` | Body, default button | regular | Button default | Video row | VideoDigestWindow.swift:368 |
| `gearshape` | Body, small control; also in the compact toolbar | default | Control default | Main window Settings button | NativeUntypeUILauncher.swift:3792 |
| `gearshape` | Body, frame width 16 | regular | Secondary, primary on hover | Dropdown "Settings…" | UntypeMenuBarPanel.swift:70 (drawn 432) |
| `gearshape.fill` | 10 in 18 x 15 | semibold | White 0.7, hovered 0.95 | Overlay tray | NativeUntypeUILauncher.swift:5826 |
| `gearshape.fill` | 11 in a 22 x 22 tile | semibold | White on the gray gradient | Settings sidebar, General | UntypeSettingsWindow.swift:299 (name 167-179) |
| `key.fill` | 20 in 36 x 36 | semibold | accentAmber | Credentials header | NativeUntypeUILauncher.swift:6066 |
| `keyboard` | `.caption2` | semibold | Tone colour | Output pill, focused input only | NativeUntypeUILauncher.swift:3955 (name 3971-3978) |
| `list.bullet.indent` | Body, frame width 18 | regular | accentAmber selected, else secondary | Main sidebar "Events" | NativeUntypeUILauncher.swift:4013 (drawn 4039) |
| `lock.fill` | `.caption` (Label) | regular | Secondary | Settings header "Locked while a session is active" | UntypeSettingsWindow.swift:340 |
| `lock.shield` | Body, small control | default | Control default | Title-bar button, permission setup | NativeUntypeUILauncher.swift:3866 |
| `lock.shield` | `.caption2` | semibold | Tone colour | Permissions pill | NativeUntypeUILauncher.swift:3961 (drawn UntypeDesignSystem.swift:107) |
| `lock.shield` | Body | regular | accentAmber | Onboarding permission guide | NativeUntypeUILauncher.swift:6422 |
| `lock.shield.fill` | 11 in a 22 x 22 tile | semibold | White on the green gradient | Settings sidebar, Permissions & Keys | UntypeSettingsWindow.swift:299 (name 167-179) |
| `mic` | Body or the row's `.callout`, prominent button (Label) | default | Button text colour | Video conversation "Speak (Space)" | VideoConversationWindow.swift:306 |
| `mic.fill` | Same as `mic` | default | Button text colour | Video conversation "Send (Space)" | VideoConversationWindow.swift:306 |
| `mic.fill` | Body, button-style toggle (Label) | default | Toggle default | Mute off | VideoConversationWindow.swift:321 |
| `mic.fill` | 11 in a 22 x 22 tile | semibold | White on the red gradient | Settings sidebar, Push-to-Talk | UntypeSettingsWindow.swift:299 (name 167-179) |
| `mic.slash.fill` | Body, button-style toggle (Label) | default | Toggle default | Mute on | VideoConversationWindow.swift:321 |
| `moon.fill` | Menu item (Label) | default | Menu default | Appearance menu, Dark | NativeUntypeUILauncher.swift:3875 |
| `moon.fill` | Body, small control | default | Control default | Appearance menu label when Dark | NativeUntypeUILauncher.swift:3879 (name 3916) |
| `paperclip` | 10 in 18 x 15 | semibold | White 0.7, hovered 0.95 | Overlay tray, while a meeting runs | NativeUntypeUILauncher.swift:5801 |
| `paperclip` | Small control (Label) | default | Control default | Transcription Attach; dropdown Attach | TranscriptionWindow.swift:477, UntypeMenuBarPanel.swift:247 |
| `paperclip` | 13 (Label) | semibold | Default | Transcription drop hint | TranscriptionWindow.swift:576 |
| `paperclip` | 11 | semibold | Secondary | Transcription attachment row | TranscriptionWindow.swift:752 |
| `pause.fill` | Small control (Label) | default | Control default | Transcription Pause | TranscriptionWindow.swift:456 |
| `person.2.wave.2.fill` | 11 in a 22 x 22 tile | semibold | White on the pink gradient | Settings sidebar, Meetings | UntypeSettingsWindow.swift:299 (name 167-179) |
| `pin` | 6.5 in 13 x 13 | bold | White | Overlay chip, not pinned | NativeUntypeUILauncher.swift:5362 |
| `pin.fill` | 6.5 in 13 x 13 | bold | Black 0.85 | Overlay chip, pinned | NativeUntypeUILauncher.swift:5362 |
| `play.fill` | Small control (Label) | default | Control default, tint accentAmber | Transcription Resume | TranscriptionWindow.swift:456 |
| `play.rectangle` | Body, frame width 16 | regular | Secondary, primary on hover | Dropdown "Video digest" | UntypeMenuBarPanel.swift:65 (drawn 432) |
| `power` | Body, frame width 16 | regular | Secondary, primary on hover | Dropdown "Quit untype" | UntypeMenuBarPanel.swift:74 (drawn 432) |
| `record.circle` | Small control (Label) | default | Control default, tint `.red` | Dropdown "Record meeting" | UntypeMenuBarPanel.swift:237 |
| `record.circle.fill` | `.caption2` | semibold | Tone colour | Main window Session pill, running | NativeUntypeUILauncher.swift:3943 (drawn UntypeDesignSystem.swift:107) |
| `rectangle.compress.vertical` | Body, small control | default | Control default | Enter compact mode | NativeUntypeUILauncher.swift:3891 |
| `rectangle.expand.vertical` | Body, toolbar item | default | Control default | Exit compact mode | NativeUntypeUILauncher.swift:3806 |
| `return` | 7.5 | heavy | White 0.7 | Overlay naming card "Done" | NativeUntypeUILauncher.swift:5688 (drawn 5572) |
| `sparkles` | Small control (Label) | default | Control default | Transcription "Ask" | TranscriptionWindow.swift:495 |
| `sparkles` | Body, frame width 16 | regular | Secondary, primary on hover | Dropdown "Meeting assistant" | UntypeMenuBarPanel.swift:62 (drawn 432) |
| `square.and.arrow.down` | Body (Label in a button) | default | Control default | Events "Save", History "Save" | NativeUntypeUILauncher.swift:4121, 4248 |
| `stop.circle.fill` | Small control (Label) | default | Control default, tint `.red` | Dropdown "Stop recording" | UntypeMenuBarPanel.swift:237 |
| `stop.circle.fill` | 22 | regular | Plain-button label colour | Assistant: stop | MeetingAssistant.swift:975 |
| `stop.fill` | 9.5 in 24 x 24 | heavy | White | Overlay meeting card | NativeUntypeUILauncher.swift:5510 (drawn 5476) |
| `stop.fill` | 7 | bold | White | Overlay tray "Stop" | NativeUntypeUILauncher.swift:5783 |
| `sun.max` | Menu item (Label) | default | Menu default | Appearance menu, Light | NativeUntypeUILauncher.swift:3874 |
| `sun.max` | Body, small control | default | Control default | Appearance menu label when Light | NativeUntypeUILauncher.swift:3879 (name 3915) |
| `switch.2` | 11 in a 22 x 22 tile | semibold | White on the orange gradient | Settings sidebar, Operators | UntypeSettingsWindow.swift:299 (name 167-179) |
| `text.bubble.fill` | 11 in a 22 x 22 tile | semibold | White on the teal gradient | Settings sidebar, Prompts | UntypeSettingsWindow.swift:299 (name 167-179) |
| `trash` | Body (Label in a button) | default | Control default | History "Clear" | NativeUntypeUILauncher.swift:4254 |
| `trash` | Body, borderless button | regular | Button default | Dictionary: remove the word | UntypeSettingsWindow.swift:895 |
| `trash` | 11, padding 4 | regular | Secondary | Transcript row, on hover | TranscriptionWindow.swift:864 |
| `trash` | Body, default button | regular | Button default | Video row | VideoDigestWindow.swift:372 |
| `wand.and.stars` | 11 in a 22 x 22 tile | semibold | White on the purple gradient | Settings sidebar, Push-to-Act | UntypeSettingsWindow.swift:299 (name 167-179) |
| `waveform` | `.caption2` | semibold | Tone colour | Main window Audio pill | NativeUntypeUILauncher.swift:3949 (drawn UntypeDesignSystem.swift:107) |
| `waveform` | 11 in a 22 x 22 tile | semibold | White on the blue gradient | Settings sidebar, Speech | UntypeSettingsWindow.swift:299 (name 167-179) |
| `waveform` | Status-bar default, template NSImage | default | Menu bar | Status item, idle | UntypeMenuBarController.swift:75-77 |
| `waveform.and.mic` | Body (Label in a button) | default | Control default | Video digest "Agent" | VideoDigestWindow.swift:325 |
| `waveform.and.mic` | Body, default button | regular | Button default | Video row, talk | VideoDigestWindow.swift:347 |
| `waveform.badge.mic` | Status-bar default, template NSImage | default | Menu bar | Status item, recording | UntypeMenuBarController.swift:75-76 |
| `xmark` | Body, borderless button | regular | Button default | Dismiss the account banner; dismiss the digest problem | TranscriptionWindow.swift:379, VideoDigestWindow.swift:314 |
| `xmark.circle.fill` | `.caption`, borderless button | regular | Button default | Dictionary: remove a heard form | UntypeSettingsWindow.swift:913 |

Distinct (size, weight) pairs set in code or inherited: 6.5 bold; 7 bold; 7.5 heavy; 9.5 semibold; 9.5 heavy; 10 semibold; 11 regular; 11 semibold; 11.5 semibold; 12 regular; 13 semibold; 20 semibold; 22 regular; `.caption` regular; `.caption2` semibold; `.callout` regular (possible for the Speak button, set on its row at VideoConversationWindow.swift:226); body regular (13 *(platform)*); small-control size; menu-item size; status-bar size.

Symbols where the system chooses the icon size (a `Label` with no font, or a bare image inside a system control):

- Buttons at `.controlSize(.small)`: `gearshape`, `arrow.clockwise`, `lock.shield`, `rectangle.compress.vertical`, `sun.max`, `moon.fill`, `circle.lefthalf.filled` (title-bar capsule); `play.fill`, `pause.fill`, `arrow.turn.down.left`, `paperclip`, `doc.badge.plus`, `sparkles`, `doc.on.doc`, `checkmark`, `eraser` (transcription); `record.circle`, `stop.circle.fill`, `paperclip` (dropdown); `arrow.clockwise` (onboarding).
- Buttons at the default size: `doc.on.doc`, `square.and.arrow.down`, `trash` (History and Events); `waveform.and.mic`, `folder`, `trash` (video digest); `mic`, `mic.fill` (Speak).
- Borderless buttons: `trash` (dictionary), `folder` (prompts), `xmark` (banner, problem box).
- Toggle in button style: `mic.fill`, `mic.slash.fill`.
- Menu items (inline Picker in a Menu): `circle.lefthalf.filled`, `sun.max`, `moon.fill`.
- Toolbar items: `rectangle.expand.vertical`, `gearshape`.
- `Label` whose text font is set, so the icon follows it: `cpu`, both warning triangles, `checkmark.circle.fill`, `lock.fill`, `arrow.down.circle.fill`, `paperclip` in the drop hint. In the Settings sidebar the `Label` has a custom icon view with its own font.
- Status item: `waveform`, `waveform.badge.mic`.

## Animations and timed updates

There is no `withAnimation`, `NSAnimationContext`, `contentTransition`, `symbolEffect`, `repeatForever` or Core Animation use. All programmatic scrolling, hover changes and card changes are immediate.

| Line | Kind | What changes | Duration or rate | Curve | Trigger |
|---|---|---|---|---|---|
| NativeUntypeUILauncher.swift:3744 | `.animation(value:)` | Main split view's sidebar and content | 0.16 s | easeInOut | `monitorSidebarExpanded` |
| NativeUntypeUILauncher.swift:3745 | `.animation(value:)` | Swap of the normal and compact layouts | 0.18 s | easeInOut | `compactWindow` |
| NativeUntypeUILauncher.swift:5925 | `.animation(value:)` | Overlay chip row: chips come and go, opacity | 0.15 s | easeOut | `chipsCollapsed` |
| NativeUntypeUILauncher.swift:5967 | `.animation(value:)` | Whole overlay: tray opens and closes | 0.15 s | easeOut | `trayOpen` |
| UntypeDesignSystem.swift:254 | `.animation(value:)` | Record button: glyph, gradient, shadow | 0.18 s | easeInOut | `isRecording` |
| NativeUntypeUILauncher.swift:5872 | `.transition(.opacity)` | Overlay tray controls fade | from NativeUntypeUILauncher.swift:5967 | easeOut | Tray opens or closes |
| NativeUntypeUILauncher.swift:5933 | `.transition(.opacity)` | Overlay tray background fades | from NativeUntypeUILauncher.swift:5967 | easeOut | Tray opens or closes |
| NativeUntypeUILauncher.swift:238 | `setFrame(animate: true)` | Main window shrinks to compact, top edge fixed | AppKit default | system | `compactWindow` on |
| NativeUntypeUILauncher.swift:245 | `setFrame(animate: true)` | Main window grows back, top edge fixed | AppKit default | system | `compactWindow` off |
| UntypeMenuBarController.swift:53 | `popover.animates = true` | Dropdown opens and closes | system | system | Click on the icon |
| NativeUntypeUILauncher.swift:4989 | `animationBehavior = .utilityWindow` | Overlay panel order-in and order-out | system | system | Show and hide |
| NativeUntypeUILauncher.swift:5498 | TimelineView, at most 30 fps | Meeting card: dot, clock, level bars | continuous | see NativeUntypeUILauncher.swift:5434 | Card visible |
| NativeUntypeUILauncher.swift:5632 | TimelineView, at most 30 fps | Reminder card dot | continuous | see NativeUntypeUILauncher.swift:5434 | Card visible |
| NativeUntypeUILauncher.swift:5662 | TimelineView, at most 30 fps | Naming card dot and level bars | continuous | see NativeUntypeUILauncher.swift:5434 | Card visible |
| NativeUntypeUILauncher.swift:5883 | TimelineView, at most 60 fps | Oscilloscope trace, or the travelling wave while processing | continuous | gain: exponential, rate 25 down and 4 up (UntypeOverlayLayout.swift:179-183) | Recording, finalizing |
| CaretIndicator.swift:303 | TimelineView, at most 60 fps | Caret wave: breathing sin(2.4 t), travelling 6 t | continuous | sine | Panel visible while finalizing |
| NativeUntypeUILauncher.swift:5434 | Formula | Pulsing dot opacity 0.55 to 1.0 | period about 1.57 s | `0.55 + 0.45 * (0.5 + 0.5 * sin(4 t))` | Within the three 30 fps views |
| NativeUntypeUILauncher.swift:4844 | Timer | Overlay mouse follower: hover, tray, click-through | 1/30 s | none | Overlay visible |
| CaretIndicator.swift:213-214 | DispatchSourceTimer | Caret indicator position | 200 ms | none | Finalizing |
| NativeUntypeUILauncher.swift:4787-4807 | Task sleep | Overlay hides after a turn or notice | 1.2 s default; notices 1 to 30 s; 2 s more while the pointer is on a card with an action | none | `hideAfterDelay` |
| NativeUntypeUILauncher.swift:1429-1432 | Task sleep | "Listening: say … now… N" countdown | 1 s steps from 4 | none | Teach |
| NativeUntypeUILauncher.swift:1524-1527 | Task sleep | "Listening: read a sentence aloud now… N" countdown | 1 s steps from 8, then "Measuring…" for up to 5 s | none | Learn |
| NativeUntypeUILauncher.swift:1163-1169 | Timer | Soniox balance text, banner, warning | 15 min | none | From launch |
| NativeUntypeUILauncher.swift:3481-3488 | Timer, `.common` mode | Calendar status, reminder card and caption | 15 s | none | From launch |
| TranscriptionWindow.swift:212-217 | Task sleep | Attach note in the status line goes away | 4 s | none | Attach result |
| TranscriptionWindow.swift:643-647 | Task sleep | Copy icon returns from checkmark | 1.5 s | none | Copy |
| VideoConversationWindow.swift:339 | ProgressView value | Microphone level meter | each audio callback, not smoothed | none | Listening and not muted |
| VideoDigestWindow.swift:124-127 | Timer, `.common` mode | Video list refresh | 30 s | none | From launch |
| UntypeUpdater.swift:426 | Timer | Looks for a new version (GitHub at most every 6 h) | 15 min | none | From launch |
| UntypeUpdater.swift:432 | Task sleep | First look for a new version | 30 s after start | none | Launch |
| `MeetingRecorder.swift:328` | Timer | Silence check that ends a recording | 5 s | none | Meeting recording |
| MeetingAssistant.swift:773 | ProgressView spinner | Model catalogue loading | system | system | No catalogue yet |
| MeetingAssistant.swift:891 | ProgressView spinner | Assistant activity line | system | system | `activity` set |
| UntypeSettingsWindow.swift:1155 | ProgressView spinner | Language model check | system | system | Check running |
| UntypeUpdater.swift:646 | ProgressView spinner | Update installing | system | system | Installing |
| VideoDigestWindow.swift:302 | ProgressView spinner | Video being made | system | system | `running` set |
| VideoDigestWindow.swift:448 | ProgressView spinner | Channels sheet working | system | system | `working` |

`UntypeWaveformView` (UntypeDesignSystem.swift:259-294) looks like a meter but is static: bar heights come from a fixed formula and only change, at once, with `isActive`.

## AppKit and system pieces

### NSStatusItem

| Line | What it does |
|---|---|
| UntypeMenuBarController.swift:37 | `NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)` |
| UntypeMenuBarController.swift:39-44 | Button target and action, left and right mouse-up, tool tip "untype" |
| UntypeMenuBarController.swift:74-80 | Image: `waveform` or `waveform.badge.mic`, template; accessibility description "untype" or "untype, recording" |
| UntypeMenuBarController.swift:93-106 | Click: right or Control opens the menu; left toggles the popover and activates the app |
| NativeUntypeUILauncher.swift:180-186 | Recording state feeds the icon; only `captureState == "recording"` changes it, not a manual "listening" session or a meeting |

### NSMenu and menu items (titles, key equivalents, states)

No item sets a state (check mark), an image or an enabled flag in code. Target nil means the responder chain.

| Line | Menu | Title | Key | Action |
|---|---|---|---|---|
| NativeUntypeUILauncher.swift:291 | App | About untype | none | `orderFrontStandardAboutPanel:` |
| NativeUntypeUILauncher.swift:293-295 | App | Settings… | ⌘, | Settings window, no tab |
| NativeUntypeUILauncher.swift:297 | App | Hide untype | ⌘H | `hide:` |
| NativeUntypeUILauncher.swift:298-300 | App | Hide Others | ⌥⌘H | `hideOtherApplications:` |
| NativeUntypeUILauncher.swift:301 | App | Show All | none | `unhideAllApplications:` |
| NativeUntypeUILauncher.swift:303 | App | Quit untype | ⌘Q | `terminate:` |
| NativeUntypeUILauncher.swift:309 | File | Close Window | ⌘W | `performClose:` |
| NativeUntypeUILauncher.swift:315 | Edit | Undo | ⌘Z | `undo:` |
| NativeUntypeUILauncher.swift:316-318 | Edit | Redo | ⇧⌘Z | `redo:` |
| NativeUntypeUILauncher.swift:320 | Edit | Cut | ⌘X | `cut:` |
| NativeUntypeUILauncher.swift:321 | Edit | Copy | ⌘C | `copy:` |
| NativeUntypeUILauncher.swift:322 | Edit | Paste | ⌘V | `paste:` |
| NativeUntypeUILauncher.swift:323 | Edit | Select All | ⌘A | `selectAll:` |
| NativeUntypeUILauncher.swift:329-331 | Window | History | ⌘2 | Main window, History tab |
| NativeUntypeUILauncher.swift:333 | Window | Minimize | ⌘M | `performMiniaturize:` |
| UntypeMenuBarController.swift:127 | Status item | History | ⌘2 | Main window, History tab |
| UntypeMenuBarController.swift:128 | Status item | Settings… | ⌘, | Settings window |
| UntypeMenuBarController.swift:130 | Status item | Quit untype | ⌘Q | `terminate:` |

Separators: NativeUntypeUILauncher.swift:292, 296, 302, 319, 332; UntypeMenuBarController.swift:129. AppKit adds its window list to Window (`windowsMenu`, NativeUntypeUILauncher.swift:335).

### SwiftUI Menu / contextMenu

| Line | Kind | Items |
|---|---|---|
| NativeUntypeUILauncher.swift:3871-3884 | Menu, `.borderlessButton`, indicator hidden, `.fixedSize()` | Inline Picker "Appearance": System, Light, Dark; the selected one is ticked by the system |
| VideoConversationWindow.swift:252-258 | Menu "Earlier conversations (N)" | `<date> · <n> turns` for each; opens it for reading |
| VideoConversationWindow.swift:261-267 | Menu "Documents (N)" | File name without extension; opens the file |
| TranscriptionWindow.swift:774-781 | contextMenu, attachment row | Open; Show in Finder |
| TranscriptionWindow.swift:875-879 | contextMenu, transcript row | Delete from the meeting (destructive), only when `canDelete` |
| VideoDigestWindow.swift:377-384 | contextMenu, video row | Talk about it… (when `canTalk`); Show in Finder; Delete… (destructive, disabled while that video is being made) |
| VideoDigestWindow.swift:560-562 | contextMenu, channel row | Open on YouTube |

### NSOpenPanel / NSSavePanel / fileImporter / fileExporter (allowed types, options)

| Line | Panel | Options |
|---|---|---|
| NativeUntypeUILauncher.swift:2361-2372 | NSSavePanel | Title "Save Transcript" or "Save Events"; name `untype-transcript-yyyyMMdd-HHmmss.txt` or `untype-events-yyyyMMdd-HHmmss.txt`; `allowedContentTypes = [.plainText]`; `canCreateDirectories = true`; `runModal()` |
| UntypeSettingsWindow.swift:399-413 | NSOpenPanel | Folders only, one, may create folders; starts at the current folder; prompt "Use Folder"; no title; `runModal()` |
| TranscriptionWindow.swift:617-633 | NSOpenPanel | Title "Attach to the meeting", prompt "Attach"; files and folders, several; no content types; `begin {}` |

`fileImporter` and `fileExporter`: not used.

### NSAlert / alert / confirmationDialog (texts, buttons, styles)

| Line | Title | Message | Buttons |
|---|---|---|---|
| TranscriptionWindow.swift:407-423 (attachment) | Delete this attachment from the meeting? | Its copy in the meeting folder is deleted and it leaves the list of attachments. The original is not touched. | Delete (destructive), Cancel (cancel) |
| TranscriptionWindow.swift:407-423 (line) | Delete this line from the meeting? | It leaves the transcript and its files. The audio recording is not changed. | Delete (destructive), Cancel (cancel) |
| VideoDigestWindow.swift:387-397 | Delete “<title>”? | Its folder goes to the Trash with everything in it (<size>: audio, transcript, digest, full transcript, screenshots). untype studio no longer lists it. | Move to Trash (destructive), Cancel (cancel) |

`NSAlert` and `.alert`: not used. "Clear" in History (NativeUntypeUILauncher.swift:4251) and "Clear" in the transcription window (TranscriptionWindow.swift:508) act without asking.

### NSSharingService / ShareLink

Not used.

### Drag and drop (onDrag, onDrop, draggable, dropDestination, NSPasteboard)

| Line | What it does |
|---|---|
| TranscriptionWindow.swift:586-590 | `.dropDestination(for: URL.self)` on the transcript: attaches the files; refused when not recording. Its targeted state draws the dashed outline and the hint (TranscriptionWindow.swift:570-583) |
| NativeUntypeUILauncher.swift:5160-5197, 4906-4934 | Not system drag and drop: the hosting view's mouse events move the overlay panel; double-click resets its place |

`onDrag`, `onDrop`, `draggable` and dragging pasteboards: not used.

### Pasteboard (copy actions)

| Line | Direction | What |
|---|---|---|
| `MacOSClipboardWriter.swift:16-25` | write | Shared writer: clear, set string |
| NativeUntypeUILauncher.swift:2125 | write | Push-to-Act in a terminal: the result, when the prompt could not be cleared and nothing was typed |
| NativeUntypeUILauncher.swift:2294 | write | History section copy button |
| NativeUntypeUILauncher.swift:2335 | write | Events or Transcript "Copy" (the whole log or timeline) |
| TranscriptionWindow.swift:641-642 | write | Transcription window Copy |
| WindowScreenshotCapture.swift:81-94 | write | Screenshot as PNG and TIFF |
| VideoDigestWindow.swift:276 | read | "Paste" next to the address |
| VideoDigestWindow.swift:458 | read | "Paste" in the channels sheet |
| MeetingAttachments.swift:100-115 | read | Attach: files first; else a picture (PNG, TIFF, JPEG, HEIC, GIF, BMP) and the text |
| `VoiceAgentProtocolController.swift:620-626` (through the shared writer) | write | Result of a dictation when the Clipboard operator is on |
| `FocusedInputHelper.swift:374-380, 477-497` | write, then restore | Delivers text by paste and puts the earlier contents back |
| `SelectedTextReader.swift:169-196` | read by a synthetic ⌘C, then restore | Reads the selection when the accessibility API cannot |

### Text input (TextField, SecureField, TextEditor: style, axis, line limits, onSubmit, focus, formatters, prompt text)

| Line | Kind | Style and size | Prompt or label | Submit and other behaviour |
|---|---|---|---|---|
| MeetingAssistant.swift:963-972 | TextField, vertical axis | `.plain`, 13, `lineLimit(1...6)`, own rounded background | Ask about the meeting | `onSubmit(send)`; `@FocusState`; disabled without a meeting |
| NativeUntypeUILauncher.swift:6141 | SecureField | `.roundedBorder`, 12 monospaced, no autocorrection | The field's hint | Saved by the Save button |
| NativeUntypeUILauncher.swift:6143 | TextField | Same as above | The field's hint | Replaces the SecureField when "Show" is on, or for keys that are not secret |
| UntypeSettingsWindow.swift:649-652 | TextField | default | `/full/path/m365mail calendar export --from {from} --to {to} --no-description` | `onSubmit` saves the calendar command |
| UntypeSettingsWindow.swift:708, 758 | TextField | `.roundedBorder`, max width 180, label hidden | Label "Hotkey" | Each keystroke writes the setting; there is no key recorder |
| UntypeSettingsWindow.swift:805 | TextField | default, label hidden | Label "Model" | Each keystroke |
| UntypeSettingsWindow.swift:814 | TextField | default | el, en | Each keystroke; split on commas |
| UntypeSettingsWindow.swift:842-852 | TextField, number value | `.roundedBorder`, max width 90, label hidden | Label "Amount" | 0 to 2 fraction digits; written on commit when above 0 |
| UntypeSettingsWindow.swift:874-876 | TextField | default, label hidden | A name, an abbreviation, a term | `onSubmit` adds the word |
| UntypeSettingsWindow.swift:1079, 1103, 1121 | TextField | default | Label "Model" | Each keystroke |
| VideoConversationWindow.swift:287-292 | TextField, integer value | `.roundedBorder`, widths 44, 44, 72, right aligned | none | No grouping; `onSubmit` and each change apply the search settings |
| VideoDigestWindow.swift:272-274 | TextField | `.roundedBorder` | YouTube address | `onSubmit` starts |
| VideoDigestWindow.swift:445-447 | TextField | `.roundedBorder` | A channel's address, its handle (@name) or the address of one of its videos | `onSubmit` follows |
| VideoDigestWindow.swift:538-540 | TextField | `.roundedBorder` | A topic to look for, as search terms | `onSubmit` adds |
| UntypePromptSettingsView.swift:115-123 | TextEditor | 12.5 monospaced, padding 6, text background, radius 6, border primary 0.1 or warnGold 0.8 when invalid | none | Draft kept in memory; saved by ⌘S |
| VideoDigestWindow.swift:453-456 | TextEditor | `.callout`, height 90, radius 6 `.quaternary` outline | none | none |

### Tooltips (`.help`)

There are 67 `.help(` calls, plus the status item's `toolTip = "untype"` (UntypeMenuBarController.swift:43). Every text (Swift interpolation as in the source):

| Line | Text |
|---|---|
| MeetingAssistant.swift:848 | The model the assistant answers with |
| MeetingAssistant.swift:979 | Stop the answer |
| MeetingAssistant.swift:987 | Ask (Return) |
| NativeUntypeUILauncher.swift:3794 | Settings and prompts (⌘,) |
| NativeUntypeUILauncher.swift:3808 | Exit Compact Mode |
| NativeUntypeUILauncher.swift:3829 | `model.settings.monitorSidebarExpanded ? "Hide Monitor Sidebar" : "Show Monitor Sidebar"` |
| NativeUntypeUILauncher.swift:3861 | Refresh credentials and permission status |
| NativeUntypeUILauncher.swift:3868 | Open permission setup |
| NativeUntypeUILauncher.swift:3884 | Appearance: \(model.settings.appearance.capitalized) |
| NativeUntypeUILauncher.swift:3893 | Enter Compact Mode |
| NativeUntypeUILauncher.swift:4432 | Copy \(kind.displayName) |
| NativeUntypeUILauncher.swift:6082 | Reveal secret values while editing |
| TranscriptionWindow.swift:382 | Hide this warning |
| TranscriptionWindow.swift:450 | Show what the microphone heard, what the system played (the call), or both |
| TranscriptionWindow.swift:461 | `isPaused ? "Resume capturing the \(Self.name(of: side))" : "Pause capturing the \(Self.name(of: side)): nothing of it is transcribed or saved until you resume. The other side goes on."` |
| TranscriptionWindow.swift:473 | End the lines being spoken at their last full stop: the sentences finished so far go into the transcript now (the assistant can read them), the words after them stay in progress. Asking the assistant does this by itself. |
| TranscriptionWindow.swift:481 | Attach what the clipboard holds (text, a screenshot or other picture, copied files) to this moment of the meeting. It is saved in the meeting folder. |
| TranscriptionWindow.swift:490 | Choose files to attach to this moment of the meeting. Files can also be dropped on the transcript. |
| TranscriptionWindow.swift:498 | Ask the meeting assistant about this meeting: it reads the transcript and the attachments |
| TranscriptionWindow.swift:507 | Copy what the window shows of the chosen side (\(channel.title)) |
| TranscriptionWindow.swift:516 | Empty this window. The recording goes on and nothing is removed from the meeting's files. |
| TranscriptionWindow.swift:521 | On: the window stays with the recording, the newest text in view. Off: it stays where you scrolled; new text is still added at the end. |
| TranscriptionWindow.swift:773 | Open the attachment |
| TranscriptionWindow.swift:871 | Delete from the meeting |
| UntypeMenuBarPanel.swift:61 | The transcript of the meeting being recorded, live |
| UntypeMenuBarPanel.swift:64 | Ask about the meeting being recorded: the assistant reads its transcript and attachments |
| UntypeMenuBarPanel.swift:67 | A YouTube video as key points, how it is said and screenshots (HTML, Word) |
| UntypeMenuBarPanel.swift:69 | Forget the Ask conversation that Follow-up sends along |
| UntypeMenuBarPanel.swift:85 | The version and build of the untype that is running |
| UntypeMenuBarPanel.swift:154 | `model.canReshapeSession ? "Listen for the global hotkey" : "Locked while a turn or a manual session is running"` |
| UntypeMenuBarPanel.swift:208 | Keep the dictation overlay on screen when you are not dictating. Also in Settings → General. |
| UntypeMenuBarPanel.swift:228 | Offer the experimental operators: Follow-up (F), Selection (S), Screenshot (W) and Window text (X). Off: they are switched off and hidden. Also in Settings → Operators. |
| UntypeMenuBarPanel.swift:250 | Attach what the clipboard holds (text, a screenshot, copied files) to this moment of the meeting |
| UntypeMenuBarPanel.swift:258 | Record both sides of a call into a transcript. Also from the overlay's tray (⏺). |
| UntypeMenuBarPanel.swift:366 | Language Translate turns the text into |
| UntypeMenuBarPanel.swift:385 | This turn only: switched off again after each push-to-talk turn |
| UntypeMenuBarPanel.swift:394 | \(entry.detail) (hotkey + \(entry.letter)) |
| UntypePromptSettingsView.swift:58 | Unsaved changes |
| UntypePromptSettingsView.swift:99 | Reveal in Finder |
| UntypePromptSettingsView.swift:133 | Put the built-in prompt in the editor; Save to apply it |
| UntypeSettingsWindow.swift:319 | The version and build of the untype that is running |
| UntypeSettingsWindow.swift:344 | Some settings of this pane cannot change while a session is active |
| UntypeSettingsWindow.swift:811 | Use \(speechProvider.title)'s current realtime model (\(speechProvider.defaultModel)) |
| UntypeSettingsWindow.swift:891 | Say the word: untype learns how speech recognition writes it |
| UntypeSettingsWindow.swift:899 | Remove the word |
| UntypeSettingsWindow.swift:917 | Stop writing “\(entry.term)” for “\(heard)” |
| UntypeSettingsWindow.swift:1060 | “This turn”: switched off again after each push-to-talk turn |
| UntypeSettingsWindow.swift:1153 | `LLMConnectionCheck.summary(outcome)` |
| VideoConversationWindow.swift:217 | How many results a search lists, for how many of the first ones the page content comes along, and the most characters of one page. Changes apply from the next search. |
| VideoConversationWindow.swift:220 | For a room where other people talk: the model hears nothing until you press Speak, and answers when you press it again. |
| VideoConversationWindow.swift:236 | Go on with this conversation: the model is told what was said, and the new turns are added to it. |
| VideoConversationWindow.swift:255 | Read it; Continue goes on with it |
| VideoConversationWindow.swift:267 | Documents written from conversations; ask for one while talking (“write a document of what we said”) |
| VideoConversationWindow.swift:324 | The model hears nothing while this is on |
| VideoDigestWindow.swift:285 | Digest: what the video says and how. Full transcript: every word said, punctuated and in sections with notes. |
| VideoDigestWindow.swift:324 | The YouTube channels you follow, the muted ones and your topics |
| VideoDigestWindow.swift:326 | Ask by voice for new videos of your channels and topics, have one transcribed and talk about it |
| VideoDigestWindow.swift:340 | The full transcript |
| VideoDigestWindow.swift:344 | The transcript as it was read, with the conversations about the video |
| VideoDigestWindow.swift:348 | Talk about this video with a voice model that has its transcript and a web search |
| VideoDigestWindow.swift:352 | Make the digest of this video |
| VideoDigestWindow.swift:354 | Make the full transcript of this video |
| VideoDigestWindow.swift:360 | Make the full transcript of this video |
| VideoDigestWindow.swift:363 | Make the digest of this video |
| VideoDigestWindow.swift:369 | Show in Finder |
| VideoDigestWindow.swift:373 | Delete this video (to the Trash) |
| VideoDigestWindow.swift:515 | Its videos are never listed again |

The overlay draws its own tooltips (texts in B 2.3, from NativeUntypeUILauncher.swift:5283-5315); it uses no `.help`.

### Keyboard shortcuts (`.keyboardShortcut`, `onKeyPress`, NSEvent monitors, key equivalents)

| Line | Keys | Action |
|---|---|---|
| NativeUntypeUILauncher.swift:3854 | ⌘R | Record button of the main window |
| NativeUntypeUILauncher.swift:3869 | ⌥⌘P | Open permission setup |
| NativeUntypeUILauncher.swift:3894 | ⌥⌘M | Enter compact mode |
| NativeUntypeUILauncher.swift:3809 | ⌥⌘M | Exit compact mode (never on screen together with the one above) |
| NativeUntypeUILauncher.swift:6106 | Esc (`.cancelAction`) | Credentials: Cancel |
| NativeUntypeUILauncher.swift:6110 | Return (`.defaultAction`) | Credentials: Save |
| UntypeMenuBarPanel.swift:58 | ⌘2 | Dropdown: History |
| UntypeMenuBarPanel.swift:60 | ⌘3 | Dropdown: Transcription window |
| UntypeMenuBarPanel.swift:63 | ⌘4 | Dropdown: Meeting assistant |
| UntypeMenuBarPanel.swift:66 | ⌘5 | Dropdown: Video digest |
| UntypeMenuBarPanel.swift:71 | ⌘, | Dropdown: Settings… |
| UntypeMenuBarPanel.swift:75 | ⌘Q | Dropdown: Quit untype |
| UntypePromptSettingsView.swift:142 | ⌘S | Prompts: Save |
| UntypeUpdater.swift:623 | Return | Install and restart |
| VideoConversationWindow.swift:205 | Return, only when no earlier conversation is open | Talk |
| VideoConversationWindow.swift:234 | Return | Continue an earlier conversation |
| VideoConversationWindow.swift:309 | Space, no modifier | Speak / Send |
| VideoDigestWindow.swift:297 | Return | Digest / Transcribe |
| VideoDigestWindow.swift:442 | Return | Channels sheet: Done |
| PushToActPanel.swift:185-208 | Return, keypad Enter, Esc, 1 2 3, R T A F C W, L | Push-to-Act panel, through `sendEvent` (PushToActPanel.swift:146-151); other keys beep |
| NativeUntypeUILauncher.swift:6772 | keyDown, keyUp, flagsChanged | NSEvent global monitor, only when the Quartz event tap could not start |
| NativeUntypeUILauncher.swift:6776 | keyDown, keyUp, flagsChanged | NSEvent local monitor for the hotkey |
| NativeUntypeUILauncher.swift:7173 | The configured hotkey | Quartz event tap |
| NativeUntypeUILauncher.swift:6967-7016 | The configured hotkey | Carbon hotkey |
| NativeUntypeUILauncher.swift:7422-7449 | R T A F S L W X C I while the hotkey is held | Toggle operators |
| NativeUntypeUILauncher.swift:7262-7398 | Return (36), keypad Enter (76), Esc (53), without modifiers | Event tap for hands-free dictation and the naming card |

Menu key equivalents are in the NSMenu table. `onKeyPress`: not used. ⌘3, ⌘4 and ⌘5 exist only in the dropdown, not in the main menu.

### Scrolling (ScrollView, ScrollViewReader, List, scroll position memory, scroll indicators)

| Line | Container | Behaviour |
|---|---|---|
| NativeUntypeUILauncher.swift:3922 | ScrollView, horizontal, indicators hidden | Status strip |
| NativeUntypeUILauncher.swift:4132-4159 | ScrollViewReader, ScrollView, LazyVStack | Events: jumps to the end when the filtered count changes, even when scrolled up |
| NativeUntypeUILauncher.swift:4258-4281 | Same | History: jumps to the last turn when the item count changes |
| NativeUntypeUILauncher.swift:6085 | ScrollView | Credentials fields |
| NativeUntypeUILauncher.swift:6212 | ScrollView | Onboarding content; the footer stays outside |
| TranscriptionWindow.swift:528-612 | ScrollViewReader, ScrollView, LazyVStack | Follows the newest text while "Follow" is on; scrolling by hand does not switch it off |
| MeetingAssistant.swift:865-908 | Same | Always to the end on a new message, streamed text or activity |
| UntypeUpdater.swift:598-606 | ScrollView, height 220 | Release notes |
| VideoConversationWindow.swift:381-403 | ScrollViewReader, ScrollView, LazyVStack | To the last turn on each change |
| VideoDigestWindow.swift:467-481 | ScrollView, max height 180 | Found channels |
| UntypeSettingsWindow.swift:289 | List | Settings sidebar |
| UntypePromptSettingsView.swift:45 | List | Prompt files |
| VideoDigestWindow.swift:328, 510 | List | Videos; channels and topics |
| UntypeSettingsWindow.swift:363 | Form (one scroll view for all panes) | `UntypePaneScrollMemory` keeps an offset per pane (`PaneScrollMemory.swift:41-141`), in memory only, cleared when the window closes |

### Text selection (`.textSelection`)

18 uses, all `.enabled`, each on a single text, so a selection cannot run across rows.

| Line | Text |
|---|---|
| NativeUntypeUILauncher.swift:4145 | Event line |
| NativeUntypeUILauncher.swift:4358, 4371 | History section, long and short |
| NativeUntypeUILauncher.swift:6644 | Compact view live text |
| TranscriptionWindow.swift:374, 671 | Account banner; transcript text |
| MeetingAssistant.swift:936, 944 | User and assistant messages |
| UntypePromptSettingsView.swift:90 | Prompt file path |
| UntypeSettingsWindow.swift:864, 885, 1282 | Balance text; dictionary term; `mono` values |
| UntypeUpdater.swift:601 | Release notes |
| VideoConversationWindow.swift:274, 347, 390 | Problem; notice; turn text |
| VideoDigestWindow.swift:312, 508 | Problem; channels problem |

### Focus (`@FocusState`, `.focused`, `.focusable`, first responder handling)

| Line | What it does |
|---|---|
| MeetingAssistant.swift:813, 827, 967 | The assistant's input is focused when the view first appears |
| PushToActPanel.swift:346 | Push-to-Act pills are not focusable |
| NativeUntypeUILauncher.swift:5164-5166 | The overlay's hosting view accepts the first mouse click |
| NativeUntypeUILauncher.swift:4985 | Overlay panel becomes key only if needed, so in practice never |
| PushToActPanel.swift:143-144 | The Push-to-Act panel can become key but not main |
| UntypeMenuBarController.swift:104 | The popover's window is made key |

No `makeFirstResponder` call anywhere.

### NSWorkspace / opening URLs

| Line | What it opens |
|---|---|
| NativeUntypeUILauncher.swift:3297, 3299 | Saved card "Open": the transcript in Finder, or the folder |
| NativeUntypeUILauncher.swift:3337 | The meetings folder |
| NativeUntypeUILauncher.swift:6343, 6466, 6565 | System Settings privacy panes from onboarding |
| UntypeSettingsWindow.swift:1248 | System Settings privacy panes from Settings |
| UntypePromptSettingsView.swift:94 | Prompt file in Finder |
| UntypeUpdater.swift:615 | Release page |
| TranscriptionWindow.swift:778, 833 | Attachment in Finder; attachment in its app |
| TranscriptionWindow.swift:847 | `icon(forFile:)`, drawn at 32 x 32 |
| VideoConversationWindow.swift:133, 231, 263 | Document written during a conversation (opens by itself); saved conversation in Finder; earlier document |
| VideoDigestWindow.swift:180, 243, 336, 339 | Plain transcript page; finished page (opens by itself); digest page; transcript page |
| VideoDigestWindow.swift:367, 381 | Video folder in Finder |
| VideoDigestWindow.swift:561 | Channel on YouTube |
| NativeUntypeUILauncher.swift:625-627, 6783 | `didActivateApplicationNotification` observers: last external app; hotkey pass-through |

### Other AppKit

| Piece | Line | What it does |
|---|---|---|
| NSHostingView | NativeUntypeUILauncher.swift:109, CaretIndicator.swift:289, MeetingAssistant.swift:725, PushToActPanel.swift:68, TranscriptionWindow.swift:335, UntypeUpdater.swift:580, VideoConversationWindow.swift:461, VideoDigestWindow.swift:605 | Window and panel content |
| NSHostingView subclass | NativeUntypeUILauncher.swift:5160-5197 | Overlay: first click, dragging, double-click |
| NSHostingView subclass | UntypeSettingsWindow.swift:121-132 | Settings: reports itself opaque |
| NSHostingController | UntypeMenuBarController.swift:61-63 | Popover content |
| NSViewRepresentable | UntypeSettingsWindow.swift:71-105 | Sets the Settings window's appearance |
| NSViewRepresentable | `PaneScrollMemory.swift:41-141` | Reads and restores the scroll offset |
| SwiftUI `Layout` | PushToActPanel.swift:352-391 | `FlowRow`: wrapping row; algorithm in D 2.9 |
| NSVisualEffectView | none | Materials come from SwiftUI only |
| `preferredColorScheme` | NativeUntypeUILauncher.swift:3746, UntypeMenuBarPanel.swift:88 | Theme setting for the main window and the dropdown |
| `NSApplication.didBecomeActiveNotification` | UntypeSettingsWindow.swift:271 | Reads the screen-recording grant again |
| `NSWindow.didResignKeyNotification` | PushToActPanel.swift:83-91 | Cancels Push-to-Act |
| NSApp activation | UntypeMenuBarController.swift:102, 160 | Status-item click; show rule |
| NSApp hide, terminate | UntypeMenuBarController.swift:121; UntypeMenuBarController.swift:59, UntypeUpdater.swift:398 | Gives the focus back; quits |
| `NSRunningApplication.activate` | NativeUntypeUILauncher.swift:988, 1007, 1044, 1969, 2082, 2111 | Brings the target app back |
| NSScreen | NativeUntypeUILauncher.swift:4900, 5002; CaretIndicator.swift:243-247; PushToActPanel.swift:134 | Panel placement |
| `NSEvent.mouseLocation` | NativeUntypeUILauncher.swift:4867, 4910, 4917, 5001; PushToActPanel.swift:133 | Hover polling, dragging, screen under the mouse |
| NSSound.beep | PushToActPanel.swift:109, 205 | Push-to-Act cannot run, or unknown key |
| UserDefaults | UntypeMenuBarController.swift:69, 83, 89; NativeUntypeUILauncher.swift:6588, 6592; VideoConversationWindow.swift:47-49; TranscriptionWindow.swift:351, 355; UntypeUpdater.swift:377-378, 386, 408-409, 504 | Window open flag; onboarding skipped; on-demand microphone; transcription channel and follow; update options |
| App delegate | NativeUntypeUILauncher.swift:273-283 | Clean-up at quit; stays alive after the last window closes. No reopen handler |

## System controls census

Counts are of constructor calls in `Sources/UntypeMac`, comments left out.

| Control | Total | Configuration | Count | References (up to 6) |
|---|---|---|---|---|
| Button | 133 | `.plain` | 21 | NativeUntypeUILauncher.swift:4062, 5772, PushToActPanel.swift:345, TranscriptionWindow.swift:771, MeetingAssistant.swift:978, UntypeMenuBarPanel.swift:450 |
| | | `.borderless` | 7 | NativeUntypeUILauncher.swift:4430, 6297, TranscriptionWindow.swift:381, UntypePromptSettingsView.swift:98, UntypeSettingsWindow.swift:897, VideoDigestWindow.swift:314 |
| | | `.borderedProminent`: tint accentAmber (3), accentAmberStrong (1), red or accent colour (1) | 5 | NativeUntypeUILauncher.swift:6108, 6350, UntypePromptSettingsView.swift:143, PushToActPanel.swift:287, VideoConversationWindow.swift:311 |
| | | `.bordered`, small | 3 | NativeUntypeUILauncher.swift:6411, 6469, 6570 |
| | | Automatic style, small (own or inherited `controlSize`) | 18 | NativeUntypeUILauncher.swift:3856, TranscriptionWindow.swift:453, UntypeMenuBarPanel.swift:232, UntypePromptSettingsView.swift:128, UntypeSettingsWindow.swift:1246, MeetingAssistant.swift:841 |
| | | Automatic style, default size | 66 | NativeUntypeUILauncher.swift:4112, 6105, UntypeSettingsWindow.swift:448, UntypeUpdater.swift:609, VideoConversationWindow.swift:202, VideoDigestWindow.swift:296 |
| | | Items of menus and dialogs | 13 | TranscriptionWindow.swift:412, 775, 877, VideoConversationWindow.swift:254, VideoDigestWindow.swift:382, 393 |
| | | Role destructive (4) and cancel (2), all in the group above | 6 | TranscriptionWindow.swift:412, 418, 877, VideoDigestWindow.swift:382, 393, 394 |
| | | Icon only through `.labelStyle(.iconOnly)` | 4 | TranscriptionWindow.swift:470, 487, 504, 513 |
| | | Tint without a style: amber when paused; red | 2 | TranscriptionWindow.swift:459, UntypeMenuBarPanel.swift:241 |
| Toggle | 28 | `.switch`, small, tint accentAmber, label hidden | 4 | UntypeMenuBarPanel.swift:147, 199, 219, 388 |
| | | `.switch`, small, label shown, no tint | 2 | NativeUntypeUILauncher.swift:6079, TranscriptionWindow.swift:517 |
| | | `.button` | 1 | VideoConversationWindow.swift:320-323 |
| | | Automatic in the grouped form (a switch *(platform)*) | 18 | UntypeSettingsWindow.swift:440, 564, 704, 832, 1075, UntypeUpdater.swift:668 |
| | | of these, label hidden | 1 | UntypeSettingsWindow.swift:1061 |
| | | Automatic outside a form (a checkbox *(platform)*) | 3 | VideoConversationWindow.swift:219, VideoDigestWindow.swift:294, 471 |
| Picker | 22 | `.segmented`, label hidden | 3 | TranscriptionWindow.swift:442 (fixed size), UntypeMenuBarPanel.swift:36, 158 |
| | | `.segmented`, label shown | 2 | UntypeSettingsWindow.swift:420, VideoDigestWindow.swift:280 (max width 360) |
| | | `.inline` inside a Menu | 1 | NativeUntypeUILauncher.swift:3872 |
| | | Automatic (pop-up), label shown | 14 | UntypeSettingsWindow.swift:508, 798, 1076, MeetingAssistant.swift:744, VideoConversationWindow.swift:189 (max width 300), VideoDigestWindow.swift:289 (max width 280) |
| | | Automatic, label hidden, small | 2 | UntypeSettingsWindow.swift:1050 (fixed size), UntypeMenuBarPanel.swift:359 |
| Stepper | 2 | Label hidden | 2 | UntypeSettingsWindow.swift:638 (0 to 60, step 1), 819 (8000 to 48000, step 1000) |
| Slider | 0 | | | |
| ProgressView | 7 | Indeterminate, small | 6 | MeetingAssistant.swift:773, 891, UntypeSettingsWindow.swift:1155, UntypeUpdater.swift:646, VideoDigestWindow.swift:302, 448 |
| | | Determinate linear, width 90, 0 to 1 | 1 | VideoConversationWindow.swift:339 |
| TextField | 16 | `.roundedBorder` | 8 | NativeUntypeUILauncher.swift:6143, UntypeSettingsWindow.swift:708, 758, 842, VideoConversationWindow.swift:287, VideoDigestWindow.swift:272 |
| | | Automatic | 7 | UntypeSettingsWindow.swift:649, 805, 814, 874, 1079, 1103 |
| | | `.plain`, vertical axis | 1 | MeetingAssistant.swift:963 |
| SecureField | 1 | `.roundedBorder`, 12 monospaced | 1 | NativeUntypeUILauncher.swift:6141 |
| TextEditor | 2 | Own background, 12.5 monospaced; `.callout`, height 90 | 2 | UntypePromptSettingsView.swift:115, VideoDigestWindow.swift:453 |
| Menu | 3 | `.borderlessButton`, no indicator, fixed size | 1 | NativeUntypeUILauncher.swift:3871 |
| | | Automatic, max width 260 or 200 | 2 | VideoConversationWindow.swift:252, 261 |
| DisclosureGroup | 3 | No binding, starts closed | 1 | NativeUntypeUILauncher.swift:4354 |
| | | `isExpanded` binding | 2 | NativeUntypeUILauncher.swift:6359, VideoDigestWindow.swift:451 |
| List | 4 | `.sidebar`, single selection, background hidden | 1 | UntypeSettingsWindow.swift:289 |
| | | `.inset`, single selection | 1 | UntypePromptSettingsView.swift:45 |
| | | `.inset`, no selection | 2 | VideoDigestWindow.swift:328, 510 |
| Form | 1 | `.grouped`, window background | 1 | UntypeSettingsWindow.swift:363 |
| Section | 36 | In the grouped form | 31 | UntypeSettingsWindow.swift:419, 439, 507, 678, 831, 1219 |
| | | In lists | 5 | UntypeSettingsWindow.swift:294 (no header), UntypePromptSettingsView.swift:47, VideoDigestWindow.swift:511, 520, 529 |
| LabeledContent | 28 | Own content | 26 | UntypeSettingsWindow.swift:444, 605, 803, 948, 1148, UntypeUpdater.swift:670 |
| | | `value:` text | 2 | UntypeSettingsWindow.swift:464, 738 |
| Divider | 16 | Horizontal | 13 | MeetingAssistant.swift:820, PushToActPanel.swift:278, TranscriptionWindow.swift:395, UntypeMenuBarPanel.swift:46, UntypeSettingsWindow.swift:349, VideoDigestWindow.swift:319 |
| | | Vertical | 3 | NativeUntypeUILauncher.swift:6306 (max height 88), UntypePromptSettingsView.swift:26, UntypeSettingsWindow.swift:258 |
| ScrollView | 10 | Vertical 9, horizontal without indicators 1 | 10 | See Scrolling |
| NavigationSplitView | 1 | `.balanced`; sidebar 200, 220, 260 | 1 | NativeUntypeUILauncher.swift:3726 |
| ToolbarItem | 3 | `.primaryAction` 2, `.navigation` 1 | 3 | NativeUntypeUILauncher.swift:3799, 3802, 3817 |
| Label | 32 | See SF Symbols | 32 | |
| GroupBox, TabView, Table, ColorPicker, DatePicker, Link, ShareLink | 0 | | | |

Other settings across controls: `.controlSize` is used 31 times, always `.small`. `.labelsHidden()` 17 times. `.tint` 11 times (NativeUntypeUILauncher.swift:6109, 6351, PushToActPanel.swift:288, TranscriptionWindow.swift:459, UntypeMenuBarPanel.swift:151, 206, 226, 241, 392, UntypePromptSettingsView.swift:144, VideoConversationWindow.swift:310). No fixed heights on system controls except the two text areas above.

Disabled conditions (71 `.disabled` calls):

| Condition | References |
|---|---|
| Session cannot be reshaped (`!model.canReshapeSession`) | UntypeMenuBarPanel.swift:152, 167, 365; UntypeSettingsWindow.swift:705, 715, 732, 769, 829, 982, 1013, 1081, 1105, 1123 |
| `operatorControlsDisabled`, which is always false | UntypeSettingsWindow.swift:999, 1005, 1035 |
| Nothing to copy, save or clear | NativeUntypeUILauncher.swift:4117, 4123, 4244, 4250, 4256; TranscriptionWindow.swift:506, 515 |
| No unsaved change, or invalid | NativeUntypeUILauncher.swift:6111; UntypePromptSettingsView.swift:132, 138, 145; UntypeSettingsWindow.swift:451, 659, 661, 810 |
| Not recording a meeting, or meeting busy | TranscriptionWindow.swift:460, 472, 480, 489; UntypeMenuBarPanel.swift:242 |
| Empty input or missing choice | MeetingAssistant.swift:756, 761, 986; UntypeSettingsWindow.swift:878; VideoConversationWindow.swift:206, 235; VideoDigestWindow.swift:298, 449, 460, 498, 541 |
| Parent switch is off | UntypeSettingsWindow.swift:723, 745, 765, 859 |
| Wrong provider or no voice sample | UntypeSettingsWindow.swift:580, 947, 956 |
| Work in progress | UntypeSettingsWindow.swift:856, 890, 898, 953, 1164; UntypeUpdater.swift:613, 619, 624, 676; VideoDigestWindow.swift:375, 383 |
| Other | MeetingAssistant.swift:972 (no meeting); PushToActPanel.swift:289 (cannot run); UntypeUpdater.swift:669 (cannot update); VideoConversationWindow.swift:196 (talking), 312 (not listening); VideoDigestWindow.swift:478 (already followed) |

## View structs

| Name | Kind | File and lines | Shows | Observes; state of note | Presented by |
|---|---|---|---|---|---|
| `UntypeRootView` | View | NativeUntypeUILauncher.swift:3715-4436 | Main window: sidebar, status strip, History or Events; or the compact view | `UntypeUIModel`; `showOnboarding` | Main window (NativeUntypeUILauncher.swift:109) |
| `UntypeOverlayView` | View | NativeUntypeUILauncher.swift:5210-6025 | Overlay: trace, notices, cards, tray, operator chips, tooltip | `UntypeOverlayController`; `frames` | Overlay panel (NativeUntypeUILauncher.swift:4990) |
| `UntypeOverlayHostingView` | NSHostingView subclass | NativeUntypeUILauncher.swift:5160-5197 | Hosts the overlay; drag and double-click | Weak `controller` | Overlay panel |
| `UntypeOverlayChipFrames` | PreferenceKey | NativeUntypeUILauncher.swift:5201-5207 | Nothing: reports the hit areas | none | `UntypeOverlayView` |
| `UntypeCredentialsEditorView` | View | NativeUntypeUILauncher.swift:6030-6197 | Provider keys form | `UntypeUIModel`; `values`, `original`, `errorMessage`, `revealSecrets` | Sheets NativeUntypeUILauncher.swift:6223, UntypeSettingsWindow.swift:274 |
| `UntypeOnboardingView` | View | NativeUntypeUILauncher.swift:6200-6596 | Welcome, three setup cards, permission guide | `UntypeUIModel`; `showCredentials`, `showPermissionGuide` | Sheets NativeUntypeUILauncher.swift:3751, UntypeSettingsWindow.swift:279 |
| `UntypeMiniView` | View | NativeUntypeUILauncher.swift:6601-6701 | Compact window: state, live text, chips | `UntypeUIModel` | `UntypeRootView` when compact |
| `CaretIndicatorView` | View | CaretIndicator.swift:299-334 | Processing wave at the text caret | none | Caret panel (CaretIndicator.swift:289) |
| `UntypeSettingsView` | View | UntypeSettingsWindow.swift:229-1419 | Settings: sidebar and all panes | `UntypeUIModel`; `showCredentialsEditor`, `showOnboarding`, `newDictionaryWord`, `calendarCommandDraft`, `screenRecordingGranted` | Settings window (UntypeSettingsWindow.swift:45) |
| `UntypeWindowAppearance` | NSViewRepresentable | UntypeSettingsWindow.swift:71-105 | Nothing: sets the window's appearance | Input `appearance` | `UntypeSettingsView` (UntypeSettingsWindow.swift:264) |
| `UntypeOpaqueHostingView` | NSHostingView subclass | UntypeSettingsWindow.swift:121-132 | Hosts Settings | none | Settings window |
| `UntypePaneScrollMemory` | NSViewRepresentable | `PaneScrollMemory.swift:41-141` | Nothing: scroll offset per pane | `UntypePaneScrollStore` (plain class) | `UntypeSettingsView` (UntypeSettingsWindow.swift:368) |
| `UntypePromptSettingsView` | View | UntypePromptSettingsView.swift:11-259 | Prompt file list and editor | `UntypeUIModel`; `selection`, `saved`, `drafts`, `loadError`, `saveError`, `lastSavedName` | `UntypeSettingsView` (UntypeSettingsWindow.swift:358), always mounted |
| `UntypeMenuBarPanel` | View | UntypeMenuBarPanel.swift:12-419 | Dropdown: state, controls or operators, actions | `UntypeUIModel`; `selectedTab` | Popover (UntypeMenuBarController.swift:61) |
| `UntypeMenuBarActionRow` | View | UntypeMenuBarPanel.swift:422-453 | One dropdown action with its shortcut | none; `hovering` | `UntypeMenuBarPanel` |
| `UntypeUpdateMenuRow` | View | UntypeMenuBarPanel.swift:455-472 | "Build N is available — update…" | `UntypeUpdateModel` | `UntypeMenuBarPanel` (UntypeMenuBarPanel.swift:79) |
| `UntypeUpdateView` | View | UntypeUpdater.swift:586-661 | New version, notes, install buttons | `UntypeUpdateModel` | Update window (UntypeUpdater.swift:580) |
| `UntypeUpdateSettingsRows` | View | UntypeUpdater.swift:664-694 | Update switch and status rows | `UntypeUpdateModel` | `UntypeSettingsView` (UntypeSettingsWindow.swift:432) |
| `UntypeTranscriptionView` | View | TranscriptionWindow.swift:344-735 | Live transcript of a meeting | `MeetingTranscriptFeed`; `channelValue`, `follow` (AppStorage), `copied`, `dropTargeted`, `pendingDelete` | Transcription window (TranscriptionWindow.swift:335) |
| `TranscriptionAttachmentRow` | View | TranscriptionWindow.swift:739-850 | Attachment with a preview | none; `image`, `text`, `hovered` | `UntypeTranscriptionView` |
| `TranscriptionDeletableRow` | View, generic | TranscriptionWindow.swift:853-881 | Wraps a row; trash button on hover | none; `hovered` | `UntypeTranscriptionView` |
| `MeetingAssistantModelPicker` | View | MeetingAssistant.swift:736-805 | Provider and model choice | `MeetingAssistantModel`; `provider`, `modelID` | Popover MeetingAssistant.swift:850, conversation MeetingAssistant.swift:871, Settings UntypeSettingsWindow.swift:525 |
| `UntypeAssistantView` | View | MeetingAssistant.swift:807-1000 | Chat about the meeting | `MeetingAssistantModel`; `draft`, `showsModel`, `inputFocused` | Assistant window (MeetingAssistant.swift:725) |
| `PushToActView` | View | PushToActPanel.swift:211-348 | Selected text, model, operators, translation | `PushToActPanelState` | Push-to-Act panel (PushToActPanel.swift:68) |
| `PushToActKeyPanel` | NSPanel subclass | PushToActPanel.swift:140-152 | Panel that can take the keyboard | `onKeyDown` closure | `PushToActPanelController` |
| `FlowRow` | Layout | PushToActPanel.swift:352-391 | Wrapping row of pills | none | `PushToActView` |
| `VideoConversationView` | View | VideoConversationWindow.swift:182-296 | Spoken conversation about a video | `VideoTalkModel` | Conversation window (VideoConversationWindow.swift:461) |
| `SpeakButton` | View | VideoConversationWindow.swift:299-314 | Speak / Send | `VideoConversation` | `VideoConversationView` |
| `MuteToggle` | View | VideoConversationWindow.swift:316-326 | Mute | `VideoConversation` | `VideoConversationView` |
| `VideoConversationTurns` | View | VideoConversationWindow.swift:328-373 | State line, level meter, turns | `VideoConversation` | `VideoConversationView` |
| `VideoConversationTurnList` | View | VideoConversationWindow.swift:376-414 | List of turns | none | `VideoConversationView`, `VideoConversationTurns` |
| `VideoDigestView` | View | VideoDigestWindow.swift:264-420 | Address, options, list of videos | `VideoDigestModel`; `deleting`, `channelsLibrary` | Digest window (VideoDigestWindow.swift:605) |
| `VideoChannelsView` | View | VideoDigestWindow.swift:429-577 | Channels and topics | `VideoChannelsModel` (StateObject); `address`, `topic`, `text`, `fromText` | Sheet VideoDigestWindow.swift:405 |
| `UntypeBrandMark` | View | UntypeDesignSystem.swift:43-68 | Amber tile with a "u" | none | Main toolbar, onboarding, compact view, dropdown |
| `UntypeStatusDot` | View | UntypeDesignSystem.swift:70-90 | Coloured dot with ring and glow | none | Many |
| `UntypeStatusPill` | View | UntypeDesignSystem.swift:92-130 | Symbol, label, value | none | `UntypeRootView` status strip |
| `UntypeOperatorChip` | View | UntypeDesignSystem.swift:132-191 | Operator button | none | `UntypeMiniView` |
| `UntypeRecordButton` | View | UntypeDesignSystem.swift:193-257 | Start / Stop button | none | `UntypeRootView`, `UntypeMiniView` |
| `UntypeWaveformView` | View | UntypeDesignSystem.swift:259-294 | Static bars | none | `UntypeMiniView` |
| `UntypeKbd` | View | UntypeDesignSystem.swift:296-312 | Key cap | none | Onboarding, Settings, Prompts, dropdown |
| `UntypeSectionHeader` | View | UntypeDesignSystem.swift:314-325 | Uppercase header | none | Main sidebar, credentials, onboarding |

No view uses `@EnvironmentObject`, `@Environment`, `@Bindable` or `@Observable`.

### Shared components in full

No part file describes `UntypeDesignSystem.swift`, so its values are here. All are read from the source. `s` is the component's `size`; corners are continuous unless noted.

| Component | Drawing |
|---|---|
| `UntypeBrandMark(size: 24)` | Rounded rectangle s x s, radius 0.28 s, linear gradient accentAmber (top left) to accentAmberStrong (bottom right); "u" 0.55 s bold rounded, white, moved up 0.02 s; shadow accentAmber 0.35, radius 6, y 3; hidden from accessibility. Sizes in use: 20, 26, 32, 52 |
| `UntypeStatusDot(tone, size: 7)` | Circle s, tone colour; centred ring stroke tone 0.25, width max(2, s / 2); shadow tone 0.55, radius 0.7 s; hidden from accessibility. Sizes in use: 5, 6, 7 |
| `UntypeStatusPill` | HStack 6: symbol `.caption2` semibold in the tone colour; label `.caption2` semibold secondary, uppercase; value `.caption` medium primary, one line, tail truncation; padding 10 / 5; `.thinMaterial` capsule; border primary 0.06; read as "label: value" |
| `UntypeOperatorChip` | Plain button. HStack 7 (compact 5): dot size 6 (5), off / recording / accent; letter 12 (11) bold monospaced, accentAmber or secondary; label 12 (11) semibold, primary or secondary. Padding horizontal 12 (9; 10 without a label), vertical 6 (4). Capsule accentAmber 0.16 or primary 0.04; border accentAmber 0.45 or primary 0.10. Only the compact form is in use |
| `UntypeRecordButton` | Plain button. HStack 9: white 12 x 12 glyph in 16 x 16, a circle, or a square of radius 3 while recording; title 13 semibold white. Padding 14 / 7. Capsule, vertical gradient accentAmber to accentAmberStrong, or recordingRed to recordingRedDeep; border white 0.20; shadow of the first colour 0.45, radius 10, y 5; easeInOut 0.18 s |
| `UntypeWaveformView(barCount: 28, height: 22, seed: 0)` | HStack 2 of bars 3 wide, radius 1.5; x = (i + 7 seed) 0.31, v = 0.4 sin(x) + 0.3 sin(2.3 x) + 0.3 sin(0.5 x), value = clamp(0.5 v + 0.5, 0.10, 1); height max(2, value * height * (active 1, else 0.4)); recordingRed 0.95 active, accentAmber 0.45 idle; padding horizontal 4 |
| `UntypeKbd` | Text 11 semibold monospaced; padding 6 / 2; primary 0.06, radius 5; border primary 0.10; read as "Keyboard shortcut …" |
| `UntypeSectionHeader` | Text 11 semibold, secondary, uppercase, tracking 0.8 |

Tone mapping from status text is `UntypeStatusToneMap` (UntypeDesignSystem.swift:330-365).

## Gaps and contradictions

### Grep counts against the parts

Run over `Sources/UntypeMac/*.swift`, whole-line comments left out.

| Pattern | Source count | Parts cover |
|---|---|---|
| `struct .*: View` | 34 | 26 in full; the 8 of `UntypeDesignSystem.swift` are only named by A and B |
| `NSViewRepresentable` | 2 | 2 (C) |
| `NSWindow(` | 7 | 7 (A 1, C 2, D 4) |
| `NSPanel(` | 2, plus `PushToActKeyPanel(` 1 | 3 (B 2, D 1) |
| `NSPopover(` | 1 | 1 (C) |
| `NSAlert(` | 0 | 0 |
| `NSOpenPanel(` | 2 | 2 (C 1, D 1) |
| `NSSavePanel(` | 1 | 1 (A) |
| `.sheet(` | 5 | 5 (A 1, B 1, C 2, D 1) |
| `.popover(` | 1 | 1 (D) |
| `.alert(` | 0 | 0 |
| `.confirmationDialog(` | 2 | 2 (D) |
| `Image(systemName` | 36 | 36; the one in UntypeDesignSystem.swift:107 is covered through the pill's four uses |
| `systemImage:` | 44, of which 4 are declarations or pass-through (NativeUntypeUILauncher.swift:4034, UntypeMenuBarPanel.swift:399, 400, 424), so 40 uses | 40 |
| `systemSymbolName:` | 2 (UntypeMenuBarController.swift:76-77) | 2 (C) |
| `.help(` | 67 | 67 |
| `.keyboardShortcut(` | 19 | 19 |
| `.textSelection(` | 18 | 18 |
| `.contextMenu` | 4 | 4 (D) |

SwiftUI and AppKit are imported only in `Sources/UntypeMac`; the other targets have no UI.

### Spot check

91 line references from the four parts were compared with the source by script. 88 had the expected text on the exact line. In the other 3 (hands-free hint, NativeUntypeUILauncher.swift:1788-1790; copied reset, TranscriptionWindow.swift:643-647; picture size, TranscriptionWindow.swift:787-820) the text is inside the range the part gives, but on another line than the one tested. No reference was wrong. Several larger blocks were also read against the source: overlay tray row, credentials, Push-to-Act, both video views, dropdown controls, transcription controls and window creation. They matched.

### Not covered by any part

1. `UntypeDesignSystem.swift` (8 shared views, tokens, tone mapping) was left to "someone else" by all four parts. Filled in above.
2. The pasteboard round trips in `FocusedInputHelper.swift` and `SelectedTextReader.swift`. They have no UI, but they briefly change the user's clipboard. The dictation copy in `VoiceAgentProtocolController.swift:620-626` is also missing from the parts. Both are listed under Pasteboard.
3. The 5 s silence timer in `MeetingRecorder.swift:328`. Listed under Animations.
4. The standard About panel is only a menu row in A; listed as a surface here.

### Disagreements and points to settle

1. **Compact view height.** The view asks for at least 440 x 220 (NativeUntypeUILauncher.swift:6698) while the window's minimum is 440 x 260 (NativeUntypeUILauncher.swift:70). The larger one wins. B 1.5 gives both.
2. **Minimum sizes of the video windows.** Neither sets `contentMinSize`; the minimum comes from the SwiftUI frame through the hosting view. Set it explicitly in the rebuild.
3. **Update window height.** The content rect says 420, but the view has no height, so C infers that the content decides. Not confirmed in a running app.
4. **Theme setting.** Main window, dropdown and Settings follow it (the first two through `preferredColorScheme`, Settings through `window.appearance`). The transcription, assistant, two video and update windows and the Push-to-Act panel follow the system. The overlay and caret indicator are always dark. Decide whether the rebuild keeps this.
5. **"not trusted" counts as granted.** `UntypeStatusToneMap.accessibility` (UntypeDesignSystem.swift:338-343) and the Permissions pill (NativeUntypeUILauncher.swift:3995) look for "trust", and the only values are "trusted" and "not trusted" (`MacOSPermissionStatus.swift:17`). A and B both report it. C does not draw the consequence for Settings: the Accessibility row (UntypeSettingsWindow.swift:1191-1196) is always green and never shows "Open System Settings". It looks like a bug.
6. **Microphone "not determined" and "restricted"** map to the off tone (UntypeDesignSystem.swift:331-336). Onboarding and the pill treat that as missing, but the Settings row shows its button only for the warn tone, so it offers none.
7. **Operator names differ** between surfaces: "Focused input" in the overlay (NativeUntypeUILauncher.swift:5085) and Settings, "Input" in the compact view (NativeUntypeUILauncher.swift:6687) and dropdown (UntypeMenuBarPanel.swift:311); "Alt LLM" in the overlay and compact view, "Alternative LLM" in the dropdown and Settings. The hints and tooltips differ too.
8. **Translation direction in the dropdown** (UntypeMenuBarPanel.swift:359-361) has no tag for `opposite`, which Settings and the overlay offer, so the picker then shows no selection.
9. **Settings, Operators** says "Locked while a session is active", but its switches are never disabled (`operatorControlsDisabled` is always false).
10. **Overlay during a meeting.** With "Keep overlay visible" off, the meeting card disappears while a dictation is processed at the caret (NativeUntypeUILauncher.swift:4551-4557 does not look at `meetingStart`).
11. **Events stop following the end** at 300 rows, because the scroll is triggered by the row count.
12. **`Window` menu.** Only History has an entry; the transcription, assistant and digest windows are reachable from the dropdown (⌘3 to ⌘5) but not from the main menu, apart from AppKit's own list of open windows.

### Could not be confirmed from the source (check in the running app)

- Which of two nested context menus opens on an attachment row (TranscriptionWindow.swift:774 inside TranscriptionWindow.swift:875).
- Whether Return in the channels sheet submits the text field or presses "Done".
- Whether ⌘S fires from another Settings pane, since the Prompts view stays mounted at opacity 0.
- Whether the system sidebar toggle appears next to the brand button (nothing removes it).
- Whether the empty middle of an unselected main-sidebar row takes clicks (clear fill, no content shape).
- The exact rendered sizes of symbols in small controls, menu items, toolbar items and the status item: the code gives none.

---

# Part 5. Per-file detail

Every view with its line range, layout values, texts, states and the model it observes; the controls and their configuration; the strings built by formatting. A pointer such as "A 1.2" in Part 4 is section 1.2 of part A.

| Part | File | Covers |
|---|---|---|
| A | [ui-inventory-part-A.md](ui-inventory-part-A.md) | `NativeUntypeUILauncher.swift` lines 1 to 4438: launcher, app delegate, main menu, `UntypeUIModel`, `UntypeRootView` (main window, normal and compact) |
| B | [ui-inventory-part-B.md](ui-inventory-part-B.md) | `NativeUntypeUILauncher.swift` from line 4439, `CaretIndicator.swift`, `UntypeOverlayLayout.swift`: dictation overlay, caret indicator, credentials editor, onboarding, mini view, hotkey monitors |
| C | [ui-inventory-part-C.md](ui-inventory-part-C.md) | `UntypeSettingsWindow.swift`, `UntypePromptSettingsView.swift`, `UntypeMenuBarController.swift`, `UntypeMenuBarPanel.swift`, `UntypeUpdater.swift`: Settings, Prompts pane, menu-bar icon and dropdown, update window |
| D | [ui-inventory-part-D.md](ui-inventory-part-D.md) | `TranscriptionWindow.swift`, `MeetingAssistant.swift`, `PushToActPanel.swift`, `VideoConversationWindow.swift`, `VideoDigestWindow.swift`, `UntypeUserNotifier.swift`: transcription window, meeting assistant, Push-to-Act pop-up, video windows, notifications |

The shared components of `UntypeDesignSystem.swift` are described in Part 4 ("View structs") and ported in `crates/untype/src/design/untype_design_system.rs`.
