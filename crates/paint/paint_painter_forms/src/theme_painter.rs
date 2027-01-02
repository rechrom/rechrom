#![allow(non_snake_case, non_upper_case_globals)]

// Painter family: forms. Names only its own family's modules, the
// painter base, paint_artifact, prepaint, layout and value roots; other
// families are reached through the PainterRegistry.
//
// ThemePainter (core/paint/theme_painter.cc) dispatches on the effective
// appearance to ThemePainterDefault (core/paint/theme_painter_default.cc),
// which builds the WebThemeEngine extra params and paints through the web
// NativeTheme. On Windows and Linux that is NativeThemeAura / Fluent, both
// NativeThemeBase for form controls (ui/native_theme/native_theme.cc:75-85,
// native_theme_base.cc); the colors are the Blink color provider's
// kColorWebNativeControl* ids (ui/color/color_provider_utils.cc:617-782).
// The cc::PaintCanvas calls are recorded as DisplayItems on the painter's
// PaintContext.

use std::cell::RefCell;
use std::sync::Arc;

use foundation::PhysicalDirection;
use layout_style::style::appearance::AppearanceValue;
use layout_style::style::computed_style::ComputedStyle;
use layout_style_paint::style_paint_values::ColorValue;
use layout_style::style::visited_dependent_color::{ColorLonghand, VisitedDependentColorFast};
use paint_input_types::layout_input::{
    BorderLineStyle, FontSmoothing, Offset, PaintPathCommand, PaintPathVerb,
};
use paint_input_types::layout_input_types::{
    ArrowRectF, Color, FluentArrowRect, PathForArrow, ScrollbarArrowIconTypeface,
    ScrollbarArrowPart, ScrollbarColorOverrides, ScrollbarPartState,
};
use paint_input_types::paint_input::{PaintCornerRadii, PaintCornerRadius};

use crate::contoured_border_geometry::UniformCornerRadii;
use crate::paint_context::PaintContext;
use crate::paint_engine::{DisplayItem, DisplayItemType, PaintPhase};
use crate::paint_info::PaintInfo;
use crate::paint_object::{FragmentPaintOffset, PaintObject};
use crate::PaintRect;

// ---------------------------------------------------------------------------
// SkColor and ui/gfx/color_utils.cc helpers.

type SkColor = u32;

const SK_ColorTRANSPARENT: SkColor = 0;
const SK_ColorWHITE: SkColor = 0xFFFF_FFFF;

const fn SkColorSetARGB(a: u32, r: u32, g: u32, b: u32) -> SkColor {
    (a << 24) | (r << 16) | (g << 8) | b
}

const fn SkColorSetRGB(r: u32, g: u32, b: u32) -> SkColor {
    SkColorSetARGB(0xFF, r, g, b)
}

const fn SkColorGetA(color: SkColor) -> u32 {
    color >> 24
}

const fn SkColorGetR(color: SkColor) -> u32 {
    (color >> 16) & 0xFF
}

const fn SkColorGetG(color: SkColor) -> u32 {
    (color >> 8) & 0xFF
}

const fn SkColorGetB(color: SkColor) -> u32 {
    color & 0xFF
}

const fn SkColorSetA(color: SkColor, alpha: u32) -> SkColor {
    (color & 0x00FF_FFFF) | (alpha << 24)
}

// SkColor4f::toSkColor: pin to [0, 1], scale and round.
fn ToSkColor(color: Color) -> SkColor {
    let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    SkColorSetARGB(
        channel(color.alpha),
        channel(color.red),
        channel(color.green),
        channel(color.blue),
    )
}

fn ToPaintColor(color: SkColor) -> Color {
    Color {
        red: SkColorGetR(color) as f32 / 255.0,
        green: SkColorGetG(color) as f32 / 255.0,
        blue: SkColorGetB(color) as f32 / 255.0,
        alpha: SkColorGetA(color) as f32 / 255.0,
    }
}

mod color_utils {
    use super::*;

    // ui/gfx/color_utils.h: kMinimumVisibleContrastRatio.
    pub const kMinimumVisibleContrastRatio: f32 = 3.0;

    // base::ClampRound<U8CPU>.
    fn ClampRound(value: f32) -> u32 {
        value.round().clamp(0.0, 255.0) as u32
    }

    // color_utils.cc:62-68.
    fn Linearize(component: f32) -> f32 {
        if component <= 0.04045 {
            component / 12.92
        } else {
            ((component + 0.055) / 1.055).powf(2.4)
        }
    }

    // color_utils.cc:421-428.
    fn GetRelativeLuminance(color: SkColor) -> f32 {
        0.2126 * Linearize(SkColorGetR(color) as f32 / 255.0)
            + 0.7152 * Linearize(SkColorGetG(color) as f32 / 255.0)
            + 0.0722 * Linearize(SkColorGetB(color) as f32 / 255.0)
    }

    // color_utils.cc:402-419.
    pub fn GetContrastRatio(color_a: SkColor, color_b: SkColor) -> f32 {
        let a = GetRelativeLuminance(color_a) + 0.05;
        let b = GetRelativeLuminance(color_b) + 0.05;
        if a > b {
            a / b
        } else {
            b / a
        }
    }

    pub struct HSL {
        pub h: f64,
        pub s: f64,
        pub l: f64,
    }

    // color_utils.cc:436-465.
    pub fn SkColorToHSL(c: SkColor) -> HSL {
        let r = SkColorGetR(c) as f32 / 255.0;
        let g = SkColorGetG(c) as f32 / 255.0;
        let b = SkColorGetB(c) as f32 / 255.0;
        let vmin = r.min(g).min(b);
        let vmax = r.max(g).max(b);
        let delta = vmax - vmin;
        let l = (vmin + vmax) / 2.0;
        if SkColorGetR(c) == SkColorGetG(c) && SkColorGetR(c) == SkColorGetB(c) {
            return HSL {
                h: 0.0,
                s: 0.0,
                l: l as f64,
            };
        }
        let dr = (((vmax - r) / 6.0) + (delta / 2.0)) / delta;
        let dg = (((vmax - g) / 6.0) + (delta / 2.0)) / delta;
        let db = (((vmax - b) / 6.0) + (delta / 2.0)) / delta;
        let mut h = if r >= g && r >= b {
            db - dg
        } else if g >= r && g >= b {
            (1.0 / 3.0) + dr - db
        } else {
            (2.0 / 3.0) + dg - dr
        };
        if h < 0.0 {
            h += 1.0;
        } else if h > 1.0 {
            h -= 1.0;
        }
        let s = delta / if l < 0.5 { vmax + vmin } else { 2.0 - vmax - vmin };
        HSL {
            h: h as f64,
            s: s as f64,
            l: l as f64,
        }
    }

    // color_utils.cc:44-60.
    fn calcHue(temp1: f32, temp2: f32, mut hue: f32) -> u32 {
        if hue < 0.0 {
            hue += 1.0;
        } else if hue > 1.0 {
            hue -= 1.0;
        }
        let mut result = temp1;
        if hue * 6.0 < 1.0 {
            result = temp1 + (temp2 - temp1) * hue * 6.0;
        } else if hue * 2.0 < 1.0 {
            result = temp2;
        } else if hue * 3.0 < 2.0 {
            result = temp1 + (temp2 - temp1) * (2.0 / 3.0 - hue) * 6.0;
        }
        ClampRound(result * 255.0)
    }

    // color_utils.cc:467-486.
    pub fn HSLToSkColor(hsl: &HSL, alpha: u32) -> SkColor {
        let hue = hsl.h as f32;
        let saturation = hsl.s as f32;
        let lightness = hsl.l as f32;
        if saturation == 0.0 {
            let light = ClampRound(lightness * 255.0);
            return SkColorSetARGB(alpha, light, light, light);
        }
        let temp2 = if lightness < 0.5 {
            lightness * (1.0 + saturation)
        } else {
            lightness + saturation - (lightness * saturation)
        };
        let temp1 = 2.0 * lightness - temp2;
        SkColorSetARGB(
            alpha,
            calcHue(temp1, temp2, hue + 1.0 / 3.0),
            calcHue(temp1, temp2, hue),
            calcHue(temp1, temp2, hue - 1.0 / 3.0),
        )
    }

    // color_utils.cc:577-610.
    fn AlphaBlend(foreground: SkColor, background: SkColor, alpha: f32) -> SkColor {
        if alpha == 0.0 {
            return background;
        }
        if alpha == 1.0 {
            return foreground;
        }
        let f_alpha = SkColorGetA(foreground) as f32;
        let b_alpha = SkColorGetA(background) as f32;
        let normalizer = f_alpha * alpha + b_alpha * (1.0 - alpha);
        if normalizer == 0.0 {
            return SK_ColorTRANSPARENT;
        }
        let f_weight = f_alpha * alpha / normalizer;
        let b_weight = b_alpha * (1.0 - alpha) / normalizer;
        let mix = |f: u32, b: u32| f as f32 * f_weight + b as f32 * b_weight;
        SkColorSetARGB(
            ClampRound(normalizer),
            ClampRound(mix(SkColorGetR(foreground), SkColorGetR(background))),
            ClampRound(mix(SkColorGetG(foreground), SkColorGetG(background))),
            ClampRound(mix(SkColorGetB(foreground), SkColorGetB(background))),
        )
    }

    // color_utils.cc:612-615.
    pub fn GetResultingPaintColor(foreground: SkColor, background: SkColor) -> SkColor {
        AlphaBlend(
            SkColorSetA(foreground, 0xFF),
            background,
            SkColorGetA(foreground) as f32 / 255.0,
        )
    }
}

// ---------------------------------------------------------------------------
// ui::NativeTheme / NativeThemeBase.

// ui::NativeTheme::State (native_theme.h); the order indexes the
// NativeThemeBase color arrays.
#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    kDisabled = 0,
    kHovered = 1,
    kNormal = 2,
    kPressed = 3,
}

// NativeThemeBase::ControlColorId (native_theme_base.h), the ids the form
// controls read.
#[derive(Clone, Copy)]
enum ControlColorId {
    kBorder,
    kDisabledBorder,
    kHoveredBorder,
    kPressedBorder,
    kAccent,
    kDisabledAccent,
    kHoveredAccent,
    kPressedAccent,
    kCheckboxBackground,
    kDisabledCheckboxBackground,
    kFill,
    kDisabledFill,
    kHoveredFill,
    kPressedFill,
    kLightenLayer,
    kAutoCompleteBackground,
    kButtonBorder,
    kButtonDisabledBorder,
    kButtonHoveredBorder,
    kButtonPressedBorder,
    kButtonFill,
    kButtonDisabledFill,
    kButtonHoveredFill,
    kButtonPressedFill,
}
use ControlColorId::*;

// native_theme_base.h:263-275.
const kBorderColors: [ControlColorId; 4] =
    [kDisabledBorder, kHoveredBorder, kBorder, kPressedBorder];
// native_theme_base.h:270-271.
const kFillColors: [ControlColorId; 4] =
    [kDisabledFill, kHoveredFill, kFill, kPressedFill];
const kAccentColors: [ControlColorId; 4] =
    [kDisabledAccent, kHoveredAccent, kAccent, kPressedAccent];
const kCheckboxBackgroundColors: [ControlColorId; 4] = [
    kDisabledCheckboxBackground,
    kCheckboxBackground,
    kCheckboxBackground,
    kCheckboxBackground,
];
// native_theme_base.h:104-105.
const kButtonBorderColors: [ControlColorId; 4] = [
    kButtonDisabledBorder,
    kButtonHoveredBorder,
    kButtonBorder,
    kButtonPressedBorder,
];
// native_theme_base.cc:874-876.
const kButtonFillColors: [ControlColorId; 4] =
    [kButtonDisabledFill, kButtonHoveredFill, kButtonFill, kButtonPressedFill];

// NativeThemeBase::GetControlColor (native_theme_base.cc:291-352) through
// the kColorWebNativeControl* ids of the Blink default color provider
// (ui/color/color_provider_utils.cc:617-782
// CompleteDefaultWebNativeRendererColorIdsDefinition).
fn GetControlColor(color_id: ControlColorId, dark_mode: bool) -> SkColor {
    if dark_mode {
        match color_id {
            kAccent => SkColorSetRGB(0x99, 0xC8, 0xFF),
            kDisabledAccent => SkColorSetRGB(0x75, 0x75, 0x75),
            kHoveredAccent => SkColorSetRGB(0xD1, 0xE6, 0xFF),
            kPressedAccent => SkColorSetRGB(0x61, 0xA9, 0xFF),
            kAutoCompleteBackground => SkColorSetARGB(0x66, 0x46, 0x5a, 0x7E),
            kBorder => SkColorSetRGB(0x85, 0x85, 0x85),
            kDisabledBorder => SkColorSetRGB(0x62, 0x62, 0x62),
            kHoveredBorder => SkColorSetRGB(0xAC, 0xAC, 0xAC),
            kPressedBorder => SkColorSetRGB(0x6E, 0x6E, 0x6E),
            kButtonBorder => SkColorSetRGB(0x6B, 0x6B, 0x6B),
            kButtonDisabledBorder => SkColorSetRGB(0x36, 0x36, 0x36),
            kButtonHoveredBorder => SkColorSetRGB(0x7B, 0x7B, 0x7B),
            kButtonPressedBorder => SkColorSetRGB(0x61, 0x61, 0x61),
            kButtonFill => SkColorSetRGB(0x6B, 0x6B, 0x6B),
            kButtonDisabledFill => SkColorSetRGB(0x36, 0x36, 0x36),
            kButtonHoveredFill => SkColorSetRGB(0x7B, 0x7B, 0x7B),
            kButtonPressedFill => SkColorSetRGB(0x61, 0x61, 0x61),
            kCheckboxBackground => SkColorSetRGB(0x3B, 0x3B, 0x3B),
            kDisabledCheckboxBackground => SkColorSetRGB(0x3B, 0x3B, 0x3B),
            kFill => SkColorSetRGB(0x3B, 0x3B, 0x3B),
            kDisabledFill => SkColorSetRGB(0x36, 0x36, 0x36),
            kHoveredFill => SkColorSetRGB(0x3B, 0x3B, 0x3B),
            kPressedFill => SkColorSetRGB(0x3B, 0x3B, 0x3B),
            kLightenLayer => SkColorSetRGB(0x3B, 0x3B, 0x3B),
        }
    } else {
        match color_id {
            kAccent => SkColorSetRGB(0x00, 0x75, 0xFF),
            kDisabledAccent => SkColorSetARGB(0x4D, 0x76, 0x76, 0x76),
            kHoveredAccent => SkColorSetRGB(0x00, 0x5C, 0xC8),
            kPressedAccent => SkColorSetRGB(0x37, 0x93, 0xFF),
            kAutoCompleteBackground => SkColorSetRGB(0xE8, 0xF0, 0xFE),
            kBorder => SkColorSetRGB(0x76, 0x76, 0x76),
            kDisabledBorder => SkColorSetARGB(0x4D, 0x76, 0x76, 0x76),
            kHoveredBorder => SkColorSetRGB(0x4F, 0x4F, 0x4F),
            kPressedBorder => SkColorSetRGB(0x8D, 0x8D, 0x8D),
            kButtonBorder => SkColorSetRGB(0x76, 0x76, 0x76),
            kButtonDisabledBorder => SkColorSetARGB(0x4D, 0x76, 0x76, 0x76),
            kButtonHoveredBorder => SkColorSetRGB(0x4F, 0x4F, 0x4F),
            kButtonPressedBorder => SkColorSetRGB(0x8D, 0x8D, 0x8D),
            kButtonFill => SkColorSetRGB(0xEF, 0xEF, 0xEF),
            kButtonDisabledFill => SkColorSetARGB(0x4D, 0xEF, 0xEF, 0xEF),
            kButtonHoveredFill => SkColorSetRGB(0xE5, 0xE5, 0xE5),
            kButtonPressedFill => SkColorSetRGB(0xF5, 0xF5, 0xF5),
            kCheckboxBackground => SK_ColorWHITE,
            kDisabledCheckboxBackground => SkColorSetA(SK_ColorWHITE, 0x99),
            kFill => SkColorSetRGB(0xEF, 0xEF, 0xEF),
            kDisabledFill => SkColorSetARGB(0x4D, 0xEF, 0xEF, 0xEF),
            kHoveredFill => SkColorSetRGB(0xE5, 0xE5, 0xE5),
            kPressedFill => SkColorSetRGB(0xF5, 0xF5, 0xF5),
            kLightenLayer => SkColorSetARGB(0x33, 0xA9, 0xA9, 0xA9),
        }
    }
}

// native_theme_base.cc:443-450.
fn GetControlColorForState(colors: [ControlColorId; 4], state: State, dark_mode: bool) -> SkColor {
    GetControlColor(colors[state as usize], dark_mode)
}

// native_theme_base.cc:540-568.
fn GetAccentOrControlColorForState(
    accent_color: Option<SkColor>,
    colors: [ControlColorId; 4],
    state: State,
    dark_mode: bool,
) -> SkColor {
    let Some(accent_color) = accent_color.filter(|_| state != State::kDisabled) else {
        return GetControlColorForState(colors, state, dark_mode);
    };
    if state == State::kNormal {
        return accent_color;
    }
    // Approximates the lightness difference between `kAccent` and
    // `kHoveredAccent`.
    const kLightnessAdjust: f64 = 0.11;
    let mut l_adjust = if state == State::kPressed {
        kLightnessAdjust
    } else {
        -kLightnessAdjust
    };
    if dark_mode {
        l_adjust = -l_adjust;
    }
    let mut hsl = color_utils::SkColorToHSL(accent_color);
    hsl.l = (hsl.l + l_adjust).clamp(0.0, 1.0);
    color_utils::HSLToSkColor(&hsl, SkColorGetA(accent_color))
}

// NativeTheme::AdjustBorderWidthByZoom (native_theme.cc:186-190).
fn AdjustBorderWidthByZoom(border_width: f32, zoom_level: f32) -> f32 {
    (border_width * zoom_level).floor().max(1.0)
}

// The NativeTheme::Part values whose radius NativeThemeBase computes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    kCheckbox,
    kPushButton,
    kRadio,
    kTextField,
}

// NativeTheme::AdjustBorderRadiusByZoom (native_theme.cc:192-199).
fn AdjustBorderRadiusByZoom(part: Part, border_radius: f32, zoom: f32) -> f32 {
    if matches!(part, Part::kCheckbox | Part::kTextField | Part::kPushButton) {
        AdjustBorderWidthByZoom(border_radius, zoom)
    } else {
        border_radius
    }
}

// NativeThemeBase::GetBorderRadiusForPart (native_theme_base.cc:115-129).
fn GetBorderRadiusForPart(part: Part, width: f32, height: f32) -> f32 {
    match part {
        Part::kCheckbox | Part::kPushButton | Part::kTextField => 2.0,
        Part::kRadio => width.max(height) * 0.5,
    }
}

// native_theme_base.cc:46-49.
const kCheckboxSize: (f32, f32) = (13.0, 13.0);
const kBorderWidth: f32 = 1.0;
// native_theme_base.cc:47.
const kSliderTrackThickness: f32 = 8.0;

// SkRect.
#[derive(Clone, Copy)]
struct SkRect {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

impl SkRect {
    fn MakeXYWH(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            left: x,
            top: y,
            right: x + width,
            bottom: y + height,
        }
    }

    fn x(&self) -> f32 {
        self.left
    }

    fn y(&self) -> f32 {
        self.top
    }

    fn width(&self) -> f32 {
        self.right - self.left
    }

    fn height(&self) -> f32 {
        self.bottom - self.top
    }

    fn centerY(&self) -> f32 {
        (self.top + self.bottom) * 0.5
    }

    fn isEmpty(&self) -> bool {
        !(self.left < self.right && self.top < self.bottom)
    }

    fn makeInset(&self, dx: f32, dy: f32) -> Self {
        Self {
            left: self.left + dx,
            top: self.top + dy,
            right: self.right - dx,
            bottom: self.bottom - dy,
        }
    }
}

// gfx::Rect (integer geometry, ui/gfx/geometry/rect.h).
#[derive(Clone, Copy, PartialEq, Eq)]
struct IntRect {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

impl IntRect {
    fn right(&self) -> i32 {
        self.x + self.width
    }

    fn bottom(&self) -> i32 {
        self.y + self.height
    }

    // gfx::Rect::Intersect.
    fn Intersect(&mut self, other: &IntRect) {
        let left = self.x.max(other.x);
        let top = self.y.max(other.y);
        let right = self.right().min(other.right());
        let bottom = self.bottom().min(other.bottom());
        if left >= right || top >= bottom {
            *self = IntRect {
                x: 0,
                y: 0,
                width: 0,
                height: 0,
            };
            return;
        }
        *self = IntRect {
            x: left,
            y: top,
            width: right - left,
            height: bottom - top,
        };
    }

    fn ToSkRect(&self) -> SkRect {
        SkRect::MakeXYWH(
            self.x as f32,
            self.y as f32,
            self.width as f32,
            self.height as f32,
        )
    }
}

// cc::PaintFlags, the members the theme sets.
#[derive(Clone, Copy)]
struct PaintFlags {
    color: SkColor,
    anti_alias: bool,
    // kStroke_Style with this width; None is kFill_Style.
    stroke_width: Option<f32>,
}

impl PaintFlags {
    fn new() -> Self {
        Self {
            color: 0xFF00_0000,
            anti_alias: false,
            stroke_width: None,
        }
    }
}

// The cc::PaintCanvas the theme draws on: the painter's PaintContext, with
// ThemePainterDefault::ApplyZoomToRect's translate/scale/translate
// (theme_painter_default.cc:909-925) applied to the recorded geometry.
struct ThemeCanvas<'n, 'f, 'c, 'o> {
    node: PaintObject<'n, 'f>,
    context: &'c RefCell<PaintContext<'o>>,
    phase: PaintPhase,
    zoom_origin: (f64, f64),
    zoom: f64,
}

impl<'n, 'f, 'c, 'o> ThemeCanvas<'n, 'f, 'c, 'o> {
    fn new(
        node: PaintObject<'n, 'f>,
        context: &'c RefCell<PaintContext<'o>>,
        phase: PaintPhase,
    ) -> Self {
        Self {
            node,
            context,
            phase,
            zoom_origin: (0.0, 0.0),
            zoom: 1.0,
        }
    }

    fn node_id(&self) -> u64 {
        self.node
            .Fragment()
            .expect("paint tree node has a fragment")
            .ViewNodeId()
    }

    fn MapX(&self, x: f32) -> f64 {
        self.zoom_origin.0 + (x as f64 - self.zoom_origin.0) * self.zoom
    }

    fn MapY(&self, y: f32) -> f64 {
        self.zoom_origin.1 + (y as f64 - self.zoom_origin.1) * self.zoom
    }

    fn MapRect(&self, rect: &SkRect) -> PaintRect {
        PaintRect {
            x: self.MapX(rect.left),
            y: self.MapY(rect.top),
            width: rect.width() as f64 * self.zoom,
            height: rect.height() as f64 * self.zoom,
        }
    }

    fn Append(&self, item: DisplayItem) {
        self.context.borrow_mut().Append(item, self.node);
    }

    // cc::PaintCanvas::drawRect.
    fn drawRect(&self, rect: &SkRect, flags: &PaintFlags) {
        if let Some(stroke_width) = flags.stroke_width {
            self.drawRoundRect(rect, 0.0, flags.with_stroke(stroke_width));
            return;
        }
        self.Append(DisplayItem {
            r#type: DisplayItemType::kDrawRect,
            phase: self.phase,
            node_id: self.node_id(),
            rect: self.MapRect(rect),
            color: ToPaintColor(flags.color),
            antialias: flags.anti_alias,
            ..Default::default()
        });
    }

    // cc::PaintCanvas::drawRoundRect(rect, radius, radius, flags). A stroked
    // round rect is recorded as the equivalent double round rect, which the
    // raster turns back into the stroke (graphics_context.cc DrawDRRect).
    fn drawRoundRect(&self, rect: &SkRect, radius: f32, flags: PaintFlags) {
        let radius = radius.max(0.0) as f64 * self.zoom;
        let mapped = self.MapRect(rect);
        match flags.stroke_width {
            None => {
                self.Append(DisplayItem {
                    r#type: if radius > 0.0 {
                        DisplayItemType::kDrawRoundedRect
                    } else {
                        DisplayItemType::kDrawRect
                    },
                    phase: self.phase,
                    node_id: self.node_id(),
                    rect: mapped,
                    color: ToPaintColor(flags.color),
                    corner_radius: radius,
                    corner_radii: UniformCornerRadii(radius),
                    antialias: flags.anti_alias,
                    ..Default::default()
                });
            }
            Some(stroke_width) => {
                let half = stroke_width as f64 * self.zoom * 0.5;
                // SkRRect::setRectXY scales a radius that does not fit.
                let radius = radius.min(mapped.width * 0.5).min(mapped.height * 0.5);
                let (outer_radius, inner_radius) = if radius > 0.0 {
                    (radius + half, (radius - half).max(0.0))
                } else {
                    (0.0, 0.0)
                };
                let outer = PaintRect {
                    x: mapped.x - half,
                    y: mapped.y - half,
                    width: mapped.width + 2.0 * half,
                    height: mapped.height + 2.0 * half,
                };
                let inner = PaintRect {
                    x: mapped.x + half,
                    y: mapped.y + half,
                    width: (mapped.width - 2.0 * half).max(0.0),
                    height: (mapped.height - 2.0 * half).max(0.0),
                };
                self.Append(DisplayItem {
                    r#type: DisplayItemType::kDrawDoubleRoundedRect,
                    phase: self.phase,
                    node_id: self.node_id(),
                    rect: outer,
                    inner_rect: inner,
                    color: ToPaintColor(flags.color),
                    line_style: BorderLineStyle::kSolid,
                    corner_radius: outer_radius,
                    inner_corner_radius: inner_radius,
                    corner_radii: UniformCornerRadii(outer_radius),
                    inner_corner_radii: UniformCornerRadii(inner_radius),
                    antialias: flags.anti_alias,
                    ..Default::default()
                });
            }
        }
    }

    // cc::PaintCanvas::drawPath of an open polyline with a stroking flags.
    fn drawPolyline(&self, points: &[(f32, f32)], flags: &PaintFlags) {
        let Some(stroke_width) = flags.stroke_width else {
            return;
        };
        let path = points
            .iter()
            .enumerate()
            .map(|(index, &(x, y))| PaintPathCommand {
                verb: if index == 0 {
                    PaintPathVerb::kMoveTo
                } else {
                    PaintPathVerb::kLineTo
                },
                point: Offset {
                    x: self.MapX(x),
                    y: self.MapY(y),
                },
                ..Default::default()
            })
            .collect();
        self.Append(DisplayItem {
            r#type: DisplayItemType::kStrokePath,
            phase: self.phase,
            node_id: self.node_id(),
            color: ToPaintColor(flags.color),
            line_style: BorderLineStyle::kSolid,
            stroke_width: stroke_width as f64 * self.zoom,
            antialias: flags.anti_alias,
            path,
            ..Default::default()
        });
    }

    // cc::PaintCanvas::drawRRect of a filled SkRRect with the corner radii
    // [upper left, upper right, lower right, lower left];
    // SkRRect::setRectRadii scales radii that do not fit the rect.
    fn drawRRect(&self, rect: &SkRect, radii: [f64; 4], color: Color, anti_alias: bool) {
        let mapped = self.MapRect(rect);
        let [ul, ur, lr, ll] = radii.map(|radius| radius.max(0.0) * self.zoom);
        let mut scale = 1.0f64;
        for (length, sum) in [
            (mapped.width, ul + ur),
            (mapped.width, ll + lr),
            (mapped.height, ul + ll),
            (mapped.height, ur + lr),
        ] {
            if sum > length && sum > 0.0 {
                scale = scale.min(length / sum);
            }
        }
        let corner = |radius: f64| PaintCornerRadius {
            x: radius * scale,
            y: radius * scale,
        };
        self.Append(DisplayItem {
            r#type: DisplayItemType::kDrawRoundedRect,
            phase: self.phase,
            node_id: self.node_id(),
            rect: mapped,
            color,
            corner_radius: ul.max(ur).max(lr).max(ll) * scale,
            corner_radii: PaintCornerRadii {
                top_left: corner(ul),
                top_right: corner(ur),
                bottom_right: corner(lr),
                bottom_left: corner(ll),
            },
            antialias: anti_alias,
            ..Default::default()
        });
    }

    // NativeThemeBase::PaintArrow (native_theme_base.cc:500-508): drawPath of
    // the closed PathForArrow triangle with default (non-anti-aliased)
    // flags. `bounds` is the button rect the item covers.
    fn drawArrowPath(&self, points: &[(f32, f32); 3], bounds: &SkRect, color: Color) {
        let point = |(x, y): (f32, f32)| Offset {
            x: self.MapX(x),
            y: self.MapY(y),
        };
        let path = [
            (PaintPathVerb::kMoveTo, point(points[0])),
            (PaintPathVerb::kLineTo, point(points[1])),
            (PaintPathVerb::kLineTo, point(points[2])),
            (PaintPathVerb::kClose, point(points[0])),
        ]
        .into_iter()
        .map(|(verb, point)| PaintPathCommand {
            verb,
            point,
            ..Default::default()
        })
        .collect();
        self.Append(DisplayItem {
            r#type: DisplayItemType::kDrawPath,
            phase: self.phase,
            node_id: self.node_id(),
            rect: self.MapRect(bounds),
            color,
            line_style: BorderLineStyle::kSolid,
            path,
            antialias: false,
            ..Default::default()
        });
    }

    // NativeThemeFluent::PaintArrowButton's icon branch
    // (native_theme_fluent.cc:235-255): drawTextBlob of the kCodePointMap
    // glyph with SkFont(typeface, bounding_rect.width()), kAntiAlias edging
    // and subpixel positioning, at (bounding_rect.x(),
    // bounding_rect.bottom()), with anti-aliased flags.
    fn drawArrowGlyph(
        &self,
        typeface: &'static ScrollbarArrowIconTypeface,
        part: ScrollbarArrowPart,
        bounding_rect: &ArrowRectF,
        bounds: &SkRect,
        color: Color,
    ) {
        self.Append(DisplayItem {
            r#type: DisplayItemType::kDrawGlyphRun,
            phase: self.phase,
            node_id: self.node_id(),
            rect: self.MapRect(bounds),
            color,
            typeface: Some(typeface.Typeface()),
            font_size: bounding_rect.width as f64 * self.zoom,
            font_smoothing: FontSmoothing::kAntialiased,
            text_blob_origin: Offset {
                x: self.MapX(bounding_rect.x),
                y: self.MapY(bounding_rect.y + bounding_rect.height),
            },
            glyphs: Arc::new(vec![paint_input_types::PaintGlyph {
                id: u32::from(typeface.Glyph(part)),
                ..Default::default()
            }]),
            antialias: true,
            ..Default::default()
        });
    }
}

impl PaintFlags {
    fn with_stroke(mut self, width: f32) -> Self {
        self.stroke_width = Some(width);
        self
    }
}

// NativeThemeBase::PaintLightenLayer (native_theme_base.cc:483-498).
fn PaintLightenLayer(
    canvas: &ThemeCanvas<'_, '_, '_, '_>,
    skrect: &SkRect,
    state: State,
    border_radius: f32,
    dark_mode: bool,
) {
    if state != State::kDisabled {
        return;
    }
    let mut flags = PaintFlags::new();
    flags.anti_alias = true;
    flags.color = GetControlColor(kLightenLayer, dark_mode);
    canvas.drawRoundRect(skrect, border_radius, flags);
}

// NativeTheme::ButtonExtraParams.
#[derive(Default)]
struct ButtonExtraParams {
    checked: bool,
    indeterminate: bool,
    has_border: bool,
    zoom: f32,
}

// NativeTheme::TextFieldExtraParams.
#[derive(Default)]
struct TextFieldExtraParams {
    has_border: bool,
    auto_complete_active: bool,
    background_color: SkColor,
    zoom: f32,
}

// NativeTheme::ArrowDirection.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ArrowDirection {
    kDown,
    kLeft,
    kRight,
}

// NativeTheme::MenuListExtraParams.
struct MenuListExtraParams {
    has_border: bool,
    has_border_radius: bool,
    arrow_x: i32,
    arrow_y: i32,
    arrow_size: i32,
    arrow_direction: ArrowDirection,
    arrow_color: SkColor,
    background_color: SkColor,
    zoom: f32,
}

// NativeThemeBase::PaintCheckboxRadioCommon (native_theme_base.cc:1082-1138).
fn PaintCheckboxRadioCommon(
    canvas: &ThemeCanvas<'_, '_, '_, '_>,
    state: State,
    rect: &IntRect,
    extra_params: &ButtonExtraParams,
    is_checkbox: bool,
    border_radius: f32,
    dark_mode: bool,
    accent_color: Option<SkColor>,
) -> Option<SkRect> {
    // Use the largest square that fits inside the provided rectangle. This
    // matches other browsers (gfx::RectF::ClampToCenteredSize).
    let rect_f = rect.ToSkRect();
    let min_side = rect_f.width().min(rect_f.height());
    let skrect = SkRect::MakeXYWH(
        rect_f.x() + (rect_f.width() - min_side) / 2.0,
        rect_f.y() + (rect_f.height() - min_side) / 2.0,
        min_side,
        min_side,
    );
    let border_color = if extra_params.checked {
        GetAccentOrControlColorForState(accent_color, kAccentColors, state, dark_mode)
    } else {
        GetControlColorForState(kBorderColors, state, dark_mode)
    };

    // If the square is too small then paint only a square.
    let mut flags = PaintFlags::new();
    if skrect.width() <= 2.0 {
        flags.color = border_color;
        canvas.drawRect(&skrect, &flags);
        return None;
    }

    // Paint the background.
    // Shrink the rect slightly to avoid antialiasing artifacts with the border.
    let background_rect = skrect.makeInset(kBorderWidth * 0.2, kBorderWidth * 0.2);
    PaintLightenLayer(canvas, &background_rect, state, border_radius, dark_mode);
    flags.anti_alias = true;
    flags.color = GetControlColorForState(kCheckboxBackgroundColors, state, dark_mode);
    canvas.drawRoundRect(&background_rect, border_radius, flags);

    // Paint the border.
    // Indeterminate and checked checkboxes do not draw a border; they will draw
    // an accent-colored background instead on the caller side.
    if !is_checkbox || (!extra_params.checked && !extra_params.indeterminate) {
        flags.color = border_color;
        flags.stroke_width = Some(kBorderWidth);
        canvas.drawRoundRect(
            &skrect.makeInset(kBorderWidth / 2.0, kBorderWidth / 2.0),
            border_radius,
            flags,
        );
    }

    // Let the caller draw any additional decorations.
    Some(skrect)
}

// NativeThemeBase::PaintCheckbox (native_theme_base.cc:599-650).
fn NativePaintCheckbox(
    canvas: &ThemeCanvas<'_, '_, '_, '_>,
    state: State,
    rect: &IntRect,
    extra_params: &ButtonExtraParams,
    dark_mode: bool,
    accent_color: Option<SkColor>,
) {
    // Paint the background and border.
    let radius = GetBorderRadiusForPart(Part::kCheckbox, rect.width as f32, rect.height as f32);
    let Some(skrect) = PaintCheckboxRadioCommon(
        canvas,
        state,
        rect,
        extra_params,
        true,
        radius,
        dark_mode,
        accent_color,
    ) else {
        return;
    };
    if skrect.isEmpty() {
        return;
    }

    let mut flags = PaintFlags::new();
    flags.anti_alias = true;
    if extra_params.indeterminate || extra_params.checked {
        // Paint an accent-colored background.
        flags.color =
            GetAccentOrControlColorForState(accent_color, kAccentColors, state, dark_mode);
        canvas.drawRoundRect(&skrect, radius, flags);
    }
    flags.color = GetControlColorForState(kCheckboxBackgroundColors, state, dark_mode);
    if extra_params.indeterminate {
        // Paint the dash.
        const kDashSize: (f32, f32) = (8.0, 2.0);
        const kXInset: f32 = (kCheckboxSize.0 - kDashSize.0) / 2.0;
        const kYInset: f32 = (kCheckboxSize.1 - kDashSize.1) / 2.0;
        canvas.drawRoundRect(
            &skrect.makeInset(
                kXInset * skrect.width() / kCheckboxSize.0,
                kYInset * skrect.height() / kCheckboxSize.1,
            ),
            radius,
            flags,
        );
    } else if extra_params.checked {
        // Paint the checkmark.
        let start = (skrect.x() + skrect.width() * 0.2, skrect.centerY());
        let middle = (start.0 + skrect.width() * 0.2, start.1 + skrect.height() * 0.2);
        let end = (
            skrect.right - skrect.width() * 0.2,
            skrect.y() + skrect.height() * 0.2,
        );
        flags.stroke_width = Some(skrect.height() * 0.16);
        canvas.drawPolyline(&[start, middle, end], &flags);
    }
}

// NativeThemeBase::PaintRadio (native_theme_base.cc:909-935).
fn NativePaintRadio(
    canvas: &ThemeCanvas<'_, '_, '_, '_>,
    state: State,
    rect: &IntRect,
    extra_params: &ButtonExtraParams,
    dark_mode: bool,
    accent_color: Option<SkColor>,
) {
    // Paint the background and border.
    let radius = GetBorderRadiusForPart(Part::kRadio, rect.width as f32, rect.height as f32);
    let Some(skrect) = PaintCheckboxRadioCommon(
        canvas,
        state,
        rect,
        extra_params,
        false,
        radius,
        dark_mode,
        accent_color,
    ) else {
        return;
    };
    if skrect.isEmpty() || !extra_params.checked {
        return;
    }

    // Paint the dot.
    let mut flags = PaintFlags::new();
    flags.anti_alias = true;
    flags.color = GetAccentOrControlColorForState(accent_color, kAccentColors, state, dark_mode);
    canvas.drawRoundRect(
        &skrect.makeInset(skrect.width() * 0.2, skrect.height() * 0.2),
        radius,
        flags,
    );
}

// NativeThemeBase::PaintButton (native_theme_base.cc:864-907).
fn NativePaintButton(
    canvas: &ThemeCanvas<'_, '_, '_, '_>,
    state: State,
    rect: &IntRect,
    extra_params: &ButtonExtraParams,
    dark_mode: bool,
) {
    let mut skrect = rect.ToSkRect();
    let mut flags = PaintFlags::new();
    flags.anti_alias = true;
    flags.color = GetControlColorForState(kButtonFillColors, state, dark_mode);

    // If the button is too small, fallback to drawing a solid color rect.
    if rect.width < 5 || rect.height < 5 {
        canvas.drawRect(&skrect, &flags);
        return;
    }

    let border_width = AdjustBorderWidthByZoom(kBorderWidth, extra_params.zoom);
    skrect = skrect.makeInset(border_width / 2.0, border_width / 2.0);
    let radius = AdjustBorderRadiusByZoom(
        Part::kPushButton,
        GetBorderRadiusForPart(Part::kPushButton, skrect.width(), skrect.height()),
        extra_params.zoom,
    );

    // Paint the background.
    PaintLightenLayer(canvas, &skrect, state, radius, dark_mode);
    canvas.drawRoundRect(&skrect, radius, flags);

    // Paint the border.
    if extra_params.has_border {
        flags.stroke_width = Some(border_width);
        flags.color = GetControlColorForState(kButtonBorderColors, state, dark_mode);
        canvas.drawRoundRect(&skrect, radius, flags);
    }
}

// NativeThemeBase::PaintTextField (native_theme_base.cc:1011-1080).
fn NativePaintTextField(
    canvas: &ThemeCanvas<'_, '_, '_, '_>,
    state: State,
    rect: &IntRect,
    extra_params: &TextFieldExtraParams,
    dark_mode: bool,
) {
    let border_width = AdjustBorderWidthByZoom(kBorderWidth, extra_params.zoom);
    let bounds = rect
        .ToSkRect()
        .makeInset(border_width / 2.0, border_width / 2.0);
    let radius = AdjustBorderRadiusByZoom(
        Part::kTextField,
        GetBorderRadiusForPart(Part::kTextField, bounds.width(), bounds.height()),
        extra_params.zoom,
    );

    // Paint the background.
    let paint_autocomplete_background =
        extra_params.auto_complete_active && state != State::kDisabled;
    if paint_autocomplete_background || SkColorGetA(extra_params.background_color) != 0 {
        PaintLightenLayer(canvas, &bounds, state, radius, dark_mode);
        let mut bg_flags = PaintFlags::new();
        // Status quo behavior (native_theme_base.cc:1049-1063): the default
        // background replaces the passed-in background color.
        let default_bg_color = GetControlColorForState(kCheckboxBackgroundColors, state, dark_mode);
        bg_flags.color = if paint_autocomplete_background {
            GetControlColor(kAutoCompleteBackground, dark_mode)
        } else {
            default_bg_color
        };
        canvas.drawRoundRect(&bounds, radius, bg_flags);
    }

    // Paint the border.
    if extra_params.has_border {
        let mut border_flags = PaintFlags::new();
        border_flags.color = GetControlColorForState(kBorderColors, state, dark_mode);
        border_flags.stroke_width = Some(border_width);
        canvas.drawRoundRect(&bounds, radius, border_flags);
    }
}

// NativeThemeBase::PaintMenuList (native_theme_base.cc:690-800).
fn NativePaintMenuList(
    canvas: &ThemeCanvas<'_, '_, '_, '_>,
    state: State,
    rect: &IntRect,
    extra_params: &MenuListExtraParams,
    dark_mode: bool,
) {
    if !extra_params.has_border_radius {
        let params = TextFieldExtraParams {
            background_color: extra_params.background_color,
            has_border: extra_params.has_border,
            zoom: extra_params.zoom,
            auto_complete_active: false,
        };
        NativePaintTextField(canvas, state, rect, &params, dark_mode);
    }

    // The arrow base is twice the arrow height, giving 45 degree sides.
    const kAspectRatio: f32 = 2.0;

    let points: [(f32, f32); 3];
    if extra_params.arrow_direction == ArrowDirection::kDown {
        let intended_width = extra_params.arrow_size;
        let intended_height = (intended_width as f32 / kAspectRatio).floor() as i32;

        // `extra_params.arrow_x` is the left edge, but `extra_params.arrow_y`
        // is the vertical center.
        let mut arrow = IntRect {
            x: extra_params.arrow_x,
            y: extra_params.arrow_y - (intended_height / 2),
            width: intended_width,
            height: intended_height,
        };

        // Fit the arrow within the paint rect.
        arrow.Intersect(rect);
        if arrow.width != intended_width || arrow.height != intended_height {
            let height_clip = ((intended_height - arrow.height) as f32 * kAspectRatio) as i32;
            let width_clip = intended_width - arrow.width;
            if height_clip > width_clip {
                arrow.width = (arrow.height as f32 * kAspectRatio) as i32;
            } else {
                arrow.height = (arrow.width as f32 / kAspectRatio) as i32;
            }
            arrow.x = extra_params.arrow_x + (intended_width - arrow.width) / 2;
            arrow.y = extra_params.arrow_y - arrow.height / 2;
        }

        points = [
            (arrow.x as f32, arrow.y as f32),
            ((arrow.x + arrow.width / 2) as f32, arrow.bottom() as f32),
            (arrow.right() as f32, arrow.y as f32),
        ];
    } else {
        // Arrow direction is either left or right.
        let intended_height = extra_params.arrow_size;
        let intended_width = (intended_height as f32 / kAspectRatio).floor() as i32;

        // `extra_params.arrow_x` is the horizontal center, but
        // `extra_params.arrow_y` is the top edge.
        let mut arrow = IntRect {
            x: extra_params.arrow_x - (intended_width / 2),
            y: extra_params.arrow_y,
            width: intended_width,
            height: intended_height,
        };

        // Fit the arrow within the paint rect.
        arrow.Intersect(rect);
        if arrow.width != intended_width || arrow.height != intended_height {
            let height_clip = intended_height - arrow.height;
            let width_clip = ((intended_width - arrow.width) as f32 * kAspectRatio) as i32;
            if height_clip > width_clip {
                arrow.width = (arrow.height as f32 / kAspectRatio) as i32;
            } else {
                arrow.height = (arrow.width as f32 * kAspectRatio) as i32;
            }
            arrow.x = extra_params.arrow_x - arrow.width / 2;
            arrow.y = extra_params.arrow_y + (intended_height - arrow.height) / 2;
        }

        points = if extra_params.arrow_direction == ArrowDirection::kLeft {
            [
                (arrow.right() as f32, arrow.y as f32),
                (arrow.x as f32, (arrow.y + arrow.height / 2) as f32),
                (arrow.right() as f32, arrow.bottom() as f32),
            ]
        } else {
            [
                (arrow.x as f32, arrow.y as f32),
                (arrow.right() as f32, (arrow.y + arrow.height / 2) as f32),
                (arrow.x as f32, arrow.bottom() as f32),
            ]
        };
    }
    // NOTE: Do not close the path; we want a "v" shape, not a triangle.

    let mut flags = PaintFlags::new();
    flags.color = extra_params.arrow_color;
    flags.anti_alias = true;
    flags.stroke_width = Some(2.0);
    canvas.drawPolyline(&points, &flags);
}

// NativeTheme::InnerSpinButtonExtraParams (native_theme.h);
// `spin_arrows_direction` kUpDown is `up_down`, kLeftRight its negation.
struct InnerSpinButtonExtraParams {
    spin_up: bool,
    read_only: bool,
    up_down: bool,
}

// NativeThemeBase::PaintInnerSpinButton (native_theme_base.cc:652-689).
fn NativePaintInnerSpinButton(
    canvas: &ThemeCanvas<'_, '_, '_, '_>,
    theme: &layout::result::InnerSpinButtonArrowTheme,
    mut state: State,
    mut rect: IntRect,
    extra_params: &InnerSpinButtonExtraParams,
) {
    if extra_params.read_only {
        state = State::kDisabled;
    }

    let mut increase_state = state;
    let mut decrease_state = state;
    let other = if state == State::kDisabled {
        State::kDisabled
    } else {
        State::kNormal
    };
    if extra_params.spin_up {
        decrease_state = other;
    } else {
        increase_state = other;
    }

    // `const ScrollbarArrowExtraParams arrow = {.zoom = 1.0f}`: no
    // `scrollbar-color` track or thumb, no rounded corner, left to right.
    if extra_params.up_down {
        rect.height /= 2;
        NativePaintArrowButton(canvas, theme, &rect, ScrollbarArrowPart::kScrollbarUpArrow, increase_state);
        rect.y = rect.bottom();
        NativePaintArrowButton(canvas, theme, &rect, ScrollbarArrowPart::kScrollbarDownArrow, decrease_state);
    } else {
        rect.width /= 2;
        NativePaintArrowButton(canvas, theme, &rect, ScrollbarArrowPart::kScrollbarLeftArrow, decrease_state);
        rect.x = rect.right();
        NativePaintArrowButton(canvas, theme, &rect, ScrollbarArrowPart::kScrollbarRightArrow, increase_state);
    }
}

fn ToScrollbarPartState(state: State) -> ScrollbarPartState {
    match state {
        State::kDisabled => ScrollbarPartState::kDisabled,
        State::kHovered => ScrollbarPartState::kHovered,
        State::kNormal => ScrollbarPartState::kNormal,
        State::kPressed => ScrollbarPartState::kPressed,
    }
}

// NativeThemeBase::GetArrowRect (native_theme_base.cc:278-288).
fn BaseArrowRect(rect: &IntRect) -> ArrowRectF {
    let min_side = rect.width.min(rect.height);
    let max_side = rect.width.max(rect.height);
    let side_length_inset = (max_side + 3) / 4;
    let side_length = min_side.min(max_side - side_length_inset * 2);
    // When there are an odd number of pixels, put the extra on the top/left.
    ArrowRectF {
        x: (rect.x + (rect.width - side_length + 1) / 2) as f32,
        y: (rect.y + (rect.height - side_length + 1) / 2) as f32,
        width: side_length as f32,
        height: side_length as f32,
    }
}

// The web NativeTheme's PaintArrowButton: NativeThemeFluent's
// (native_theme_fluent.cc:154-260) when Fluent scrollbars are enabled, else
// NativeThemeAura's (native_theme_aura.cc:156-200)
// (NativeTheme::GetInstanceForWeb, native_theme.cc). Forced colors and
// increased contrast are not carried to Paint.
fn NativePaintArrowButton(
    canvas: &ThemeCanvas<'_, '_, '_, '_>,
    theme: &layout::result::InnerSpinButtonArrowTheme,
    rect: &IntRect,
    part: ScrollbarArrowPart,
    state: State,
) {
    let part_state = ToScrollbarPartState(state);
    let overrides = ScrollbarColorOverrides::new(None, None, theme.uses_fluent_scrollbars);
    // Paint button background.
    let bg_color = theme.colors.ArrowBackgroundColorWith(part_state, &overrides);
    let skrect = rect.ToSkRect();
    if theme.uses_fluent_scrollbars && theme.uses_overlay_scrollbars {
        // native_theme_fluent.cc:168-186: kScrollbarPartsRadius (999) on the
        // two corners away from the track, anti-aliased.
        const kScrollbarPartsRadius: f64 = 999.0;
        let (ul, ur, lr, ll) = match part {
            ScrollbarArrowPart::kScrollbarUpArrow => (kScrollbarPartsRadius, kScrollbarPartsRadius, 0.0, 0.0),
            ScrollbarArrowPart::kScrollbarDownArrow => (0.0, 0.0, kScrollbarPartsRadius, kScrollbarPartsRadius),
            ScrollbarArrowPart::kScrollbarLeftArrow => (kScrollbarPartsRadius, 0.0, 0.0, kScrollbarPartsRadius),
            ScrollbarArrowPart::kScrollbarRightArrow => (0.0, kScrollbarPartsRadius, kScrollbarPartsRadius, 0.0),
        };
        canvas.drawRRect(&skrect, [ul, ur, lr, ll], bg_color, true);
    } else {
        // native_theme_fluent.cc:164-167 (non-overlay) and
        // native_theme_aura.cc:171-173 (kNewScrollbarArrowRadius, enabled by
        // default, without needs_rounded_corner): a plain rect.
        let mut bg_flags = PaintFlags::new();
        bg_flags.color = ToSkColor(bg_color);
        canvas.drawRect(&skrect, &bg_flags);
    }

    // Paint arrow.
    let fg_color = theme
        .colors
        .ArrowForegroundColorWith(bg_color, part_state, &overrides);
    let rect_f = ArrowRectF {
        x: rect.x as f32,
        y: rect.y as f32,
        width: rect.width as f32,
        height: rect.height as f32,
    };
    if !theme.uses_fluent_scrollbars {
        // NativeThemeAura: NativeThemeBase::PaintArrow over
        // NativeThemeBase::GetArrowRect (native_theme_base.cc:500-508).
        canvas.drawArrowPath(&PathForArrow(BaseArrowRect(rect), part), &skrect, fg_color);
        return;
    }
    let bounding_rect = FluentArrowRect(
        rect_f,
        part,
        part_state,
        theme.arrow_icon_typeface.is_some(),
    );
    if let Some(typeface) = theme.arrow_icon_typeface {
        // native_theme_fluent.cc:235-255: the kCodePointMap glyph of the
        // arrow icon typeface at (bounding_rect.x(), bounding_rect.bottom()),
        // SkFont size bounding_rect.width(), kAntiAlias edging, anti-aliased.
        canvas.drawArrowGlyph(typeface, part, &bounding_rect, &skrect, fg_color);
    } else {
        // Paint regular triangular arrows if arrow icons are not available
        // (native_theme_fluent.cc:256-259): NativeThemeBase::PaintArrow over
        // NativeThemeFluent::GetArrowRect.
        canvas.drawArrowPath(&PathForArrow(bounding_rect, part), &skrect, fg_color);
    }
}

// ---------------------------------------------------------------------------
// ThemePainterDefault helpers (theme_painter_default.cc, anonymous namespace).

// theme_painter_default.cc:73-91 GetWebThemeState. The hover-type setting
// check assumes a device with hover available.
fn GetWebThemeState(control: &layout::result::FormControlPaintData) -> State {
    if control.disabled {
        return State::kDisabled;
    }
    if control.active {
        return State::kPressed;
    }
    if control.hovered {
        return State::kHovered;
    }
    State::kNormal
}

// theme_painter_default.cc:268-323 GetAccentColor. The system accent color
// branch is for installed web apps on the initial profile only.
fn GetAccentColor(style: &ComputedStyle) -> Option<SkColor> {
    Some(OpaqueAccentColor(
        ToSkColor(ColorValue(style.AccentColorResolved()?)),
        style.DarkColorScheme(),
    ))
}

fn OpaqueAccentColor(accent_color: SkColor, dark: bool) -> SkColor {
    if SkColorGetA(accent_color) != 0xFF {
        // Transparency is removed by transposing on top of the "Canvas" CSS
        // color (LayoutTheme::SystemColor(kCanvas)).
        let background_color = if dark {
            SkColorSetRGB(0x12, 0x12, 0x12)
        } else {
            SK_ColorWHITE
        };
        return color_utils::GetResultingPaintColor(
            accent_color,
            background_color,
        );
    }
    accent_color
}

// theme_painter_default.cc:93-165 GetContrastingColorFor /
// CalculateColorSchemeForAccentColor / GetColorSchemeForAccentColor.
fn GetDarkModeForAccentColor(
    dark_mode: bool,
    accent_color: Option<SkColor>,
    adjacent: ControlColorId,
) -> bool {
    let Some(accent_color) = accent_color else {
        return dark_mode;
    };
    let contrasting = |dark: bool| GetControlColor(adjacent, dark);
    let contrast_with_light = color_utils::GetContrastRatio(accent_color, contrasting(false));
    let contrast_with_dark = color_utils::GetContrastRatio(accent_color, contrasting(true));
    if dark_mode {
        if contrast_with_dark < color_utils::kMinimumVisibleContrastRatio
            && contrast_with_dark < contrast_with_light
        {
            return false;
        }
    } else if contrast_with_light < color_utils::kMinimumVisibleContrastRatio
        && contrast_with_light < contrast_with_dark
    {
        return true;
    }
    dark_mode
}

// ---------------------------------------------------------------------------
// The pre-translation drawing still used for the appearances whose
// ThemePainterDefault inputs (indeterminate progress
// animation, the search-cancel images) are
// not yet carried to Paint.

fn Inset(mut rect: PaintRect, amount: f64) -> PaintRect {
    rect.x += amount;
    rect.y += amount;
    rect.width = (rect.width - 2.0 * amount).max(0.0);
    rect.height = (rect.height - 2.0 * amount).max(0.0);
    rect
}

impl ThemeCanvas<'_, '_, '_, '_> {
    fn Fill(&self, rect: PaintRect, color: Color, radius: f64) {
        if rect.width <= 0.0 || rect.height <= 0.0 || color.alpha <= 0.0 {
            return;
        }
        self.Append(DisplayItem {
            r#type: if radius > 0.0 {
                DisplayItemType::kDrawRoundedRect
            } else {
                DisplayItemType::kDrawRect
            },
            phase: self.phase,
            node_id: self.node_id(),
            rect,
            color,
            corner_radius: radius.max(0.0),
            corner_radii: UniformCornerRadii(radius.max(0.0)),
            antialias: true,
            ..Default::default()
        });
    }

    fn Line(&self, x1: f64, y1: f64, x2: f64, y2: f64, color: Color, width: f64, round: bool) {
        self.Append(DisplayItem {
            r#type: DisplayItemType::kStrokeLine,
            phase: self.phase,
            node_id: self.node_id(),
            rect: PaintRect {
                x: x1,
                y: y1,
                width: x2,
                height: y2,
            },
            color,
            line_style: BorderLineStyle::kSolid,
            stroke_width: width,
            round_cap: round,
            ..Default::default()
        });
    }
}

// ---------------------------------------------------------------------------
// ThemePainter.

// The snapped paint rect BoxFragmentPainter hands the theme
// (box_fragment_painter.cc:1681 ToPixelSnappedRect(paint_rect)).
fn ControlBox(node: PaintObject<'_, '_>) -> IntRect {
    let fragment = node.Fragment().expect("paint tree node has a fragment");
    let paint_offset = FragmentPaintOffset(node);
    let left = (paint_offset.x + 0.5).floor();
    let top = (paint_offset.y + 0.5).floor();
    let right = (paint_offset.x + fragment.ViewSize().width + 0.5).floor();
    let bottom = (paint_offset.y + fragment.ViewSize().height + 0.5).floor();
    IntRect {
        x: left as i32,
        y: top as i32,
        width: (right - left).max(0.0) as i32,
        height: (bottom - top).max(0.0) as i32,
    }
}

fn IsVisible(node: PaintObject<'_, '_>, rect: &IntRect) -> bool {
    let Some(cull_rect) = node.cull_rect() else {
        return true;
    };
    let (x, y, w, h) = (
        rect.x as f64,
        rect.y as f64,
        rect.width as f64,
        rect.height as f64,
    );
    x < cull_rect.x + cull_rect.width
        && cull_rect.x < x + w
        && y < cull_rect.y + cull_rect.height
        && cull_rect.y < y + h
}

// cpp: paint/theme_painter.h
pub struct ThemePainter<'n, 'f, 'c, 'o> {
    node: PaintObject<'n, 'f>,
    context: &'c RefCell<PaintContext<'o>>,
}

impl<'n, 'f, 'c, 'o> ThemePainter<'n, 'f, 'c, 'o> {
    pub fn new(node: PaintObject<'n, 'f>, context: &'c RefCell<PaintContext<'o>>) -> Self {
        Self { node, context }
    }

    fn Appearance(&self) -> AppearanceValue {
        self.node
            .Fragment()
            .expect("paint tree node has a fragment")
            .paint
            .FormControl()
            .map_or(AppearanceValue::kNone, |control| control.appearance)
    }

    // ThemePainter::Paint (theme_painter.cc:94-207). Returns true when the
    // box needs CSS painting and/or PaintBorderOnly().
    pub fn Paint(&self, paint_info: &PaintInfo<'c, 'o>) -> bool {
        let fragment = self
            .node
            .Fragment()
            .expect("paint tree node has a fragment");
        let Some(control) = fragment.paint.FormControl() else {
            return true;
        };
        let rect = ControlBox(self.node);
        // A control outside the cull rect records nothing; the answer
        // whether CSS painting is needed stays the appearance's.
        let visible = rect.width > 0 && rect.height > 0 && IsVisible(self.node, &rect);
        let canvas = ThemeCanvas::new(self.node, self.context, paint_info.phase);
        let style = self.node.Style();
        match control.appearance {
            AppearanceValue::kCheckbox => {
                if visible {
                    self.PaintCheckbox(&canvas, &control, style, &rect, true);
                }
                false
            }
            AppearanceValue::kRadio => {
                if visible {
                    self.PaintCheckbox(&canvas, &control, style, &rect, false);
                }
                false
            }
            AppearanceValue::kPushButton
            | AppearanceValue::kSquareButton
            | AppearanceValue::kButton => {
                if visible {
                    Self::PaintButton(&canvas, &control, style, &rect);
                }
                false
            }
            AppearanceValue::kMenulist => {
                if visible {
                    Self::PaintMenuList(&canvas, &control, style, &rect);
                }
                false
            }
            AppearanceValue::kTextField
            | AppearanceValue::kTextArea
            | AppearanceValue::kSearchField => {
                // ThemePainterDefault::PaintTextField (theme_painter_
                // default.cc:439-475): WebThemeEngine does not handle border
                // rounded corner and background image, so CSS paints them.
                if style.HasBorderRadius() || style.HasBackgroundImage() {
                    return true;
                }
                if visible {
                    Self::PaintTextField(&canvas, &control, style, &rect);
                }
                false
            }
            AppearanceValue::kInnerSpinButton => {
                if visible {
                    Self::PaintInnerSpinButton(&canvas, &control, style, &rect);
                }
                false
            }
            AppearanceValue::kProgressBar => {
                if !control.is_progress {
                    return true;
                }
                if visible {
                    if let Some(position) = control.value_ratio {
                        Self::PaintDeterminateProgressBar(&canvas, &control, style, &rect, position);
                    } else {
                        self.PaintPendingPart(&canvas, &control, &rect);
                    }
                }
                false
            }
            AppearanceValue::kSliderHorizontal
            | AppearanceValue::kSliderVertical
            | AppearanceValue::kSliderThumbHorizontal
            | AppearanceValue::kSliderThumbVertical => {
                if visible {
                    Self::PaintSlider(&canvas, &control, style, &rect);
                }
                false
            }
            AppearanceValue::kSearchFieldCancelButton => {
                if visible {
                    self.PaintPendingPart(&canvas, &control, &rect);
                }
                false
            }
            AppearanceValue::kMeter
            | AppearanceValue::kMediaSlider
            | AppearanceValue::kMediaSliderThumb
            | AppearanceValue::kMediaVolumeSlider
            | AppearanceValue::kMediaVolumeSliderThumb
            | AppearanceValue::kMenulistButton
            | AppearanceValue::kListbox => true,
            // We don't support the appearance, so let the normal
            // background/border paint.
            AppearanceValue::kNone
            | AppearanceValue::kAuto
            | AppearanceValue::kMediaControl
            | AppearanceValue::kBase
            | AppearanceValue::kBaseSelect => true,
        }
    }

    // ThemePainter::PaintBorderOnly (theme_painter.cc:209-265). Returns true
    // when the box needs CSS border painting.
    pub fn PaintBorderOnly(&self, _paint_info: &PaintInfo<'c, 'o>) -> bool {
        match self.Appearance() {
            AppearanceValue::kTextField | AppearanceValue::kTextArea => false,
            AppearanceValue::kMenulistButton
            | AppearanceValue::kSearchField
            | AppearanceValue::kListbox => true,
            AppearanceValue::kButton
            | AppearanceValue::kCheckbox
            | AppearanceValue::kInnerSpinButton
            | AppearanceValue::kMenulist
            | AppearanceValue::kProgressBar
            | AppearanceValue::kPushButton
            | AppearanceValue::kRadio
            | AppearanceValue::kSearchFieldCancelButton
            | AppearanceValue::kSliderHorizontal
            | AppearanceValue::kSliderThumbHorizontal
            | AppearanceValue::kSliderThumbVertical
            | AppearanceValue::kSliderVertical
            | AppearanceValue::kSquareButton => false,
            AppearanceValue::kBaseSelect | AppearanceValue::kBase => true,
            AppearanceValue::kNone | AppearanceValue::kAuto => true,
            AppearanceValue::kMediaControl
            | AppearanceValue::kMeter
            | AppearanceValue::kMediaSlider
            | AppearanceValue::kMediaSliderThumb
            | AppearanceValue::kMediaVolumeSlider
            | AppearanceValue::kMediaVolumeSliderThumb => false,
        }
    }

    // ThemePainter::PaintDecorations (theme_painter.cc:267-300).
    pub fn PaintDecorations(&self, paint_info: &PaintInfo<'c, 'o>) -> bool {
        let fragment = self
            .node
            .Fragment()
            .expect("paint tree node has a fragment");
        let Some(control) = fragment.paint.FormControl() else {
            return false;
        };
        if control.appearance == AppearanceValue::kMenulistButton {
            let rect = ControlBox(self.node);
            if rect.width > 0 && rect.height > 0 && IsVisible(self.node, &rect) {
                let canvas = ThemeCanvas::new(self.node, self.context, paint_info.phase);
                Self::PaintMenuListButton(&canvas, &control, self.node.Style(), &rect);
            }
        }
        false
    }

    // ThemePainterDefault::PaintCheckbox / PaintRadio
    // (theme_painter_default.cc:330-415).
    fn PaintCheckbox(
        &self,
        canvas: &ThemeCanvas<'_, '_, '_, '_>,
        control: &layout::result::FormControlPaintData,
        style: &ComputedStyle,
        rect: &IntRect,
        is_checkbox: bool,
    ) {
        let button = ButtonExtraParams {
            checked: control.checked,
            indeterminate: is_checkbox && control.indeterminate,
            has_border: false,
            zoom: style.EffectiveZoom(),
        };
        let zoom_level = button.zoom;
        // ThemePainterDefault::ApplyZoomToRect.
        let mut unzoomed_rect = *rect;
        let mut zoomed_canvas = ThemeCanvas::new(canvas.node, canvas.context, canvas.phase);
        if zoom_level != 1.0 {
            unzoomed_rect.width = (unzoomed_rect.width as f32 / zoom_level) as i32;
            unzoomed_rect.height = (unzoomed_rect.height as f32 / zoom_level) as i32;
            zoomed_canvas.zoom_origin = (unzoomed_rect.x as f64, unzoomed_rect.y as f64);
            zoomed_canvas.zoom = zoom_level as f64;
        }
        let state = GetWebThemeState(control);
        let accent_color = GetAccentColor(style);
        let mut dark_mode = style.DarkColorScheme();
        // `accent_color` is drawn adjacent to the part; the color scheme is
        // chosen to guarantee contrast between them.
        if button.checked && state != State::kDisabled {
            dark_mode = GetDarkModeForAccentColor(dark_mode, accent_color, kCheckboxBackground);
        }
        if is_checkbox {
            NativePaintCheckbox(
                &zoomed_canvas,
                state,
                &unzoomed_rect,
                &button,
                dark_mode,
                accent_color,
            );
        } else {
            NativePaintRadio(
                &zoomed_canvas,
                state,
                &unzoomed_rect,
                &button,
                dark_mode,
                accent_color,
            );
        }
    }

    // ThemePainterDefault::PaintButton (theme_painter_default.cc:417-437).
    fn PaintButton(
        canvas: &ThemeCanvas<'_, '_, '_, '_>,
        control: &layout::result::FormControlPaintData,
        style: &ComputedStyle,
        rect: &IntRect,
    ) {
        let button = ButtonExtraParams {
            has_border: true,
            zoom: style.EffectiveZoom(),
            ..Default::default()
        };
        NativePaintButton(
            canvas,
            GetWebThemeState(control),
            rect,
            &button,
            style.DarkColorScheme(),
        );
    }

    // ThemePainterDefault::PaintProgressBar, DeterminateProgressValueRectFor
    // and DirectionFlippingScope (theme_painter_default.cc:182-219,763-804).
    fn PaintDeterminateProgressBar(
        canvas: &ThemeCanvas<'_, '_, '_, '_>,
        control: &layout::result::FormControlPaintData,
        style: &ComputedStyle,
        rect: &IntRect,
        position: f64,
    ) {
        let horizontal = style.IsHorizontalWritingMode();
        let length = if horizontal { rect.width } else { rect.height };
        let value_length = (length as f64 * position) as i32;
        let state = GetWebThemeState(control);
        let accent = GetAccentColor(style);
        let dark = GetDarkModeForAccentColor(style.DarkColorScheme(), accent, kFill);

        let item = |kind| DisplayItem {
            r#type: kind,
            phase: canvas.phase,
            node_id: canvas.node_id(),
            ..Default::default()
        };
        canvas.Append(item(DisplayItemType::kSave));
        // DirectionFlippingScope (theme_painter_default.cc:182-205)
        // transforms the entire native part including the AA clip and stroke.
        let end = style.GetWritingDirection().InlineEnd();
        if matches!(end, PhysicalDirection::kLeft | PhysicalDirection::kUp) {
            let mut flip = item(DisplayItemType::kConcat);
            if end == PhysicalDirection::kLeft {
                flip.transform.values[0] = -1.0;
                flip.transform.values[12] = 2.0 * rect.x as f64 + rect.width as f64;
            } else {
                flip.transform.values[5] = -1.0;
                flip.transform.values[13] = 2.0 * rect.y as f64 + rect.height as f64;
            }
            canvas.Append(flip);
        }

        // NativeThemeBase::PaintProgressBar and AlignSliderTrack (is_value
        // false for both rectangles). native_theme_base.cc:47-84,115-125,802-861.
        const kSliderThumbThickness: f32 = 16.0;
        let mut track = rect.ToSkRect();
        let cross = if horizontal {
            track.height()
        } else {
            track.width()
        };
        let thickness = cross * kSliderTrackThickness / kSliderThumbThickness;
        let inset = (cross - thickness) * 0.5;
        track = if horizontal {
            track.makeInset(0.0, inset)
        } else {
            track.makeInset(inset, 0.0)
        };
        let radius = 40.0;
        let mut flags = PaintFlags::new();
        flags.anti_alias = true;
        flags.color = GetControlColorForState(kFillColors, state, dark);
        canvas.drawRoundRect(&track, radius, flags);

        let mut value = track;
        let extent = if value_length > 0 {
            value_length.max(2) as f32
        } else {
            0.0
        };
        if horizontal {
            value.right = value.left + extent;
        } else {
            value.bottom = value.top + extent;
        }
        canvas.Append(DisplayItem {
            rect: canvas.MapRect(&track),
            corner_radius: radius as f64,
            corner_radii: UniformCornerRadii(radius as f64),
            antialias: true,
            ..item(DisplayItemType::kClipRoundedRect)
        });
        flags.color = GetAccentOrControlColorForState(accent, kAccentColors, state, dark);
        canvas.drawRect(&value, &flags);

        Self::PaintSliderBorder(canvas, style, &track, state, dark);
        canvas.Append(item(DisplayItemType::kRestore));
    }

    // ThemePainterDefault::PaintSliderTrack / PaintSliderThumb
    // (theme_painter_default.cc:606-721). Track geometry uses the actual
    // thumb position exported by layout. A thumb takes its host's accent.
    fn PaintSlider(
        canvas: &ThemeCanvas<'_, '_, '_, '_>,
        control: &layout::result::FormControlPaintData,
        style: &ComputedStyle,
        rect: &IntRect,
    ) {
        use AppearanceValue::*;
        let thumb = matches!(
            control.appearance,
            kSliderThumbHorizontal | kSliderThumbVertical
        );
        let accent = if thumb {
            control
                .slider_host_accent
                .map(|(color, dark)| OpaqueAccentColor(ToSkColor(color), dark))
        } else {
            GetAccentColor(style)
        };
        let dark = GetDarkModeForAccentColor(style.DarkColorScheme(), accent, kFill);
        let state = GetWebThemeState(control);
        // native_theme_base.h:272-276 and color_provider_utils.cc:701-712,785-800.
        // The light disabled slider is opaque, unlike the checkbox accent.
        let color = if !dark && state == State::kDisabled {
            SkColorSetRGB(0xcb, 0xcb, 0xcb)
        } else {
            GetAccentOrControlColorForState(accent, kAccentColors, state, dark)
        };
        let mut flags = PaintFlags::new();
        flags.anti_alias = true;
        flags.color = color;
        let r = rect.ToSkRect();
        if thumb {
            // NativeThemeBase::PaintSliderThumb (native_theme_base.cc:989-1009).
            canvas.drawRoundRect(
                &r.makeInset(0.5, 0.5),
                r.width().max(r.height()) * 0.5,
                flags,
            );
            return;
        }
        let vertical_appearance = control.appearance == kSliderVertical
            && foundation::RuntimeEnabledFeatures::NonStandardAppearanceValueSliderVerticalEnabled(
            );
        let horizontal = style.IsHorizontalWritingMode();
        let vertical = !horizontal || vertical_appearance;
        let rtl =
            style.GetWritingDirection().IsFlippedInlines() || (horizontal && vertical_appearance);

        // NativeThemeBase::PaintSliderTrack, AlignSliderTrack and
        // GetBorderRadiusForPart (native_theme_base.cc:47-85,115-125,938-987).
        let half = kSliderTrackThickness * style.EffectiveZoom() * 0.5;
        let mut clip = r;
        let (x, y) = control.slider_thumb_position;
        let track = if vertical {
            let cx = (r.left + r.right) * 0.5;
            clip.left = r.left.max(cx - half);
            clip.right = r.right.min(cx + half);
            let track = clip.makeInset(0.0, 1.0);
            let edge = r.top + y as f32 + half;
            if rtl {
                clip.top = edge
            } else {
                clip.bottom = edge
            }
            track
        } else {
            let cy = r.centerY();
            clip.top = r.top.max(cy - half);
            clip.bottom = r.bottom.min(cy + half);
            let track = clip.makeInset(1.0, 0.0);
            let edge = r.left + x as f32 + half;
            if rtl {
                clip.left = edge
            } else {
                clip.right = edge
            }
            track
        };
        let radius = 40.0;
        flags.color = GetControlColorForState(kFillColors, state, dark);
        canvas.drawRoundRect(&track, radius, flags);
        let item = |kind| DisplayItem {
            r#type: kind,
            phase: canvas.phase,
            node_id: canvas.node_id(),
            ..Default::default()
        };
        canvas.Append(item(DisplayItemType::kSave));
        canvas.Append(DisplayItem {
            rect: canvas.MapRect(&clip),
            antialias: true,
            ..item(DisplayItemType::kClipRect)
        });
        flags.color = color;
        canvas.drawRoundRect(&track, radius, flags);
        canvas.Append(item(DisplayItemType::kRestore));
        Self::PaintSliderBorder(canvas, style, &track, state, dark);
    }

    // The track and progress bar share kSliderBorderColors and zoom.
    fn PaintSliderBorder(
        canvas: &ThemeCanvas<'_, '_, '_, '_>,
        style: &ComputedStyle,
        track: &SkRect,
        state: State,
        dark: bool,
    ) {
        let mut flags = PaintFlags::new();
        flags.anti_alias = true;
        let radius = 40.0;
        // native_theme_base.h:274-276, color_provider_utils.cc:702-706,786-794.
        let border = GetControlColorForState(kBorderColors, state, dark);
        flags.color = if dark || state == State::kDisabled {
            border
        } else {
            SkColorSetA(border, 0x80)
        };
        let width = AdjustBorderWidthByZoom(kBorderWidth, style.EffectiveZoom());
        flags.stroke_width = Some(width);
        canvas.drawRoundRect(&track.makeInset(width * 0.5, width * 0.5), radius, flags);
    }

    // ThemePainterDefault::PaintTextField (theme_painter_default.cc:439-475),
    // past its border-radius / background-image early return.
    fn PaintTextField(
        canvas: &ThemeCanvas<'_, '_, '_, '_>,
        control: &layout::result::FormControlPaintData,
        style: &ComputedStyle,
        rect: &IntRect,
    ) {
        let text_field = TextFieldExtraParams {
            has_border: true,
            zoom: style.EffectiveZoom(),
            background_color: ToSkColor(ColorValue(VisitedDependentColorFast(
                style,
                ColorLonghand::kBackgroundColor,
            ))),
            auto_complete_active: control.autofilled,
        };
        NativePaintTextField(
            canvas,
            GetWebThemeState(control),
            rect,
            &text_field,
            style.DarkColorScheme(),
        );
    }

    // ThemePainterDefault::PaintMenuList (theme_painter_default.cc:477-518).
    fn PaintMenuList(
        canvas: &ThemeCanvas<'_, '_, '_, '_>,
        control: &layout::result::FormControlPaintData,
        style: &ComputedStyle,
        rect: &IntRect,
    ) {
        // Fallback to transparent if the specified color object is invalid.
        let background_color = if style.HasBackground() {
            ToSkColor(ColorValue(VisitedDependentColorFast(
                style,
                ColorLonghand::kBackgroundColor,
            )))
        } else {
            SK_ColorTRANSPARENT
        };
        let mut menu_list = MenuListExtraParams {
            // Match Chromium Win behaviour of showing all borders if any are
            // shown.
            has_border: style.HasBorder(),
            has_border_radius: style.HasBorderRadius(),
            arrow_x: 0,
            arrow_y: 0,
            arrow_size: 0,
            arrow_direction: ArrowDirection::kDown,
            arrow_color: 0,
            background_color,
            zoom: style.EffectiveZoom(),
        };
        Self::SetupMenuListArrow(control, style, rect, &mut menu_list);
        NativePaintMenuList(
            canvas,
            GetWebThemeState(control),
            rect,
            &menu_list,
            style.DarkColorScheme(),
        );
    }

    // ThemePainterDefault::PaintMenuListButton
    // (theme_painter_default.cc:520-543).
    fn PaintMenuListButton(
        canvas: &ThemeCanvas<'_, '_, '_, '_>,
        control: &layout::result::FormControlPaintData,
        style: &ComputedStyle,
        rect: &IntRect,
    ) {
        let mut menu_list = MenuListExtraParams {
            has_border: false,
            has_border_radius: style.HasBorderRadius(),
            arrow_x: 0,
            arrow_y: 0,
            arrow_size: 0,
            arrow_direction: ArrowDirection::kDown,
            arrow_color: 0,
            background_color: SK_ColorTRANSPARENT,
            zoom: 0.0,
        };
        Self::SetupMenuListArrow(control, style, rect, &mut menu_list);
        NativePaintMenuList(
            canvas,
            GetWebThemeState(control),
            rect,
            &menu_list,
            style.DarkColorScheme(),
        );
    }

    // ThemePainterDefault::PaintInnerSpinButton
    // (theme_painter_default.cc:726-761), painting through the web
    // NativeTheme's kPartInnerSpinButton.
    fn PaintInnerSpinButton(
        canvas: &ThemeCanvas<'_, '_, '_, '_>,
        control: &layout::result::FormControlPaintData,
        style: &ComputedStyle,
        rect: &IntRect,
    ) {
        // The web NativeTheme facts come with the control; a frame without
        // a scrollbar theme has no NativeTheme to paint with.
        let Some(theme) = control.spin_arrow_theme.as_ref() else {
            return;
        };
        let inner_spin = InnerSpinButtonExtraParams {
            spin_up: control.spin_up,
            // DynamicTo<HTMLFormControlElement>(element) of the spin button
            // (lines 738-740), which is never a form control.
            read_only: false,
            up_down: style.IsHorizontalWritingMode(),
        };
        NativePaintInnerSpinButton(
            canvas,
            theme,
            GetWebThemeState(control),
            *rect,
            &inner_spin,
        );
    }

    // ThemePainterDefault::SetupMenuListArrow
    // (theme_painter_default.cc:545-604).
    fn SetupMenuListArrow(
        control: &layout::result::FormControlPaintData,
        style: &ComputedStyle,
        rect: &IntRect,
        menu_list: &mut MenuListExtraParams,
    ) {
        let writing_direction = style.GetWritingDirection();
        let block_end = writing_direction.BlockEnd();
        let arrow_box_size = control.menu_list_arrow_padding_size;
        let arrow_scale_factor = arrow_box_size / control.menu_list_arrow_width_in_dip as f32;
        // TODO(tkent): This should be 7.0 to match scroll bar buttons.
        let arrow_size = 8.0 * arrow_scale_factor;
        if block_end == PhysicalDirection::kDown {
            menu_list.arrow_direction = ArrowDirection::kDown;
            let left = rect.x + (style.BorderLeftWidth() as f32).floor() as i32;
            let right = rect.x + rect.width - (style.BorderRightWidth() as f32).floor() as i32;
            let middle = rect.y + rect.height / 2;

            menu_list.arrow_y = middle;
            // Put the arrow at the center of paddingForArrow area.
            // |arrow_x| is the left position for Aura theme engine.
            menu_list.arrow_x = if writing_direction.InlineEnd() == PhysicalDirection::kLeft {
                (left as f32 + (arrow_box_size - arrow_size) / 2.0) as i32
            } else {
                (right as f32 - (arrow_box_size + arrow_size) / 2.0) as i32
            };
        } else {
            menu_list.arrow_direction = if block_end == PhysicalDirection::kRight {
                ArrowDirection::kRight
            } else {
                ArrowDirection::kLeft
            };
            let bottom = rect.y + (style.BorderBottomWidth() as f32).floor() as i32;
            let top = rect.y + rect.height - (style.BorderTopWidth() as f32).floor() as i32;
            let middle = rect.x + rect.width / 2;

            menu_list.arrow_x = middle;
            // |arrow_y| is the bottom position for Aura theme engine.
            menu_list.arrow_y = if writing_direction.InlineEnd() == PhysicalDirection::kUp {
                (bottom as f32 + (arrow_box_size - arrow_size) / 2.0) as i32
            } else {
                (top as f32 - (arrow_box_size + arrow_size) / 2.0) as i32
            };
        }
        menu_list.arrow_size = arrow_size as i32;

        // TODO: (https://crbug.com/1227305)This color still does not support
        // forced dark mode
        menu_list.arrow_color = ToSkColor(ColorValue(VisitedDependentColorFast(
            style,
            ColorLonghand::kColor,
        )));
    }

    // The appearances whose ThemePainterDefault inputs are not carried to
    // Paint yet (see the stand-in section above).
    fn PaintPendingPart(
        &self,
        canvas: &ThemeCanvas<'_, '_, '_, '_>,
        control: &layout::result::FormControlPaintData,
        rect: &IntRect,
    ) {
        let box_rect = PaintRect {
            x: rect.x as f64,
            y: rect.y as f64,
            width: rect.width as f64,
            height: rect.height as f64,
        };
        let white = Color {
            red: 1.0,
            green: 1.0,
            blue: 1.0,
            alpha: 1.0,
        };
        let border = Color {
            red: 0.36,
            green: 0.39,
            blue: 0.43,
            alpha: 1.0,
        };
        let disabled_border = Color {
            red: 0.67,
            green: 0.68,
            blue: 0.7,
            alpha: 1.0,
        };
        let disabled_fill = Color {
            red: 0.93,
            green: 0.93,
            blue: 0.94,
            alpha: 1.0,
        };
        let edge = if control.disabled { disabled_border } else { border };
        let minimum = box_rect.width.min(box_rect.height);
        let one = (minimum / 10.0).min(2.0).max(1.0);
        let paint_frame = |fill: Color, radius: f64| {
            canvas.Fill(box_rect, edge, radius);
            canvas.Fill(Inset(box_rect, one), fill, (radius - one).max(0.0));
        };
        match control.appearance {
            AppearanceValue::kSearchFieldCancelButton => {
                let radius = minimum * 0.5;
                canvas.Fill(
                    box_rect,
                    if control.active { edge } else { disabled_border },
                    radius,
                );
                for (x1, y1, x2, y2) in [(0.3, 0.3, 0.7, 0.7), (0.7, 0.3, 0.3, 0.7)] {
                    canvas.Line(
                        box_rect.x + box_rect.width * x1,
                        box_rect.y + box_rect.height * y1,
                        box_rect.x + box_rect.width * x2,
                        box_rect.y + box_rect.height * y2,
                        white,
                        (minimum * 0.1).max(1.0),
                        true,
                    );
                }
            }
            AppearanceValue::kProgressBar => {
                let radius = (minimum * 0.25).min(4.0);
                paint_frame(disabled_fill, radius);
            }
            _ => {}
        }
    }
}
