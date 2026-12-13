//! Blink's CanvasStyle and the canvas colour helpers (third_party/blink/
//! renderer/modules/canvas/canvas2d/canvas_style.h/.cc at
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15): a fill or stroke style is a
//! colour, a CanvasGradient or a CanvasPattern. Colour strings parse
//! through the CSS colour parser (`css_parser::color_parser`, Blink's
//! CSSParser::ParseColor fast path); `currentcolor` resolves through the
//! context's host (the canvas element's computed `color`).
#![allow(non_snake_case)]

use std::rc::Rc;

use crate::canvas_gradient::CanvasGradient;
use crate::canvas_pattern::CanvasPattern;

/// An sRGB colour with straight (unpremultiplied) alpha, every channel in
/// [0, 1] (blink::Color in the legacy sRGB space canvas keeps).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CanvasColor {
    pub red: f32,
    pub green: f32,
    pub blue: f32,
    pub alpha: f32,
}

impl CanvasColor {
    /// Color::kBlack.
    pub const BLACK: Self = Self { red: 0.0, green: 0.0, blue: 0.0, alpha: 1.0 };
    /// Color::kTransparent (transparent black).
    pub const TRANSPARENT: Self = Self { red: 0.0, green: 0.0, blue: 0.0, alpha: 0.0 };

    /// Color::IsFullyTransparent / AlphaAsInteger() == 0.
    pub fn IsFullyTransparent(&self) -> bool {
        self.AlphaByte() == 0
    }

    fn Channel(value: f32) -> u8 {
        (value.clamp(0.0, 1.0) * 255.0).round() as u8
    }

    pub fn RedByte(&self) -> u8 {
        Self::Channel(self.red)
    }
    pub fn GreenByte(&self) -> u8 {
        Self::Channel(self.green)
    }
    pub fn BlueByte(&self) -> u8 {
        Self::Channel(self.blue)
    }
    pub fn AlphaByte(&self) -> u8 {
        Self::Channel(self.alpha)
    }

    /// The colour as SkColor (0xAARRGGBB).
    pub fn ToSkColor(&self) -> u32 {
        (u32::from(self.AlphaByte()) << 24)
            | (u32::from(self.RedByte()) << 16)
            | (u32::from(self.GreenByte()) << 8)
            | u32::from(self.BlueByte())
    }

    /// Color::SerializeAsCanvasColor (platform/graphics/color.cc): an opaque
    /// colour as `#rrggbb`, otherwise `rgba(r, g, b, a)` with the alpha as
    /// the shortest decimal of its 8-bit value.
    pub fn SerializeAsCanvasColor(&self) -> String {
        let (r, g, b, a) = (self.RedByte(), self.GreenByte(), self.BlueByte(), self.AlphaByte());
        if a == 255 {
            return format!("#{r:02x}{g:02x}{b:02x}");
        }
        // Color::SerializeLegacyColorAsCSSColor, the CSSOM <alphavalue>
        // rule: two decimals when they round-trip the alpha byte, else three.
        let int_alpha = f32::from(a);
        let mut rounded = (int_alpha * 100.0 / 255.0).round() / 100.0;
        let mut digits = 2;
        if (rounded * 255.0).round() != int_alpha {
            rounded = (int_alpha * 1000.0 / 255.0).round() / 1000.0;
            digits = 3;
        }
        let mut text = format!("{rounded:.digits$}");
        while text.contains('.') && text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
        format!("rgba({r}, {g}, {b}, {text})")
    }
}

/// ColorParseResult (canvas_style.h): what a canvas colour string named.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CanvasColorParseResult {
    Color(CanvasColor),
    /// `currentcolor`: the canvas element's computed `color` (black for a
    /// canvas without computed style).
    CurrentColor,
}

/// ParseCanvasColorString (canvas_style.cc): `currentcolor` (any ASCII
/// case) is reported as such; any other string is a CSS colour or fails.
pub fn ParseColorOrCurrentColor(color_string: &str) -> Option<CanvasColorParseResult> {
    let trimmed = color_string.trim_matches(|c: char| c.is_ascii_whitespace());
    if trimmed.eq_ignore_ascii_case("currentcolor") {
        return Some(CanvasColorParseResult::CurrentColor);
    }
    let color = css_parser::color_parser::ParseCSSColor(trimmed)?;
    Some(CanvasColorParseResult::Color(CanvasColor {
        red: color.red,
        green: color.green,
        blue: color.blue,
        alpha: color.alpha,
    }))
}

/// ParseCanvasColorString(color_string, Color&) (canvas_style.cc): the
/// overload CanvasGradient::addColorStop and the shadow colour use, where
/// `currentcolor` is black.
pub fn ParseCanvasColorString(color_string: &str) -> Option<CanvasColor> {
    match ParseColorOrCurrentColor(color_string)? {
        CanvasColorParseResult::Color(color) => Some(color),
        CanvasColorParseResult::CurrentColor => Some(CanvasColor::BLACK),
    }
}

/// CanvasStyle (canvas_style.h:47-110): a colour, gradient or pattern.
#[derive(Clone)]
pub enum CanvasStyle {
    Color(CanvasColor),
    Gradient(Rc<CanvasGradient>),
    Pattern(Rc<CanvasPattern>),
}

impl Default for CanvasStyle {
    /// The initial fillStyle / strokeStyle: opaque black.
    fn default() -> Self {
        Self::Color(CanvasColor::BLACK)
    }
}

impl CanvasStyle {
    /// CanvasStyle::IsEquivalentColor.
    pub fn IsEquivalentColor(&self, color: CanvasColor) -> bool {
        matches!(self, Self::Color(own) if *own == color)
    }
}
