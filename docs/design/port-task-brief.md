# Standing brief for a port task

> **History.** The brief of a finished stage of the port (December 2026). Do not follow it: the Swift sources, the recorders, the
> reference captures and the comparison scripts it names are no longer part of this project.

You are porting part of a Swift macOS app to Rust, exactly. Read this whole brief and
`docs/design/porting-conventions.md` before writing code.

## Where things are
- Swift source of truth (read-only, never edit): a clone of https://github.com/BikS2013-tools-history/untype-s — `Sources/UntypeCore`, `Sources/UntypeMac`; tests in `Tests/UntypeCoreTests`, `Tests/UntypeMacTests` (Swift Testing, `@Test func`).
- Rust workspace: the folder of this repository.
- Scratchpad for throw-away files: `/private/tmp/claude-501/s/411994933016/scratchpad/` (make your own subfolder).

## The foundation that exists — use it, copy its patterns
`crates/untype-core/src` already holds the ported foundation. Before writing, read `untype_error.rs`, `resolved_config.rs`, `transcription_session_types.rs`, `text_refining.rs`, `stream_writer.rs` and skim `swift_json.rs` and `swift_compat.rs`. Patterns:
- `UntypeError { code, message, exit_code }`, one constructor per Swift static (`UntypeError::invalid_configuration("…")`). A function that throws only `UntypeError` returns `Result<T, UntypeError>`; protocol methods and Swift's untyped `throws` return `anyhow::Result`; `error as? UntypeError` is `err.downcast_ref::<UntypeError>()`; `localizedDescription` is `swift_compat::localized_description(&err)`.
- Enums with raw values: `as_str()`, `from_raw()`, `ALL_CASES`. Caseless Swift enums: `pub enum X {}` with associated functions.
- Protocols → traits (`Send + Sync`, `&self`, `#[async_trait]` for async), shared as `Arc<dyn Trait>`. Closures: `Arc<dyn Fn(..) + Send + Sync>`, async ones as in `transcription_session_types.rs` (`AsyncHandler<T>`).
- Default arguments: `new(required…)` plus `with_…` setters. Overloads: `name()` / `name_with(..)`.
- Swift `Int` → `i64`. Clock: `jiff::Timestamp`, injected where Swift injects it. Home folder: `untype_home::untype_home_directory()`.
- Internals that Swift `@testable` tests reach: `#[doc(hidden)] pub`.
- JSON that reaches a file, a socket, an HTTP body or a test comparison: `swift_json::encode(&value, Options::…)` (as `JSONEncoder`) / `swift_json::serialize(&json, Options::…)` (as `JSONSerialization`) with the option set the Swift site uses. Dates: `#[serde(with = "swift_json::iso8601")]`.
- Text: Swift counts grapheme clusters — use the `swift_compat` helpers (`prefix`, trimming sets, folding, comparisons). If you need a helper that is missing, add it at the END of `swift_compat.rs` in one clearly delimited block headed `// --- added for <your group> ---`, verified against real Swift output.

## Proof of exactness
1. Port every Swift test that covers your files — same name in snake_case, same inputs, same expected values. Never weaken or drop a test to make it pass. Put them in `crates/<crate>/tests/<swift_test_file_snake_case>.rs` (if that file already exists with a few tests ported, add to it).
2. Where Swift tests are thin, do what the foundation did: write a small Swift program in the scratchpad that calls the real Swift code (the package builds with `swift build` — do NOT build inside that clone; copy what you need or use a scratch package that depends on it by path with its own `--scratch-path` in the scratchpad), record its outputs for many inputs as a JSON fixture under `crates/<crate>/tests/fixtures/`, and compare the Rust port against the fixture. Do this for every non-trivial pure function and every encoder.
3. Network code: the Swift code has mockable transports (`RealtimeWebSocketClient`, `LLMHTTPClient`, …). Keep the same seams as traits; tests use mocks exactly as the Swift tests do; the live implementations use `tokio-tungstenite` / `reqwest`. The frames and request bodies sent must be byte-identical to Swift's wherever Swift's output is deterministic; headers, URLs, query strings, timeouts and retry counts identical.

## Rules
- Exactness over idiom: same constants, strings byte for byte, same order of checks and side effects. Odd Swift behaviour is ported as it is with a `// PORT-NOTE:` comment.
- One Swift file → one Rust module with the same name in snake_case, same order of declarations, first line `//! Port of Sources/<Module>/<File>.swift`.
- Only crates from the workspace `[workspace.dependencies]`. If you truly need another, stop and report it.
- Edit only the files assigned to you (plus your test files and the delimited block in `swift_compat.rs`). `lib.rs` already declares your modules behind your cargo feature; do not edit `lib.rs` or any `Cargo.toml`.
- The crate must keep compiling WITHOUT your feature at every moment, because others build it at the same time. If you extend a file that is compiled unconditionally, put the new items behind `#[cfg(feature = "<your feature>")]`.
- Build and test only with `cargo test -p <crate> --features <your feature>` (never `--workspace`, never other features unless told). Others run cargo at the same time: "waiting for file lock" is normal, wait. The local disk is nearly full: never set another target directory, never run `cargo build --release`.
- If your files need a type from a Swift file that is not ported yet and not yours, do not write a stand-in: report it. If you cannot compile without it, put the smallest faithful piece in the correctly named module file marked `// PORT-NOTE: partial, rest of the file is ported later`, and say so in the report — but that needs a `lib.rs` line, so report the exact line to add instead of editing `lib.rs`, and gate your use of it so your part still builds... if that is impossible, stop and report.
- No git operations.

## Report (read by the lead who continues the port; precise, no narrative)
1. Table: Swift file → Rust module → Swift lines / Rust lines → tests ported.
2. Public API of your modules that later code will call, where it deviates from a mechanical translation.
3. Every place where Rust behaviour could differ from Swift, and what you did (each `PORT-NOTE`).
4. Swift tests not ported, with the reason; references to modules outside your list.
5. The final `cargo test` summary (passed/failed counts).
