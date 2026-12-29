//! JSON written byte for byte as Apple's Foundation writes it. There is no
//! Swift file behind this module: it stands for `JSONEncoder` and
//! `JSONSerialization.data(withJSONObject:options:)` wherever the Swift code
//! uses them, for the option sets the app uses (`.sortedKeys`,
//! `.prettyPrinted`, `.withoutEscapingSlashes`, in any combination).
//!
//! The two Foundation writers agree on everything except numbers that are
//! `Double`s and the order of sorted keys, so there are two entry points:
//!
//! * [`encode`] / [`encode_value`] — `JSONEncoder().encode(value)`.
//! * [`serialize`] — `JSONSerialization.data(withJSONObject: value, options:)`.
//!
//! What both do (all of it read off Foundation's own output on macOS 27,
//! see the tests):
//!
//! * Compact output has no spaces: `{"a":1,"b":[1,2]}`.
//! * `.prettyPrinted` indents by two spaces and writes `"key" : value`. An
//!   empty array is `[`, an empty line, `]`; an empty object likewise.
//! * `/` is written `\/` unless `.withoutEscapingSlashes` is set. `"` and
//!   `\` are escaped; U+0008, U+0009, U+000A, U+000C and U+000D are `\b`
//!   `\t` `\n` `\f` `\r`; every other character below U+0020 is `\u00xx`
//!   with lower-case hex. Nothing else is escaped: U+007F, U+2028, U+2029
//!   and all non-ASCII text are written as they are, in UTF-8.
//! * Integers are written in full. `true`, `false`, `null`.
//!
//! Where they differ:
//!
//! * A `Double`: `JSONEncoder` writes Swift's shortest description without
//!   a trailing `.0` (`1`, `0.1`, `1e+21`, `-0`, `1e-05`);
//!   `JSONSerialization` writes C's `%.17g` (`1`, `0.10000000000000001`,
//!   `1e+21`, `-0`, `1.0000000000000001e-05`, `10000000000000000` for 1e16).
//!   A number is a `Double` here when its `serde_json::Number` holds an
//!   `f64`; build values from `f64` where the Swift value is a `Double` and
//!   from an integer where it is an `Int`.
//! * `.sortedKeys`: `JSONEncoder` orders keys by their UTF-8 bytes.
//!   `JSONSerialization` orders them the way Finder orders file names
//!   (see [`compare_keys_localized`]).
//!
//! Without `.sortedKeys` Foundation gives no stable order at all: a
//! `JSONEncoder` holds the keys of an object in a dictionary, and so does the
//! `[String: Any]` handed to `JSONSerialization`, so the order changes from
//! run to run. This module then writes the keys in the order the
//! `serde_json::Value` holds them (the crate is built with `preserve_order`),
//! that is, in the order they were inserted or declared.
//!
//! A Swift `Encodable` with an optional property leaves the key out when the
//! value is nil. A `Serialize` type handed to [`encode`] must do the same
//! with `#[serde(skip_serializing_if = "Option::is_none")]`; a nil inside an
//! array is `null` in both. A `Double` that is NaN or infinite makes
//! `JSONEncoder` throw; `serde_json` turns it into `null`.
//!
//! Dates: `JSONEncoder.dateEncodingStrategy = .iso8601` is the [`iso8601`]
//! serde module; the default strategy (a `Double`, seconds since 2001) is
//! [`deferred_to_date`].

use std::cmp::Ordering;

use serde::Serialize;
use serde_json::Value;
use unicode_normalization::UnicodeNormalization;

use crate::swift_compat;

/// `JSONEncoder.OutputFormatting` / `JSONSerialization.WritingOptions`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub sorted_keys: bool,
    pub pretty_printed: bool,
    pub without_escaping_slashes: bool,
}

impl Options {
    /// `[]`.
    pub const NONE: Options = Options { sorted_keys: false, pretty_printed: false, without_escaping_slashes: false };
    /// `[.sortedKeys]`.
    pub const SORTED_KEYS: Options = Options { sorted_keys: true, pretty_printed: false, without_escaping_slashes: false };
    /// `[.sortedKeys, .withoutEscapingSlashes]`.
    pub const SORTED_KEYS_WITHOUT_ESCAPING_SLASHES: Options =
        Options { sorted_keys: true, pretty_printed: false, without_escaping_slashes: true };
    /// `[.prettyPrinted, .sortedKeys]`.
    pub const PRETTY_SORTED_KEYS: Options =
        Options { sorted_keys: true, pretty_printed: true, without_escaping_slashes: false };
    /// `[.prettyPrinted, .sortedKeys, .withoutEscapingSlashes]`.
    pub const PRETTY_SORTED_KEYS_WITHOUT_ESCAPING_SLASHES: Options =
        Options { sorted_keys: true, pretty_printed: true, without_escaping_slashes: true };

    pub const fn sorted_keys(mut self) -> Self {
        self.sorted_keys = true;
        self
    }

    pub const fn pretty_printed(mut self) -> Self {
        self.pretty_printed = true;
        self
    }

    pub const fn without_escaping_slashes(mut self) -> Self {
        self.without_escaping_slashes = true;
        self
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Writer {
    Encoder,
    Serialization,
}

/// `JSONEncoder().encode(value)` with `outputFormatting = options`, as text.
pub fn encode<T: Serialize + ?Sized>(value: &T, options: Options) -> Result<String, serde_json::Error> {
    Ok(encode_value(&serde_json::to_value(value)?, options))
}

/// [`encode`] for a value that is already a `serde_json::Value`.
pub fn encode_value(value: &Value, options: Options) -> String {
    let mut out = String::new();
    write_value(&mut out, value, options, Writer::Encoder, 0);
    out
}

/// `JSONSerialization.data(withJSONObject: value, options: options)`, as
/// text. Foundation refuses a top-level value that is not an array or an
/// object unless `.fragmentsAllowed` is set; this writes any value.
pub fn serialize(value: &Value, options: Options) -> String {
    let mut out = String::new();
    write_value(&mut out, value, options, Writer::Serialization, 0);
    out
}

fn write_indent(out: &mut String, depth: usize) {
    for _ in 0..depth {
        out.push_str("  ");
    }
}

fn write_value(out: &mut String, value: &Value, options: Options, writer: Writer, depth: usize) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Number(number) => write_number(out, number, writer),
        Value::String(text) => write_string(out, text, options),
        Value::Array(items) => {
            out.push('[');
            if options.pretty_printed {
                out.push('\n');
                if items.is_empty() {
                    out.push('\n');
                }
            }
            for (index, item) in items.iter().enumerate() {
                if options.pretty_printed {
                    write_indent(out, depth + 1);
                }
                write_value(out, item, options, writer, depth + 1);
                if index + 1 < items.len() {
                    out.push(',');
                }
                if options.pretty_printed {
                    out.push('\n');
                }
            }
            if options.pretty_printed {
                write_indent(out, depth);
            }
            out.push(']');
        }
        Value::Object(map) => {
            let mut entries: Vec<(&String, &Value)> = map.iter().collect();
            if options.sorted_keys {
                match writer {
                    Writer::Encoder => entries.sort_by(|left, right| left.0.as_bytes().cmp(right.0.as_bytes())),
                    Writer::Serialization => entries.sort_by(|left, right| compare_keys_localized(left.0, right.0)),
                }
            }
            out.push('{');
            if options.pretty_printed {
                out.push('\n');
                if entries.is_empty() {
                    out.push('\n');
                }
            }
            for (index, (key, item)) in entries.iter().enumerate() {
                if options.pretty_printed {
                    write_indent(out, depth + 1);
                }
                write_string(out, key, options);
                out.push_str(if options.pretty_printed { " : " } else { ":" });
                write_value(out, item, options, writer, depth + 1);
                if index + 1 < entries.len() {
                    out.push(',');
                }
                if options.pretty_printed {
                    out.push('\n');
                }
            }
            if options.pretty_printed {
                write_indent(out, depth);
            }
            out.push('}');
        }
    }
}

fn write_string(out: &mut String, text: &str, options: Options) {
    out.push('"');
    for scalar in text.chars() {
        match scalar {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '/' if !options.without_escaping_slashes => out.push_str("\\/"),
            '\u{08}' => out.push_str("\\b"),
            '\u{09}' => out.push_str("\\t"),
            '\u{0A}' => out.push_str("\\n"),
            '\u{0C}' => out.push_str("\\f"),
            '\u{0D}' => out.push_str("\\r"),
            control if (control as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", control as u32)),
            other => out.push(other),
        }
    }
    out.push('"');
}

fn write_number(out: &mut String, number: &serde_json::Number, writer: Writer) {
    if let Some(value) = number.as_i64() {
        out.push_str(&value.to_string());
    } else if let Some(value) = number.as_u64() {
        out.push_str(&value.to_string());
    } else if let Some(value) = number.as_f64() {
        match writer {
            Writer::Encoder => out.push_str(&encoder_double(value)),
            Writer::Serialization => out.push_str(&serialization_double(value)),
        }
    } else {
        out.push_str(&number.to_string());
    }
}

/// A `Double` as `JSONEncoder` writes it: Swift's description without a
/// trailing `.0`.
pub fn encoder_double(value: f64) -> String {
    let description = swift_compat::double_description(value);
    match description.strip_suffix(".0") {
        Some(whole) => whole.to_string(),
        None => description,
    }
}

/// A `Double` as `JSONSerialization` writes it: C's `%.17g`.
pub fn serialization_double(value: f64) -> String {
    if value == 0.0 {
        return if value.is_sign_negative() { "-0".to_string() } else { "0".to_string() };
    }
    let sign = if value < 0.0 { "-" } else { "" };
    let magnitude = value.abs();
    let scientific = format!("{magnitude:.16e}");
    let (mantissa, exponent) = scientific.split_once('e').expect("exponent form");
    let exponent: i32 = exponent.parse().expect("exponent");
    let trimmed = |digits: &str| -> String {
        if digits.contains('.') {
            digits.trim_end_matches('0').trim_end_matches('.').to_string()
        } else {
            digits.to_string()
        }
    };
    if !(-4..17).contains(&exponent) {
        return format!(
            "{sign}{}e{}{:02}",
            trimmed(mantissa),
            if exponent < 0 { '-' } else { '+' },
            exponent.abs()
        );
    }
    let decimals = (16 - exponent) as usize;
    format!("{sign}{}", trimmed(&format!("{magnitude:.decimals$}")))
}

// ---------------------------------------------------------------------------
// `JSONSerialization` `.sortedKeys`
// ---------------------------------------------------------------------------

/// Punctuation in the order Foundation's localized comparison puts it,
/// before every digit and letter.
const PUNCTUATION_ORDER: &str = "\t\n\u{0B}\u{0C}\r _-,;:!?.'\"()[]{}@*/\\&#%`^+<=>|~$";

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Primary {
    class: u8,
    weight: u64,
}

#[derive(Default)]
struct CollationKey {
    primary: Vec<Primary>,
    /// Per primary element: how many accents hang on it.
    secondary: Vec<u8>,
    /// Per primary element: 1 for an upper-case letter.
    tertiary: Vec<u8>,
}

fn collation_key(text: &str) -> CollationKey {
    let mut key = CollationKey::default();
    let mut digits: Option<u64> = None;
    let flush = |key: &mut CollationKey, digits: &mut Option<u64>| {
        if let Some(value) = digits.take() {
            key.primary.push(Primary { class: 1, weight: value });
            key.secondary.push(0);
            key.tertiary.push(0);
        }
    };
    for scalar in text.nfd() {
        if scalar.is_ascii_digit() {
            let digit = u64::from(scalar as u8 - b'0');
            // Foundation reads the number into 64 bits and lets it wrap.
            digits = Some(digits.unwrap_or(0).wrapping_mul(10).wrapping_add(digit));
            continue;
        }
        flush(&mut key, &mut digits);
        if let Some(position) = PUNCTUATION_ORDER.find(scalar).filter(|_| scalar.is_ascii()) {
            key.primary.push(Primary { class: 0, weight: position as u64 });
            key.secondary.push(0);
            key.tertiary.push(0);
        } else if scalar.is_ascii_alphabetic() {
            key.primary.push(Primary { class: 2, weight: u64::from(scalar.to_ascii_lowercase() as u8) });
            key.secondary.push(0);
            key.tertiary.push(u8::from(scalar.is_ascii_uppercase()));
        } else if scalar.is_ascii() {
            // The other control characters carry no weight.
        } else if unicode_normalization::char::is_combining_mark(scalar) {
            if let Some(last) = key.secondary.last_mut() {
                *last = last.saturating_add(1);
            }
        } else {
            let lower = scalar.to_lowercase().next().unwrap_or(scalar);
            key.primary.push(Primary { class: 3, weight: u64::from(lower as u32) });
            key.secondary.push(0);
            key.tertiary.push(u8::from(lower != scalar));
        }
    }
    flush(&mut key, &mut digits);
    key
}

/// The order `JSONSerialization` gives keys under `.sortedKeys`: Foundation's
/// localized, numeric comparison, as Finder sorts names.
///
/// For ASCII keys, which is what every payload of the app has, the order is
/// reproduced:
///
/// * punctuation first, in this order: tab, line feed, vertical tab, form
///   feed, carriage return, space, then `_ - , ; : ! ? . ' " ( ) [ ] { } @
///   * / \ & # % ` ^ + < = > | ~ $`; then digits; then letters;
/// * a run of digits counts as its number (`a2` before `a10`); leading
///   zeros do not count, and a number that does not fit 64 bits wraps;
/// * letters compare without case; only when two keys are otherwise equal
///   does the first difference in case decide, lower case first (`key`,
///   `Key`, `KEY`, then `key_1`).
///
/// `Ordering::Equal` for two different keys (numbers that differ only in
/// leading zeros, or in ignored control characters) means Foundation leaves
/// their order to chance; the sort keeps them in the order of the value.
///
/// PORT-NOTE: outside ASCII Foundation uses the collation rules of the
/// user's language from ICU, which this crate does not carry. A letter with
/// an accent sorts with its plain letter (`é` between `e` and `f`) and other
/// scripts follow in code point order; that matches Foundation for Latin
/// and Greek text in most cases, not all. No key the app writes with
/// `JSONSerialization` is outside ASCII.
pub fn compare_keys_localized(left: &str, right: &str) -> Ordering {
    let left = collation_key(left);
    let right = collation_key(right);
    left.primary
        .cmp(&right.primary)
        .then_with(|| left.secondary.cmp(&right.secondary))
        .then_with(|| left.tertiary.cmp(&right.tertiary))
}

// ---------------------------------------------------------------------------
// Dates
// ---------------------------------------------------------------------------

/// `dateEncodingStrategy = .iso8601` / `dateDecodingStrategy = .iso8601` for
/// a `jiff::Timestamp` field: `#[serde(with = "swift_json::iso8601")]`.
///
/// Written as `2026-12-26T16:00:00Z`: UTC, whole seconds, the fraction cut
/// off. Read back from that form, with `Z` or a numeric offset.
///
/// PORT-NOTE: Foundation's reader also takes a few impossible values and
/// rolls them over (`24:00:00`, 30 February, second 60); they are refused
/// here.
pub mod iso8601 {
    use serde::{Deserialize, Deserializer, Serializer};

    use crate::swift_compat;

    pub fn serialize<S: Serializer>(date: &jiff::Timestamp, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&swift_compat::iso8601_internet_date_time(*date))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<jiff::Timestamp, D::Error> {
        let text = String::deserialize(deserializer)?;
        parse(&text).ok_or_else(|| serde::de::Error::custom("Expected date string to be ISO8601-formatted."))
    }

    /// The instant an ISO-8601 date-time string stands for, when it has the
    /// form Foundation accepts.
    pub fn parse(text: &str) -> Option<jiff::Timestamp> {
        static FORM: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
            regex::Regex::new(r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d+)?(Z|[+-]\d{2}(:?\d{2})?)$")
                .expect("valid pattern")
        });
        if !FORM.is_match(text) {
            return None;
        }
        text.parse::<jiff::Timestamp>().ok()
    }

    /// The same for `Date?`: `#[serde(default, with = "swift_json::iso8601::option",
    /// skip_serializing_if = "Option::is_none")]`.
    pub mod option {
        use serde::{Deserialize, Deserializer, Serializer};

        use crate::swift_compat;

        pub fn serialize<S: Serializer>(date: &Option<jiff::Timestamp>, serializer: S) -> Result<S::Ok, S::Error> {
            match date {
                Some(date) => serializer.serialize_str(&swift_compat::iso8601_internet_date_time(*date)),
                None => serializer.serialize_none(),
            }
        }

        pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<jiff::Timestamp>, D::Error> {
            match Option::<String>::deserialize(deserializer)? {
                None => Ok(None),
                Some(text) => super::parse(&text)
                    .map(Some)
                    .ok_or_else(|| serde::de::Error::custom("Expected date string to be ISO8601-formatted.")),
            }
        }
    }
}

/// The default `dateEncodingStrategy` (`.deferredToDate`) for a
/// `jiff::Timestamp` field: a `Double`, seconds since 2001-01-01T00:00:00Z.
///
/// PORT-NOTE: a Swift `Date` is that `Double`; a `jiff::Timestamp` counts
/// nanoseconds. For an instant that has a fraction of a second the last
/// digits written can differ from Swift's by the rounding of the `Double`.
pub mod deferred_to_date {
    use serde::{Deserialize, Deserializer, Serializer};

    const REFERENCE_DATE_UNIX_SECONDS: i128 = 978_307_200;

    pub fn serialize<S: Serializer>(date: &jiff::Timestamp, serializer: S) -> Result<S::Ok, S::Error> {
        let nanoseconds = date.as_nanosecond() - REFERENCE_DATE_UNIX_SECONDS * 1_000_000_000;
        let seconds = nanoseconds.div_euclid(1_000_000_000) as f64;
        let fraction = nanoseconds.rem_euclid(1_000_000_000) as f64 / 1e9;
        serializer.serialize_f64(seconds + fraction)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<jiff::Timestamp, D::Error> {
        let seconds = f64::deserialize(deserializer)?;
        let nanoseconds = (seconds * 1e9).round() as i128 + REFERENCE_DATE_UNIX_SECONDS * 1_000_000_000;
        jiff::Timestamp::from_nanosecond(nanoseconds).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    // Every expected string below was printed by Foundation (Swift 6.4,
    // macOS 27) for the same value.

    fn double(value: f64) -> Value {
        Value::from(value)
    }

    // 3.14 below is the Float Swift was given, not an attempt at pi.
    #[allow(clippy::approx_constant)]
    #[test]
    fn doubles_are_written_as_each_writer_writes_them() {
        // (value, JSONEncoder, JSONSerialization)
        let cases: [(f64, &str, &str); 28] = [
            (1.0, "1", "1"),
            (0.1, "0.1", "0.10000000000000001"),
            (1e21, "1e+21", "1e+21"),
            (-0.0, "-0", "-0"),
            (0.0, "0", "0"),
            (1.5, "1.5", "1.5"),
            (100.0, "100", "100"),
            (1e15, "1000000000000000", "1000000000000000"),
            (1e16, "1e+16", "10000000000000000"),
            (1e17, "1e+17", "1e+17"),
            (9007199254740992.0, "9007199254740992", "9007199254740992"),
            (9007199254740994.0, "9.007199254740994e+15", "9007199254740994"),
            (18014398509481984.0, "1.8014398509481984e+16", "18014398509481984"),
            (123456789012345680.0, "1.2345678901234568e+17", "1.2345678901234568e+17"),
            (0.0001, "0.0001", "0.0001"),
            (0.00001, "1e-05", "1.0000000000000001e-05"),
            (1.23e-7, "1.23e-07", "1.23e-07"),
            (std::f64::consts::PI, "3.141592653589793", "3.1415926535897931"),
            (1e100, "1e+100", "1e+100"),
            (5e-324, "5e-324", "4.9406564584124654e-324"),
            (f64::MAX, "1.7976931348623157e+308", "1.7976931348623157e+308"),
            (-2.5, "-2.5", "-2.5"),
            (16000.0, "16000", "16000"),
            (0.30000000000000004, "0.30000000000000004", "0.30000000000000004"),
            (1234567.125, "1234567.125", "1234567.125"),
            (4.35, "4.35", "4.3499999999999996"),
            (2.675, "2.675", "2.6749999999999998"),
            (0.001, "0.001", "0.001"),
        ];
        for (value, encoder, serialization) in cases {
            assert_eq!(encode_value(&json!([double(value)]), Options::NONE), format!("[{encoder}]"));
            assert_eq!(serialize(&json!([double(value)]), Options::NONE), format!("[{serialization}]"));
        }
        // A Float goes through JSONSerialization as the Double it widens to.
        assert_eq!(serialize(&json!([double(f64::from(0.1f32))]), Options::NONE), "[0.10000000149011612]");
        assert_eq!(serialize(&json!([double(f64::from(3.14f32))]), Options::NONE), "[3.1400001049041748]");
    }

    #[test]
    fn integers_booleans_and_null_are_written_in_full() {
        let value = json!([i64::MAX, i64::MIN, 0, -1]);
        assert_eq!(encode_value(&value, Options::NONE), "[9223372036854775807,-9223372036854775808,0,-1]");
        assert_eq!(serialize(&value, Options::NONE), "[9223372036854775807,-9223372036854775808,0,-1]");
        assert_eq!(encode_value(&json!([u64::MAX]), Options::NONE), "[18446744073709551615]");
        assert_eq!(serialize(&json!([true, false, null]), Options::NONE), "[true,false,null]");
        assert_eq!(encode_value(&json!([null, 1]), Options::NONE), "[null,1]");
    }

    #[test]
    fn strings_are_escaped_as_foundation_escapes_them() {
        let controls: String = (0u8..0x20).map(char::from).collect();
        let expected = "[\"\\u0000\\u0001\\u0002\\u0003\\u0004\\u0005\\u0006\\u0007\\b\\t\\n\\u000b\\f\\r\\u000e\\u000f\\u0010\\u0011\\u0012\\u0013\\u0014\\u0015\\u0016\\u0017\\u0018\\u0019\\u001a\\u001b\\u001c\\u001d\\u001e\\u001f\"]";
        for options in [Options::NONE, Options::NONE.without_escaping_slashes()] {
            assert_eq!(encode_value(&json!([controls]), options), expected);
            assert_eq!(serialize(&json!([controls]), options), expected);
        }
        // (value, default, .withoutEscapingSlashes); both writers agree.
        let cases = [
            ("\u{7f}", "[\"\u{7f}\"]", "[\"\u{7f}\"]"),
            ("\u{80}\u{9f}", "[\"\u{80}\u{9f}\"]", "[\"\u{80}\u{9f}\"]"),
            ("a/b", "[\"a\\/b\"]", "[\"a/b\"]"),
            ("q\"q", "[\"q\\\"q\"]", "[\"q\\\"q\"]"),
            ("b\\b", "[\"b\\\\b\"]", "[\"b\\\\b\"]"),
            ("é ΤΈΛΟΣ εντολής", "[\"é ΤΈΛΟΣ εντολής\"]", "[\"é ΤΈΛΟΣ εντολής\"]"),
            ("\u{2028}\u{2029}", "[\"\u{2028}\u{2029}\"]", "[\"\u{2028}\u{2029}\"]"),
            ("😀", "[\"😀\"]", "[\"😀\"]"),
            ("</script>", "[\"<\\/script>\"]", "[\"</script>\"]"),
            ("\u{feff}x", "[\"\u{feff}x\"]", "[\"\u{feff}x\"]"),
            ("e\u{301}", "[\"e\u{301}\"]", "[\"e\u{301}\"]"),
        ];
        for (value, escaped, unescaped) in cases {
            assert_eq!(encode_value(&json!([value]), Options::NONE), escaped);
            assert_eq!(serialize(&json!([value]), Options::NONE), escaped);
            assert_eq!(encode_value(&json!([value]), Options::NONE.without_escaping_slashes()), unescaped);
            assert_eq!(serialize(&json!([value]), Options::NONE.without_escaping_slashes()), unescaped);
        }
        // Keys are escaped like values.
        let object = json!({"a/b\"\n": 1});
        assert_eq!(encode_value(&object, Options::NONE), "{\"a\\/b\\\"\\n\":1}");
        assert_eq!(serialize(&object, Options::NONE), "{\"a\\/b\\\"\\n\":1}");
        // Fragments.
        assert_eq!(encode_value(&json!("x/y"), Options::NONE), "\"x\\/y\"");
        assert_eq!(encode_value(&json!(5), Options::NONE.pretty_printed()), "5");
    }

    fn sample() -> Value {
        json!({
            "x": 1,
            "list": [1, 2],
            "empty": [],
            "emptyObj": {},
            "s": "a/b",
            "nested": [[], [1]],
            "d": {"k": {}, "j": {"z": 1}},
        })
    }

    const PRETTY_SORTED: &str = "{\n  \"d\" : {\n    \"j\" : {\n      \"z\" : 1\n    },\n    \"k\" : {\n\n    }\n  },\n  \"empty\" : [\n\n  ],\n  \"emptyObj\" : {\n\n  },\n  \"list\" : [\n    1,\n    2\n  ],\n  \"nested\" : [\n    [\n\n    ],\n    [\n      1\n    ]\n  ],\n  \"s\" : \"a\\/b\",\n  \"x\" : 1\n}";

    #[test]
    fn pretty_printing_matches_foundation() {
        assert_eq!(encode_value(&sample(), Options::PRETTY_SORTED_KEYS), PRETTY_SORTED);
        assert_eq!(serialize(&sample(), Options::PRETTY_SORTED_KEYS), PRETTY_SORTED);
        assert_eq!(
            encode_value(&sample(), Options::PRETTY_SORTED_KEYS_WITHOUT_ESCAPING_SLASHES),
            PRETTY_SORTED.replace("a\\/b", "a/b")
        );
        assert_eq!(encode_value(&json!([]), Options::NONE.pretty_printed()), "[\n\n]");
        assert_eq!(encode_value(&json!({}), Options::NONE.pretty_printed()), "{\n\n}");
        assert_eq!(serialize(&json!([]), Options::NONE.pretty_printed()), "[\n\n]");
        assert_eq!(serialize(&json!({}), Options::NONE.pretty_printed()), "{\n\n}");
        assert_eq!(encode_value(&json!([]), Options::NONE), "[]");
        assert_eq!(serialize(&json!({}), Options::NONE), "{}");
        let list = json!([{"a": 1}, {}]);
        let expected = "[\n  {\n    \"a\" : 1\n  },\n  {\n\n  }\n]";
        assert_eq!(encode_value(&list, Options::PRETTY_SORTED_KEYS), expected);
        assert_eq!(serialize(&list, Options::PRETTY_SORTED_KEYS), expected);
    }

    #[test]
    fn compact_output_has_no_spaces() {
        assert_eq!(
            encode_value(&sample(), Options::SORTED_KEYS),
            "{\"d\":{\"j\":{\"z\":1},\"k\":{}},\"empty\":[],\"emptyObj\":{},\"list\":[1,2],\"nested\":[[],[1]],\"s\":\"a\\/b\",\"x\":1}"
        );
        let mut with_more = sample();
        with_more["n"] = Value::Null;
        with_more["t"] = Value::Bool(true);
        with_more["f"] = double(1.5);
        assert_eq!(
            serialize(&with_more, Options::SORTED_KEYS),
            "{\"d\":{\"j\":{\"z\":1},\"k\":{}},\"empty\":[],\"emptyObj\":{},\"f\":1.5,\"list\":[1,2],\"n\":null,\"nested\":[[],[1]],\"s\":\"a\\/b\",\"t\":true,\"x\":1}"
        );
    }

    #[test]
    fn unsorted_keys_keep_the_order_of_the_value() {
        let value = json!({"z": 1, "a": 2, "m": 3});
        assert_eq!(encode_value(&value, Options::NONE), "{\"z\":1,\"a\":2,\"m\":3}");
        assert_eq!(serialize(&value, Options::NONE), "{\"z\":1,\"a\":2,\"m\":3}");
    }

    fn small_keys() -> Value {
        let mut map = serde_json::Map::new();
        for key in [
            "a", "B", "A", "b", "a10", "a2", "a02", "_a", "-a", "Z", "é", "e", "f", "α", "Ά", "10", "9", "1", "01",
            "key_10", "key_2", "Key_3",
        ] {
            map.insert(key.to_string(), json!(1));
        }
        Value::Object(map)
    }

    #[test]
    fn the_encoder_sorts_keys_by_their_bytes() {
        assert_eq!(
            encode_value(&small_keys(), Options::SORTED_KEYS),
            "{\"-a\":1,\"01\":1,\"1\":1,\"10\":1,\"9\":1,\"A\":1,\"B\":1,\"Key_3\":1,\"Z\":1,\"_a\":1,\"a\":1,\"a02\":1,\"a10\":1,\"a2\":1,\"b\":1,\"e\":1,\"f\":1,\"key_10\":1,\"key_2\":1,\"é\":1,\"Ά\":1,\"α\":1}"
        );
    }

    #[test]
    fn serialization_sorts_keys_as_finder_sorts_names() {
        // "1" and "01" are the same number; Foundation printed "1" first.
        assert_eq!(
            serialize(&small_keys(), Options::SORTED_KEYS),
            "{\"_a\":1,\"-a\":1,\"1\":1,\"01\":1,\"9\":1,\"10\":1,\"a\":1,\"A\":1,\"a2\":1,\"a02\":1,\"a10\":1,\"b\":1,\"B\":1,\"e\":1,\"é\":1,\"f\":1,\"key_2\":1,\"Key_3\":1,\"key_10\":1,\"Z\":1,\"α\":1,\"Ά\":1}"
        );
        // Punctuation and control characters between two letters.
        let order = [
            "a\tb", "a\nb", "a\u{0b}b", "a\u{0c}b", "a\rb", "a b", "a_b", "a-b", "a'b", "a\"b", "a(b", "a*b", "a/b",
            "a\\b", "a&b", "a$b", "a0b", "a\u{0}b", "a\u{1}b", "a\u{1b}b", "a\u{1f}b", "ab", "a\u{7f}b",
        ];
        for pair in order.windows(2) {
            assert_ne!(compare_keys_localized(pair[0], pair[1]), Ordering::Greater, "{:?} {:?}", pair[0], pair[1]);
        }
        assert_eq!(compare_keys_localized("a0b", "ab"), Ordering::Less);
        assert_eq!(compare_keys_localized("a\u{1}b", "ab"), Ordering::Equal);
    }

    fn fixture(text: &str) -> Vec<String> {
        text.lines()
            .map(|line| {
                let bytes: Vec<u8> = (0..line.len())
                    .step_by(2)
                    .map(|index| u8::from_str_radix(&line[index..index + 2], 16).unwrap())
                    .collect();
                String::from_utf8(bytes).unwrap()
            })
            .collect()
    }

    /// 670 keys (ASCII letters in both cases, digits, punctuation, numbers
    /// with leading zeros and beyond 64 bits, accented Latin, Greek, CJK,
    /// emoji) in the order `JSONEncoder` wrote them with `.sortedKeys`.
    #[test]
    fn the_encoder_order_matches_foundation_for_a_large_key_set() {
        let expected = fixture(include_str!("../tests/fixtures/swift_json_sorted_keys_encoder.txt"));
        let mut map = serde_json::Map::new();
        for key in expected.iter().rev() {
            map.insert(key.clone(), json!(1));
        }
        let written = encode_value(&Value::Object(map), Options::SORTED_KEYS_WITHOUT_ESCAPING_SLASHES);
        let body: Vec<String> = expected
            .iter()
            .map(|key| format!("{}:1", serde_json::to_string(key).unwrap()))
            .collect();
        assert_eq!(written, format!("{{{}}}", body.join(",")));
    }

    /// The same keys in the order `JSONSerialization` wrote them. Every
    /// neighbouring pair of ASCII keys must be in order (or equal, where
    /// Foundation leaves the order to chance).
    #[test]
    fn the_serialization_order_matches_foundation_for_ascii_keys() {
        let expected = fixture(include_str!("../tests/fixtures/swift_json_sorted_keys_serialization.txt"));
        let ascii: Vec<&String> = expected.iter().filter(|key| key.is_ascii()).collect();
        assert!(ascii.len() > 200);
        for pair in ascii.windows(2) {
            assert_ne!(compare_keys_localized(pair[0], pair[1]), Ordering::Greater, "{:?} {:?}", pair[0], pair[1]);
        }
        // Keys that compare equal differ only in leading zeros.
        for pair in ascii.windows(2) {
            if compare_keys_localized(pair[0], pair[1]) == Ordering::Equal {
                let strip = |key: &str| -> String {
                    let mut out = String::new();
                    let mut number = String::new();
                    for scalar in key.chars().chain(std::iter::once('\u{0}')) {
                        if scalar.is_ascii_digit() {
                            number.push(scalar);
                        } else {
                            if !number.is_empty() {
                                let trimmed = number.trim_start_matches('0');
                                out.push_str(if trimmed.is_empty() { "0" } else { trimmed });
                                number.clear();
                            }
                            out.push(scalar);
                        }
                    }
                    out
                };
                assert_eq!(strip(pair[0]), strip(pair[1]), "{:?} {:?}", pair[0], pair[1]);
            }
        }
    }

    #[derive(Serialize)]
    struct Optional {
        #[serde(skip_serializing_if = "Option::is_none")]
        a: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        b: Option<String>,
    }

    #[derive(Serialize, serde::Deserialize, PartialEq, Debug)]
    struct Dated {
        #[serde(with = "iso8601")]
        d: jiff::Timestamp,
    }

    #[derive(Serialize)]
    struct Deferred {
        #[serde(with = "deferred_to_date")]
        d: jiff::Timestamp,
    }

    #[test]
    fn serializable_values_are_encoded() {
        // struct Opt: Encodable { let a: Int?; let b: String? } with a == nil
        assert_eq!(encode(&Optional { a: None, b: Some("x".to_string()) }, Options::NONE).unwrap(), "{\"b\":\"x\"}");
    }

    #[test]
    fn iso8601_dates_are_written_and_read_as_foundation_does() {
        let at = |seconds: i64, nanoseconds: i32| jiff::Timestamp::new(seconds, nanoseconds).unwrap();
        let cases = [
            (at(0, 0), "{\"d\":\"1970-01-01T00:00:00Z\"}"),
            (at(1, 0), "{\"d\":\"1970-01-01T00:00:01Z\"}"),
            (at(0, 500_000_000), "{\"d\":\"1970-01-01T00:00:00Z\"}"),
            (at(0, 999_000_000), "{\"d\":\"1970-01-01T00:00:00Z\"}"),
            (at(0, -500_000_000), "{\"d\":\"1969-12-31T23:59:59Z\"}"),
            (at(1_798_300_800, 999_600_000), "{\"d\":\"2026-12-26T16:00:00Z\"}"),
        ];
        for (date, expected) in cases {
            assert_eq!(encode(&Dated { d: date }, Options::NONE).unwrap(), expected);
        }
        // JSONDecoder with .iso8601: accepted forms and their instants.
        let accepted = [
            ("2026-05-16T00:00:00Z", 1_778_889_600),
            ("2026-05-16T00:00:00.000Z", 1_778_889_600),
            ("2026-05-16T02:00:00+02:00", 1_778_889_600),
            ("2026-05-16T02:00:00+0200", 1_778_889_600),
            ("2026-05-16T00:00:00-00:30", 1_778_891_400),
            ("2026-05-16T00:00:00+02", 1_778_882_400),
        ];
        for (text, seconds) in accepted {
            let decoded: Dated = serde_json::from_str(&format!("{{\"d\":\"{text}\"}}")).unwrap();
            assert_eq!(decoded.d.as_second(), seconds, "{text}");
        }
        for text in [
            "2026-05-16t00:00:00z",
            "2026-05-16 00:00:00Z",
            "2026-05-16T00:00:00",
            "2026-05-16T00:00Z",
            "20260516T000000Z",
            " 2026-05-16T00:00:00Z",
        ] {
            assert!(serde_json::from_str::<Dated>(&format!("{{\"d\":\"{text}\"}}")).is_err(), "{text}");
        }
    }

    #[test]
    fn deferred_dates_are_seconds_since_2001() {
        let at = |seconds: i64, nanoseconds: i32| jiff::Timestamp::new(seconds, nanoseconds).unwrap();
        // Date(timeIntervalSince1970: 0), 1, 0.5, -0.5
        assert_eq!(encode(&Deferred { d: at(0, 0) }, Options::NONE).unwrap(), "{\"d\":-978307200}");
        assert_eq!(encode(&Deferred { d: at(1, 0) }, Options::NONE).unwrap(), "{\"d\":-978307199}");
        assert_eq!(encode(&Deferred { d: at(0, 500_000_000) }, Options::NONE).unwrap(), "{\"d\":-978307199.5}");
        assert_eq!(encode(&Deferred { d: at(0, -500_000_000) }, Options::NONE).unwrap(), "{\"d\":-978307200.5}");
        assert_eq!(encode(&Deferred { d: at(100_000_000_000, 0) }, Options::NONE).unwrap(), "{\"d\":99021692800}");
    }
}
