# Plan 003: a speech model on this Mac

State: built 2026-12-30 (build 131), tried by the user in two short dictations. Asked for by the user: the model untype studio downloads, among the models of dictation.

## The model

Cohere Transcribe 2 (2B parameters, 14 languages, Apache 2.0), 8 bit, 2.4 GB, run by transcribe.cpp (Rust crate `transcribe-cpp`, MIT). untype studio has the engine,
the checked download and the handling of a change of language in Rust (`crates/ntakker-providers/src/providers/cohere`). It was measured there against other
local models: 4.8 % of the words wrong in Greek, 1.6 % of English terms inside Greek.

## Measured for dictation

M5 Max, one synthetic Greek voice, the model alone (without the language and lost-speech steps), median of four:

| sound | 1 s | 2 s | 5 s | 10 s | 20 s | 27 s |
|---|---|---|---|---|---|---|
| time | 28 ms | 62 ms | 89 ms | 118 ms | 198 ms | 259 ms |

Loading takes 4.3 s; the first run after it 0.12 s. It is a batch model, with no stream. It is fast enough to hear the growing phrase again about twice a
second, which gives text while the user speaks. The last word of such a text is often wrong until the word is whole ("τζιπλά" for "deployment").

Not measured: real dictations, a noisy room, memory of the GPU, battery, a slower Mac.

## How it would be built

- A fourth provider, `local`, "On this Mac". No key and no address: `ConfigResolver` must not ask for them. 16 kHz, the 14 languages.
- A `RuntimeTranscriber` that keeps the sound of the phrase, leaves silence out (a warm session sends zeros for hours), runs the model on a thread of its own, gives
  partials while the user speaks, and answers `commit()` with the final text. Quick Close submits the last partial, so partials are needed for it.
- The model hears at most 35 s: a longer turn is cut at a pause.
- Loaded when the session is warmed, not at the press. Unloaded before the process ends: the library aborts otherwise (`engine.rs` of the studio).
- Settings → Speech: state, download and removal of the model. Download with `reqwest`, SHA-256 checked, resumable.
- `transcribe-cpp` needs CMake to build; it is vetted before it is added, and stays out of the helper.

## Decided by the user (2026-12-30)

1. The text is shown while the user speaks.
2. One file, untype studio's.
3. Meetings and "Only my voice" stay with Soniox.

## As built

- `crates/untype-mac/src/local_speech`: `transcriber.rs` (the phrase, the pauses, `commit()`), `mod.rs` (one engine for the process, let go two minutes after the last
  session), `engine.rs`, `language_runs.rs`, `model_files.rs`; `untype_ui_model/local_speech.rs` and Settings → Speech → Model files.
- A phrase is heard again after 0.3 s of new sound, at most a third of the time; it ends at a pause of 0.8 s (endpoint detection) or before 28 s, in the longest pause
  of its second half. Partials lose the final period. A sound without speech gives no words.
- Measured through the whole transcriber, synthetic voices, at the pace of speech: the text comes 80 to 260 ms after the release, also for Greek followed by
  English (`UNTYPE_LOCAL_SPEECH=<wav> cargo test --release -p untype-mac --test local_transcriber_tests real -- --nocapture`).

## Whisper Large v3 Turbo (2026-12-30)

Request: the Whisper that the user runs with whisper.cpp, as a second model on this Mac. It is chosen in Settings → Speech → Model (`whisper-large-v3-turbo`, 100 languages); Cohere stays the default.

- whisper.cpp's own file (1.6 GB) is read by transcribe.cpp: no server. When it is in `~/whisper-models` it is copied from there and checked, not downloaded.
- One engine is loaded at a time. The files that find speech and its language are shared; they go with the last model.
- Whisper writes subtitles' credits for silence and leaves out sentences around a pause. So it gets no audio without speech, it is asked for the times of its sentences, a made-up answer (credits, or a sentence that ends after the audio) is asked for again with a little silence in front, and speech without words is heard again.
- Errors on the same unseen clips: Greek 11.8 % (Cohere 2.7 %), English 6.3 % (4.8 %); the table is in untype studio's `docs/plans/plan-002-whisper.md`.
- After the release of the key the text came in 0.2 to 0.8 s (synthetic voice).
