//! Blink's CanvasRenderingContext2DState (third_party/blink/renderer/
//! modules/canvas/canvas2d/canvas_rendering_context_2d_state.h/.cc at
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15): one entry of the save()
//! stack, and the keyword values its attributes take (platform/graphics/
//! graphics_types.cc's canvas parsers and serializers).
#![allow(non_snake_case)]

use std::sync::Arc;

use font_contracts::description::FontDescription;
use foundation::blink_geometry::transforms::affine_transform::AffineTransform;
use foundation::WindRule;

use crate::canvas_style::{CanvasColor, CanvasStyle};
use crate::draw_element_image::ResolvedElementImageFilter;
use crate::path_builder::Path;

/// LineCap (graphics_types.h).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineCap {
    Butt,
    Round,
    Square,
}

impl LineCap {
    /// ParseLineCap (graphics_types.cc).
    pub fn Parse(value: &str) -> Option<Self> {
        match value {
            "butt" => Some(Self::Butt),
            "round" => Some(Self::Round),
            "square" => Some(Self::Square),
            _ => None,
        }
    }
    /// LineCapName.
    pub fn Name(self) -> &'static str {
        match self {
            Self::Butt => "butt",
            Self::Round => "round",
            Self::Square => "square",
        }
    }
}

/// LineJoin (graphics_types.h).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineJoin {
    Miter,
    Round,
    Bevel,
}

impl LineJoin {
    /// ParseLineJoin (graphics_types.cc).
    pub fn Parse(value: &str) -> Option<Self> {
        match value {
            "miter" => Some(Self::Miter),
            "round" => Some(Self::Round),
            "bevel" => Some(Self::Bevel),
            _ => None,
        }
    }
    /// LineJoinName.
    pub fn Name(self) -> &'static str {
        match self {
            Self::Miter => "miter",
            Self::Round => "round",
            Self::Bevel => "bevel",
        }
    }
}

/// The SkBlendMode a canvas composite / blend operation maps to
/// (WebCoreCompositeToSkiaComposite, platform/graphics/skia/skia_utils.cc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Canvas2DBlendMode {
    Clear,
    Src,
    SrcOver,
    SrcIn,
    SrcOut,
    SrcATop,
    DstOver,
    DstIn,
    DstOut,
    DstATop,
    Xor,
    Plus,
    Multiply,
    Screen,
    Overlay,
    Darken,
    Lighten,
    ColorDodge,
    ColorBurn,
    HardLight,
    SoftLight,
    Difference,
    Exclusion,
    Hue,
    Saturation,
    Color,
    Luminosity,
}

const COMPOSITE_OPERATORS: &[(&str, Canvas2DBlendMode)] = &[
    ("clear", Canvas2DBlendMode::Clear),
    ("copy", Canvas2DBlendMode::Src),
    ("source-over", Canvas2DBlendMode::SrcOver),
    ("source-in", Canvas2DBlendMode::SrcIn),
    ("source-out", Canvas2DBlendMode::SrcOut),
    ("source-atop", Canvas2DBlendMode::SrcATop),
    ("destination-over", Canvas2DBlendMode::DstOver),
    ("destination-in", Canvas2DBlendMode::DstIn),
    ("destination-out", Canvas2DBlendMode::DstOut),
    ("destination-atop", Canvas2DBlendMode::DstATop),
    ("xor", Canvas2DBlendMode::Xor),
    ("lighter", Canvas2DBlendMode::Plus),
];

const BLEND_MODES: &[(&str, Canvas2DBlendMode)] = &[
    ("multiply", Canvas2DBlendMode::Multiply),
    ("screen", Canvas2DBlendMode::Screen),
    ("overlay", Canvas2DBlendMode::Overlay),
    ("darken", Canvas2DBlendMode::Darken),
    ("lighten", Canvas2DBlendMode::Lighten),
    ("color-dodge", Canvas2DBlendMode::ColorDodge),
    ("color-burn", Canvas2DBlendMode::ColorBurn),
    ("hard-light", Canvas2DBlendMode::HardLight),
    ("soft-light", Canvas2DBlendMode::SoftLight),
    ("difference", Canvas2DBlendMode::Difference),
    ("exclusion", Canvas2DBlendMode::Exclusion),
    ("hue", Canvas2DBlendMode::Hue),
    ("saturation", Canvas2DBlendMode::Saturation),
    ("color", Canvas2DBlendMode::Color),
    ("luminosity", Canvas2DBlendMode::Luminosity),
];

impl Canvas2DBlendMode {
    /// ParseCanvasCompositeAndBlendMode (graphics_types.cc): a composite
    /// operator, or a blend mode over source-over ("normal" is source-over).
    pub fn ParseGlobalCompositeOperation(value: &str) -> Option<Self> {
        if value == "normal" {
            return Some(Self::SrcOver);
        }
        COMPOSITE_OPERATORS
            .iter()
            .chain(BLEND_MODES)
            .find(|(name, _)| *name == value)
            .map(|(_, mode)| *mode)
    }

    /// CanvasCompositeOperatorName: the blend mode's name, else the
    /// composite operator's.
    pub fn GlobalCompositeOperationName(self) -> &'static str {
        COMPOSITE_OPERATORS
            .iter()
            .chain(BLEND_MODES)
            .find(|(_, mode)| *mode == self)
            .map_or("source-over", |(name, _)| *name)
    }

    /// IsFullCanvasCompositeMode (base_rendering_context_2d.cc): the
    /// operators that affect pixels outside the drawn shape.
    pub fn IsFullCanvasCompositeMode(self) -> bool {
        matches!(self, Self::SrcIn | Self::SrcOut | Self::DstIn | Self::DstATop)
    }
}

/// ImageSmoothingQuality (canvas_image_smoothing.idl's enumeration),
/// mapped to cc::PaintFlags::FilterQuality.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageSmoothingQuality {
    Low,
    Medium,
    High,
}

impl ImageSmoothingQuality {
    pub fn Parse(value: &str) -> Option<Self> {
        match value {
            "low" => Some(Self::Low),
            "medium" => Some(Self::Medium),
            "high" => Some(Self::High),
            _ => None,
        }
    }
    pub fn Name(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }
}

/// TextAlign (graphics_types.h kStartTextAlign ...).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextAlign {
    Start,
    End,
    Left,
    Right,
    Center,
}

impl TextAlign {
    /// ParseTextAlign (graphics_types.cc).
    pub fn Parse(value: &str) -> Option<Self> {
        match value {
            "start" => Some(Self::Start),
            "end" => Some(Self::End),
            "left" => Some(Self::Left),
            "right" => Some(Self::Right),
            "center" => Some(Self::Center),
            _ => None,
        }
    }
    /// TextAlignName.
    pub fn Name(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::End => "end",
            Self::Left => "left",
            Self::Right => "right",
            Self::Center => "center",
        }
    }
}

/// TextBaseline (graphics_types.h).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextBaseline {
    Alphabetic,
    Top,
    Middle,
    Bottom,
    Ideographic,
    Hanging,
}

impl TextBaseline {
    /// ParseTextBaseline (graphics_types.cc).
    pub fn Parse(value: &str) -> Option<Self> {
        match value {
            "alphabetic" => Some(Self::Alphabetic),
            "top" => Some(Self::Top),
            "middle" => Some(Self::Middle),
            "bottom" => Some(Self::Bottom),
            "ideographic" => Some(Self::Ideographic),
            "hanging" => Some(Self::Hanging),
            _ => None,
        }
    }
    /// TextBaselineName.
    pub fn Name(self) -> &'static str {
        match self {
            Self::Alphabetic => "alphabetic",
            Self::Top => "top",
            Self::Middle => "middle",
            Self::Bottom => "bottom",
            Self::Ideographic => "ideographic",
            Self::Hanging => "hanging",
        }
    }
}

/// CanvasRenderingContext2DState::Direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CanvasDirection {
    Inherit,
    Rtl,
    Ltr,
}

impl CanvasDirection {
    pub fn Parse(value: &str) -> Option<Self> {
        match value {
            "inherit" => Some(Self::Inherit),
            "rtl" => Some(Self::Rtl),
            "ltr" => Some(Self::Ltr),
            _ => None,
        }
    }
    pub fn Name(self) -> &'static str {
        match self {
            Self::Inherit => "inherit",
            Self::Rtl => "rtl",
            Self::Ltr => "ltr",
        }
    }
}

/// The font a context draws with (CanvasRenderingContext2DState's
/// unparsed_font_ / font_ pair): the serialization the `font` getter
/// returns and the FontDescription the host computed for it.
#[derive(Clone)]
pub struct Canvas2DFont {
    pub serialized: String,
    pub description: FontDescription,
}

/// One clip of the state (ClipList::ClipOp, clip_list.cc): the clip path
/// mapped by the CTM it was clipped under, so it replays under the
/// identity matrix (BaseRenderingContext2D::RestoreMatrixClipStack).
#[derive(Clone)]
pub struct CanvasClip {
    pub path: Path,
    pub anti_alias: bool,
}

/// CanvasRenderingContext2DState (canvas_rendering_context_2d_state.h).
#[derive(Clone)]
pub struct CanvasRenderingContext2DState {
    pub transform: AffineTransform,
    pub fill_style: CanvasStyle,
    pub stroke_style: CanvasStyle,
    pub line_width: f64,
    pub line_cap: LineCap,
    pub line_join: LineJoin,
    pub miter_limit: f64,
    /// The dash list as getLineDash returns it (an odd list doubled).
    pub line_dash: Vec<f64>,
    pub line_dash_offset: f64,
    pub global_alpha: f64,
    pub global_composite: Canvas2DBlendMode,
    pub shadow_offset_x: f64,
    pub shadow_offset_y: f64,
    pub shadow_blur: f64,
    pub shadow_color: CanvasColor,
    pub image_smoothing_enabled: bool,
    pub image_smoothing_quality: ImageSmoothingQuality,
    /// None until the first font use or `font` assignment realizes the
    /// default "10px sans-serif".
    pub font: Option<Arc<Canvas2DFont>>,
    /// The string last assigned to `font` (SetUnparsedFont), compared before
    /// a new assignment is parsed again.
    pub unparsed_font: String,
    pub text_align: TextAlign,
    pub text_baseline: TextBaseline,
    pub direction: CanvasDirection,
    /// The `filter` attribute's string. Only "none" has an effect today.
    pub unparsed_filter: String,
    pub resolved_filter: ResolvedElementImageFilter,
    pub clip_list: Vec<CanvasClip>,
}

impl Default for CanvasRenderingContext2DState {
    /// CanvasRenderingContext2DState() (canvas_rendering_context_2d_state.cc:
    /// 66-86): the initial values the HTML specification lists.
    fn default() -> Self {
        Self {
            transform: AffineTransform::default(),
            fill_style: CanvasStyle::default(),
            stroke_style: CanvasStyle::default(),
            line_width: 1.0,
            line_cap: LineCap::Butt,
            line_join: LineJoin::Miter,
            miter_limit: 10.0,
            line_dash: Vec::new(),
            line_dash_offset: 0.0,
            global_alpha: 1.0,
            global_composite: Canvas2DBlendMode::SrcOver,
            shadow_offset_x: 0.0,
            shadow_offset_y: 0.0,
            shadow_blur: 0.0,
            shadow_color: CanvasColor::TRANSPARENT,
            image_smoothing_enabled: true,
            image_smoothing_quality: ImageSmoothingQuality::Low,
            font: None,
            unparsed_font: String::new(),
            text_align: TextAlign::Start,
            text_baseline: TextBaseline::Alphabetic,
            direction: CanvasDirection::Inherit,
            unparsed_filter: "none".into(),
            resolved_filter: ResolvedElementImageFilter::None,
            clip_list: Vec::new(),
        }
    }
}

impl CanvasRenderingContext2DState {
    /// ShouldDrawShadows (canvas_rendering_context_2d_state.cc): a visible
    /// shadow colour and a blur or a non-zero offset.
    pub fn ShouldDrawShadows(&self) -> bool {
        !self.shadow_color.IsFullyTransparent()
            && (self.shadow_blur != 0.0 || self.shadow_offset_x != 0.0 || self.shadow_offset_y != 0.0)
    }

    /// HasClip.
    pub fn HasClip(&self) -> bool {
        !self.clip_list.is_empty()
    }

    /// The filter state is not "none" (StateHasFilter). Rechrom keeps the
    /// string but applies no canvas filter yet.
    pub fn HasFilter(&self) -> bool {
        false
    }
}

/// ParseWinding (base_rendering_context_2d.cc): CanvasFillRule.
pub fn ParseWinding(rule: &str) -> WindRule {
    if rule == "evenodd" {
        WindRule::RULE_EVENODD
    } else {
        WindRule::RULE_NONZERO
    }
}
