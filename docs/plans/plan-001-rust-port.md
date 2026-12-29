# Plan 001 — Rust port of the Mac app

**Finished 2026-12-29 (build 130).** Kept as a record; the Swift code is no longer read by anything here.

Source: https://github.com/BikS2013-tools-history/untype-s at commit `4be0338` (Mac build 112). 47,136 lines of Swift in scope
(`UntypeCore` 19,380; `UntypeMac` 27,756, of which about 15,000 are SwiftUI views), 731 tests.

State values: `todo`, `in progress`, `ported` (code and tests pass), `reviewed` (compared line by
line with the Swift file by a second reader).

## Stages

| # | Stage | Contents | State |
|---|---|---|---|
| 0 | Workspace | Cargo workspace, GPUI toolchain check, conventions, vetted dependencies | done 2026-12-26 |
| C1 | Core foundation | errors, exit codes, dotenv, env chain, `.env` template, `ResolvedConfig`, `ConfigResolver`, prompts, app version, deep links, session types, `swift_json`, `swift_compat` | ported 2026-12-26: 22 files, 153 tests, plus 330 resolver cases and 418 prompt-validation cases compared with output recorded from the Swift code |
| C2a | Core protocol | marker matcher, state machine, JSONL writer, settings store, transcript renderer, UI timeline and export, user dictionary | ported 2026-12-27: 218 tests pass with `--features protocol`; compared with Swift recordings (441 KB fixture; about 27,500 marker searches and 14,300 state-machine sessions in larger runs) |
| C2b | Core speech | Soniox, ElevenLabs, Google transcribers, Soniox balance, voice filter (the Soniox file transcriber moves to C3a, the microphone source to M4) | ported 2026-12-26: 236 tests pass with `--features stt`; `--features llm,stt` together: 303 passed, 0 failed, 2 ignored |
| C2c | Core language models | `LLMRefiners`, `LLMFailureNotice`, `ProviderAccountAlert` | ported 2026-12-26: 219 tests pass with `--features llm` (2 live tests ignored); compared with Swift recordings of 410 requests, 338 answers, 42 streams, 768 alerts. |
| C3a | Core meetings | `MeetingTranscript`, `AppleNotesHTML` | ported 2026-12-27: `--features protocol,meeting` (all finished core groups): 403 passed, 0 failed, 2 live tests ignored; 6,000 timestamps, 5,000 folder dates in 12 time zones, 500 token streams compared with Swift recordings |
| C3b | Core video digest | models, YouTube, Soniox file transcriber, analyzer, pipeline, documents, library, full transcript, transcript document and page | ported 2026-12-27: `--features video` 370 passed, 0 failed; 11 whole pipeline scenarios and document bytes compared with Swift recordings |
| C3c | Core conversation and agent | video conversation and its document, live voice, web search (feature `voice`); agent, channels, history, site watch, conversation, phone and work-mail tools (feature `agent`) | ported 2026-12-27. **Whole core together: `cargo test -p untype-core` 555 passed, 0 failed, 2 live tests ignored.** 24 whole conversations and 55 agent sessions compared with Swift recordings |
| M1 | Mac data and logic | `UntypeUISettings`, `ReleaseLatencyLogger`, `SelectionHotkey`, `UntypeTurnContext`, `LLMSetup`, `UntypeOverlayLayout`, `MeetingCalendar`, `MeetingAttachments`, `VideoDigestMac`, small files | ported 2026-12-27: `cargo test -p untype-mac --features data` 121 passed, 0 failed, 1 live test ignored; 371 settings patch sequences and 495 state files compared with Swift recordings |
| M2 | Mac runtime | `TranscriptionSessionRuntime`, `UntypeRuntimeFactory`, `VoiceAgentProtocolController`, `UntypeCommand` | ported 2026-12-27: controller, session runtime (1,707 scripted sessions match Swift), factory, command, live-voice audio and the `untype-input-helper` executable (375 command/factory cases match Swift; `diagnose` gives the same output as the Swift helper). `cargo test -p untype-mac --features cli`: 434 passed, 0 failed, 10 ignored (agent report). Never run: a started listening session, real delivery, live voice with a real microphone |
| M3 | Mac text and Accessibility | focused-input delivery and helper, live typer, hands-free punctuation, selected text, sentence context, turn field, terminal prompt, window text, screenshot, clipboard, permissions | ported 2026-12-27: `--features text` 216 passed, 0 failed; 26 pure functions compared on about 12,000 recorded inputs. System calls never run: `test_scripts/focused-input-smoke.md` |
| M4 | Mac audio and meetings | `MeetingAudio`, echo canceller (WebRTC library), `MeetingRecorder`, output volume, live-voice audio, Apple Notes writer | ported 2026-12-27 incl. `MeetingRecorder` (49 scripted meetings match Swift). Device paths never run: `test_scripts/audio-smoke.md`, `test_scripts/meeting-recorder-smoke.md` |
| M5 | Mac hotkeys and updater | hotkey monitors and event taps (from `NativeUntypeUILauncher.swift`), updater logic | ported 2026-12-27 (hotkeys; updater logic in `untype_updater.rs`). System paths never run: `test_scripts/hotkey-smoke.md` |
| M6 | Meeting assistant's agent | the TypeScript program `agent/` on Node.js, not a Swift file → `crates/untype-mac/src/meeting_agent` | done 2026-12-29: 26 + 3 tests; 147 models asked as before; 123 of 123 tool results of 12 real recordings equal; live answers of azure-anthropic, azure, openai, google |
| U0 | UI shell prototype | menu-bar item, non-activating overlay window, agent app without Dock icon, tokio ↔ GPUI bridge | todo |
| U1 | UI model and design system | `UntypeUIModel`, design tokens and shared controls | U1a done 2026-12-27: `UntypeDesignSystem.swift` → `crates/untype/src/design/` (13 tests), gallery comparison and `docs/design/ui-inventory.md`; `UntypeUIModel` todo |
| U2 | UI windows | main window, overlay, onboarding, credentials, mini view, settings, prompts, menu-bar panel, push-to-act panel, caret indicator, transcription window, assistant, video windows, updater window | todo |
| P | Packaging | app bundle, Info.plist, entitlements, icon, signing, install script | todo |
| V | Verification | every stage reviewed against Swift; side-by-side screenshots of each window; push-to-talk and focused-input smoke checks | todo |

## Merged state (2026-12-27)

All finished groups are on by default. `cargo test -p untype-core`: 555 passed, 0 failed, 2 ignored. `cargo test -p untype-mac`: 421 passed, 0 failed, 6 ignored (live device, calendar, provider and replay tests). The per-group cargo features remain only as switches; remove the `cfg` gates when the port is complete.

## Shell prototype (U0) — 2026-12-27

`crates/untype/examples/shell_probe.rs` (`PROBE_SECONDS=8 cargo run -p untype --example shell_probe`). Observed in the VM: agent app without Dock icon (`ActivationPolicy::Accessory`); `NSStatusItem` made with objc2 appears in the menu bar next to GPUI's run loop; a `WindowKind::PopUp` window with `focus: false` and a transparent background sits at window layer 101, draws GPUI content, and the frontmost app stays the same before and after; a tokio task feeds the GPUI view through a channel awaited in `cx.spawn` (16 ticks in 8 s); `NSWindow` reached through `raw-window-handle` for `ignoresMouseEvents`, shadow and collection behaviour. Not exercised yet: the click on the menu-bar item that opens the GPUI panel under it (code is in the probe).

## UI state (feature `app`) — ported 2026-12-27

`UntypeUIModel` matches the real Swift model on 655 scripted cases (12,915 steps); overlay, menu-bar, Push-to-Act, video models and view logic match their recordings. Remaining for `crates/untype`: implement the collaborator traits (`untype_ui_model::collaborators`, and the panel/window traits of the controllers), the `UntypeAppDelegate` launch wiring (Swift 73–283), all view bodies. Checklist: `test_scripts/push-to-talk-smoke.md`.

`UntypeUIModel`, `HotkeySessionControl`, `UIEventTextOutput`; panel/overlay/menu-bar controllers' logic, video window models, scroll memory, view logic. Views themselves go to `crates/untype`. The recorders were removed on 2026-12-29.

## UI stage (U1b done, U2 started 2026-12-27)

Architecture settled by measurement: `docs/design/ui-architecture.md`; 176 pictures of the real Swift views were the reference (their harness was removed on 2026-12-29). Windows are built in four groups, each behind a feature of `crates/untype`: `ui-app` (launcher, delegate, menu bar, overlay, caret, Push-to-Act), `ui-main` (main window, onboarding, credentials), `ui-settings`, `ui-tools` (transcription, assistant, video digest and channels, conversation, update). Brief: `docs/design/window-task-brief.md`. After them: integration, packaging with an own bundle id, the smoke checklists with the user.

- `ui-main` built 2026-12-27: all 18 reference scenes compared in light and dark (`test_scripts/window-compare/main/`); not animated yet: the onboarding disclosure triangle and the fade between the two layouts. Checklist `test_scripts/main-window-smoke.md`.
- `ui-tools` built 2026-12-27: five windows, the channels sheet and the model popover; 42 captures compared, whole-window mean 0.0 to 0.6 except where the reference was captured in another focus state. Checklist `test_scripts/tool-windows-smoke.md`.
- `ui-settings` and `ui-app` written 2026-12-27 and joined with the others; 43 settings scenes and most overlay scenes compared. **Not verified on the final build:** settings behaviour run and four settings scenes, the dictation scenario, the window scenario with all windows, dropdown in dark, Push-to-Act pictures (macOS's window system was overloaded that afternoon). Checklists `test_scripts/settings-window-smoke.md`, `test_scripts/app-shell-smoke.md`.

## Controls from gpui-lib (stage U3, started 2026-12-27)

The user's decision, as a trial: the app's controls come from the user's own library `~/WorkTrail/gpui-lib` (drawn with GPUI, macOS 26 look, shared with Trail and Fixer), and controls the library lacks are added **to the library**. This replaces, for the controls only, the rule that the app looks exactly like the Swift one; texts, layout order, behaviour and everything untype draws itself (chips, record button, overlay, trace, status pills, menu-bar rows) stay as they were. The state before: `~/untype-2-before-gpui-lib`.

Done 2026-12-27: every window; what was built, what differs and what Accessibility does not take are in `docs/design/ui-architecture.md`, decision 1. The user keeps them (2026-12-27; build 114, with the native controls, is in `~/untype-2-build-114`). The shared code then moved to the library (`gpui_lib::kept`, `gpui_lib::appkit`): build 117.

## File register

Filled in as each stage reports (Swift file → Rust module → tests ported → state).

