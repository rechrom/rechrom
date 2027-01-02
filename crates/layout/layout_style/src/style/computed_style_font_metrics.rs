use font_engine::description::{Font, FontBaseline, FontHeight};
use foundation::LayoutUnit;
use foundation::MinimumValueForLength;
use style_values::EDominantBaseline;

use super::computed_style::{ComputedStyle, ComputedStyleBuilder};

#[allow(non_snake_case)]
impl ComputedStyleBuilder {
    // cpp: layoutng_style/style/computed_style_font_metrics.cc:31-36
    pub fn FontHeight(&self) -> LayoutUnit {
        if let Some(metrics) = self.GetFontSizeStyle().PrimaryMetrics() {
            return metrics
                .GetFontHeight(FontBaseline::kAlphabeticBaseline)
                .LineHeight();
        }
        LayoutUnit::default()
    }
}

#[allow(non_snake_case)]
impl ComputedStyle {
    // cpp: layoutng_style/style/computed_style.h:870
    // cpp: layoutng_style/style/computed_style_font_metrics.cc:38-65
    pub fn GetFontBaseline(&self) -> FontBaseline {
        match self.CssDominantBaseline() {
            EDominantBaseline::kAuto => {}
            EDominantBaseline::kMiddle => return FontBaseline::kXMiddleBaseline,
            EDominantBaseline::kAlphabetic => return FontBaseline::kAlphabeticBaseline,
            EDominantBaseline::kHanging => return FontBaseline::kHangingBaseline,
            EDominantBaseline::kCentral => return FontBaseline::kCentralBaseline,
            EDominantBaseline::kTextBeforeEdge => return FontBaseline::kTextOverBaseline,
            EDominantBaseline::kTextAfterEdge => return FontBaseline::kTextUnderBaseline,
            EDominantBaseline::kIdeographic => return FontBaseline::kIdeographicUnderBaseline,
            EDominantBaseline::kMathematical => return FontBaseline::kMathBaseline,
            EDominantBaseline::kUseScript
            | EDominantBaseline::kNoChange
            | EDominantBaseline::kResetSize => unreachable!("invalid dominant baseline"),
        }
        if !self.GetFontDescription().IsVerticalAnyUpright() {
            FontBaseline::kAlphabeticBaseline
        } else {
            FontBaseline::kCentralBaseline
        }
    }

    // cpp: layoutng_style/style/computed_style_font_metrics.cc:67-71
    // cpp: layoutng_style/style/computed_style.h:872
    pub fn GetFontHeight(&self, baseline: FontBaseline) -> FontHeight {
        self.GetFontSizeStyle()
            .PrimaryMetrics()
            .map_or_else(FontHeight::default, |metrics| {
                metrics.GetFontHeight(baseline)
            })
    }

    // cpp: layoutng_style/style/computed_style.h:1246
    // cpp: layoutng_style/style/computed_style_font_metrics.cc:88-90
    pub fn ComputedLineHeight(&self) -> f32 {
        self.GetFontSizeStyle().ComputedLineHeight()
    }

    // cpp: layoutng_style/style/computed_style.h:1248
    // cpp: layoutng_style/style/computed_style_font_metrics.cc:92-103
    pub fn ComputedLineHeightAsFixedForFont(&self, font: &Font) -> LayoutUnit {
        let line_height = self.LineHeight();
        if line_height.IsAuto() {
            let primary_font = font.PrimaryFont();
            if !primary_font.is_null() {
                return unsafe { (&*primary_font).GetFontMetrics().FixedLineSpacing() };
            }
            return LayoutUnit::default();
        }
        if line_height.HasPercent() {
            return MinimumValueForLength(line_height, Self::ComputedFontSizeAsFixed(font));
        }
        debug_assert!(line_height.IsFixed());
        LayoutUnit::FromFloatRound(line_height.Pixels())
    }

    // cpp: layoutng_style/style/computed_style.h:1247
    // cpp: layoutng_style/style/computed_style_font_metrics.cc:105-107
    pub fn ComputedLineHeightAsFixed(&self) -> LayoutUnit {
        if let Some(font) = unsafe { self.BoundFont().as_ref() } {
            return self.ComputedLineHeightAsFixedForFont(font);
        }
        let height = self.LineHeight();
        if height.IsAuto() {
            LayoutUnit::default()
        } else if height.HasPercent() {
            MinimumValueForLength(height, self.ComputedFontSizeAsFixedValue())
        } else {
            LayoutUnit::FromFloatRound(height.Pixels())
        }
    }
}
