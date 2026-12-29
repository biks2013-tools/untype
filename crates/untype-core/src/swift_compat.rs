//! Helpers that reproduce what the Swift standard library and Foundation do
//! where Rust's own behaviour differs. There is no Swift file behind this
//! module; every function names the Swift API it stands for, and its tests
//! hold outputs captured from Swift 6.4 / Foundation on macOS 27.
//!
//! A helper is added only when a ported file needs it.

use std::cmp::Ordering;
use std::fs;
use std::io;
use std::io::Write as _;
use std::ops::Range;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;
use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation};

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

/// `error.localizedDescription` of an `any Error`.
///
/// Every error type of the port prints, through `Display`, the text Swift's
/// `localizedDescription` gives (`UntypeError` prints its `diagnosticLine`,
/// [`CocoaError`] prints Foundation's sentence), so this is `to_string()`.
pub fn localized_description(error: &anyhow::Error) -> String {
    error.to_string()
}

/// A Foundation file error (`NSCocoaErrorDomain`). `Display` is the
/// `localizedDescription` Foundation gives for the same failure.
///
/// PORT-NOTE: only the failures a file operation commonly meets are mapped
/// (missing file, no permission, already exists, wrong text encoding); any
/// other `errno` gets Foundation's generic sentence for the operation, which
/// is what Foundation prints for most of them as well.
#[derive(Debug, thiserror::Error)]
#[error("{description}")]
pub struct CocoaError {
    pub description: String,
    #[source]
    pub source: Option<io::Error>,
}

impl CocoaError {
    /// A failure Foundation has no sentence of its own for (a write or a
    /// seek on an open file): the system's description of the error.
    pub fn other(error: io::Error) -> Self {
        Self { description: error.to_string(), source: Some(error) }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FileOperation {
    Read,
    AtomicWrite,
    Write,
}

fn last_component(path: &Path) -> String {
    match path.file_name() {
        Some(name) => name.to_string_lossy().into_owned(),
        None => path.to_string_lossy().into_owned(),
    }
}

fn parent_component(path: &Path) -> String {
    match path.parent() {
        Some(parent) => last_component(parent),
        None => String::new(),
    }
}

fn cocoa_error(operation: FileOperation, path: &Path, error: io::Error) -> CocoaError {
    let name = last_component(path);
    let folder = parent_component(path);
    let description = match (operation, error.kind()) {
        (FileOperation::Read, io::ErrorKind::NotFound) => {
            format!("The file “{name}” couldn’t be opened because there is no such file.")
        }
        (FileOperation::Read, io::ErrorKind::PermissionDenied) => {
            format!("The file “{name}” couldn’t be opened because you don’t have permission to view it.")
        }
        (FileOperation::Read, _) => format!("The file “{name}” couldn’t be opened."),
        (FileOperation::AtomicWrite, io::ErrorKind::NotFound) => {
            // Foundation names the file here, not its folder.
            format!("The folder “{name}” doesn’t exist.")
        }
        (FileOperation::Write, io::ErrorKind::NotFound) => format!("The file “{name}” doesn’t exist."),
        (FileOperation::AtomicWrite | FileOperation::Write, io::ErrorKind::PermissionDenied) => {
            format!("You don’t have permission to save the file “{name}” in the folder “{folder}”.")
        }
        (FileOperation::AtomicWrite | FileOperation::Write, io::ErrorKind::AlreadyExists) => format!(
            "The file “{name}” couldn’t be saved in the folder “{folder}” because a file with the same name already exists."
        ),
        (FileOperation::AtomicWrite | FileOperation::Write, _) => {
            format!("The file “{name}” couldn’t be saved in the folder “{folder}”.")
        }
    };
    CocoaError { description, source: Some(error) }
}

// ---------------------------------------------------------------------------
// Characters (grapheme clusters)
// ---------------------------------------------------------------------------

fn is_character_boundary(text: &str, offset: usize) -> bool {
    if offset == 0 || offset == text.len() {
        return true;
    }
    if !text.is_char_boundary(offset) {
        return false;
    }
    GraphemeCursor::new(offset, text.len(), true).is_boundary(text, 0).unwrap_or(false)
}

/// Swift `Character == Character`: canonical equivalence.
fn characters_equal(left: &str, right: &str) -> bool {
    left == right || left.nfd().eq(right.nfd())
}

/// `String.count`.
pub fn count(text: &str) -> usize {
    text.graphemes(true).count()
}

/// `String.first`.
pub fn first(text: &str) -> Option<&str> {
    text.graphemes(true).next()
}

/// `String.last`.
pub fn last(text: &str) -> Option<&str> {
    text.graphemes(true).next_back()
}

/// `String.prefix(n)`.
pub fn prefix(text: &str, n: usize) -> &str {
    match text.grapheme_indices(true).nth(n) {
        Some((offset, _)) => &text[..offset],
        None => text,
    }
}

/// `String.dropFirst(n)`.
pub fn drop_first(text: &str, n: usize) -> &str {
    match text.grapheme_indices(true).nth(n) {
        Some((offset, _)) => &text[offset..],
        None => "",
    }
}

/// `String.suffix(n)`.
pub fn suffix(text: &str, n: usize) -> &str {
    if n == 0 {
        return "";
    }
    match text.grapheme_indices(true).rev().nth(n - 1) {
        Some((offset, _)) => &text[offset..],
        None => text,
    }
}

/// `String.dropLast(n)`.
pub fn drop_last(text: &str, n: usize) -> &str {
    if n == 0 {
        return text;
    }
    match text.grapheme_indices(true).rev().nth(n - 1) {
        Some((offset, _)) => &text[..offset],
        None => "",
    }
}

/// `String.hasPrefix(_:)`: the characters of `prefix` are the first
/// characters of `text`. `"#\u{301}x"` does not have the prefix `"#"`.
pub fn has_prefix(text: &str, prefix: &str) -> bool {
    strip_prefix(text, prefix).is_some()
}

/// `text` without `prefix` when `hasPrefix(prefix)`; stands for
/// `if text.hasPrefix(p) { text.removeFirst(p.count) }`.
pub fn strip_prefix<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let mut rest = text.grapheme_indices(true);
    let mut consumed = 0;
    for wanted in prefix.graphemes(true) {
        let (offset, found) = rest.next()?;
        if !characters_equal(found, wanted) {
            return None;
        }
        consumed = offset + found.len();
    }
    Some(&text[consumed..])
}

/// `String.hasSuffix(_:)`. `"a\r\n"` does not have the suffix `"\n"`.
pub fn has_suffix(text: &str, suffix: &str) -> bool {
    strip_suffix(text, suffix).is_some()
}

/// `text` without `suffix` when `hasSuffix(suffix)`.
pub fn strip_suffix<'a>(text: &'a str, suffix: &str) -> Option<&'a str> {
    let mut rest = text.grapheme_indices(true).rev();
    let mut start = text.len();
    for wanted in suffix.graphemes(true).rev() {
        let (offset, found) = rest.next()?;
        if !characters_equal(found, wanted) {
            return None;
        }
        start = offset;
    }
    Some(&text[..start])
}

/// `String.firstIndex(of: Character)`, as a byte offset.
pub fn first_index_of(text: &str, character: &str) -> Option<usize> {
    text.grapheme_indices(true)
        .find(|(_, found)| characters_equal(found, character))
        .map(|(offset, _)| offset)
}

/// `String.range(of:)`: the first place where the characters of `needle`
/// stand in `text`.
///
/// PORT-NOTE: bytes are compared, on character boundaries. Foundation also
/// matches canonically equivalent spellings (`"é"` against `"e\u{301}"`);
/// that cannot happen for the needles the app uses (ASCII punctuation and
/// `{placeholder}` names).
pub fn range_of(text: &str, needle: &str) -> Option<Range<usize>> {
    if needle.is_empty() {
        return None;
    }
    let mut from = 0;
    while let Some(found) = text[from..].find(needle) {
        let start = from + found;
        let end = start + needle.len();
        if is_character_boundary(text, start) && is_character_boundary(text, end) {
            return Some(start..end);
        }
        from = start + text[start..].chars().next().map_or(1, char::len_utf8);
    }
    None
}

/// `String.contains(_ other: String)`. `"a#\u{301}b"` does not contain `"#"`.
pub fn contains(text: &str, needle: &str) -> bool {
    range_of(text, needle).is_some()
}

/// `Character.isNewline` for the first scalar of a character.
pub fn is_newline_scalar(scalar: char) -> bool {
    matches!(scalar, '\u{0A}'..='\u{0D}' | '\u{85}' | '\u{2028}' | '\u{2029}')
}

/// `Character.isWhitespace` (the Unicode `White_Space` property of its
/// first scalar; the same set as Rust's `char::is_whitespace`).
pub fn is_whitespace_character(character: &str) -> bool {
    character.chars().next().is_some_and(char::is_whitespace)
}

/// `text.split(whereSeparator: \.isNewline)`: the non-empty lines.
/// A newline scalar is always a character of its own (`"\r\n"` is one), so
/// splitting on scalars gives the same pieces.
pub fn split_newlines(text: &str) -> Vec<&str> {
    text.split(is_newline_scalar).filter(|piece| !piece.is_empty()).collect()
}

/// `text.split(separator: Character)` with empty pieces left out.
/// `"a\r\nb"` is not split at `"\n"`, because `"\r\n"` is one character.
pub fn split_character<'a>(text: &'a str, separator: &str) -> Vec<&'a str> {
    let mut pieces = Vec::new();
    let mut start = 0;
    for (offset, character) in text.grapheme_indices(true) {
        if characters_equal(character, separator) {
            if offset > start {
                pieces.push(&text[start..offset]);
            }
            start = offset + character.len();
        }
    }
    if start < text.len() {
        pieces.push(&text[start..]);
    }
    pieces
}

// ---------------------------------------------------------------------------
// Character sets
// ---------------------------------------------------------------------------

/// Membership in `CharacterSet.whitespaces`.
pub fn is_in_whitespaces(scalar: char) -> bool {
    matches!(
        scalar,
        '\u{09}' | '\u{20}' | '\u{A0}' | '\u{1680}' | '\u{2000}'..='\u{200B}' | '\u{202F}' | '\u{205F}' | '\u{3000}'
    )
}

/// Membership in `CharacterSet.whitespacesAndNewlines`. Unlike Rust's
/// `char::is_whitespace` it holds U+200B (zero width space).
pub fn is_in_whitespaces_and_newlines(scalar: char) -> bool {
    is_in_whitespaces(scalar) || matches!(scalar, '\u{0A}'..='\u{0D}' | '\u{85}' | '\u{2028}' | '\u{2029}')
}

/// `trimmingCharacters(in: .whitespaces)`.
pub fn trim_whitespaces(text: &str) -> &str {
    text.trim_matches(is_in_whitespaces)
}

/// `trimmingCharacters(in: .whitespacesAndNewlines)`.
pub fn trim_whitespaces_and_newlines(text: &str) -> &str {
    text.trim_matches(is_in_whitespaces_and_newlines)
}

/// `rangeOfCharacter(from: .whitespacesAndNewlines) != nil`.
pub fn contains_whitespace_or_newline(text: &str) -> bool {
    text.chars().any(is_in_whitespaces_and_newlines)
}

// ---------------------------------------------------------------------------
// Folding, ordering, numbers
// ---------------------------------------------------------------------------

/// Unicode case folding of one scalar, as `.caseInsensitive` folding does it.
///
/// PORT-NOTE: Rust has no case folding table; `lower(upper(lower(c)))` gives
/// the full folding for the scripts the app meets (`ß`→`ss`, `ς`→`σ`,
/// `ﬁ`→`fi`, `ſ`→`s`). `ı` folds to itself. Cherokee, whose folding goes to
/// upper case, comes out in lower case.
fn case_fold(scalar: char, out: &mut String) {
    if scalar == 'ı' {
        out.push(scalar);
        return;
    }
    for lower in scalar.to_lowercase() {
        for upper in lower.to_uppercase() {
            out.extend(upper.to_lowercase());
        }
    }
}

/// Mn and Me marks and the emoji skin tones: what Foundation's folding
/// treats as attached to the character before it. Spacing marks (Mc) are not.
fn is_non_base(scalar: char) -> bool {
    if matches!(scalar, '\u{1F3FB}'..='\u{1F3FF}') {
        return true;
    }
    // unicode-normalization knows the Mark category but not its three
    // parts; a spacing mark has combining class 0 and is not a "default
    // ignorable" extender, which separates it from Mn/Me well enough here.
    is_combining_mark(scalar) && !is_spacing_mark(scalar)
}

/// General category Mc, for the blocks whose marks follow letters.
fn is_spacing_mark(scalar: char) -> bool {
    static SPACING: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"^\p{Mc}$").expect("valid pattern"));
    let mut buffer = [0u8; 4];
    SPACING.is_match(scalar.encode_utf8(&mut buffer))
}

/// `text.folding(options: [.diacriticInsensitive, .caseInsensitive], locale: .current)`.
///
/// Case is folded, then every accent that hangs on a Latin, Greek or
/// Cyrillic letter (or on punctuation) is dropped: `"Τέλος"` → `"τελοσ"`,
/// `"Çà"` → `"ca"`. Marks of other scripts stay (Hebrew points, Arabic
/// vowel signs, Indic and Thai vowels, the kana voicing marks), as does a
/// mark that starts the text.
///
/// PORT-NOTE: the rule was read off Foundation's output, not its source: a
/// non-spacing mark is dropped when it is below U+0510 or the letter it
/// hangs on is. `locale: .current` matters only for Turkish and Azeri
/// casing (`I`/`ı`), which is not reproduced.
pub fn fold_diacritic_case_insensitive(text: &str) -> String {
    let mut folded = String::with_capacity(text.len());
    for scalar in text.chars() {
        case_fold(scalar, &mut folded);
    }
    let mut kept = String::with_capacity(folded.len());
    let mut base: Option<char> = None;
    for scalar in folded.nfd() {
        if is_non_base(scalar) {
            match base {
                Some(before) if (before as u32) < 0x0510 || (scalar as u32) < 0x0510 => continue,
                Some(_) => {}
                None => base = Some(scalar),
            }
            kept.push(scalar);
        } else {
            base = Some(scalar);
            kept.push(scalar);
        }
    }
    kept.nfc().collect()
}

/// Membership in `CharacterSet.alphanumerics` (general categories L, M, N).
///
/// PORT-NOTE: the categories come from the `regex` crate's Unicode tables,
/// Foundation's from the system's; characters added to Unicode between the
/// two versions can differ.
pub fn is_alphanumeric_scalar(scalar: char) -> bool {
    static ALPHANUMERIC: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"^[\p{L}\p{M}\p{N}]$").expect("valid pattern"));
    let mut buffer = [0u8; 4];
    ALPHANUMERIC.is_match(scalar.encode_utf8(&mut buffer))
}

/// `String < String`, the order `sorted()` uses: by Unicode scalar of the
/// NFC form.
pub fn compare_strings(left: &str, right: &str) -> Ordering {
    left.nfc().cmp(right.nfc())
}

/// `Double.description` (`"\(value)"`): the shortest digits that read back
/// as the same value; `1.0`, `0.1`, `1e+16`, `1e-05`, `-0.0`, `nan`, `inf`.
pub fn double_description(value: f64) -> String {
    if value.is_nan() {
        return "nan".to_string();
    }
    let sign = if value.is_sign_negative() { "-" } else { "" };
    if value.is_infinite() {
        return format!("{sign}inf");
    }
    if value == 0.0 {
        return format!("{sign}0.0");
    }
    let magnitude = value.abs();
    let scientific = format!("{magnitude:e}");
    let (mantissa, exponent) = scientific.split_once('e').expect("exponent form");
    let exponent: i32 = exponent.parse().expect("exponent");
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();

    if exponent < -4 || magnitude > 9_007_199_254_740_992.0 {
        let mut out = String::from(sign);
        out.push_str(&digits[..1]);
        if digits.len() > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        out.push('e');
        out.push(if exponent < 0 { '-' } else { '+' });
        out.push_str(&format!("{:02}", exponent.abs()));
        return out;
    }
    let mut out = String::from(sign);
    if exponent < 0 {
        out.push_str("0.");
        out.push_str(&"0".repeat((-exponent - 1) as usize));
        out.push_str(&digits);
        return out;
    }
    let whole = exponent as usize + 1;
    if digits.len() <= whole {
        out.push_str(&digits);
        out.push_str(&"0".repeat(whole - digits.len()));
        out.push_str(".0");
    } else {
        out.push_str(&digits[..whole]);
        out.push('.');
        out.push_str(&digits[whole..]);
    }
    out
}

// ---------------------------------------------------------------------------
// Paths (`URL` used for files)
// ---------------------------------------------------------------------------

/// `url.path` as a `String`.
pub fn path_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn strip_trailing_slashes(mut path: String) -> String {
    while path.len() > 1 && path.ends_with('/') {
        path.pop();
    }
    path
}

/// `url.appendingPathComponent(component)` followed by `.path`.
///
/// `PathBuf::join` is not the same: it replaces the base when the component
/// is absolute, while Foundation appends (`"/home"` + `"/abs"` is
/// `"/home/abs"`). An empty component leaves the base as it is; trailing
/// slashes are not part of `.path`.
pub fn appending_path_component(base: &Path, component: &str) -> PathBuf {
    let mut path = path_string(base);
    if component.is_empty() {
        return PathBuf::from(strip_trailing_slashes(path));
    }
    if !path.ends_with('/') && !component.starts_with('/') {
        path.push('/');
    } else if path.ends_with('/') && component.starts_with('/') {
        path.pop();
    }
    path.push_str(component);
    // A file URL holds its path decomposed (see `file_system_representation`).
    PathBuf::from(file_system_representation(&strip_trailing_slashes(path)))
}

/// `url.deletingLastPathComponent()`; `/` stays `/`.
pub fn deleting_last_path_component(path: &Path) -> PathBuf {
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        Some(_) => PathBuf::from("."),
        None => path.to_path_buf(),
    }
}

/// RFC 3986 "remove dot segments", which Foundation applies to a relative
/// file path once it stands behind the current directory.
fn remove_dot_segments(path: &str) -> String {
    let mut output: Vec<&str> = Vec::new();
    let segments: Vec<&str> = path.split('/').collect();
    let last = segments.len() - 1;
    for (index, segment) in segments.iter().enumerate().skip(1) {
        match *segment {
            "." => {
                if index == last {
                    output.push("");
                }
            }
            ".." => {
                output.pop();
                if index == last {
                    output.push("");
                }
            }
            other => output.push(other),
        }
    }
    let mut result = String::from("/");
    result.push_str(&output.join("/"));
    result
}

/// `URL(fileURLWithPath: path).path` against the given current directory.
///
/// An absolute path is kept as written, less its trailing slashes
/// (`"/a/../b/"` → `"/a/../b"`). A relative one is put behind the current
/// directory and its `.` and `..` parts are resolved (`"a/../b"` →
/// `"<cwd>/b"`); a doubled slash stays.
pub fn file_url_path_in(path: &str, current_directory: &Path) -> String {
    if path.starts_with('/') {
        return file_system_representation(&strip_trailing_slashes(path.to_string()));
    }
    let mut joined = strip_trailing_slashes(path_string(current_directory));
    if !joined.ends_with('/') {
        joined.push('/');
    }
    joined.push_str(path);
    file_system_representation(&strip_trailing_slashes(remove_dot_segments(&joined)))
}

/// `URL(fileURLWithPath: path).path`, relative to the process's current
/// directory as Foundation does.
pub fn file_url_path(path: &str) -> String {
    let current = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
    file_url_path_in(path, &current)
}

// ---------------------------------------------------------------------------
// Files (`FileManager`, `String(contentsOf:)`, `write(to:atomically:)`)
// ---------------------------------------------------------------------------

/// `FileManager.default.fileExists(atPath:)`: follows symbolic links, so a
/// dangling link does not exist.
pub fn file_exists(path: &Path) -> bool {
    path.exists()
}

/// `String(contentsOf: url, encoding: .utf8)`. A leading byte order mark is
/// not part of the string, as in Foundation.
pub fn read_string(path: &Path) -> Result<String, CocoaError> {
    let bytes = fs::read(path).map_err(|error| cocoa_error(FileOperation::Read, path, error))?;
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    match std::str::from_utf8(bytes) {
        Ok(text) => Ok(text.to_string()),
        Err(_) => Err(CocoaError {
            description: "The file couldn’t be opened because it isn’t in the correct format.".to_string(),
            source: None,
        }),
    }
}

static ATOMIC_WRITE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// `data.write(to: url, options: .atomic)`: the bytes go to a new file
/// beside the target, which then takes the target's place. A new file gets
/// the default mode (0644 under the usual umask); an existing file keeps its
/// mode. A symbolic link at the path is replaced by a regular file.
///
/// PORT-NOTE: the name of the temporary file differs from Foundation's; it
/// is never left behind.
pub fn write_atomically(path: &Path, contents: &[u8]) -> Result<(), CocoaError> {
    let failed = |error: io::Error| cocoa_error(FileOperation::AtomicWrite, path, error);
    let directory = deleting_last_path_component(path);
    let serial = ATOMIC_WRITE_COUNTER.fetch_add(1, AtomicOrdering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.subsec_nanos())
        .unwrap_or(0);
    let temporary = directory.join(format!(
        ".{}.untype-tmp-{}-{}-{}",
        last_component(path),
        std::process::id(),
        serial,
        nanos
    ));
    let existing_mode = fs::metadata(path).ok().map(|metadata| metadata.permissions().mode() & 0o7777);
    let written = (|| -> io::Result<()> {
        let mut file = fs::OpenOptions::new().write(true).create_new(true).mode(0o666).open(&temporary)?;
        file.write_all(contents)?;
        if let Some(mode) = existing_mode {
            fs::set_permissions(&temporary, fs::Permissions::from_mode(mode))?;
        }
        // Foundation calls fsync(2) here. `File::sync_all` would ask the disk
        // for a full flush (F_FULLFSYNC on macOS), which Foundation does not.
        // SAFETY: the descriptor is open for the life of `file`.
        unsafe { libc::fsync(std::os::fd::AsRawFd::as_raw_fd(&file)) };
        fs::rename(&temporary, path)
    })();
    if let Err(error) = written {
        let _ = fs::remove_file(&temporary);
        return Err(failed(error));
    }
    Ok(())
}

/// `string.write(to: url, atomically: true, encoding: .utf8)`.
pub fn write_string_atomically(path: &Path, contents: &str) -> Result<(), CocoaError> {
    write_atomically(path, contents.as_bytes())
}

/// `FileManager.default.createDirectory(at:withIntermediateDirectories:attributes:)`
/// with `attributes` either nil or `[.posixPermissions: mode]`.
///
/// Without intermediates an existing folder is an error. With them an
/// existing folder is fine, and every folder that had to be made gets the
/// mode. Without a mode the folder is 0755 under the usual umask.
pub fn create_directory(
    path: &Path,
    with_intermediate_directories: bool,
    posix_permissions: Option<u32>,
) -> Result<(), CocoaError> {
    if !with_intermediate_directories {
        fs::create_dir(path).map_err(|error| cocoa_error(FileOperation::Write, path, error))?;
        if let Some(mode) = posix_permissions {
            set_posix_permissions(path, mode)?;
        }
        return Ok(());
    }
    let mut missing: Vec<PathBuf> = Vec::new();
    let mut cursor = path.to_path_buf();
    loop {
        match fs::metadata(&cursor) {
            Ok(metadata) if metadata.is_dir() => break,
            Ok(_) => {
                let error = if cursor == path {
                    io::Error::from(io::ErrorKind::AlreadyExists)
                } else {
                    io::Error::from(io::ErrorKind::NotADirectory)
                };
                return Err(cocoa_error(FileOperation::Write, &cursor, error));
            }
            Err(_) => {
                missing.push(cursor.clone());
                match cursor.parent() {
                    Some(parent) if !parent.as_os_str().is_empty() => cursor = parent.to_path_buf(),
                    _ => break,
                }
            }
        }
    }
    for folder in missing.iter().rev() {
        match fs::create_dir(folder) {
            Ok(()) => {
                if let Some(mode) = posix_permissions {
                    set_posix_permissions(folder, mode)?;
                }
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists && folder.is_dir() => {}
            Err(error) => return Err(cocoa_error(FileOperation::Write, folder, error)),
        }
    }
    Ok(())
}

/// `FileManager.default.setAttributes([.posixPermissions: mode], ofItemAtPath:)`.
pub fn set_posix_permissions(path: &Path, mode: u32) -> Result<(), CocoaError> {
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
        .map_err(|error| cocoa_error(FileOperation::Write, path, error))
}

/// `FileManager.default.createFile(atPath:contents:attributes:)` with
/// `attributes` either nil or `[.posixPermissions: mode]`: makes the file,
/// or replaces its contents, and says whether that worked.
pub fn create_file(path: &Path, contents: &[u8], posix_permissions: Option<u32>) -> bool {
    let made = (|| -> io::Result<()> {
        let mut file = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o666).open(path)?;
        file.write_all(contents)?;
        if let Some(mode) = posix_permissions {
            fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
        }
        Ok(())
    })();
    made.is_ok()
}

/// `FileHandle(forWritingTo: url)`: opens an existing file for writing, at
/// its start, without truncating it.
pub fn open_for_writing(path: &Path) -> Result<fs::File, CocoaError> {
    fs::OpenOptions::new()
        .write(true)
        .open(path)
        .map_err(|error| cocoa_error(FileOperation::Write, path, error))
}

/// `FileManager.default.moveItem(at:to:)`: fails when the target exists.
/// The error sentences are Foundation's, which name the item moved and the
/// folder it was to go to.
pub fn move_item(from: &Path, to: &Path) -> Result<(), CocoaError> {
    let name = last_component(from);
    let target_folder = parent_component(to);
    if fs::symlink_metadata(to).is_ok() {
        return Err(CocoaError {
            description: format!(
                "“{name}” couldn’t be moved to “{target_folder}” because an item with the same name already exists."
            ),
            source: Some(io::Error::from(io::ErrorKind::AlreadyExists)),
        });
    }
    fs::rename(from, to).map_err(|error| {
        let description = match error.kind() {
            io::ErrorKind::NotFound => format!(
                "“{name}” couldn’t be moved to “{target_folder}” because either the former doesn’t exist, or the folder containing the latter doesn’t exist."
            ),
            io::ErrorKind::PermissionDenied => {
                format!("“{name}” couldn’t be moved because you don’t have permission to access “{target_folder}”.")
            }
            _ => format!("“{name}” couldn’t be moved to “{target_folder}”."),
        };
        CocoaError { description, source: Some(error) }
    })
}

/// `(attributesOfItem(atPath:)[.modificationDate] as? Date)?.timeIntervalSinceReferenceDate`:
/// seconds since 2001-01-01 as Foundation computes them from the file's
/// modification time. The link itself is read, not its target.
pub fn modification_time_since_reference_date(metadata: &fs::Metadata) -> f64 {
    use std::os::unix::fs::MetadataExt;
    (metadata.mtime() - 978_307_200) as f64 + metadata.mtime_nsec() as f64 / 1e9
}

// ---------------------------------------------------------------------------
// Dates
// ---------------------------------------------------------------------------

fn civil_utc(second: i64) -> jiff::civil::DateTime {
    let timestamp = jiff::Timestamp::from_second(second).unwrap_or(jiff::Timestamp::UNIX_EPOCH);
    timestamp.to_zoned_datetime(jiff::tz::TimeZone::UTC).datetime()
}

/// `ISO8601DateFormatter` with `[.withInternetDateTime]`, which is also
/// what `JSONEncoder.dateEncodingStrategy = .iso8601` writes: UTC, whole
/// seconds, the fraction cut off (`2026-12-26T16:00:00Z`).
///
/// PORT-NOTE: Foundation counts dates before 15 October 1582 in the Julian
/// calendar; this prints them in the Gregorian one.
pub fn iso8601_internet_date_time(date: jiff::Timestamp) -> String {
    let second = date.as_nanosecond().div_euclid(1_000_000_000) as i64;
    let civil = civil_utc(second);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        civil.year(),
        civil.month(),
        civil.day(),
        civil.hour(),
        civil.minute(),
        civil.second()
    )
}

/// `ISO8601DateFormatter` with `[.withInternetDateTime, .withFractionalSeconds]`:
/// UTC with milliseconds, rounded to the nearest one
/// (`2026-12-26T16:00:00.123Z`).
///
/// A Swift `Date` is a `Double` of seconds since 2001, and Foundation rounds
/// that value: `floor((secondsSince2001 + 978307200) * 1000 + 0.5)` in
/// `f64` fits every sample recorded from Swift, so the same arithmetic is
/// done here.
pub fn iso8601_internet_date_time_fractional(date: jiff::Timestamp) -> String {
    let seconds_since_2001 = date.as_nanosecond() as f64 / 1e9 - 978_307_200.0;
    let millisecond = ((seconds_since_2001 + 978_307_200.0) * 1000.0 + 0.5).floor() as i128;
    let second = millisecond.div_euclid(1_000) as i64;
    let fraction = millisecond.rem_euclid(1_000);
    let civil = civil_utc(second);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        civil.year(),
        civil.month(),
        civil.day(),
        civil.hour(),
        civil.minute(),
        civil.second(),
        fraction
    )
}

// ---------------------------------------------------------------------------
// The system
// ---------------------------------------------------------------------------

/// `OperatingSystemVersion`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OperatingSystemVersion {
    pub major_version: i64,
    pub minor_version: i64,
    pub patch_version: i64,
}

impl OperatingSystemVersion {
    pub fn new(major_version: i64, minor_version: i64, patch_version: i64) -> Self {
        Self { major_version, minor_version, patch_version }
    }
}

/// `ProcessInfo.processInfo.operatingSystemVersion`, read from
/// `kern.osproductversion`. All zero when the system does not say.
pub fn operating_system_version() -> OperatingSystemVersion {
    let text = os_product_version().unwrap_or_default();
    let mut parts = text.trim().split('.').map(|part| part.parse::<i64>().unwrap_or(0));
    OperatingSystemVersion {
        major_version: parts.next().unwrap_or(0),
        minor_version: parts.next().unwrap_or(0),
        patch_version: parts.next().unwrap_or(0),
    }
}

#[cfg(target_os = "macos")]
fn os_product_version() -> Option<String> {
    let name = c"kern.osproductversion";
    let mut buffer = [0u8; 64];
    let mut length = buffer.len();
    // SAFETY: `buffer` is valid for `length` bytes and `name` is a C string.
    let status = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            buffer.as_mut_ptr().cast(),
            &mut length,
            std::ptr::null_mut(),
            0,
        )
    };
    if status != 0 {
        return None;
    }
    let bytes = &buffer[..length.min(buffer.len())];
    let end = bytes.iter().position(|byte| *byte == 0).unwrap_or(bytes.len());
    Some(String::from_utf8_lossy(&bytes[..end]).into_owned())
}

#[cfg(not(target_os = "macos"))]
fn os_product_version() -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    // Every expected value below was printed by Swift 6.4 on macOS 27.

    #[test]
    fn characters_are_grapheme_clusters() {
        assert_eq!(count("a\r\nb"), 3);
        assert_eq!(count("e\u{301}"), 1);
        assert_eq!(prefix("e\u{301}xyz", 2), "e\u{301}x");
        assert_eq!(drop_first("e\u{301}xyz", 2), "yz");
        assert_eq!(drop_first("ab", 5), "");
        assert_eq!(suffix("xyze\u{301}", 2), "ze\u{301}");
        assert_eq!(drop_last("xyze\u{301}", 1), "xyz");
        assert_eq!(drop_last("ab", 0), "ab");
        assert_eq!(first("e\u{301}x"), Some("e\u{301}"));
        assert_eq!(last("xe\u{301}"), Some("e\u{301}"));
    }

    #[test]
    fn prefix_and_suffix_tests_compare_characters() {
        // "#\u{301}x".hasPrefix("#") == false, "export \u{301}X".hasPrefix("export ") == false
        assert!(!has_prefix("#\u{301}x", "#"));
        assert!(!has_prefix("export \u{301}X", "export "));
        // "\u{e9}x".hasPrefix("e\u{301}") == true
        assert!(has_prefix("\u{e9}x", "e\u{301}"));
        assert_eq!(strip_prefix("export KEY=1", "export "), Some("KEY=1"));
        // "x=\u{301}".hasSuffix("=") == false, "a\r\n".hasSuffix("\n") == false
        assert!(!has_suffix("x=\u{301}", "="));
        assert!(!has_suffix("a\r\n", "\n"));
        assert!(has_suffix("a\n", "\n"));
        assert_eq!(strip_suffix("\"v\"", "\""), Some("\"v"));
    }

    #[test]
    fn searches_respect_character_boundaries() {
        // "a#\u{301}b".contains("#") == false
        assert!(!contains("a#\u{301}b", "#"));
        assert!(contains("a#b", "#"));
        assert!(!contains("x{text}\u{301}", "{text}"));
        assert!(contains("{text}", "{text}"));
        // "x #\u{301}".range(of: " #") == nil, "x \u{301}#" == nil, "x #y" != nil
        assert_eq!(range_of("x #\u{301}", " #"), None);
        assert_eq!(range_of("x \u{301}#", " #"), None);
        assert_eq!(range_of("x #y", " #"), Some(1..3));
        // "a=\u{338}b=c".firstIndex(of: "=") is the fourth character
        assert_eq!(first_index_of("a=\u{338}b=c", "="), Some(5));
        assert_eq!(first_index_of("abc", "="), None);
    }

    #[test]
    fn newline_splitting_matches_is_newline() {
        assert_eq!(
            split_newlines("a\r\nb\n\nc\u{2028}d\u{85}e\u{0B}f\u{0C}g\rh"),
            vec!["a", "b", "c", "d", "e", "f", "g", "h"]
        );
        // "a\r\nb\nc".split(separator: "\n") == ["a\r\nb", "c"]
        assert_eq!(split_character("a\r\nb\nc", "\n"), vec!["a\r\nb", "c"]);
        assert_eq!(split_character("\n\na\n\nb\n", "\n"), vec!["a", "b"]);
    }

    #[test]
    fn character_sets_match_foundation() {
        let whitespaces: Vec<u32> = (0..=0x10FFFFu32)
            .filter(|value| char::from_u32(*value).is_some_and(is_in_whitespaces))
            .collect();
        let mut expected: Vec<u32> = vec![0x09, 0x20, 0xA0, 0x1680];
        expected.extend(0x2000..=0x200B);
        expected.extend([0x202F, 0x205F, 0x3000]);
        assert_eq!(whitespaces, expected);

        let both: Vec<u32> = (0..=0x10FFFFu32)
            .filter(|value| char::from_u32(*value).is_some_and(is_in_whitespaces_and_newlines))
            .collect();
        let mut expected: Vec<u32> = (0x09..=0x0D).collect();
        expected.extend([0x20, 0x85, 0xA0, 0x1680]);
        expected.extend(0x2000..=0x200B);
        expected.extend([0x2028, 0x2029, 0x202F, 0x205F, 0x3000]);
        assert_eq!(both, expected);

        assert_eq!(trim_whitespaces(" \t\u{200B}x \n"), "x \n");
        assert_eq!(trim_whitespaces_and_newlines(" \t\u{200B}x \r\n"), "x");
        assert!(contains_whitespace_or_newline("a\u{2028}b"));
        assert!(!contains_whitespace_or_newline("ab"));
    }

    fn hex(text: &str) -> String {
        text.bytes().map(|byte| format!("{byte:02x}")).collect()
    }

    fn unhex(text: &str) -> String {
        let bytes: Vec<u8> = (0..text.len())
            .step_by(2)
            .map(|index| u8::from_str_radix(&text[index..index + 2], 16).unwrap())
            .collect();
        String::from_utf8(bytes).unwrap()
    }

    #[test]
    fn folding_matches_foundation() {
        // input (UTF-8, hex) -> s.folding(options: [.diacriticInsensitive, .caseInsensitive], locale: .current)
        let cases = [
            ("cea4ceadcebbcebfcf822c202020ce95cebdcf84cebfcebbceaecf8221", "cf84ceb5cebbcebfcf832c202020ceb5cebdcf84cebfcebbceb7cf8321"),
            ("cea4ce95ce9bce9fcea320ce95ce9dcea4ce9fce9bce97cea32e", "cf84ceb5cebbcebfcf8320ceb5cebdcf84cebfcebbceb7cf832e"),
            ("c387612076613f20c3966c20c384524745522073747261c39f6520e1ba9e", "63612076613f206f6c2061726765722073747261737365207373"),
            ("c4b07374616e62756c20c4b1c49e", "697374616e62756c20c4b167"),
            ("efac816e616c20efac826f7720efac8320efac8620c5bf20c58920c2b5", "66696e616c20666c6f7720666669207374207320cabc6e20cebc"),
            ("ce95cebbcebbceb7cebdceb9cebaceac3a20ceacceadceaeceafcf8ccf8dcf8e20cf8ace9020cf8bceb020ce86ce88ce89ce8ace8cce8ece8f", "ceb5cebbcebbceb7cebdceb9cebaceb13a20ceb1ceb5ceb7ceb9cebfcf85cf8920ceb9ceb920cf85cf8520ceb1ceb5ceb7ceb9cebfcf85cf89"),
            ("d09fd180d0b8d0b2d0b5d18220d081d0b620d0b9", "d0bfd180d0b8d0b2d0b5d18220d0b5d0b620d0b8"),
            ("6e61c3af766520636166c3a92072c3a973756dc3a920c3856e67737472c3b66d20c385", "6e61697665206361666520726573756d6520616e677374726f6d2061"),
            ("e697a5e69cace8aa9e20e3818c20e381b120e382ac", "e697a5e69cace8aa9e20e3818c20e381b120e382ac"),
            ("ed959ceab5adec96b4", "ed959ceab5adec96b4"),
            ("c490c3a0204ee1bab56e67207068e1bb9f", "c49161206e616e672070686f"),
            ("61cc81cc8862", "6162"),
            ("c78520c78620c78420c7b0", "c78620c78620c786206a"),
            ("cea3ceafcf83cf85cf86cebfcf8220cea3ce9fcea6ce8ccea3", "cf83ceb9cf83cf85cf86cebfcf8320cf83cebfcf86cebfcf83"),
            ("cea96d65676120cea9204b20c385", "cf896d65676120cf89206b2061"),
            ("78c2b22b79c2b33dc2bd20e291a0", "78c2b22b79c2b33dc2bd20e291a0"),
            ("d7a9d6b8d781d79cd795d6b9d79d", "d7a9d6b8d781d79cd795d6b9d79d"),
            ("d985d98ed8b1d992d8add98ed8a8d98bd8a7", "d985d98ed8b1d992d8add98ed8a8d98bd8a7"),
            ("e0a4a8e0a4aee0a4b8e0a58de0a4a4e0a587", "e0a4a8e0a4aee0a4b8e0a58de0a4a4e0a587"),
            ("e0b984e0b897e0b8a220e0b8a0e0b8b2e0b8a9e0b8b2", "e0b984e0b897e0b8a220e0b8a0e0b8b2e0b8a9e0b8b2"),
        ];
        for (input, expected) in cases {
            assert_eq!(hex(&fold_diacritic_case_insensitive(&unhex(input))), expected, "{}", unhex(input));
        }
        // A mark at the start stays; after any character below U+0510 it goes.
        let scalars = [
            ("\u{301}", "\u{301}"),
            ("-\u{301}-", "--"),
            ("\u{93E}", "\u{93E}"),
            ("-\u{93E}", "-\u{93E}"),
            ("\u{301}\u{301}", "\u{301}"),
            ("-\u{20DD}", "-"),
            ("!\u{5B0}", "!"),
            ("-\u{64B}", "-"),
            ("\u{1F642}\u{301}", "\u{1F642}"),
            ("\u{301}-", "\u{301}-"),
            ("\u{93E}\u{301}", "\u{93E}"),
            ("-\u{1F3FB}", "-"),
            ("\u{200D}\u{301}", "\u{200D}"),
            ("-\u{3099}", "-"),
            ("-\u{94D}", "-"),
            ("-\u{E31}", "-"),
            ("-\u{488}", "-"),
            ("-\u{903}", "-\u{903}"),
            ("\u{640}\u{64B}", "\u{640}\u{64B}"),
            ("\u{F8}\u{111}\u{142}", "\u{F8}\u{111}\u{142}"),
        ];
        for (input, expected) in scalars {
            assert_eq!(fold_diacritic_case_insensitive(input), expected, "{input:?}");
        }
    }

    #[test]
    fn alphanumerics_are_letters_marks_and_numbers() {
        for scalar in ['a', 'Ω', 'й', '9', '٣', '²', '½', '①', '\u{301}', '\u{93E}', '한'] {
            assert!(is_alphanumeric_scalar(scalar), "{scalar:?}");
        }
        for scalar in ['-', ' ', '!', '_', '\u{1F642}', '\u{200D}', '\n'] {
            assert!(!is_alphanumeric_scalar(scalar), "{scalar:?}");
        }
    }

    #[test]
    fn strings_sort_as_swift_sorts_them() {
        let mut keys = vec!["b", "B", "a", "_", "é", "e\u{301}z", "f", "10", "9"];
        keys.sort_by(|left, right| compare_strings(left, right));
        assert_eq!(keys, vec!["10", "9", "B", "_", "a", "b", "f", "é", "e\u{301}z"]);
    }

    #[test]
    fn double_description_matches_swift() {
        let cases: [(f64, &str); 27] = [
            (1.0, "1.0"),
            (0.1, "0.1"),
            (1e21, "1e+21"),
            (-0.0, "-0.0"),
            (0.0, "0.0"),
            (1.5, "1.5"),
            (100.0, "100.0"),
            (1e15, "1000000000000000.0"),
            (1e16, "1e+16"),
            (9007199254740991.0, "9007199254740991.0"),
            (9007199254740992.0, "9007199254740992.0"),
            (9007199254740994.0, "9.007199254740994e+15"),
            (18014398509481984.0, "1.8014398509481984e+16"),
            (123456789012345680.0, "1.2345678901234568e+17"),
            (0.0001, "0.0001"),
            (0.00009999, "9.999e-05"),
            (0.00001, "1e-05"),
            (1.23e-7, "1.23e-07"),
            (std::f64::consts::PI, "3.141592653589793"),
            (1e100, "1e+100"),
            (5e-324, "5e-324"),
            (f64::MAX, "1.7976931348623157e+308"),
            (-2.5, "-2.5"),
            (0.1 + 0.2, "0.30000000000000004"),
            (788918400.123456, "788918400.123456"),
            (12345678901234567890.0, "1.2345678901234567e+19"),
            (0.001234, "0.001234"),
        ];
        for (value, expected) in cases {
            assert_eq!(double_description(value), expected);
        }
        assert_eq!(double_description(f64::INFINITY), "inf");
        assert_eq!(double_description(f64::NEG_INFINITY), "-inf");
        assert_eq!(double_description(f64::NAN), "nan");
    }

    #[test]
    fn appending_a_path_component_matches_url() {
        let base = Path::new("/tmp/home");
        let cases = [
            ("/abs", "/tmp/home/abs"),
            ("a/b", "/tmp/home/a/b"),
            ("a//b", "/tmp/home/a//b"),
            ("", "/tmp/home"),
            ("x/", "/tmp/home/x"),
            ("../y", "/tmp/home/../y"),
            (".", "/tmp/home/."),
            ("a b", "/tmp/home/a b"),
            ("/", "/tmp/home"),
            ("//abs", "/tmp/home//abs"),
            ("a//", "/tmp/home/a"),
            ("/a/", "/tmp/home/a"),
            ("~", "/tmp/home/~"),
            ("a/./b", "/tmp/home/a/./b"),
        ];
        for (component, expected) in cases {
            assert_eq!(appending_path_component(base, component), PathBuf::from(expected), "{component:?}");
        }
        assert_eq!(appending_path_component(Path::new("/tmp/home/"), ".env"), PathBuf::from("/tmp/home/.env"));
        assert_eq!(appending_path_component(Path::new("/"), ".tool-agents"), PathBuf::from("/.tool-agents"));
    }

    #[test]
    fn file_url_paths_match_url() {
        let cwd = Path::new("/private/tmp/s/scratchpad");
        let cases = [
            ("rel/x", "/private/tmp/s/scratchpad/rel/x"),
            ("./x", "/private/tmp/s/scratchpad/x"),
            ("a/../b", "/private/tmp/s/scratchpad/b"),
            ("a//b", "/private/tmp/s/scratchpad/a//b"),
            ("/abs/x/", "/abs/x"),
            ("/abs//x", "/abs//x"),
            ("/abs/./x", "/abs/./x"),
            ("/abs/../x", "/abs/../x"),
            ("~x", "/private/tmp/s/scratchpad/~x"),
            ("/", "/"),
            ("x/", "/private/tmp/s/scratchpad/x"),
            ("../x", "/private/tmp/s/x"),
            ("a/./b", "/private/tmp/s/scratchpad/a/b"),
            ("a/b/..", "/private/tmp/s/scratchpad/a"),
            (".", "/private/tmp/s/scratchpad"),
            ("..", "/private/tmp/s"),
            ("a/..", "/private/tmp/s/scratchpad"),
            ("../../../../../../../../../../../../x", "/x"),
            ("a//../b", "/private/tmp/s/scratchpad/a/b"),
            ("a/b/../../c", "/private/tmp/s/scratchpad/c"),
            ("./", "/private/tmp/s/scratchpad"),
            ("a/.", "/private/tmp/s/scratchpad/a"),
            ("", "/private/tmp/s/scratchpad"),
            (" ", "/private/tmp/s/scratchpad/ "),
            ("./../x", "/private/tmp/s/x"),
            ("a/../../x", "/private/tmp/s/x"),
            ("..//x", "/private/tmp/s//x"),
            ("a/..b", "/private/tmp/s/scratchpad/a/..b"),
            (".hidden", "/private/tmp/s/scratchpad/.hidden"),
            ("a/.../b", "/private/tmp/s/scratchpad/a/.../b"),
            ("/abs/x//", "/abs/x"),
            ("//abs", "//abs"),
        ];
        for (path, expected) in cases {
            assert_eq!(file_url_path_in(path, cwd), expected, "{path:?}");
        }
        assert_eq!(deleting_last_path_component(Path::new("/a/b/c.txt")), PathBuf::from("/a/b"));
        assert_eq!(deleting_last_path_component(Path::new("/a")), PathBuf::from("/"));
        assert_eq!(deleting_last_path_component(Path::new("/")), PathBuf::from("/"));
    }

    fn mode(path: &Path) -> u32 {
        fs::symlink_metadata(path).unwrap().permissions().mode() & 0o7777
    }

    #[test]
    fn file_helpers_match_foundation() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();

        // A new file gets the default mode; a rewritten one keeps its own.
        let file = dir.join("new.txt");
        write_string_atomically(&file, "x").unwrap();
        assert_eq!(mode(&file), 0o644);
        set_posix_permissions(&file, 0o600).unwrap();
        write_string_atomically(&file, "y").unwrap();
        assert_eq!(mode(&file), 0o600);
        assert_eq!(read_string(&file).unwrap(), "y");
        assert_eq!(fs::read_dir(dir).unwrap().count(), 1, "no temporary file is left");

        // An atomic write replaces a symbolic link; its target is untouched.
        let target = dir.join("target.txt");
        write_string_atomically(&target, "target").unwrap();
        let link = dir.join("link.txt");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        write_string_atomically(&link, "via link").unwrap();
        assert!(!fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        assert_eq!(read_string(&target).unwrap(), "target");

        // The byte order mark is dropped, a NUL is kept.
        fs::write(dir.join("bom.txt"), [0xEF, 0xBB, 0xBF, 0x41, 0x3D, 0x31]).unwrap();
        assert_eq!(read_string(&dir.join("bom.txt")).unwrap(), "A=1");
        fs::write(dir.join("nul.txt"), [0x41, 0x00, 0x42]).unwrap();
        assert_eq!(read_string(&dir.join("nul.txt")).unwrap(), "A\0B");

        // Folders.
        create_directory(&dir.join("p1/p2/p3"), true, Some(0o700)).unwrap();
        assert_eq!(mode(&dir.join("p1")), 0o700);
        assert_eq!(mode(&dir.join("p1/p2")), 0o700);
        assert_eq!(mode(&dir.join("p1/p2/p3")), 0o700);
        create_directory(&dir.join("p1/p2/p3"), true, Some(0o700)).unwrap();
        create_directory(&dir.join("q1"), false, None).unwrap();
        assert_eq!(mode(&dir.join("q1")), 0o755);

        // Files.
        assert!(create_file(&dir.join("cf.txt"), b"", Some(0o600)));
        assert_eq!(mode(&dir.join("cf.txt")), 0o600);
        assert!(create_file(&dir.join("cf2.txt"), b"", None));
        assert_eq!(mode(&dir.join("cf2.txt")), 0o644);
        fs::write(dir.join("cf2.txt"), "old").unwrap();
        assert!(create_file(&dir.join("cf2.txt"), b"", None));
        assert_eq!(fs::read(dir.join("cf2.txt")).unwrap().len(), 0);
        assert!(!create_file(&dir.join("nodir/x"), b"", None));

        std::os::unix::fs::symlink("/nonexistent/zzz", dir.join("dangling")).unwrap();
        assert!(!file_exists(&dir.join("dangling")));
    }

    #[test]
    fn file_errors_read_as_foundation_writes_them() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("fsx");
        fs::create_dir(&dir).unwrap();
        let text = |result: Result<(), CocoaError>| result.unwrap_err().to_string();

        assert_eq!(
            read_string(&dir.join("missing.txt")).unwrap_err().to_string(),
            "The file “missing.txt” couldn’t be opened because there is no such file."
        );
        fs::write(dir.join("bad.txt"), [0xFF, 0xFE, 0x41]).unwrap();
        assert_eq!(
            read_string(&dir.join("bad.txt")).unwrap_err().to_string(),
            "The file couldn’t be opened because it isn’t in the correct format."
        );
        fs::create_dir(dir.join("adir")).unwrap();
        assert_eq!(
            read_string(&dir.join("adir")).unwrap_err().to_string(),
            "The file “adir” couldn’t be opened."
        );
        fs::write(dir.join("noperm.txt"), "x").unwrap();
        set_posix_permissions(&dir.join("noperm.txt"), 0o000).unwrap();
        assert_eq!(
            read_string(&dir.join("noperm.txt")).unwrap_err().to_string(),
            "The file “noperm.txt” couldn’t be opened because you don’t have permission to view it."
        );
        assert_eq!(
            text(write_string_atomically(&dir.join("nodir/f.txt"), "x")),
            "The folder “f.txt” doesn’t exist."
        );
        fs::create_dir(dir.join("rodir")).unwrap();
        set_posix_permissions(&dir.join("rodir"), 0o500).unwrap();
        assert_eq!(
            text(write_string_atomically(&dir.join("rodir/f.txt"), "x")),
            "You don’t have permission to save the file “f.txt” in the folder “rodir”."
        );
        assert_eq!(
            text(write_string_atomically(&dir.join("adir"), "x")),
            "The file “adir” couldn’t be saved in the folder “fsx”."
        );
        assert_eq!(
            text(write_string_atomically(&dir.join("bad.txt/f.txt"), "x")),
            "The file “f.txt” couldn’t be saved in the folder “bad.txt”."
        );
        assert_eq!(
            text(create_directory(&dir.join("adir"), false, Some(0o700))),
            "The file “adir” couldn’t be saved in the folder “fsx” because a file with the same name already exists."
        );
        assert_eq!(
            text(create_directory(&dir.join("bad.txt"), false, Some(0o700))),
            "The file “bad.txt” couldn’t be saved in the folder “fsx” because a file with the same name already exists."
        );
        assert_eq!(
            text(create_directory(&dir.join("nodir/sub"), false, Some(0o700))),
            "The file “sub” doesn’t exist."
        );
        assert_eq!(
            text(create_directory(&dir.join("rodir/sub"), false, Some(0o700))),
            "You don’t have permission to save the file “sub” in the folder “rodir”."
        );
        assert_eq!(
            text(create_directory(&dir.join("bad.txt/sub"), true, None)),
            "The file “bad.txt” couldn’t be saved in the folder “fsx”."
        );
        assert_eq!(
            text(create_directory(&dir.join("bad.txt"), true, None)),
            "The file “bad.txt” couldn’t be saved in the folder “fsx” because a file with the same name already exists."
        );
        assert_eq!(
            text(set_posix_permissions(&dir.join("missing"), 0o700)),
            "The file “missing” doesn’t exist."
        );
        assert_eq!(
            open_for_writing(&dir.join("missing.txt")).unwrap_err().to_string(),
            "The file “missing.txt” doesn’t exist."
        );
        assert_eq!(
            open_for_writing(&dir.join("noperm.txt")).unwrap_err().to_string(),
            "You don’t have permission to save the file “noperm.txt” in the folder “fsx”."
        );
        assert_eq!(
            open_for_writing(&dir.join("adir")).unwrap_err().to_string(),
            "The file “adir” couldn’t be saved in the folder “fsx”."
        );
        set_posix_permissions(&dir.join("rodir"), 0o700).unwrap();
    }

    #[test]
    fn modification_time_is_computed_as_foundation_does() {
        // (st_mtimespec.tv_sec, tv_nsec) -> "\(date.timeIntervalSinceReferenceDate)"
        let cases = [
            (1784687863i64, 394588260i64, "806380663.3945882"),
            (1769799149, 79774815, "791491949.0797749"),
            (1711547557, 423876775, "733240357.4238768"),
            (1798310261, 117644378, "820003061.1176444"),
        ];
        for (second, nanosecond, expected) in cases {
            let value = (second - 978_307_200) as f64 + nanosecond as f64 / 1e9;
            assert_eq!(double_description(value), expected);
        }
    }

    #[test]
    fn iso8601_dates_match_foundation() {
        let at = |seconds: i64, nanoseconds: i32| jiff::Timestamp::new(seconds, nanoseconds).unwrap();
        // JSONEncoder .iso8601: the fraction is cut off, towards the past.
        assert_eq!(iso8601_internet_date_time(at(0, 0)), "1970-01-01T00:00:00Z");
        assert_eq!(iso8601_internet_date_time(at(0, 999_000_000)), "1970-01-01T00:00:00Z");
        assert_eq!(iso8601_internet_date_time(at(1, 999_900_000)), "1970-01-01T00:00:01Z");
        assert_eq!(iso8601_internet_date_time(at(0, -500_000_000)), "1969-12-31T23:59:59Z");
        assert_eq!(iso8601_internet_date_time(at(-1, -500_000_000)), "1969-12-31T23:59:58Z");
        assert_eq!(iso8601_internet_date_time(at(1_798_300_800, 123_000_000)), "2026-12-26T16:00:00Z");
        assert_eq!(iso8601_internet_date_time(at(100_000_000_000, 0)), "5138-11-16T09:46:40Z");
        // ISO8601DateFormatter [.withInternetDateTime, .withFractionalSeconds]: nearest millisecond.
        assert_eq!(iso8601_internet_date_time_fractional(at(0, 0)), "1970-01-01T00:00:00.000Z");
        assert_eq!(iso8601_internet_date_time_fractional(at(0, 400_000_000)), "1970-01-01T00:00:00.400Z");
        assert_eq!(iso8601_internet_date_time_fractional(at(0, 999_000_000)), "1970-01-01T00:00:00.999Z");
        assert_eq!(iso8601_internet_date_time_fractional(at(1, 999_900_000)), "1970-01-01T00:00:02.000Z");
        assert_eq!(iso8601_internet_date_time_fractional(at(0, 999_490_000)), "1970-01-01T00:00:00.999Z");
        assert_eq!(iso8601_internet_date_time_fractional(at(0, -500_000_000)), "1969-12-31T23:59:59.500Z");
        assert_eq!(iso8601_internet_date_time_fractional(at(0, -500_000)), "1970-01-01T00:00:00.000Z");
        assert_eq!(
            iso8601_internet_date_time_fractional(at(1_798_300_800, 123_000_000)),
            "2026-12-26T16:00:00.123Z"
        );
        assert_eq!(
            iso8601_internet_date_time_fractional(at(1_798_300_800, 999_600_000)),
            "2026-12-26T16:00:01.000Z"
        );
    }

    #[test]
    fn operating_system_version_is_read() {
        let version = operating_system_version();
        if cfg!(target_os = "macos") {
            assert!(version.major_version >= 10);
        }
    }
}

// --- added for the protocol group ---

/// `String.lowercased()`: every scalar by its own full mapping.
///
/// Rust's `str::to_lowercase` writes a capital sigma at the end of a word
/// as `ς`; Swift always writes `σ` (`"ΤΕΛΟΣ".lowercased()` is `"τελοσ"`).
pub fn lowercased(text: &str) -> String {
    text.chars().flat_map(char::to_lowercase).collect()
}

/// `text.folding(options: [.diacriticInsensitive, .caseInsensitive],
/// locale: Locale(identifier: "el_GR"))`; the same for every locale but the
/// Turkic ones.
///
/// Unlike [`fold_diacritic_case_insensitive`] this follows Foundation for
/// the iota subscript too (`"ᾳ"` → `"α"`, not `"αι"`) and leaves letters of
/// other scripts composed as they are. The rule was read off Foundation's
/// output for every scalar and 200 000 random sequences. A letter below
/// U+0510, once decomposed, loses its accents; any letter loses its case.
/// What extends the letter (the grapheme break property `Extend`) is then
/// dropped when the folded letter is below U+0510. Otherwise it stays, in
/// canonical order, except that after a letter without case the first
/// extending scalar is dropped when it is below U+0510.
///
/// PORT-NOTE: for marks newer than the tables of the
/// `unicode-normalization` crate only the order of two or more of them on
/// one letter can differ.
pub fn folding_diacritics_and_case(text: &str) -> String {
    let mut folded = String::with_capacity(text.len());
    let mut scalars = text.chars().peekable();
    while let Some(scalar) = scalars.next() {
        let mut decomposed = None;
        unicode_normalization::char::decompose_canonical(scalar, |part| {
            decomposed.get_or_insert(part);
        });
        let letter = decomposed.filter(|part| (*part as u32) < 0x0510).unwrap_or(scalar);
        let start = folded.len();
        // The Cyrillic variants of Unicode 9 fold to nothing else here.
        if matches!(letter, '\u{1C80}'..='\u{1C88}') {
            folded.push(letter);
        } else {
            case_fold(letter, &mut folded);
        }
        let mut extending: Vec<char> = Vec::new();
        while let Some(next) = scalars.next_if(|next| is_grapheme_extend(*next)) {
            extending.push(next);
        }
        if extending.is_empty() || folded[start..].chars().next().is_some_and(|first| (first as u32) < 0x0510) {
            continue;
        }
        if folded[start..].chars().eq([scalar]) && (extending[0] as u32) < 0x0510 {
            extending.remove(0);
        }
        let mut run: Vec<char> = Vec::new();
        if is_grapheme_extend(scalar) {
            run.extend(folded.drain(start..));
        }
        for scalar in extending {
            unicode_normalization::char::decompose_canonical(scalar, |part| run.push(part));
        }
        run.sort_by_key(|scalar| unicode_normalization::char::canonical_combining_class(*scalar));
        folded.extend(run);
    }
    folded
}

/// The grapheme break property `Extend`.
fn is_grapheme_extend(scalar: char) -> bool {
    static EXTEND: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"^\p{gcb=Extend}$").expect("valid pattern"));
    // Marks of Unicode 17, which macOS 27 knows and the crate does not yet.
    (scalar as u32) >= 0x0300
        && (EXTEND.is_match(scalar.encode_utf8(&mut [0u8; 4]))
            || matches!(
                scalar as u32,
                0x1ACF..=0x1ADD
                    | 0x1AE0..=0x1AEB
                    | 0x10EFA..=0x10EFB
                    | 0x11B60
                    | 0x11B62..=0x11B64
                    | 0x11B66
                    | 0x1E6E3
                    | 0x1E6E6
                    | 0x1E6EE..=0x1E6EF
                    | 0x1E6F5
            ))
}

/// Membership in `CharacterSet.alphanumerics` as macOS 27 has it, for every
/// scalar: [`is_alphanumeric_scalar`] with the additions of Unicode 17, and
/// without Todhri and Tangut, which Foundation's set lacks.
pub fn is_in_alphanumerics(scalar: char) -> bool {
    if (scalar as u32) < 0x088F {
        return is_alphanumeric_scalar(scalar);
    }
    match scalar as u32 {
        0x105C0..=0x105F3 | 0x17000..=0x187F7 | 0x18D00..=0x18D08 => false,
        0x088F | 0x0C5C | 0x0CDC
        | 0x1ACF..=0x1ADD | 0x1AE0..=0x1AEB
        | 0xA7CE..=0xA7CF | 0xA7D2 | 0xA7D4 | 0xA7F1
        | 0x10940..=0x10959 | 0x10EC5..=0x10EC7 | 0x10EFA..=0x10EFB
        | 0x11B60..=0x11B67 | 0x11DB0..=0x11DDB | 0x11DE0..=0x11DE9
        | 0x16EA0..=0x16EB8 | 0x16EBB..=0x16ED3 | 0x16FF2..=0x16FF6
        | 0x18D80..=0x18DF2
        | 0x1E6C0..=0x1E6DE | 0x1E6E0..=0x1E6F5 | 0x1E6FE..=0x1E6FF
        | 0x2B73A..=0x2B73F | 0x2CEA2..=0x2CEAD | 0x323B0..=0x33479 => true,
        _ => is_alphanumeric_scalar(scalar),
    }
}

/// `String == String` (and `Character == Character`): canonical equivalence.
pub fn strings_equal(left: &str, right: &str) -> bool {
    characters_equal(left, right)
}

/// `String.range(of:range:)` on `from..<endIndex`, with Foundation's
/// canonical equivalence: whole characters are compared, `"é"` is found as
/// `"e\u{301}"`. An empty needle is never found.
pub fn range_of_canonical(text: &str, needle: &str, from: usize) -> Option<Range<usize>> {
    range_of_folded(text, needle, from, |character| character.nfd().collect())
}

/// `String.range(of:options: [.caseInsensitive], range:locale: nil)` on
/// `from..<endIndex`. Case is folded in full (`"ﬁ"` is found for `"fi"`);
/// the place found starts and ends between characters.
pub fn range_of_case_insensitive(text: &str, needle: &str, from: usize) -> Option<Range<usize>> {
    range_of_folded(text, needle, from, case_folded_canonical)
}

fn range_of_folded(text: &str, needle: &str, from: usize, fold: impl Fn(&str) -> String) -> Option<Range<usize>> {
    if needle.is_empty() {
        return None;
    }
    let wanted: String = needle.graphemes(true).map(&fold).collect();
    let characters: Vec<(usize, &str)> = text[from..].grapheme_indices(true).collect();
    for start in 0..characters.len() {
        let mut rest = wanted.as_str();
        for (offset, character) in &characters[start..] {
            match rest.strip_prefix(fold(character).as_str()) {
                Some("") => return Some(from + characters[start].0..from + offset + character.len()),
                Some(remaining) => rest = remaining,
                None => break,
            }
        }
    }
    None
}

/// Full case folding, decomposed: equal for two texts that differ only in
/// case or in canonically equivalent spelling. As in Foundation the text is
/// composed first (`"ᾳ"` folds to `"αι"` whatever its marks).
fn case_folded_canonical(text: &str) -> String {
    let mut folded = String::with_capacity(text.len());
    for scalar in text.nfc() {
        case_fold(scalar, &mut folded);
    }
    folded.nfd().collect()
}

/// The full case folding of one scalar, as ICU's case-insensitive regular
/// expressions compare it.
pub fn case_folded_scalar(scalar: char) -> String {
    let mut folded = String::new();
    case_fold(scalar, &mut folded);
    folded
}

/// `left.compare(right, options: [.caseInsensitive]) == .orderedSame`.
///
/// PORT-NOTE: Foundation has a fault here, which is reproduced: while it is
/// inside a letter of `right` that folds to several (`ß` → `ss`), it does
/// not look at the letter of `left` it compares, so `"sx"` is the same as
/// `"ß"` (but `"ß"` not the same as `"sx"`). The rule was checked against
/// 310 000 pairs.
pub fn equal_case_insensitive(left: &str, right: &str) -> bool {
    // The second comparison is for a text that starts with a lone iota
    // subscript, which composing would move behind other marks.
    let folded_as_written =
        |text: &str| -> String { text.chars().map(case_folded_scalar).collect::<String>().nfd().collect() };
    if case_folded_canonical(left) == case_folded_canonical(right) || folded_as_written(left) == folded_as_written(right) {
        return true;
    }
    // Each folded scalar, and whether it starts the folding of its letter.
    let folded = |text: &str| -> Vec<(char, bool)> {
        text.nfc()
            .flat_map(|scalar| {
                case_folded_scalar(scalar).chars().enumerate().map(|(index, part)| (part, index == 0)).collect::<Vec<_>>()
            })
            .collect()
    };
    let (left, right) = (folded(left), folded(right));
    left.len() == right.len()
        && left
            .iter()
            .zip(&right)
            .all(|((one, one_starts), (other, other_starts))| one == other || (*one_starts && !other_starts))
}

/// `Data(contentsOf: url)`.
pub fn read_data(path: &Path) -> Result<Vec<u8>, CocoaError> {
    fs::read(path).map_err(|error| cocoa_error(FileOperation::Read, path, error))
}

/// Swift's `DecodingError` as `JSONDecoder` throws it. The text inside is
/// the context's `debugDescription`; `Display` is `localizedDescription`.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum DecodingError {
    #[error("The data couldn’t be read because it isn’t in the correct format.")]
    TypeMismatch(String),
    #[error("The data couldn’t be read because it is missing.")]
    ValueNotFound(String),
    #[error("The data couldn’t be read because it is missing.")]
    KeyNotFound(String),
    #[error("The data couldn’t be read because it isn’t in the correct format.")]
    DataCorrupted(String),
}

impl DecodingError {
    /// `context.debugDescription`.
    pub fn debug_description(&self) -> &str {
        match self {
            Self::TypeMismatch(text) | Self::ValueNotFound(text) | Self::KeyNotFound(text) | Self::DataCorrupted(text) => {
                text
            }
        }
    }

    fn not_valid_json() -> Self {
        Self::DataCorrupted("The given data was not valid JSON.".to_string())
    }

    fn type_mismatch(expected: &str, value: &serde_json::Value) -> Self {
        use serde_json::Value;
        let found = match value {
            Value::Null => "null",
            Value::Bool(_) => "bool",
            Value::Number(_) => "number",
            Value::String(_) => "a string",
            Value::Array(_) => "an array",
            Value::Object(_) => "a dictionary",
        };
        Self::TypeMismatch(format!("Expected to decode {expected} but found {found} instead."))
    }
}

/// [`parse_json`], with the error `JSONDecoder` throws for text that is not
/// JSON.
pub fn decode_json(data: &[u8]) -> Result<serde_json::Value, DecodingError> {
    parse_json(data).ok_or_else(DecodingError::not_valid_json)
}

/// `decoder.container(keyedBy:)`.
pub fn decode_keyed_container(
    value: &serde_json::Value,
) -> Result<&serde_json::Map<String, serde_json::Value>, DecodingError> {
    match value {
        serde_json::Value::Object(members) => Ok(members),
        serde_json::Value::Null => Err(DecodingError::ValueNotFound(
            "Cannot get keyed decoding container -- found null value instead".to_string(),
        )),
        other => Err(DecodingError::type_mismatch("Dictionary<String, Any>", other)),
    }
}

/// The elements an array type is decoded from.
pub fn decode_array(value: &serde_json::Value) -> Result<&Vec<serde_json::Value>, DecodingError> {
    match value {
        serde_json::Value::Array(values) => Ok(values),
        serde_json::Value::Null => Err(DecodingError::ValueNotFound(
            "Cannot get unkeyed decoding container -- found null value instead".to_string(),
        )),
        other => Err(DecodingError::type_mismatch("Array<Any>", other)),
    }
}

/// The value `container.decode(_:forKey:)` reads: a missing key is an error,
/// a `null` is left to the type. The key type is named `CodingKeys`.
pub fn decode_member<'a>(
    container: &'a serde_json::Map<String, serde_json::Value>,
    key: &str,
) -> Result<&'a serde_json::Value, DecodingError> {
    container.get(key).ok_or_else(|| {
        DecodingError::KeyNotFound(format!(
            "No value associated with key CodingKeys(stringValue: \"{key}\", intValue: nil) (\"{key}\")."
        ))
    })
}

/// The value `container.decodeIfPresent(_:forKey:)` reads: a missing key
/// and `null` are both nil.
pub fn decode_member_if_present<'a>(
    container: &'a serde_json::Map<String, serde_json::Value>,
    key: &str,
) -> Option<&'a serde_json::Value> {
    container.get(key).filter(|value| !value.is_null())
}

/// `decode(String.self)`.
pub fn decode_string(value: &serde_json::Value) -> Result<&str, DecodingError> {
    match value {
        serde_json::Value::String(text) => Ok(text),
        serde_json::Value::Null => {
            Err(DecodingError::ValueNotFound("Cannot get value of type String -- found null value instead".to_string()))
        }
        other => Err(DecodingError::type_mismatch("String", other)),
    }
}

/// `decode(Bool.self)`. A `null` is a type mismatch here, unlike for the
/// other types.
pub fn decode_bool(value: &serde_json::Value) -> Result<bool, DecodingError> {
    value.as_bool().ok_or_else(|| DecodingError::type_mismatch("Bool", value))
}

/// `decode(Int.self)`: a whole number however it is written (`1.0`, `1e0`).
pub fn decode_int(value: &serde_json::Value) -> Result<i64, DecodingError> {
    match value {
        serde_json::Value::Number(number) => number
            .as_i64()
            .or_else(|| {
                let double = number.as_f64()?;
                (double.fract() == 0.0 && (-9.223_372_036_854_775_808e18..9.223_372_036_854_775_808e18).contains(&double))
                    .then_some(double as i64)
            })
            .ok_or_else(DecodingError::not_valid_json),
        serde_json::Value::Null => {
            Err(DecodingError::ValueNotFound("Cannot get value of type Int -- found null value instead".to_string()))
        }
        other => Err(DecodingError::type_mismatch("Int", other)),
    }
}

// --- end of the protocol group's additions ---

// --- added for llm ---

/// `URLError` (`NSURLErrorDomain`): what `URLSession` throws. `Display` is
/// its `localizedDescription`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct URLError {
    /// `URLError.Code.rawValue`.
    pub code: i64,
    /// The sentence `URLSession` puts in `NSLocalizedDescriptionKey`; None
    /// for an error made by hand (`URLError(.timedOut)`).
    pub description: Option<String>,
}

impl URLError {
    pub const UNKNOWN: i64 = -1;
    pub const CANCELLED: i64 = -999;
    pub const BAD_URL: i64 = -1000;
    pub const TIMED_OUT: i64 = -1001;
    pub const UNSUPPORTED_URL: i64 = -1002;
    pub const CANNOT_FIND_HOST: i64 = -1003;
    pub const CANNOT_CONNECT_TO_HOST: i64 = -1004;
    pub const NETWORK_CONNECTION_LOST: i64 = -1005;
    pub const HTTP_TOO_MANY_REDIRECTS: i64 = -1007;
    pub const NOT_CONNECTED_TO_INTERNET: i64 = -1009;
    pub const CANNOT_PARSE_RESPONSE: i64 = -1017;
    pub const SECURE_CONNECTION_FAILED: i64 = -1200;
    pub const SERVER_CERTIFICATE_UNTRUSTED: i64 = -1202;

    /// `URLError(code)`.
    pub fn new(code: i64) -> Self {
        Self { code, description: None }
    }

    /// The error as `URLSession` raises it, with CFNetwork's English
    /// sentence for the code (read from its string table on macOS 27).
    pub fn from_session(code: i64) -> Self {
        let description = match code {
            Self::UNKNOWN => "unknown error",
            Self::CANCELLED => "cancelled",
            Self::BAD_URL => "bad URL",
            Self::TIMED_OUT => "The request timed out.",
            Self::UNSUPPORTED_URL => "unsupported URL",
            Self::CANNOT_FIND_HOST => "A server with the specified hostname could not be found.",
            Self::CANNOT_CONNECT_TO_HOST => "Could not connect to the server.",
            Self::NETWORK_CONNECTION_LOST => "The network connection was lost.",
            Self::HTTP_TOO_MANY_REDIRECTS => "too many HTTP redirects",
            Self::NOT_CONNECTED_TO_INTERNET => "The Internet connection appears to be offline.",
            Self::CANNOT_PARSE_RESPONSE => "cannot parse response",
            Self::SECURE_CONNECTION_FAILED => "A TLS error caused the secure connection to fail.",
            Self::SERVER_CERTIFICATE_UNTRUSTED => "The certificate for this server is invalid.",
            _ => return Self::new(code),
        };
        Self { code, description: Some(description.to_string()) }
    }
}

impl std::fmt::Display for URLError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.description {
            Some(description) => formatter.write_str(description),
            None => write!(formatter, "The operation couldn’t be completed. (NSURLErrorDomain error {}.)", self.code),
        }
    }
}

impl std::error::Error for URLError {}

/// `value.addingPercentEncoding(withAllowedCharacters:)`; `allowed` is asked
/// for ASCII only (Foundation encodes everything else).
pub fn adding_percent_encoding(value: &str, allowed: impl Fn(u8) -> bool) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii() && allowed(byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// RFC 3986 `unreserved` and `sub-delims`.
fn is_url_plain(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=".contains(&byte)
}

/// `CharacterSet.urlQueryAllowed`, for ASCII.
pub fn is_url_query_allowed(byte: u8) -> bool {
    is_url_plain(byte) || b":@/?".contains(&byte)
}

fn has_only_valid_percent_escapes(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.iter().enumerate().all(|(index, byte)| {
        *byte != b'%'
            || (bytes.get(index + 1).is_some_and(u8::is_ascii_hexdigit)
                && bytes.get(index + 2).is_some_and(u8::is_ascii_hexdigit))
    })
}

/// One component as `URL(string:)` keeps it: unchanged when it is valid,
/// otherwise encoded as a whole, `%` included.
fn url_component(text: &str, allowed: impl Fn(u8) -> bool) -> String {
    if has_only_valid_percent_escapes(text) && text.bytes().all(|byte| byte == b'%' || allowed(byte)) {
        text.to_string()
    } else {
        adding_percent_encoding(text, allowed)
    }
}

fn url_host(host: &str) -> Option<String> {
    if let Some(literal) = host.strip_prefix('[') {
        let inside = literal.strip_suffix(']')?;
        return Some(format!("[{}]", url_component(inside, |byte| is_url_plain(byte) || byte == b':')));
    }
    if host.is_ascii() {
        let valid = has_only_valid_percent_escapes(host) && host.bytes().all(|byte| byte == b'%' || is_url_plain(byte));
        return valid.then(|| host.to_string());
    }
    if host.bytes().any(|byte| byte.is_ascii() && byte != b'%' && !is_url_plain(byte)) {
        return None;
    }
    // PORT-NOTE: international names go through the `url` crate's UTS 46
    // mapping. A name that mixes them with percent escapes, which
    // Foundation turns into an unusable host, is refused here.
    if host.contains('%') {
        return None;
    }
    if host.split(['.', '。']).any(|label| label.starts_with('-') || label.ends_with('-')) {
        return None;
    }
    match url::Url::parse(&format!("https://{host}/")).ok()?.host()? {
        url::Host::Domain(domain) => Some(domain.to_string()),
        _ => None,
    }
}

/// `URL(string: text)?.absoluteString`: None when Foundation refuses the
/// text, otherwise the text with its invalid parts percent-encoded and an
/// international host in Punycode. Nothing is normalized (letter case,
/// default port and `..` stay), unlike `url::Url`.
pub fn url_string(text: &str) -> Option<String> {
    if text.is_empty() {
        return None;
    }
    let mut out = String::new();
    let mut rest = text;
    let mut has_scheme = false;
    // An `@` or a square bracket before the first colon makes the text a
    // relative path.
    if let Some(end) = text.find([':', '/', '?', '#', '[', ']', '@'])
        && text[end..].starts_with(':')
    {
        let scheme = &text[..end];
        let mut bytes = scheme.bytes();
        let valid = bytes.next().is_none_or(|first| first.is_ascii_alphabetic())
            && bytes.all(|byte| byte.is_ascii_alphanumeric() || b"+-.".contains(&byte));
        if !valid {
            return None;
        }
        out.push_str(&text[..=end]);
        rest = &text[end + 1..];
        has_scheme = true;
    }
    if let Some(after) = rest.strip_prefix("//") {
        let end = after.find(['/', '?', '#']).unwrap_or(after.len());
        let (authority, tail) = after.split_at(end);
        rest = tail;
        out.push_str("//");
        let mut host_and_port = authority;
        if let Some(at) = authority.rfind('@') {
            host_and_port = &authority[at + 1..];
            let user_info = &authority[..at];
            match user_info.split_once(':') {
                Some((user, password)) => {
                    out.push_str(&url_component(user, is_url_plain));
                    out.push(':');
                    out.push_str(&url_component(password, is_url_plain));
                }
                None => out.push_str(&url_component(user_info, is_url_plain)),
            }
            out.push('@');
        }
        let host_end = if host_and_port.starts_with('[') {
            host_and_port.find(']')? + 1
        } else {
            host_and_port.find(':').unwrap_or(host_and_port.len())
        };
        let (host, port) = host_and_port.split_at(host_end);
        out.push_str(&url_host(host)?);
        if !port.is_empty() {
            let digits = port.strip_prefix(':')?;
            if !digits.bytes().all(|byte| byte.is_ascii_digit()) {
                return None;
            }
            out.push_str(port);
        }
    }
    let (before_fragment, fragment) = match rest.split_once('#') {
        Some((before, fragment)) => (before, Some(fragment)),
        None => (rest, None),
    };
    let (path, query) = match before_fragment.split_once('?') {
        Some((path, query)) => (path, Some(query)),
        None => (before_fragment, None),
    };
    let path = url_component(path, |byte| is_url_plain(byte) || b":@/".contains(&byte));
    match path.split_once('/') {
        // In an encoded relative path a colon must not look like a scheme's.
        Some((first, others)) if !has_scheme && first.contains(':') && path != before_fragment => {
            out.push_str(&format!("{}/{others}", first.replace(':', "%3A")));
        }
        _ => out.push_str(&path),
    }
    if let Some(query) = query {
        out.push('?');
        out.push_str(&url_component(query, is_url_query_allowed));
    }
    if let Some(fragment) = fragment {
        out.push('#');
        out.push_str(&url_component(fragment, is_url_query_allowed));
    }
    Some(out)
}

/// `String(data: data, encoding: .utf8)`, which drops a byte order mark.
pub fn string_from_utf8_data(data: &[u8]) -> Option<String> {
    let data = data.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(data);
    std::str::from_utf8(data).ok().map(str::to_string)
}

/// `text.replacingOccurrences(of: needle, with: replacement)`, for needles
/// that are ASCII text such as `{placeholder}`. As in Foundation, a needle
/// whose last character goes on with a combining mark, a variation selector
/// or an emoji modifier is left alone; a zero-width joiner or a spacing mark
/// after it does not matter.
pub fn replacing_occurrences(text: &str, needle: &str, replacement: &str) -> String {
    static EXTENDS: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"^\p{gcb=Extend}").expect("valid pattern"));
    if needle.is_empty() {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(needle) {
        let end = start + needle.len();
        out.push_str(&rest[..start]);
        out.push_str(if EXTENDS.is_match(&rest[end..]) { needle } else { replacement });
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// Reads JSON as `JSONSerialization` and `JSONDecoder` do. Unlike
/// `serde_json` they take a comma after the last element, keep the first of
/// two equal keys, take UTF-16 and UTF-32 and nest up to 512 levels. Any
/// value is taken at the top level; see [`json_object`]. None: not JSON.
pub fn parse_json(data: &[u8]) -> Option<serde_json::Value> {
    let text = json_text(data)?;
    let mut reader = JsonReader { text: &text, at: 0 };
    let value = reader.value(0)?;
    reader.skip_whitespace();
    (reader.at == text.len()).then_some(value)
}

/// `try? JSONSerialization.jsonObject(with: data)`: [`parse_json`] with an
/// array or an object at the top.
pub fn json_object(data: &[u8]) -> Option<serde_json::Value> {
    parse_json(data).filter(|value| value.is_array() || value.is_object())
}

fn json_text(data: &[u8]) -> Option<std::borrow::Cow<'_, str>> {
    fn utf16(data: &[u8], unit: fn([u8; 2]) -> u16) -> Option<std::borrow::Cow<'static, str>> {
        if data.len() % 2 != 0 {
            return None;
        }
        let units: Vec<u16> = data.chunks_exact(2).map(|pair| unit([pair[0], pair[1]])).collect();
        String::from_utf16(&units).ok().map(Into::into)
    }
    fn utf32(data: &[u8], scalar: fn([u8; 4]) -> u32) -> Option<std::borrow::Cow<'static, str>> {
        if data.len() % 4 != 0 {
            return None;
        }
        let text: Option<String> =
            data.chunks_exact(4).map(|four| char::from_u32(scalar([four[0], four[1], four[2], four[3]]))).collect();
        text.map(Into::into)
    }
    match data {
        [0xEF, 0xBB, 0xBF, rest @ ..] => std::str::from_utf8(rest).ok().map(Into::into),
        [0, 0, 0xFE, 0xFF, rest @ ..] => utf32(rest, u32::from_be_bytes),
        [0xFE, 0xFF, rest @ ..] => utf16(rest, u16::from_be_bytes),
        // A little-endian UTF-32 mark is read as a UTF-16 one, and fails.
        [0xFF, 0xFE, rest @ ..] => utf16(rest, u16::from_le_bytes),
        [0, 0, 0, _, ..] => utf32(data, u32::from_be_bytes),
        [_, 0, 0, 0, ..] => utf32(data, u32::from_le_bytes),
        [0, _, 0, _, ..] => utf16(data, u16::from_be_bytes),
        [_, 0, _, 0, ..] => utf16(data, u16::from_le_bytes),
        _ => std::str::from_utf8(data).ok().map(Into::into),
    }
}

struct JsonReader<'a> {
    text: &'a str,
    at: usize,
}

impl JsonReader<'_> {
    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }

    fn skip_whitespace(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    fn take(&mut self, byte: u8) -> bool {
        let found = self.peek() == Some(byte);
        self.at += usize::from(found);
        found
    }

    fn value(&mut self, depth: usize) -> Option<serde_json::Value> {
        use serde_json::Value;
        self.skip_whitespace();
        match self.peek()? {
            b'{' => {
                if depth > 512 {
                    return None;
                }
                self.at += 1;
                let mut map = serde_json::Map::new();
                loop {
                    self.skip_whitespace();
                    if self.take(b'}') {
                        return Some(Value::Object(map));
                    }
                    let key = self.string()?;
                    self.skip_whitespace();
                    if !self.take(b':') {
                        return None;
                    }
                    let value = self.value(depth + 1)?;
                    map.entry(key).or_insert(value);
                    self.skip_whitespace();
                    if !self.take(b',') {
                        return self.take(b'}').then_some(Value::Object(map));
                    }
                }
            }
            b'[' => {
                if depth > 512 {
                    return None;
                }
                self.at += 1;
                let mut items = Vec::new();
                loop {
                    self.skip_whitespace();
                    if self.take(b']') {
                        return Some(Value::Array(items));
                    }
                    items.push(self.value(depth + 1)?);
                    self.skip_whitespace();
                    if !self.take(b',') {
                        return self.take(b']').then_some(Value::Array(items));
                    }
                }
            }
            b'"' => self.string().map(Value::String),
            _ => {
                // `true`, `false`, `null` and numbers follow the same rules
                // as in `serde_json`.
                let rest = &self.text[self.at..];
                let end = rest
                    .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')))
                    .unwrap_or(rest.len());
                let value = serde_json::from_str(&rest[..end]).ok()?;
                self.at += end;
                Some(value)
            }
        }
    }

    fn string(&mut self) -> Option<String> {
        let rest = &self.text[self.at..];
        if !rest.starts_with('"') {
            return None;
        }
        let bytes = rest.as_bytes();
        let mut end = 1;
        while *bytes.get(end)? != b'"' {
            end += if bytes[end] == b'\\' { 2 } else { 1 };
        }
        // Escapes, control characters and lone surrogates are judged alike.
        let value = serde_json::from_str(rest.get(..=end)?).ok()?;
        self.at += end + 1;
        Some(value)
    }
}

// --- end of the block added for llm ---

// --- added for stt ---

impl URLError {
    pub const BAD_SERVER_RESPONSE: i64 = -1011;

    /// What URLSession raises when a WebSocket's opening request gets an
    /// answer that is not an upgrade, whatever its HTTP status.
    pub fn bad_server_response() -> Self {
        Self {
            code: Self::BAD_SERVER_RESPONSE,
            description: Some("There was a bad response from the server.".to_string()),
        }
    }
}

/// An `NSError` of `NSPOSIXErrorDomain`: what an open URLSession WebSocket
/// fails with. `Display` is its `localizedDescription`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct POSIXError {
    /// The `errno` value.
    pub code: i32,
}

impl POSIXError {
    pub fn new(code: i32) -> Self {
        Self { code }
    }
}

impl std::fmt::Display for POSIXError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // `strerror` with " (os error N)" after it.
        let text = io::Error::from_raw_os_error(self.code).to_string();
        let text = text.split(" (os error ").next().unwrap_or_default();
        write!(formatter, "The operation couldn’t be completed. {text}")
    }
}

impl std::error::Error for POSIXError {}

/// Swift's `CancellationError`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("The operation couldn’t be completed. (Swift.CancellationError error 1.)")]
pub struct CancellationError;

/// `object[key] as? Int` of a `JSONSerialization` object: a number that is
/// whole and in range however it is written; `true` and `false` are 1 and 0.
pub fn json_as_int(value: Option<&serde_json::Value>) -> Option<i64> {
    match value? {
        serde_json::Value::Bool(flag) => Some(i64::from(*flag)),
        number @ serde_json::Value::Number(_) => decode_int(number).ok(),
        _ => None,
    }
}

/// `object[key] as? Bool` of a `JSONSerialization` object: the numbers 0
/// and 1 count as well.
pub fn json_as_bool(value: Option<&serde_json::Value>) -> Option<bool> {
    match value? {
        serde_json::Value::Bool(flag) => Some(*flag),
        serde_json::Value::Number(number) => match number.as_f64() {
            Some(0.0) => Some(false),
            Some(1.0) => Some(true),
            _ => None,
        },
        _ => None,
    }
}

/// `text.contains { $0.isLetter || $0.isNumber }`, which look at the first
/// scalar of each character.
///
/// PORT-NOTE: Rust's Unicode tables are newer than those of Swift 6.4, so
/// letters added to Unicode in between count here and not there; Swift also
/// counts some of Apple's private characters (U+F882…U+F8D6).
pub fn contains_letter_or_number(text: &str) -> bool {
    text.graphemes(true)
        .filter_map(|character| character.chars().next())
        .any(|scalar| scalar.is_alphabetic() || scalar.is_numeric())
}

/// `URLQueryItem`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct URLQueryItem {
    pub name: String,
    pub value: Option<String>,
}

impl URLQueryItem {
    pub fn new(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self { name: name.into(), value: Some(value.into()) }
    }
}

/// `text.removingPercentEncoding`: None when the bytes are not UTF-8.
fn removing_percent_encoding(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' {
            out.push(u8::from_str_radix(text.get(at + 1..at + 3)?, 16).ok()?);
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// `URLComponents(string: url)`, its `queryItems` changed by `change` and
/// set again, then `.url?.absoluteString`. `url` is a [`url_string`] with a
/// host. As in Foundation the items are decoded and encoded anew, the
/// fragment stays last and a `:` without a port goes.
pub fn url_replacing_query_items(url: &str, change: impl FnOnce(&mut Vec<URLQueryItem>)) -> String {
    let (before_fragment, fragment) = match url.split_once('#') {
        Some((before, fragment)) => (before, Some(fragment)),
        None => (url, None),
    };
    let (base, query) = match before_fragment.split_once('?') {
        Some((base, query)) => (base, query),
        None => (before_fragment, ""),
    };
    let mut items: Vec<URLQueryItem> = if query.is_empty() {
        Vec::new()
    } else {
        query
            .split('&')
            .map(|item| {
                let (name, value) = match item.split_once('=') {
                    Some((name, value)) => (name, Some(value)),
                    None => (item, None),
                };
                URLQueryItem {
                    name: removing_percent_encoding(name).unwrap_or_default(),
                    value: value.and_then(removing_percent_encoding),
                }
            })
            .collect()
    };
    change(&mut items);

    let mut out = String::from(base);
    if let Some(start) = base.find("//").map(|slashes| slashes + 2) {
        let end = base[start..].find('/').map_or(base.len(), |length| start + length);
        if base[start..end].ends_with(':') {
            out.remove(end - 1);
        }
    }
    let encode = |text: &str| {
        adding_percent_encoding(text, |byte| is_url_query_allowed(byte) && byte != b'&' && byte != b'=')
    };
    for (index, item) in items.iter().enumerate() {
        out.push(if index == 0 { '?' } else { '&' });
        out.push_str(&encode(&item.name));
        if let Some(value) = &item.value {
            out.push('=');
            out.push_str(&encode(value));
        }
    }
    if let Some(fragment) = fragment {
        out.push('#');
        out.push_str(fragment);
    }
    out
}

// --- end of the block added for stt ---

// --- added for meeting ---

/// The text of a path as a file `URL` holds it: `URL(fileURLWithPath:)` and
/// `appendingPathComponent(_:)` decompose what they are given (`"ά"` becomes
/// `"α\u{301}"`), so `.path`, `.lastPathComponent` and the names of files made
/// through them are decomposed too. U+2000…U+2FFF and the CJK compatibility
/// ideographs stay as they are, as in every macOS file name.
pub fn file_system_representation(text: &str) -> String {
    use unicode_normalization::char::{canonical_combining_class, decompose_canonical};
    fn put(run: &mut Vec<char>, out: &mut String) {
        run.sort_by_key(|mark| canonical_combining_class(*mark));
        out.extend(run.drain(..));
    }
    let mut out = String::with_capacity(text.len());
    let mut run: Vec<char> = Vec::new();
    let mut add = |scalar: char| {
        if canonical_combining_class(scalar) == 0 {
            put(&mut run, &mut out);
            out.push(scalar);
        } else {
            run.push(scalar);
        }
    };
    for scalar in text.chars() {
        match scalar as u32 {
            0x2000..=0x2FFF | 0xF900..=0xFAFF | 0x2F800..=0x2FAFF => add(scalar),
            _ => decompose_canonical(scalar, &mut add),
        }
    }
    put(&mut run, &mut out);
    out
}

// --- end of the block added for meeting ---

// --- added for data (untype-mac) ---

/// Swift `Decodable` read through `JSONDecoder`, with its errors.
pub trait JSONDecodable: Sized {
    fn decode_json(value: &serde_json::Value) -> Result<Self, DecodingError>;
}

impl JSONDecodable for String {
    fn decode_json(value: &serde_json::Value) -> Result<Self, DecodingError> {
        decode_string(value).map(str::to_string)
    }
}

impl JSONDecodable for bool {
    fn decode_json(value: &serde_json::Value) -> Result<Self, DecodingError> {
        decode_bool(value)
    }
}

impl JSONDecodable for i64 {
    fn decode_json(value: &serde_json::Value) -> Result<Self, DecodingError> {
        decode_int(value)
    }
}

impl JSONDecodable for f64 {
    fn decode_json(value: &serde_json::Value) -> Result<Self, DecodingError> {
        decode_double(value)
    }
}

impl<T: JSONDecodable> JSONDecodable for Vec<T> {
    fn decode_json(value: &serde_json::Value) -> Result<Self, DecodingError> {
        decode_array(value)?.iter().map(T::decode_json).collect()
    }
}

/// [`decode_json`], with every `Double` read to the nearest value, as
/// Foundation reads it. `serde_json` (built without `float_roundtrip`) can
/// be one unit off in the last place when a number has 16 or 17 digits, so
/// a file read and written again would change.
///
/// The numbers with a fraction, an exponent or more digits than an integer
/// holds are read here, and pass through the shared reader as text behind a
/// mark that stands nowhere in the data. A number too small for a `Double`
/// is refused, as `decode(Double.self)` refuses it.
///
/// PORT-NOTE: Foundation also refuses some zeros with an exponent (`0E1`,
/// `-0.0e2`, but not `-0e1`); they are read as zero here.
pub fn decode_json_exact(data: &[u8]) -> Result<serde_json::Value, DecodingError> {
    let text = json_text(data).ok_or_else(DecodingError::not_valid_json)?;
    let mark = (0..).map(|n| format!("<double {n}>")).find(|mark| !text.contains(mark.as_str())).unwrap_or_default();
    let is_number_part = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.');
    let bytes = text.as_bytes();
    let mut marked = String::with_capacity(text.len());
    let (mut copied, mut at) = (0, 0);
    while at < bytes.len() {
        if bytes[at] == b'"' {
            at += 1;
            while at < bytes.len() && bytes[at] != b'"' {
                at += if bytes[at] == b'\\' { 2 } else { 1 };
            }
            at += 1;
        } else if bytes[at] == b'-' || bytes[at].is_ascii_digit() {
            let end = bytes[at..].iter().position(|byte| !is_number_part(*byte)).map_or(bytes.len(), |length| at + length);
            let token = &text[at..end];
            if serde_json::from_str::<serde_json::Number>(token).is_ok_and(|number| number.is_f64()) {
                let value: f64 = token.parse().map_err(|_| DecodingError::not_valid_json())?;
                let digits = token.split(['e', 'E']).next().unwrap_or(token);
                if value == 0.0 && digits.bytes().any(|byte| matches!(byte, b'1'..=b'9')) {
                    return Err(DecodingError::not_valid_json());
                }
                marked.push_str(&text[copied..at]);
                marked.push_str(&format!("\"{mark}{token}\""));
                copied = end;
            }
            at = end;
        } else {
            at += 1;
        }
    }
    marked.push_str(&text[copied.min(text.len())..]);

    fn unmark(value: &mut serde_json::Value, mark: &str) {
        match value {
            serde_json::Value::String(text) => {
                let number = text.strip_prefix(mark).and_then(|token| token.parse::<f64>().ok());
                if let Some(number) = number.and_then(serde_json::Number::from_f64) {
                    *value = serde_json::Value::Number(number);
                }
            }
            serde_json::Value::Array(items) => items.iter_mut().for_each(|item| unmark(item, mark)),
            serde_json::Value::Object(members) => members.values_mut().for_each(|member| unmark(member, mark)),
            _ => {}
        }
    }
    let mut value = decode_json(marked.as_bytes())?;
    unmark(&mut value, &mark);
    Ok(value)
}

/// `decode(Double.self)`.
pub fn decode_double(value: &serde_json::Value) -> Result<f64, DecodingError> {
    match value {
        serde_json::Value::Number(number) => number.as_f64().ok_or_else(DecodingError::not_valid_json),
        serde_json::Value::Null => {
            Err(DecodingError::ValueNotFound("Cannot get value of type Double -- found null value instead".to_string()))
        }
        other => Err(DecodingError::type_mismatch("Double", other)),
    }
}

/// `container.decode(T.self, forKey: key)`.
pub fn decode_required<T: JSONDecodable>(
    container: &serde_json::Map<String, serde_json::Value>,
    key: &str,
) -> Result<T, DecodingError> {
    T::decode_json(decode_member(container, key)?)
}

/// `container.decodeIfPresent(T.self, forKey: key)`.
pub fn decode_optional<T: JSONDecodable>(
    container: &serde_json::Map<String, serde_json::Value>,
    key: &str,
) -> Result<Option<T>, DecodingError> {
    decode_member_if_present(container, key).map(T::decode_json).transpose()
}

/// Implements [`JSONDecodable`] as Swift's synthesized `init(from:)` does,
/// key by key in the order given, and serde's `Deserialize` through it:
/// `swift_decodable!(Point { x: decode_required = "x", note: decode_optional = "note" });`
/// (`decode_required` and `decode_optional`, or a function like them, in scope).
#[macro_export]
macro_rules! swift_decodable {
    ($name:ident { $($field:ident : $decode:ident = $key:literal),+ $(,)? }) => {
        impl $crate::swift_compat::JSONDecodable for $name {
            fn decode_json(
                value: &::serde_json::Value,
            ) -> ::std::result::Result<Self, $crate::swift_compat::DecodingError> {
                let container = $crate::swift_compat::decode_keyed_container(value)?;
                ::std::result::Result::Ok(Self { $($field: $decode(container, $key)?),+ })
            }
        }

        impl<'de> ::serde::Deserialize<'de> for $name {
            fn deserialize<D: ::serde::Deserializer<'de>>(
                deserializer: D,
            ) -> ::std::result::Result<Self, D::Error> {
                let value = <::serde_json::Value as ::serde::Deserialize>::deserialize(deserializer)?;
                <Self as $crate::swift_compat::JSONDecodable>::decode_json(&value)
                    .map_err(|error| ::serde::de::Error::custom(error.debug_description()))
            }
        }
    };
}

/// Swift's `EncodingError.invalidValue`, which `JSONEncoder` throws for a
/// `Double` that is not finite.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("The data couldn’t be written because it isn’t in the correct format.")]
pub struct EncodingError;

/// The check `JSONEncoder` makes of every `Double` it writes.
/// `swift_json::encode` does not make it.
pub fn check_encodable_doubles(values: impl IntoIterator<Item = f64>) -> Result<(), EncodingError> {
    if values.into_iter().all(f64::is_finite) { Ok(()) } else { Err(EncodingError) }
}

/// `DispatchTime.now().uptimeNanoseconds`: nanoseconds the machine has been
/// awake since it started.
pub fn dispatch_uptime_nanoseconds() -> u64 {
    #[cfg(target_vendor = "apple")]
    {
        unsafe extern "C" {
            fn clock_gettime_nsec_np(clock_id: libc::clockid_t) -> u64;
        }
        // SAFETY: the call takes no pointers.
        unsafe { clock_gettime_nsec_np(libc::CLOCK_UPTIME_RAW) }
    }
    #[cfg(not(target_vendor = "apple"))]
    {
        static START: std::sync::LazyLock<std::time::Instant> = std::sync::LazyLock::new(std::time::Instant::now);
        START.elapsed().as_nanos() as u64
    }
}

// --- end of the block added for data ---

// --- added for models (untype-mac) ---

/// What `try process.run()` throws when a program could not be started.
/// Foundation looks at the program and at the working folder first and
/// answers with its file sentence; what the system refuses after that is an
/// `NSPOSIXErrorDomain` error.
pub fn process_launch_error(program: &Path, current_directory: Option<&Path>, error: io::Error) -> CocoaError {
    use std::os::unix::ffi::OsStrExt as _;
    let is_executable = std::ffi::CString::new(program.as_os_str().as_bytes())
        // SAFETY: the path is a C string for the length of the call.
        .is_ok_and(|path| unsafe { libc::access(path.as_ptr(), libc::X_OK) } == 0);
    let missing = if !is_executable { Some(program) } else { current_directory.filter(|folder| !folder.exists()) };
    let description = match (missing, error.raw_os_error()) {
        (Some(path), _) => format!("The file “{}” doesn’t exist.", last_component(path)),
        (None, Some(code)) => POSIXError::new(code).to_string(),
        (None, None) => error.to_string(),
    };
    CocoaError { description, source: Some(error) }
}

/// The `URLError` that `URLSession` throws where `reqwest` gives `error`
/// for a request to `host`.
#[cfg(feature = "stt")]
pub fn url_session_error(error: &reqwest::Error, host: &str) -> URLError {
    crate::soniox_transcriber::url_session_error(error, host)
}

// --- end of the block added for models ---

// --- added for the UI model (feature `app` of untype-mac) ---

/// `data.write(to: url)`, not atomic: an existing file is emptied and
/// written again.
pub fn write_data(path: &Path, contents: &[u8]) -> Result<(), CocoaError> {
    fs::write(path, contents).map_err(|error| cocoa_error(FileOperation::Write, path, error))
}

// --- end of the block for the UI model ---
