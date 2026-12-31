# untype — project design

Always current. untype was ported from a Swift app in December 2026; since 2026-12-29 the source of truth is this repository, its
code and its tests, and nothing here reads the Swift code. The column "Ports" below only says where a part came from.

## Crates

| Crate | Ports | Depends on |
|---|---|---|
| `untype-core` | `Sources/UntypeCore`: configuration, speech providers, model calls, protocol, dictionary, prompts, meeting transcript | tokio, reqwest, tokio-tungstenite, serde |
| `untype-mac` | the non-UI part of `Sources/UntypeMac`: session runtime, protocol controller, hotkeys and event taps, focused-input delivery (Accessibility), audio capture, meeting recording and echo cancellation, UI settings store, updater logic | `untype-core`, `objc2` and its framework crates, the WebRTC echo canceller (`Vendor/UntypeAEC`, static library behind a C interface) |
| `untype` | `Sources/untype` and the SwiftUI part of `Sources/UntypeMac`: the executable (CLI and `ui`), the UI model, every window | `untype-core`, `untype-mac`, `gpui-kit` |
| `untype-input-helper` | `Sources/untype-input-helper` | `untype-core`, `untype-mac` |

A Swift file maps to one Rust module of the same name in `snake_case`. The one exception is
`NativeUntypeUILauncher.swift` (7,773 lines): its hotkey monitors and event taps go to
`untype-mac`, its model and views to `untype`, one module per top-level type.

## UI: GPUI and AppKit

The UI is drawn by GPUI (`gpui-kit 1.1.0` = `gpui 0.3.0` + `gpui-component 1.1.0`). Checked on
2026-12-26: a GPUI window opens and renders on this Mac (a macOS VM).

What the Swift app does with AppKit, and how it is done here:

| Need | Swift | Here |
|---|---|---|
| App without Dock icon (`LSUIElement`) | Info.plist + `NSApp.setActivationPolicy` | Info.plist + `App::set_activation_policy(ActivationPolicy::Accessory)` |
| Overlay, caret indicator, push-to-act panel: on top, never takes focus | non-activating `NSPanel` | `WindowKind::PopUp` (GPUI makes a non-activating `NSPanel`), then level, collection behaviour and mouse handling set on the `NSWindow` through `objc2` to the values the Swift code sets |
| Transparent or blurred window background | `NSVisualEffectView`, clear background | `WindowBackgroundAppearance::Transparent` / `Blurred` |
| Menu-bar item | `NSStatusItem` + SwiftUI panel | `NSStatusItem` through `objc2`; its panel is a GPUI `PopUp` window placed under the item |
| Global hotkeys, event taps, Accessibility, audio, screen capture | AppKit / CoreGraphics / AVFoundation / ScreenCaptureKit | the same system calls through `objc2` crates, in `untype-mac` |

### Design system (`crates/untype/src/design`, added 2026-12-27)

The shared styles of the Swift UI (`UntypeDesignSystem.swift`, system colours, system fonts, SF
Symbols, continuous corners, shadows, plain buttons, materials, animations) are ported in
`crates/untype/src/design/` and were compared with the Swift originals pixel by pixel in
December 2026. `crates/untype/examples/design_gallery.rs` shows them all in one window (`test_scripts/design-gallery/run_rust.sh`). The
rules every window follows, the measured values, the comparison numbers and the complete inventory
of the Swift UI are in `docs/design/ui-inventory.md` (with `ui-inventory-part-A.md` to `-D.md`).

Points that shape everything else:

- `crates/untype/build.rs` links every target of the crate with the SDK version 26.0, because AppKit
  chooses title bars, window background, menus and panels by that stamp (`ui-architecture.md`, 9). The packaging
  script checks it.
- Text is drawn by `swift_text`, symbols by `sf_symbol` (AppKit draws them into cached bitmaps),
  rounded shapes by the continuous-corner paths of `shapes.rs`; GPUI's own text elements, icons and
  corner radii do not give the same pixels.
- The controls (switches, pickers, buttons, text fields, scroll bars) are drawn by GPUI, from the
  user's library `gpui-lib`, through the one seam `design::controls` (`ui-architecture.md`,
  decision 1; a trial since 2026-12-27). An AppKit view can be shown inside a GPUI window
  (`gpui_lib::appkit::native_view`, `visual_effect_view`, on GPUI's `NativeView`); only selectable text and
  materials still are.
- Sheets are GPUI windows of kind `WindowKind::Dialog` (GPUI calls `beginSheet`).

## Threads

- GPUI owns the main thread; entities (the UI model) live there, as the `@MainActor` types do in Swift.
- A tokio runtime (multi-thread) runs network and file work of `untype-core` and `untype-mac`. Results come back to the main thread by awaiting the tokio task from a GPUI task, or through a channel drained by a GPUI task.
- Callbacks from the system on other threads (audio render, event tap) do the same minimal work as in Swift and hand over through channels.

## Files and identity

The copy reads and writes the same files as the Swift app (`~/.tool-agents/untype/`), in the same
formats (`untype_core::swift_json` writes JSON as Foundation does). During development its bundle
identifier is different from `com.local.untype`, so that macOS permissions of the installed Swift
app are never affected; the two apps are not meant to run at the same time.

## What the Swift app has and this one does not (2026-12-28)

The video digest and transcripts, the channels and sites, the video agent, the spoken conversation with its audio, web
search, and the tools for contacts, calendar and work mail: the user's decision, because they serve the iPhone app. They are
in `../Untype-iOS-2`. Gone with them: the row "Video digest" (⌘5) of the dropdown and the subcommands `video-digest`,
`video-talk`, `video-agent`, `video-channels`. Requests the iPhone app sends with "On my Mac" are answered by the Swift app
only, while it runs. The meeting assistant, the transcription window and the updater are the Mac's and stay. Earlier
documents (`docs/plans`, `ui-inventory*.md`, `ui-architecture.md`) still describe the removed windows.

## The meeting assistant's agent (2026-12-29)

In the Swift app the agent is a TypeScript program (`pi-durable`) on a bundled Node.js. Here it is Rust,
`crates/untype-mac/src/meeting_agent`; the user's decision, to have no TypeScript and an app without Node.js (159 MB of 203).

- **Process.** Still a process of its own, so that a fault there cannot stop push-to-talk: untype's executable started again as
  `untype meeting-agent serve` (`main.rs` looks for the word before anything of the app). Same JSON lines as before; it reads PDF, old
  Word and rich text files itself, so it never sends `extract`. `MeetingAssistantInstallation::bundled` answers only inside the
  packaged app: a test or an example would otherwise start itself.
- **On Agent-RustLib** since 2026-12-29 (https://github.com/BikS2013-worktrail/Agent-RustLib, the user's own library, shared with the translator's agent): the loop of
  model and tools, the providers, the catalogue of models, the file of a conversation and its shortening are there.
- **Files.** `serve.rs` requests and what the window is told · `catalog.rs` untype's names of providers and variables, put into the library's ·
  `conversation.rs` opens a meeting's conversation, and takes over a file of builds 124 and 125 (the old one stays as `….jsonl.v1`) · `tools.rs`,
  `meeting_files.rs`, `office.rs`, `images.rs` · `instructions.txt`.
- **Providers:** anthropic, azure-anthropic, azure, openai, google (the user's decision). The other catalogue entries of pi-ai are gone, and
  `azure/deepseek-v4-pro`, the only model that needed the Chat Completions API.
- **Conversations:** `~/.tool-agents/untype/agent/conversations/<key>.jsonl`, only ever added to, 0600. The Swift app's `state.sqlite`
  beside it is neither read nor written: old conversations stay there (the user's decision).
- **Thinking.** A model's own blocks go back to it unchanged (they are signed); another model gets text and calls. Claude is told to drop
  blocks that no longer fit (`block_binding`), which happens only when a long conversation was shortened.
- **Long conversations.** Before the limit of the model the old results of tools are left out (it can call them again), then the oldest
  questions; the first version had the model write a summary. The same keeps a
  request under 18 MB and 90 pictures (Google takes 20 MB), which the first version did not look at. The window shows everything.
- **On purpose not as the first version:** the text before and after a tool is parted by an empty line (it ran together); an answer begun
  again after a broken connection replaces its first beginning (both were shown); a picture that cannot be read is told as such (it was sent,
  and refused in every later question); on Azure Foundry no server-side fallback model is asked for (not offered there); a run cut by
  quitting is not taken up again.
- **Tests:** `meeting_agent_tests.rs`, `meeting_agent_process.rs`; in the library, 147 models asked as pi-ai 1.5.2 asked them, from a recording.

## What this app has and the Swift app does not

- **Push-to-ask** (2026-12-27): a hotkey that starts a push-to-talk turn with Ask on for that turn alone. `untype_hotkey_monitor.rs` and
  `untype_quartz_hotkey_event_tap.rs` tell `AskPress`; `untype_ui_model/turns.rs` does the rest. Off by default; a settings file without it
  is what the Swift app writes.
- **Shortcuts after a tap of the hotkey** (2026-12-29; `turn_shortcuts.rs`). Control+` tapped, then Control+R, T, A, F, S, L, W, X, C or I: the operator
  of that letter is switched, on or off, as by the letter while the hotkey is held; the turn goes on hands-free. Command+, opens the
  settings; a turn without a word yet is discarded, one with words goes on. The usual keys are the modifiers of the hotkey with the letter,
  none for a hotkey without Control, Command or Option; others are chosen, or switched off, in Settings → Push-to-Talk
  (`turnShortcuts` in `ui-state.json`, absent while all are the usual ones, so the Swift app reads the file). A chosen shortcut goes
  before the usual keys of another operator. Caught by the tap of Enter and Esc (`UntypeReturnEscapeKeyTap::set_shortcuts`), so only
  while a hands-free turn runs; a chosen one also by the hotkey's own tap while the hotkey is still held. Experimental operators only when they
  are offered. `UntypeUIModel::handle_turn_shortcut`.
- **Only my voice, judged on the Mac** (2026-12-29; `docs/plans/plan-002-only-my-voice-on-the-mac.md`). `voice_judge.rs` (core) cuts the provider's
  text into phrases, compares the sound of each with the voices the user taught and with 460 strangers (logistic regression, learned when the
  app starts) and decides; `voice_model.rs` is the model (ERes2Net in Core ML, `packaging/voice`, 19 MB, some ms a phrase).
  `SonioxVoiceFilterMode::Judge`: no sample is sent; `partial` holds judged text only, so the field, the commands and Quick Close never see
  other words; what is not judged yet goes to the overlay alone (`VoiceFilterEvent::Preview`). A judge that fails or takes over 1.5 s keeps the
  words. Taught in Settings → Speech → Add my voice (30 s) into `voice-profile.json` (0600, numbers only; the Swift app does not read it; it
  still gets its `voice-sample.wav`). Nothing taught: the filter of the Swift app, with a warning in the event log. Needs 16 kHz. Dictation only.
- **A hotkey for "Only my voice"** (2026-12-29): Control+., or the keys chosen in Settings → Speech (`voiceHotkey` in `ui-state.json`, absent
  for the usual ones, empty for none; the usual ones give way to the other hotkeys). `UntypeHotkeyEvent::VoiceHotkey`, heard before all else by the
  event tap, so also while push-to-talk is held; needs push-to-talk to be enabled. With a taught voice the stream has a judge also while the
  filter is off, and a `VoiceSwitch` turns it: what was said before the press stays as it was decided. The provider is asked for speaker labels
  only when the filter was on as the stream began. Without a taught voice the change counts from the next dictation. A notice says which; within a
  dictation the overlay then goes back to it (`show_passing_notice`).
- **`LeftShift`** as a modifier of the push-to-ask and Push-to-Act hotkeys.

## Speech models in the settings (2026-12-30)

- **Lists.** `STTProvider::models()` holds the models to choose from, the default first; "Other…" gives a row to type a name in (`panes::speech_model`). A
  superseded model is never listed: `current_model` would replace it.
- **Meetings** are always transcribed by Soniox, with a model of their own (`meeting.speechModel` in `ui-state.json`, absent: Soniox's current one), whatever
  dictation uses: `UntypeUISettings::meeting_arguments`. Until then a meeting took dictation's provider and could not start unless that was Soniox.
- **Language Models** shows both, with buttons to the panes where they are chosen.
- **On this Mac** (`STTProvider::Local`): Cohere Transcribe 2 or Whisper Large v3 Turbo through transcribe.cpp, no key, no address (`docs/plans/plan-003-a-speech-model-on-this-mac.md`).

## The Mac's sound while dictating (2026-12-30)

Settings → Push-to-Talk → The Mac's sound, `macSound` in `ui-state.json` (absent: left alone). The user's wish, against a video that plays while they dictate.

- **Silence it**: `OutputVolumeDuck` from the press to the release, down to 0 (dictating to the meeting assistant lowers to 15 %, as before). Not while a meeting is
  recorded.
- **Remove it from the microphone** (`speaker_remover.rs`): the meetings' canceller and ScreenCaptureKit capture in front of the session's microphone. One for the
  process, because a session ends with every turn and the canceller must know the room before the first word; let go 20 s after the last session. Where the
  capture is refused or ends, the microphone goes on as it is and the event log says so.
- The cleaned audio comes about 0.1 s late. So a source may say `is_delayed()`: the gate then goes by the time of capture (`RuntimeAudioGate::was_open_at`), and the
  runtime asks for `settle()` before it commits. A plain microphone goes the way it went.
