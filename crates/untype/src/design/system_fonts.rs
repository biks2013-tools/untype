//! The macOS system font as SwiftUI uses it: `.system(size:weight:design:)` and the text styles.
//!
//! Port of every `.font(…)` in `Sources/UntypeMac/*.swift`. Measured on macOS 27.3.1:
//!
//! - GPUI's family `.SystemUIFont` is `.AppleSystemUIFont` (San Francisco); `design: .rounded` is the
//!   family `.AppleSystemUIFontRounded`, `design: .monospaced` is `.AppleSystemUIFontMonospaced`.
//!   GPUI shapes the text with CoreText at the exact point size, so the widths (SF tracks by size)
//!   are the ones AppKit gives; `examples/design_gallery.rs` with `GALLERY_MEASURE=1` prints them
//!   next to `NSAttributedString.size()`.
//! - GPUI picks the face of a family by CSS weight (font-kit). The system faces report the weights
//!   regular 400, medium 530, semibold 600, bold 700, heavy 780, black 810, so asking for 500 gives
//!   the regular face and asking for 800 gives black: [`Weight::gpui`] holds the numbers that select
//!   the right faces.
//! - The height of a line of SwiftUI `Text` depends only on the point size and is what
//!   `NSAttributedString.size()` returns (13 → 16, 12 → 15, 11 → 14, 10 → 13, 15 → 19, 26 → 30 …).
//!   [`line_height`] asks AppKit; [`MEASURED_LINE_HEIGHTS`] is the table for the sizes the UI uses.

use std::cell::RefCell;
use std::collections::HashMap;

use gpui_kit::{Font, FontFeatures, FontStyle, FontWeight, SharedString};
use objc2::AnyThread;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{
    NSAttributedStringNSStringDrawing, NSFont, NSFontAttributeName, NSFontDescriptorSystemDesignMonospaced,
    NSFontDescriptorSystemDesignRounded, NSFontWeightBold, NSFontWeightHeavy, NSFontWeightMedium,
    NSFontWeightRegular, NSFontWeightSemibold,
};
use objc2_foundation::{NSAttributedString, NSDictionary, NSString};

/// `Font.Weight` (the cases the UI uses).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Weight {
    Regular,
    Medium,
    Semibold,
    Bold,
    Heavy,
}

impl Weight {
    pub const ALL: [Weight; 5] = [Weight::Regular, Weight::Medium, Weight::Semibold, Weight::Bold, Weight::Heavy];

    pub fn as_str(self) -> &'static str {
        match self {
            Weight::Regular => "regular",
            Weight::Medium => "medium",
            Weight::Semibold => "semibold",
            Weight::Bold => "bold",
            Weight::Heavy => "heavy",
        }
    }

    pub fn from_raw(raw: &str) -> Option<Self> {
        Weight::ALL.into_iter().find(|weight| weight.as_str() == raw)
    }

    /// The weight to ask GPUI for so that it selects this face of the system family (see the module text).
    pub fn gpui(self) -> FontWeight {
        match self {
            Weight::Regular => FontWeight(400.0),
            Weight::Medium => FontWeight(530.0),
            Weight::Semibold => FontWeight(600.0),
            Weight::Bold => FontWeight(700.0),
            Weight::Heavy => FontWeight(780.0),
        }
    }

    /// `NSFont.Weight`.
    pub fn ns_font_weight(self) -> f64 {
        unsafe {
            match self {
                Weight::Regular => NSFontWeightRegular,
                Weight::Medium => NSFontWeightMedium,
                Weight::Semibold => NSFontWeightSemibold,
                Weight::Bold => NSFontWeightBold,
                Weight::Heavy => NSFontWeightHeavy,
            }
        }
    }
}

/// `Font.Design` (the cases the UI uses).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Design {
    Default,
    Rounded,
    Monospaced,
}

impl Design {
    pub const ALL: [Design; 3] = [Design::Default, Design::Rounded, Design::Monospaced];

    pub fn as_str(self) -> &'static str {
        match self {
            Design::Default => "default",
            Design::Rounded => "rounded",
            Design::Monospaced => "monospaced",
        }
    }

    pub fn from_raw(raw: &str) -> Option<Self> {
        Design::ALL.into_iter().find(|design| design.as_str() == raw)
    }

    /// The CoreText family GPUI loads for this design.
    pub fn family(self) -> &'static str {
        match self {
            Design::Default => ".SystemUIFont",
            Design::Rounded => ".AppleSystemUIFontRounded",
            Design::Monospaced => ".AppleSystemUIFontMonospaced",
        }
    }
}

/// `Font.system(size:weight:design:)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SystemFont {
    pub size: f32,
    pub weight: Weight,
    pub design: Design,
    /// `.monospacedDigit()`.
    pub monospaced_digit: bool,
    /// The line height of a text style whose font carries extra leading (`.largeTitle`, `.title2`);
    /// `None`: the height of `.system(size:)`.
    pub style_line_height: Option<f32>,
    /// `.italic()`.
    pub italic: bool,
}

impl SystemFont {
    /// `.system(size:)`: regular weight, default design.
    pub const fn system(size: f32) -> Self {
        SystemFont { size, weight: Weight::Regular, design: Design::Default, monospaced_digit: false, style_line_height: None, italic: false }
    }

    /// `.system(size:weight:design:)`.
    pub const fn new(size: f32, weight: Weight, design: Design) -> Self {
        SystemFont { size, weight, design, monospaced_digit: false, style_line_height: None, italic: false }
    }

    /// `.weight(_:)`.
    pub const fn weight(mut self, weight: Weight) -> Self {
        self.weight = weight;
        self
    }

    /// `design:`.
    pub const fn design(mut self, design: Design) -> Self {
        self.design = design;
        self
    }

    /// `.italic()`.
    pub const fn italic(mut self) -> Self {
        self.italic = true;
        self
    }

    /// `.monospacedDigit()`.
    pub const fn monospaced_digit(mut self) -> Self {
        self.monospaced_digit = true;
        self
    }

    /// The GPUI font: family and weight; the size is given where the text is laid out.
    pub fn gpui_font(&self) -> Font {
        Font {
            family: SharedString::new_static(self.design.family()),
            features: if self.monospaced_digit {
                FontFeatures(std::sync::Arc::new(vec![("tnum".to_string(), 1)]))
            } else {
                FontFeatures::default()
            },
            fallbacks: None,
            weight: self.weight.gpui(),
            style: if self.italic { FontStyle::Italic } else { FontStyle::Normal },
        }
    }

    /// The height SwiftUI gives one line of `Text` in this font.
    pub fn line_height(&self) -> f32 {
        if let Some(height) = self.style_line_height {
            return height;
        }
        line_height(self.size)
    }

    /// The distance from the top of a line of `Text` to its first baseline, as SwiftUI lays it out:
    /// the font's ascent (`NSFont.ascender`, the same in the three designs) rounded to a whole
    /// point. See `swift_text::baseline_offset`.
    pub fn first_baseline(&self) -> f32 {
        (NSFont::systemFontOfSize(self.size as f64).ascender() as f32).round()
    }

    /// `NSFont.systemFont(ofSize:weight:)` with the design applied.
    pub fn ns_font(&self) -> Retained<NSFont> {
        let upright = self.upright_ns_font();
        if !self.italic {
            return upright;
        }
        let descriptor = upright.fontDescriptor();
        let italic = descriptor.symbolicTraits() | objc2_app_kit::NSFontDescriptorSymbolicTraits::TraitItalic;
        NSFont::fontWithDescriptor_size(&descriptor.fontDescriptorWithSymbolicTraits(italic), self.size as f64)
            .unwrap_or(upright)
    }

    fn upright_ns_font(&self) -> Retained<NSFont> {
        let base = NSFont::systemFontOfSize_weight(self.size as f64, self.weight.ns_font_weight());
        let design = unsafe {
            match self.design {
                Design::Default => return base,
                Design::Rounded => NSFontDescriptorSystemDesignRounded,
                Design::Monospaced => NSFontDescriptorSystemDesignMonospaced,
            }
        };
        let descriptor = base
            .fontDescriptor()
            .fontDescriptorWithDesign(design)
            .expect("the system font has a rounded and a monospaced design");
        NSFont::fontWithDescriptor_size(&descriptor, self.size as f64).expect("a system font for the descriptor")
    }
}

/// `Font.SwiftTextStyle` on macOS: point size and weight, measured with
/// `NSFont.preferredFont(forTextStyle:)` (macOS has no Dynamic Type; the sizes are fixed).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SwiftTextStyle {
    LargeTitle,
    Title,
    Title2,
    Title3,
    Headline,
    Subheadline,
    Body,
    Callout,
    Footnote,
    Caption,
    Caption2,
}

impl SwiftTextStyle {
    pub const ALL: [SwiftTextStyle; 11] = [
        SwiftTextStyle::LargeTitle,
        SwiftTextStyle::Title,
        SwiftTextStyle::Title2,
        SwiftTextStyle::Title3,
        SwiftTextStyle::Headline,
        SwiftTextStyle::Subheadline,
        SwiftTextStyle::Body,
        SwiftTextStyle::Callout,
        SwiftTextStyle::Footnote,
        SwiftTextStyle::Caption,
        SwiftTextStyle::Caption2,
    ];

    /// `.font(.body)` and so on.
    ///
    /// Sizes and weights are those of `NSFont.preferredFont(forTextStyle:)` on macOS (they do not
    /// follow a Dynamic Type setting there). The fonts of `.largeTitle` and `.title2` carry extra
    /// leading: SwiftUI lays their lines out 31 and 21 pt high, where `.system(size: 26)` and
    /// `.system(size: 17)` give 30 and 20 (measured; the other nine styles equal `.system(size:)`).
    pub const fn font(self) -> SystemFont {
        match self {
            SwiftTextStyle::LargeTitle => {
                SystemFont { style_line_height: Some(31.0), ..SystemFont::system(26.0) }
            }
            SwiftTextStyle::Title => SystemFont::system(22.0),
            SwiftTextStyle::Title2 => SystemFont { style_line_height: Some(21.0), ..SystemFont::system(17.0) },
            SwiftTextStyle::Title3 => SystemFont::system(15.0),
            SwiftTextStyle::Headline => SystemFont::system(13.0).weight(Weight::Bold),
            SwiftTextStyle::Subheadline => SystemFont::system(11.0),
            SwiftTextStyle::Body => SystemFont::system(13.0),
            SwiftTextStyle::Callout => SystemFont::system(12.0),
            SwiftTextStyle::Footnote => SystemFont::system(10.0),
            SwiftTextStyle::Caption => SystemFont::system(10.0),
            SwiftTextStyle::Caption2 => SystemFont::system(10.0).weight(Weight::Medium),
        }
    }
}

/// The line heights of SwiftUI `Text` measured for the point sizes the UI uses (size, height).
pub const MEASURED_LINE_HEIGHTS: [(f32, f32); 24] = [
    (6.5, 8.0),
    (7.0, 9.0),
    (7.5, 9.0),
    (8.0, 10.0),
    (9.0, 11.0),
    (9.5, 12.0),
    (10.0, 13.0),
    (10.5, 13.0),
    (11.0, 14.0),
    (11.5, 14.0),
    (12.0, 15.0),
    (12.5, 15.0),
    (13.0, 16.0),
    (14.0, 17.0),
    (15.0, 19.0),
    (16.0, 19.0),
    (17.0, 20.0),
    (18.0, 21.0),
    (20.0, 24.0),
    (22.0, 26.0),
    (24.0, 28.0),
    (26.0, 30.0),
    (28.0, 33.0),
    (32.0, 38.0),
];

/// The height of one line of SwiftUI `Text` at `size` points: `NSAttributedString.size().height`
/// with the system font (the same for every weight and design).
pub fn line_height(size: f32) -> f32 {
    thread_local! {
        static CACHE: RefCell<HashMap<u32, f32>> = RefCell::new(HashMap::new());
    }
    if let Some(height) = CACHE.with(|cache| cache.borrow().get(&size.to_bits()).copied()) {
        return height;
    }
    let font = NSFont::systemFontOfSize(size as f64);
    let height = attributed_size("Ag", &font).1;
    CACHE.with(|cache| cache.borrow_mut().insert(size.to_bits(), height));
    height
}

/// `NSAttributedString(string:attributes:[.font: font]).size()` — what AppKit measures for one line.
pub fn attributed_size(text: &str, font: &NSFont) -> (f32, f32) {
    let key: &NSString = unsafe { NSFontAttributeName };
    let value: &AnyObject = font;
    let attributes = NSDictionary::from_slices(&[key], &[value]);
    let string = unsafe {
        NSAttributedString::initWithString_attributes(
            NSAttributedString::alloc(),
            &NSString::from_str(text),
            Some(&attributes),
        )
    };
    let size = string.size();
    (size.width as f32, size.height as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_heights_match_the_measured_table() {
        for (size, height) in MEASURED_LINE_HEIGHTS {
            assert_eq!(line_height(size), height, "size {size}");
        }
    }

    #[test]
    fn first_baselines_match_the_measured_table() {
        // `d[.firstTextBaseline]` of SwiftUI `Text`, measured.
        let measured = [
            (6.5, 6.0), (7.0, 7.0), (7.5, 7.0), (8.0, 8.0), (9.0, 9.0), (9.5, 9.0), (10.0, 10.0), (10.5, 10.0),
            (11.0, 11.0), (11.5, 11.0), (12.0, 12.0), (12.5, 12.0), (13.0, 13.0), (14.0, 14.0), (15.0, 15.0),
            (16.0, 15.0), (17.0, 16.0), (18.0, 17.0), (20.0, 19.0), (22.0, 21.0), (24.0, 23.0), (26.0, 25.0),
            (28.0, 27.0), (32.0, 31.0),
        ];
        for (size, baseline) in measured {
            for design in Design::ALL {
                assert_eq!(SystemFont::new(size, Weight::Regular, design).first_baseline(), baseline, "{size}");
            }
        }
    }

    #[test]
    fn text_styles_match_appkit() {
        use objc2_app_kit::*;
        let styles = unsafe {
            [
                (SwiftTextStyle::LargeTitle, NSFontTextStyleLargeTitle),
                (SwiftTextStyle::Title, NSFontTextStyleTitle1),
                (SwiftTextStyle::Title2, NSFontTextStyleTitle2),
                (SwiftTextStyle::Title3, NSFontTextStyleTitle3),
                (SwiftTextStyle::Headline, NSFontTextStyleHeadline),
                (SwiftTextStyle::Subheadline, NSFontTextStyleSubheadline),
                (SwiftTextStyle::Body, NSFontTextStyleBody),
                (SwiftTextStyle::Callout, NSFontTextStyleCallout),
                (SwiftTextStyle::Footnote, NSFontTextStyleFootnote),
                (SwiftTextStyle::Caption, NSFontTextStyleCaption1),
                (SwiftTextStyle::Caption2, NSFontTextStyleCaption2),
            ]
        };
        for (style, name) in styles {
            let font = unsafe { NSFont::preferredFontForTextStyle_options(name, &NSDictionary::new()) };
            assert_eq!(font.pointSize() as f32, style.font().size, "{style:?}");
            // The same face and weight: equal advance widths (the two fonts go by different names).
            let sample = "Hamburgefonstiv 0123456789";
            let (width, height) = attributed_size(sample, &font);
            assert_eq!(width, attributed_size(sample, &style.font().ns_font()).0, "{style:?}");
            // SwiftUI's line height is AppKit's, rounded up to a whole point.
            assert_eq!(height.ceil(), style.font().line_height(), "{style:?}");
        }
    }
}
