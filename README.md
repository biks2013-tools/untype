# untype

Push-to-talk voice dictation for the Mac, in Rust: hold a hotkey, speak, release, and the text is in the field you were in. The words
are typed while you speak; a language model can refine, translate or answer them. It also records meetings with a transcript and an
assistant, and can keep to your voice alone when others speak around you ("Only my voice", judged on the Mac).

It replaces the Swift app of [untype-s](https://github.com/BikS2013-tools-history/untype-s).

**User guide:** https://biks2013-tools.github.io/untype/ (what it does, how to set it up, recipes).

## Install

```sh
brew install --cask biks2013-tools/untype/untype
```

or the disk image from the [releases](https://github.com/biks2013-tools/untype/releases/latest). Apple silicon, macOS 14 or later;
signed and notarized. You need a key of your own for one speech provider (Soniox, ElevenLabs or Google), or the speech
model that runs on the Mac without key or network (Settings → Speech → On this Mac, 2.4 GB). First steps:
[`packaging/macos/INSTALL.txt`](packaging/macos/INSTALL.txt).

## Build

Rust 1.100.1 (taken from `rust-toolchain.toml`) CMake and Xcode's command line tools, on an Apple silicon Mac.

```sh
cargo test --workspace
cargo run -p untype -- ui
scripts/package-macos-app.sh --bundle-id com.example.untype --version 0.1.0 --build 1 --unsigned
```

| Folder | What it holds |
|---|---|
| `crates/untype-core` | configuration, speech and language-model providers, protocol, transcripts |
| `crates/untype-mac` | hotkeys, delivery into the focused field, audio, meetings, the meeting assistant's agent, updater |
| `crates/untype` | the app and the command line, windows drawn with GPUI |
| `crates/untype-input-helper` | the small program that writes into the focused field |
| `docs/design` | the design; `test_scripts` the recorders and comparisons with the Swift app |

The controls come from [gpui-lib](https://github.com/BikS2013-worktrail/gpui-lib), the agent's loop from
[Agent-RustLib](https://github.com/BikS2013-worktrail/Agent-RustLib).

## Licence

MIT (`LICENSE`), except for others' work below, which keeps its own licence.

## Others' work

WebRTC's echo canceller (`vendor/UntypeAEC/licenses`); the voice model ERes2Net and voice prints computed from FLEURS
(`packaging/voice/README.md`); transcribe.cpp and ggml (`packaging/speech/NOTICE.md`), with the models Cohere Transcribe 2 and Whisper Large v3 Turbo, which are downloaded; the guides of gpui-kit in `docs/reference` (Apache 2.0).
