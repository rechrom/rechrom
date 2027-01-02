// cpp: layoutng_style/style/font_size_style.h:8-10
use super::style_font::StyleFont;
use font_engine::description::Font;
use foundation::{LayoutUnit, Length, MinimumValueForLength};

// cpp: layoutng_style/style/font_size_style.h:14-26
/// Borrowed font-size inputs used during CSS length resolution.
pub struct FontSizeStyle<'a> {
    font_: &'a StyleFont,
    specified_line_height_: &'a Length,
    effective_zoom_: f32,
}

#[allow(non_snake_case)]
impl<'a> FontSizeStyle<'a> {
    pub(super) fn new(
        font: &'a StyleFont,
        specified_line_height: &'a Length,
        effective_zoom: f32,
    ) -> Self {
        Self {
            font_: font,
            specified_line_height_: specified_line_height,
            effective_zoom_: effective_zoom,
        }
    }

    // cpp: layoutng_style/style/font_size_style.h:34-39
    pub fn ComputedLineHeight(&self) -> f32 {
        let height = self.LineHeight();
        if height.IsAuto() {
            return self.PrimaryMetrics().map_or(0., |m| m.FloatLineSpacing());
        }
        if height.HasPercent() {
            let size = self.font_.DescriptionRef().ComputedSize();
            return MinimumValueForLength(height, LayoutUnit::from_f32(size)).ToFloat();
        }
        debug_assert!(height.IsFixed());
        height.Pixels()
    }

    fn BoundFont(&self) -> Option<&Font> {
        unsafe { self.font_.BoundFont().as_ref() }
    }

    pub(super) fn PrimaryMetrics(&self) -> Option<&font_engine::description::FontMetrics> {
        Some(unsafe { self.BoundFont()?.PrimaryFont().as_ref()? }.GetFontMetrics())
    }

    // CSS length conversions read a single retained face metric. Keep the
    // character-specific checks lazy, particularly the water ideograph.
    pub fn XHeight(&self) -> Option<f32> {
        let metrics = self.PrimaryMetrics()?;
        metrics.HasXHeight().then(|| metrics.XHeight())
    }

    pub fn ZeroWidth(&self) -> Option<f32> {
        let face = unsafe { self.BoundFont()?.PrimaryFontWithDigitZero().as_ref()? };
        Some(face.GetFontMetrics().ZeroWidth())
    }

    pub fn IdeographicInlineSize(&self) -> Option<f32> {
        let face = unsafe { self.BoundFont()?.PrimaryFontWithCjkWater().as_ref()? };
        *face.IdeographicInlineSize()
    }

    pub fn CapHeight(&self) -> Option<f32> {
        Some(self.PrimaryMetrics()?.CapHeight())
    }

    pub fn LineHeight(&self) -> &Length {
        self.specified_line_height_
    }
    pub fn SpecifiedFontSize(&self) -> f32 {
        self.font_.DescriptionRef().SpecifiedSize()
    }
    pub fn EffectiveZoom(&self) -> f32 {
        self.effective_zoom_
    }
}

// cpp: layoutng_style/style/font_size_style.h:28-32
impl PartialEq for FontSizeStyle<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.font_ == other.font_
            && self.specified_line_height_ == other.specified_line_height_
            && self.effective_zoom_ == other.effective_zoom_
    }
}
