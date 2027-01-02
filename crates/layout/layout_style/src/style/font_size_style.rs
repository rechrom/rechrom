// cpp: layoutng_style/style/font_size_style.h:8-10
use super::computed_style::ComputedStyle;
use font_engine::description::Font;
use foundation::Length;

// cpp: layoutng_style/style/font_size_style.h:14-26
/// Borrowed font-size inputs used during CSS length resolution.
pub struct FontSizeStyle<'a> {
    font_: Option<&'a Font>,
    specified_line_height_: &'a Length,
    effective_zoom_: f32,
}

#[allow(non_snake_case)]
impl<'a> FontSizeStyle<'a> {
    pub fn new(font: Option<&'a Font>, specified_line_height: &'a Length, effective_zoom: f32) -> Self {
        Self {
            font_: font,
            specified_line_height_: specified_line_height,
            effective_zoom_: effective_zoom,
        }
    }

    // cpp: layoutng_style/style/font_size_style.h:34-39
    pub fn ComputedLineHeight(&self) -> f32 {
        self.font_.map_or(0., |font| {
            ComputedStyle::ComputedLineHeightFromLength(self.LineHeight(), font)
        })
    }

    // CSS length conversions read a single retained face metric. Keep the
    // character-specific checks lazy, particularly the water ideograph.
    pub fn XHeight(&self) -> Option<f32> {
        let metrics = unsafe { self.font_?.PrimaryFont().as_ref()? }.GetFontMetrics();
        metrics.HasXHeight().then(|| metrics.XHeight())
    }

    pub fn ZeroWidth(&self) -> Option<f32> {
        let face = unsafe { self.font_?.PrimaryFontWithDigitZero().as_ref()? };
        Some(face.GetFontMetrics().ZeroWidth())
    }

    pub fn IdeographicInlineSize(&self) -> Option<f32> {
        let face = unsafe { self.font_?.PrimaryFontWithCjkWater().as_ref()? };
        *face.IdeographicInlineSize()
    }

    pub fn CapHeight(&self) -> Option<f32> {
        let face = unsafe { self.font_?.PrimaryFont().as_ref()? };
        Some(face.GetFontMetrics().CapHeight())
    }

    pub fn LineHeight(&self) -> &Length {
        self.specified_line_height_
    }
    pub fn SpecifiedFontSize(&self) -> f32 {
        self.font_.expect("font size requires a font").GetFontDescription().SpecifiedSize()
    }
    pub fn EffectiveZoom(&self) -> f32 {
        self.effective_zoom_
    }
}

// cpp: layoutng_style/style/font_size_style.h:28-32
impl PartialEq for FontSizeStyle<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.font_.map(std::ptr::from_ref) == other.font_.map(std::ptr::from_ref)
            && self.specified_line_height_ == other.specified_line_height_
            && self.effective_zoom_ == other.effective_zoom_
    }
}
