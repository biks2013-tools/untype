//! `FloatingPointFormatStyle.number.precision(.fractionLength(0...2))`, the format of the "Warn
//! below" field (UntypeSettingsWindow.swift 850), in the user's locale.
//!
//! PORT-NOTE: `NSNumberFormatter`, lenient, reading as far as there is a number, gives what the
//! format style gives. Compared in the Swift app on 23 texts and 8 values (scene `settings-typing`
//! of the reference harness): "7." and "7a" read 7; where "," is the decimal separator "7.2" reads
//! 7 and "7.25" reads 725; halves round to even (0.125 shows 0.12).

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::msg_send;
use objc2_foundation::{NSNumber, NSNumberFormatter, NSNumberFormatterStyle, NSRange, NSString};

fn formatter() -> Retained<NSNumberFormatter> {
    let formatter = NSNumberFormatter::new();
    formatter.setNumberStyle(NSNumberFormatterStyle::DecimalStyle);
    formatter.setMinimumFractionDigits(0);
    formatter.setMaximumFractionDigits(2);
    formatter.setLenient(true);
    formatter
}

/// What the field shows for a value.
pub fn format_amount(value: f64) -> String {
    formatter().stringFromNumber(&NSNumber::numberWithDouble(value)).map(|text| text.to_string()).unwrap_or_default()
}

/// The value of what was typed: the number the text begins with; None: it begins with none.
pub fn parse_amount(text: &str) -> Option<f64> {
    if text.is_empty() {
        return None;
    }
    let string = NSString::from_str(text);
    let mut range = NSRange::new(0, string.length());
    let mut value: Option<Retained<AnyObject>> = None;
    let read: bool = unsafe {
        msg_send![
            &formatter(),
            getObjectValue: &mut value,
            forString: &*string,
            range: &mut range,
            error: std::ptr::null_mut::<*mut AnyObject>()
        ]
    };
    value.filter(|_| read)?.downcast::<NSNumber>().ok().map(|number| number.doubleValue())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_read_as_far_as_they_go() {
        for (text, value) in [
            ("7", Some(7.0)),
            ("7.", Some(7.0)),
            ("7,", Some(7.0)),
            ("7a", Some(7.0)),
            (" 7", Some(7.0)),
            ("-3", Some(-3.0)),
            ("0", Some(0.0)),
            ("a7", None),
            ("$7", None),
            ("", None),
        ] {
            assert_eq!(parse_amount(text), value, "{text:?}");
        }
        assert_eq!(format_amount(5.0), "5");
        // Whatever the locale's separator, a shown value reads as itself.
        assert_eq!(parse_amount(&format_amount(0.5)), Some(0.5));
        assert_eq!(parse_amount(&format_amount(7255.25)), Some(7255.25));
        assert_eq!(parse_amount(&format_amount(0.125)), Some(0.12));
    }
}
