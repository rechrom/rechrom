//! CSS Fonts matching shared by FontFaceSet, web fonts and the platform
//! catalog. The caller owns the face list, tie order and unicode ranges.
use crate::description::{kNormalWidthValue, FontSelectionRange, FontSelectionValue};
use foundation::AtomicString;

// CSS family matching uses Unicode default case folding, like the Style-owned
// feature-values registry. Keep the common ASCII comparison allocation-free.
pub fn EqualFamilyName(unicode: &dyn foundation::unicode::IUnicodeProvider, left: &str, right: &str) -> bool {
    if left.is_ascii() && right.is_ascii() {
        return left.eq_ignore_ascii_case(right);
    }
    // String's char* constructor is Latin-1; the host boundary here is UTF-8.
    foundation::String::FromUtf8(left.as_bytes()).FoldCase(unicode)
        == foundation::String::FromUtf8(right.as_bytes()).FoldCase(unicode)
}

/// Compare a DOM family without allocating a UTF-8 string for ASCII names.
/// A non-ASCII name can fold to ASCII, for example the ligature ﬃ.
pub fn EqualAtomicFamilyName(unicode: &dyn foundation::unicode::IUnicodeProvider, left: &AtomicString, right: &str) -> bool {
    if right.is_ascii()
        && left
            .utf16_units()
            .unwrap_or_default()
            .iter()
            .all(|&c| c < 128)
    {
        return left.EqualsUtf8IgnoringAsciiCase(right);
    }
    EqualFamilyName(unicode, &left.Utf8(), right)
}

/// Blink compares width, slope, then weight (font_selection_algorithm.cc). Keep scalar
/// catalog weights at full precision and quantize CSS ranges only.
pub struct FontSelectionAlgorithm {
    width: FontSelectionValue,
    weight: f64,
    italic: bool,
}

/// Lower ranks win. Equal ranks retain the first matching group.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct FontSelectionRank {
    stretch: (bool, u16),
    slope_mismatch: bool,
    weight: (u8, f64),
}

impl FontSelectionAlgorithm {
    pub fn new(width: FontSelectionValue, weight: f64, italic: bool) -> Self {
        Self {
            width,
            weight,
            italic,
        }
    }

    // StretchDistance (font_selection_algorithm.cc:30-51). Blink adds
    // the distance to the family's outer bound on the less preferred side.
    // That offset is the same for every candidate on that side and greater
    // than or equal to every preferred distance. Compare the side first to
    // preserve that order without scanning the family again for its bounds.
    fn StretchRank(&self, width: FontSelectionRange) -> (bool, u16) {
        let nearest = width.clampToRange(self.width);
        let other_side = if self.width > kNormalWidthValue {
            nearest < self.width
        } else {
            nearest > self.width
        };
        (
            other_side,
            nearest.RawValue().abs_diff(self.width.RawValue()),
        )
    }

    pub fn RankRange(
        &self,
        width: FontSelectionRange,
        weight: FontSelectionRange,
        italic: bool,
    ) -> FontSelectionRank {
        FontSelectionRank {
            stretch: self.StretchRank(width),
            slope_mismatch: italic != self.italic,
            weight: FontWeightRangeRank(weight, self.weight),
        }
    }

    pub fn RankWeight(
        &self,
        width: FontSelectionRange,
        weight: f64,
        italic: bool,
    ) -> FontSelectionRank {
        FontSelectionRank {
            stretch: self.StretchRank(width),
            slope_mismatch: italic != self.italic,
            weight: FontWeightRank(weight, self.weight),
        }
    }
}

// cpp: platform/fonts/font_selection_algorithm.cc:98-135, WeightDistance.
// Inside a range the distance is zero. Outside it the directional search
// compares the near endpoint, using the same ordering as a single weight.
pub fn FontWeightRangeRank(range: FontSelectionRange, requested: f64) -> (u8, f64) {
    let request = FontSelectionValue::from_double(requested);
    FontWeightRank(
        range.clampToRange(request).ToFloat() as f64,
        request.ToFloat() as f64,
    )
}

// Blink FontSelectionAlgorithm / CSS Fonts weight matching is directional.
// Above 500, prefer a heavier face before searching lighter weights; between
// 400 and 500, first search upward through 500, then downward, then above 500.
pub fn FontWeightRank(candidate: f64, requested: f64) -> (u8, f64) {
    if requested < 400.0 {
        if candidate <= requested {
            (0, requested - candidate)
        } else {
            (1, candidate - requested)
        }
    } else if requested <= 500.0 {
        if candidate >= requested && candidate <= 500.0 {
            (0, candidate - requested)
        } else if candidate < requested {
            (1, requested - candidate)
        } else {
            (2, candidate - requested)
        }
    } else if candidate >= requested {
        (0, candidate - requested)
    } else {
        (1, requested - candidate)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn family_matching_uses_default_unicode_case_folding() {
        assert!(EqualFamilyName(&icu_text::UnicodeProvider, "ﬃ", "FFI"));
        assert!(EqualFamilyName(&icu_text::UnicodeProvider, "𐐀", "𐐨"));
        assert!(
            !EqualFamilyName(&icu_text::UnicodeProvider, "İ", "i"),
            "default case folding does not use Turkish locale rules"
        );
        for (name, request) in [
            ("Serif", "SERIF"),
            ("ﬃ", "FFI"),
            ("𐐀", "𐐨"),
            ("İ", "i"),
            ("abc", "xyz"),
        ] {
            let atom = AtomicString::FromUtf8(name.as_bytes());
            assert_eq!(
                EqualAtomicFamilyName(&icu_text::UnicodeProvider, &atom, request),
                EqualFamilyName(&icu_text::UnicodeProvider, name, request)
            );
        }
    }

    #[test]
    fn matching_uses_css_directional_weight_before_catalog_order() {
        assert!(FontWeightRank(500.0, 400.0) < FontWeightRank(300.0, 400.0));
        assert!(FontWeightRank(500.0, 450.0) < FontWeightRank(400.0, 450.0));
        assert!(FontWeightRank(800.0, 600.0) < FontWeightRank(500.0, 600.0));
        assert!(FontWeightRank(200.0, 300.0) < FontWeightRank(400.0, 300.0));
    }

    #[test]
    fn width_precedes_slope_and_searches_the_preferred_side_first() {
        let single = |value| FontSelectionRange::single(FontSelectionValue::from_int(value));
        let normal = FontSelectionAlgorithm::new(kNormalWidthValue, 400., false);
        assert!(
            normal.RankWeight(single(75), 900., true) < normal.RankWeight(single(101), 400., false)
        );
        let expanded = FontSelectionAlgorithm::new(FontSelectionValue::from_int(110), 400., false);
        let range = FontSelectionRange::new(single(90).minimum, single(120).maximum);
        assert!(
            expanded.RankWeight(range, 900., true) < expanded.RankWeight(single(111), 400., false)
        );
        assert!(
            expanded.RankWeight(single(150), 400., false)
                < expanded.RankWeight(single(109), 400., false)
        );
    }

    #[test]
    fn slope_precedes_weight_and_variable_ranges_use_the_nearest_edge() {
        let width = FontSelectionRange::single(kNormalWidthValue);
        let request = FontSelectionAlgorithm::new(kNormalWidthValue, 450.25, true);
        let range = FontSelectionRange::new(
            FontSelectionValue::from_int(400),
            FontSelectionValue::from_int(500),
        );
        assert!(request.RankWeight(width, 700., true) < request.RankRange(width, range, false));
        assert_eq!(
            request.RankRange(width, range, true),
            request.RankWeight(width, 450.25, true)
        );
        let heavier = FontSelectionAlgorithm::new(kNormalWidthValue, 600., false);
        assert_eq!(
            heavier.RankRange(width, range, false),
            heavier.RankWeight(width, 500., false)
        );
    }
}
