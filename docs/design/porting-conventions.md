# Porting conventions (Swift `untype-s` → Rust `Untype-2`)

The source of truth is the Swift project at `../untype-s` (Mac scope: `Sources/UntypeCore`,
`Sources/UntypeMac`, `Sources/untype`, `Sources/untype-input-helper`, and their tests under
`Tests/`). `ios/` is out of scope. Never edit anything under `../untype-s`.

The goal is an exact copy: same algorithms, same constants, same strings, same file formats, same
order of side effects. When the Swift code does something that looks odd, port it as it is and add
a `// PORT-NOTE:` comment; do not "improve" it.

## One Swift file → one Rust module

- `Sources/UntypeCore/FooBar.swift` → `crates/untype-core/src/foo_bar.rs`
- `Sources/UntypeMac/FooBar.swift` → `crates/untype-mac/src/foo_bar.rs`
- Each Rust module starts with `//! Port of Sources/<Module>/<File>.swift`.
- Keep the Swift declaration order inside the file, so that the two can be read side by side.
- Names: Swift `camelCase` → Rust `snake_case`; types keep their names (`ResolvedConfig`,
  `UntypeError`). Enum cases become `PascalCase` variants. A Swift `rawValue` string stays exactly
  the same string (`as_str()` / `from_raw()` pair, plus serde `rename` where it is encoded).
- User-visible strings, log lines, event names, JSON keys, error codes and messages are copied
  byte for byte (including Greek text, punctuation, curly quotes and trailing newlines).

## Type mapping

| Swift | Rust |
|---|---|
| `struct` (value type) | `#[derive(Clone, Debug, PartialEq)] struct` |
| `final class` / `actor` with state | `struct` whose state is behind `std::sync::Mutex` (or `tokio::sync::Mutex` when held across `.await`), shared as `Arc<T>` |
| `protocol X: AnyObject` | `trait X: Send + Sync`, used as `Arc<dyn X>` |
| `async throws` function in a protocol | `#[async_trait::async_trait]` method returning `Result<T, UntypeError>` (or the module's own error) |
| `throws` | `Result<T, E>`; `UntypeError` is the shared error (`crates/untype-core/src/untype_error.rs`) |
| `Error` values that are not `UntypeError` | `anyhow::Error` only where the Swift code handles `any Error`; keep `localizedDescription` text reachable |
| `@Sendable` closure | `Arc<dyn Fn(..) + Send + Sync>` |
| `Task { }` / `Task.detached` | `tokio::spawn` |
| `AsyncStream` | `tokio::sync::mpsc` |
| `DispatchQueue` serial queue | a `Mutex`, or a dedicated task that drains a channel when ordering matters |
| `URL` for a file | `std::path::PathBuf`; for the network `url::Url` |
| `Data` | `Vec<u8>` / `bytes::Bytes` |
| `Date` | `jiff::Timestamp` (local calendar work through `jiff::Zoned`); an injected `now` closure stays injected |
| `TimeInterval` | `f64` seconds (keep the unit; do not switch to `Duration` in stored or compared values) |
| `[String: Any]` JSON | `serde_json::Value` |
| `Codable` | `serde::{Serialize, Deserialize}` with explicit `rename` per key |

## Text: where Swift and Rust differ

- `String.count`, `prefix(n)`, `dropFirst(n)`, `Character` loops work on **grapheme clusters**.
  Use `unicode-segmentation` (`graphemes(true)`), never `chars()` or bytes, wherever the Swift code
  counts or indexes characters. `utf16.count` / `NSRange` / `NSString.length` work on UTF-16 code
  units: use `encode_utf16()`.
- `lowercased()` / `uppercased()` are full Unicode mappings: `to_lowercase()` / `to_uppercase()`
  match, except that Swift is locale-independent here too. `folding(options: .diacriticInsensitive)`
  → NFD, drop combining marks (`unicode-normalization`), recompose as the Swift result would be.
- `trimmingCharacters(in: .whitespacesAndNewlines)` trims Unicode whitespace and newlines; check
  that the Rust `trim()` set is the same for the inputs that matter, and write a helper in
  `swift_compat.rs` when it is not (e.g. `.whitespaces` does not include newlines).
- `components(separatedBy:)` keeps empty parts; `split(separator:)` drops them unless
  `omittingEmptySubsequences: false`.
- `NSRegularExpression` is ICU: use the `regex` crate when the pattern is supported with the same
  meaning, `fancy-regex` for look-around and back-references. Copy the pattern text and port the
  options (`caseInsensitive`, `dotMatchesLineSeparators`, `anchorsMatchLines`) explicitly.
- `String(format:)`, number formatting and `Double` → `String` conversion: reproduce the exact
  output (Swift prints `1.0` for a whole `Double`; `"%.2f"` rounds half away from zero like C).
- `sorted()` on strings is by Unicode scalar order; `localizedStandardCompare` and friends are not
  — port those through `swift_compat.rs` helpers and say so in a `PORT-NOTE`.

## JSON written to disk or sent on the wire

Files in `~/.tool-agents/untype/` are shared with the Swift app, and requests to providers are
compared by tests, so the bytes matter.

- Use `untype_core::swift_json` to write JSON wherever the Swift code uses `JSONEncoder` or
  `JSONSerialization`. It reproduces Foundation's output for the option sets the app uses:
  `.sortedKeys`, `.prettyPrinted` (two spaces, `"key" : value`), `.withoutEscapingSlashes` (without
  it `/` is written as `\/`), ISO-8601 dates, and Foundation's number formatting.
- Reading: `serde_json`. A missing optional key and a `null` are the same for `Decodable`
  optionals; a missing required key is an error with the same handling as in Swift.
- Do not use `serde_json::to_string` for anything that reaches a file, a socket or a test
  comparison unless the Swift side has no fixed format there.

## Configuration

No fallbacks beyond those the Swift code has. A missing required setting raises the same error with
the same text. The four-step chain (CLI flag → `<cwd>/.env` → `~/.tool-agents/untype/.env` → shell
environment) is ported as it is.

## Tests

Every test in `Tests/UntypeCoreTests` and `Tests/UntypeMacTests` that covers ported code is ported
with the same name in `snake_case` and the same inputs and expected values. They are the proof of
exactness: a test is never weakened or dropped to make it pass. A test that cannot be ported (it
drives SwiftUI, a live device or a live service) is listed, with the reason, in the port report.

- Unit tests of one module: `#[cfg(test)] mod tests` at the end of the module, or
  `crates/<crate>/tests/<swift_test_file_in_snake_case>.rs` when the Swift test file covers several
  modules.
- Async tests: `#[tokio::test]`.
- Temporary folders: `tempfile::tempdir()`.

## Dependencies

Only crates listed in the workspace `Cargo.toml` `[workspace.dependencies]`. A new crate is added
there first, at its latest stable version, after checking it for advisories (`cargo audit`), and is
recorded in `Issues - Pending Items.md` under "Dependency vetting log".

## Building while others work

Several people work in the workspace at once. Build and test only your own crate and features:
`cargo test -p <crate> --features <yours>`; never `cargo build --workspace` during the port. Do not
edit files outside the ones assigned to you; when you need something from another module that is
not there yet, stop and report it instead of writing a stand-in.

## Observable models (`ObservableObject`, `@Published`, `@MainActor`)

The SwiftUI views observe model classes (`UntypeUIModel`, `MeetingAssistantModel`, `UntypeUpdateModel`,
`VideoTalkModel`, `VideoDigestModel`, `MeetingTranscriptFeed`, …). The models hold behaviour that the
Swift tests cover, so they are ported into `untype-mac` without any GPUI type, and the GPUI views in
the `untype` crate observe them:

- The model is a struct shared as `Arc<Model>`; its `@Published` properties are fields of one
  `State` struct behind a `std::sync::Mutex` (`model.state()` returns a clone or a guard-scoped read;
  setters are methods named after the property).
- Every change of a `@Published` property calls `self.changed()`, which runs the registered
  observers: `model.observe(Arc<dyn Fn() + Send + Sync>) -> ObserverToken` (dropping the token
  removes it). `untype_mac::observable::Observers` implements this once; use it, do not write another.
- `@MainActor` methods are documented `/// Main thread.` Code that Swift hops to the main actor
  (`Task { @MainActor in … }`, `DispatchQueue.main.async`) goes through `untype_mac::main_queue::dispatch_main(closure)`,
  which uses libdispatch's main queue (GPUI runs the same main run loop). In tests, where no main run loop
  turns, models take an injectable `MainHop` (`Arc<dyn Fn(Box<dyn FnOnce() + Send>) + Send + Sync>`) whose
  test version runs the closure at once, as the Swift tests' `@MainActor` test functions do.
- A GPUI view holds the `Arc<Model>` and, in an observer, schedules `cx.notify()` on its entity.
- Timers (`Timer.scheduledTimer`, `DispatchQueue.main.asyncAfter`): `main_queue::dispatch_main_after(seconds, closure)` returning a cancel handle.
