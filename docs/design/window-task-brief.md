# Standing brief for the window-building tasks

> **History.** The brief of a finished stage of the port (December 2026). Do not follow it: the Swift sources, the recorders, the
> reference captures and the comparison scripts it names are no longer part of this project.

Goal: an exact Rust copy of the macOS app in https://github.com/BikS2013-tools-history/untype-s (Swift, the source of truth, **never edited**). All logic is ported (`crates/untype-core`, `crates/untype-mac`). The windows are rebuilt with GPUI in `crates/untype`. The result must look and behave exactly like the Swift app: sizes, spacing, colours in light and dark, texts, states, animations, keyboard, focus, scrolling, tooltips, menus.

## Read first
1. `docs/design/ui-architecture.md` — in full. Its decisions are final; its last section is a list of rules.
2. `docs/design/ui-inventory.md` Parts 1 and 2, the tables of Part 4 for your windows, and the detail parts (`ui-inventory-part-A..D.md`) of your Swift files.
3. The Swift source of your views, every line. The module header in `untype-mac` of each ported file lists which ported functions a view must call: **call them, never re-implement a rule**.
4. `docs/design/porting-conventions.md`; the GPUI Kit guides in `docs/reference/gpui-kit/`. Never invent a GPUI API: grep `~/.cargo/registry/src/index.crates.io-*/gpui-0.3.0`, `gpui-component-1.1.0`, `gpui-kit-1.1.0`.

## Rules of the code
- One Swift view → one Rust view, same order of declarations, `//! Port of …` header with line ranges, `// PORT-NOTE:` for every deviation. Texts copied character by character.
- Views observe models with `model_view::observe_model` / `observe_model_with`. A model callback must never enter GPUI directly. Calls into models happen on the main thread; async model methods run inside the tokio runtime.
- Never hold a model lock, or a GPUI entity borrow, across a call that can call back.
- Build only on the blocks of `design` and `shell`. If one lacks something, extend it compatibly (others use it at the same time): additive changes, small edits, re-read the file just before editing.
- Your group has its own folder and cargo feature. Edit only that folder, your own examples/tests, and additive changes in `design`/`shell`. `untype-core` and `untype-mac`: only a fix of a real porting defect, minimal, with a test, and named in the report.
- Do not edit `lib.rs` or `Cargo.toml`; report what you need there (objc2 crate features in the root `Cargo.toml` may be added).
- No version control operations. Dependencies: none new.

## Safety on this machine
`untype.app` (`com.local.untype`) is installed and in daily use.
- Every run of a program that makes a `UntypeUIModel` or touches settings sets **`CFFIXED_USER_HOME`** to a new temporary folder (setting only `HOME` does NOT isolate: the home comes from the account) and an otherwise clean environment (`env -i`, so that no API key is inherited). Your example must refuse to start without it.
- No event taps or hotkey registration, no synthetic keyboard or mouse events, no typing or pasting into other apps, no clipboard changes, no microphone, no screen or system-audio recording, no permission prompts, no `tccutil`, no network, no messages or notifications. Use the traits' stand-ins (see `crates/untype-mac/tests/ui_model_support`).
- Pictures are taken by window id only, never of the whole screen.

## Verification
- An example `crates/untype/examples/<group>_scenes.rs` shows every reference scene of your windows with the same scripted state as `test_scripts/reference-ui` (see its README, `swift/Scenes.swift`, and the `.state` files), `SCENE=<name> SCENE_APPEARANCE=light|dark`, prints `CAPTURE <name> <window id>` when ready and quits by itself within a few seconds.
- The Swift captures are ready in `~/.cache/untype-2/reference-ui/captures/` (light and dark, with `.views.txt` frames). Compare region by region with `test_scripts/design-gallery/regions.py`; put region files in `test_scripts/window-compare/<group>/`.
- Everything that shows windows or captures runs through `test_scripts/with-screen.sh <command>` (one at a time across all agents). Hold it for one scene at a time and as briefly as possible.
- Correct until each region matches, or the rest is one of the inexactnesses already listed in `ui-architecture.md`; give numbers for what remains. Look at the pictures yourself too: a mean hides a wrong word.
- Behaviour that needs no input events is exercised in the process (focus calls, `performClick`, model changes). Everything else goes on a checklist for the user.
- Run cargo from the folder of this repository only (its config keeps the target folder on the local disk). `CARGO_TARGET_DIR=~/.cache/untype-2/target` for the scripts.

## Report
Files and Swift lines covered; table of scenes with mean / >8 % per region group, light and dark; what does not match and why; defects found in ported code; behaviour exercised and not exercised; what the integration must wire; a manual checklist. State plainly what was not verified.
