// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Blink platform/graphics/color.cc:951-1111 at
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15. CSS and canvas share
//! the legacy serialization and the WTF number conversion.
use super::{Color, ColorSpace};
use crate::number_conversion::double_conversion::ChromiumDoubleConversion;
use crate::number_conversion::dtoa::ToStringWithFixedPrecision;

// cpp: color.cc:992-1009.
fn ColorParamToString(param: f32, precision: usize) -> String {
    if param.is_infinite() {
        return if param < 0.0 {
            "calc(-infinity)".into()
        } else {
            "calc(infinity)".into()
        };
    }
    if param.is_nan() {
        return "calc(NaN)".into();
    }
    ToStringWithFixedPrecision(f64::from(param), precision, &ChromiumDoubleConversion)
        .expect("finite color channel with a supported precision")
}

impl Color {
    // cpp: color.cc:951-990.
    fn ColorSpaceToString(space: ColorSpace) -> &'static str {
        use ColorSpace::*;
        match space {
            kSRGB => "srgb",
            kSRGBLinear => "srgb-linear",
            kDisplayP3 => "display-p3",
            kDisplayP3Linear => "display-p3-linear",
            kA98RGB => "a98-rgb",
            kProPhotoRGB => "prophoto-rgb",
            kRec2020 => "rec2020",
            kRec2100Linear => "rec2100-linear",
            kXYZD50 => "xyz-d50",
            kXYZD65 => "xyz-d65",
            kLab => "lab",
            kOklab => "oklab",
            kLch => "lch",
            kOklch => "oklch",
            kSRGBLegacy => "rgb",
            kHSL => "hsl",
            kHWB => "hwb",
            kNone => unreachable!("a serialized color has a color space"),
        }
    }

    // cpp: color.cc:1011-1017.
    pub fn SerializeAsCanvasColor(&self) -> String {
        if self.IsOpaque() && Self::IsLegacyColorSpace(self.color_space_) {
            return format!("#{:06x}", self.Rgb() & 0xffffff);
        }
        self.SerializeAsCSSColor()
    }

    // cpp: color.cc:1019-1076.
    fn SerializeLegacyColorAsCSSColor(&self) -> String {
        const EPSILON: f32 = 1e-7;
        let (r, g, b) = if matches!(self.color_space_, ColorSpace::kHSL | ColorSpace::kHWB) {
            // Match the upstream bias at exact half channels after HSL/HWB
            // conversion (crbug.com/1425856). It does not apply to RGB input.
            let (r, g, b) = self.ToSRGB();
            let legacy = |v: f32| (v + EPSILON) * 255.0;
            (legacy(r), legacy(g), legacy(b))
        } else {
            (self.param0_, self.param1_, self.param2_)
        };
        let channel = |v: f32| v.clamp(0.0, 255.0).round() as u8;
        let (r, g, b) = (channel(r), channel(g), channel(b));
        if self.IsOpaque() {
            return format!("rgb({r}, {g}, {b})");
        }
        // CSSOM <alphavalue>: use two decimals if they round-trip the
        // byte, otherwise three.
        let byte = (f64::from(self.alpha_ + EPSILON) * 255.0)
            .round()
            .clamp(0.0, 255.0);
        let two = ((byte * 100.0 / 255.0).round() / 100.0) as f32;
        let alpha = if (two * 255.0).round() == byte as f32 {
            ColorParamToString(two, 2)
        } else {
            ColorParamToString(((byte * 1000.0 / 255.0).round() / 1000.0) as f32, 3)
        };
        format!("rgba({r}, {g}, {b}, {alpha})")
    }

    // cpp: color.cc:1077-1111.
    pub fn SerializeAsCSSColor(&self) -> String {
        if Self::IsLegacyColorSpace(self.color_space_) {
            return self.SerializeLegacyColorAsCSSColor();
        }
        let name = Self::ColorSpaceToString(self.color_space_);
        let mut text = if Self::IsLightnessFirstComponent(self.color_space_) {
            format!("{name}(")
        } else {
            format!("color({name} ")
        };
        let component = |value, missing| {
            if missing {
                "none".to_owned()
            } else {
                ColorParamToString(value, 6)
            }
        };
        text.push_str(&component(self.param0_, self.Param0IsNone()));
        text.push(' ');
        text.push_str(&component(self.param1_, self.Param1IsNone()));
        text.push(' ');
        text.push_str(&component(self.param2_, self.Param2IsNone()));
        if self.alpha_ != 1.0 || self.AlphaIsNone() {
            text.push_str(" / ");
            text.push_str(&component(self.alpha_, self.AlphaIsNone()));
        }
        text.push(')');
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_color_serialization_preserves_alpha_bytes() {
        for byte in 0..=255u8 {
            let color = Color::FromRGBAFloat(1.0, 0.0, 0.0, f32::from(byte) / 255.0);
            let text = color.SerializeAsCSSColor();
            if byte == 255 {
                assert_eq!(text, "rgb(255, 0, 0)");
                assert_eq!(color.SerializeAsCanvasColor(), "#ff0000");
                continue;
            }
            assert_eq!(color.SerializeAsCanvasColor(), text);
            let alpha = text
                .strip_prefix("rgba(255, 0, 0, ")
                .unwrap()
                .strip_suffix(')')
                .unwrap();
            assert_eq!((alpha.parse::<f32>().unwrap() * 255.0).round() as u8, byte);
        }
    }

    #[test]
    fn css_serialization_converts_legacy_hue_and_keeps_modern_spaces() {
        let color = |space, a, b, c, alpha| {
            Color::FromColorSpace(space, Some(a), Some(b), Some(c), alpha).SerializeAsCSSColor()
        };
        assert_eq!(
            color(ColorSpace::kHSL, 120.0, 1.0, 0.5, Some(0.5)),
            "rgba(0, 255, 0, 0.5)"
        );
        assert_eq!(
            color(ColorSpace::kHWB, 0.0, 0.2, 0.3, Some(1.0)),
            "rgb(179, 51, 51)"
        );
        assert_eq!(
            color(ColorSpace::kSRGB, 107.0 / 255.0, 87.0 / 255.0, 1.0, None),
            "color(srgb 0.419608 0.341176 1 / none)"
        );
    }
}
