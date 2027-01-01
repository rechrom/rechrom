//! Retained paint boundary schema: the plain values Paint, Raster and Style
//! consume, converted from the live ComputedStyle at paint time
//! (`layout_style_paint::style_paint_values`) or resolved from the
//! document's resources. No per-fragment style projection exists.

#![allow(non_camel_case_types)]

pub use style_values::style_constants::ECursor;
pub use foundation::InterpolationQuality;
use std::sync::Arc;

use crate::caret_shape::CaretShape;
use crate::layout_input::{
    BorderLineStyle, Edges, ObjectFit, Offset, PaintImage, PaintPathCommand, PaintShadow, Size,
    SvgShapeData, SvgViewBoxData, TextDecorationPaint, TransformMatrix,
};
use crate::layout_input_types::Color;

/// One CSS length-percentage retained until the clip reference box is known.
/// Percentages use CSS percentage units (50.0 means 50%), matching `Length`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ClipPathLength {
    pub pixels: f64,
    pub percentage: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ClipPathRadius {
    pub x: ClipPathLength,
    pub y: ClipPathLength,
}

/// The immutable equivalent of Blink's `BasicShapeInset`.  Keeping the
/// semantic shape here lets PrePaint resolve it against the actual fragment
/// reference box, just as `ShapeClipPathOperation::GetPath()` does in Blink.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ClipPathInset {
    pub top: ClipPathLength,
    pub right: ClipPathLength,
    pub bottom: ClipPathLength,
    pub left: ClipPathLength,
    pub top_left_radius: ClipPathRadius,
    pub top_right_radius: ClipPathRadius,
    pub bottom_right_radius: ClipPathRadius,
    pub bottom_left_radius: ClipPathRadius,
}

/// Blink's keyword/value radius retained until the clip reference box exists.
/// `value` is used only by `kValue`; the keyword variants are resolved from
/// the final center and box dimensions in PrePaint.
#[repr(i32)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClipPathRadiusKind {
    kValue,
    #[default]
    kClosestSide,
    kFarthestSide,
    kClosestCorner,
    kFarthestCorner,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ClipPathShapeRadius {
    pub kind: ClipPathRadiusKind,
    pub value: ClipPathLength,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ClipPathCircle {
    pub center_x: ClipPathLength,
    pub center_y: ClipPathLength,
    pub radius: ClipPathShapeRadius,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ClipPathEllipse {
    pub center_x: ClipPathLength,
    pub center_y: ClipPathLength,
    pub radius_x: ClipPathShapeRadius,
    pub radius_y: ClipPathShapeRadius,
}

/// The coordinate box remains semantic across the Style/Layout/Paint package
/// boundary. PrePaint is the first owner that has both the final fragment box
/// and SVG geometry needed to resolve it.
#[repr(i32)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClipPathReferenceBox {
    #[default]
    kBorderBox,
    kPaddingBox,
    kContentBox,
    kMarginBox,
    kFillBox,
    kStrokeBox,
    kViewBox,
    kHalfBorderBox,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClipPathPaint {
    pub reference_url: Option<String>,
    pub reference_target_id: Option<u64>,
    /// Resolved by the referenced source SVG resource's viewport owner during
    /// Layout export. Percentages do not use the consumer's bounding box.
    pub reference_viewport: Option<Size>,
    pub reference_scope:
        Option<layout_style::style::reference_clip_path_operation::SvgClipResourceScope>,
    pub reference_graph: Option<Arc<SvgClipPathGraph>>,
    pub reference_error: Option<String>,
    pub reference_box: ClipPathReferenceBox,
    /// `clip-path: <geometry-box>` has no BasicShape payload. Keep the
    /// operation distinct from `none` while PrePaint lacks Chromium's exact
    /// ContouredBorderGeometry path construction.
    pub geometry_box_only: bool,
    /// shape() retains its compiled StyleShape on the canonical style owner.
    /// PrePaint borrows that owner after resolving the final reference box;
    /// no normalized command/percentage projection crosses Layout.
    pub compiled_shape: bool,
    pub inset: Option<ClipPathInset>,
    pub circle: Option<ClipPathCircle>,
    pub ellipse: Option<ClipPathEllipse>,
    pub commands: Vec<PaintPathCommand>,
    pub percentage_commands: Vec<PaintPathCommand>,
    /// `Some` identifies polygon() even when its requested radius is zero.
    /// Chromium restricts this value to a length; retaining a length-percentage
    /// still preserves calc() without prematurely resolving it.
    pub polygon_rounding_radius: Option<ClipPathLength>,
    /// path() coordinates are unzoomed SVG user units. Blink applies the
    /// object's effective zoom only when constructing the final Path.
    pub path_zoom: f64,
    pub even_odd: bool,
}
impl Default for ClipPathPaint {
    fn default() -> Self {
        Self {
            reference_url: None,
            reference_target_id: None,
            reference_viewport: None,
            reference_scope: None,
            reference_graph: None,
            reference_error: None,
            reference_box: ClipPathReferenceBox::kBorderBox,
            geometry_box_only: false,
            compiled_shape: false,
            inset: None,
            circle: None,
            ellipse: None,
            commands: Vec::new(),
            percentage_commands: Vec::new(),
            polygon_rounding_radius: None,
            path_zoom: 1.0,
            even_odd: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SvgClipPathUnits {
    kUserSpaceOnUse,
    kObjectBoundingBox,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SvgClipTransform {
    pub values: [f64; 6],
    /// Translation coefficients for reference width/height:
    /// [tx/width, tx/height, ty/width, ty/height].
    pub percentages: [f64; 4],
}
impl Default for SvgClipTransform {
    fn default() -> Self {
        Self {
            values: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            percentages: [0.0; 4],
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SvgClipLength {
    pub value: f64,
    /// Fractional SVG percentage (0.5 means 50%).
    pub percentage: f64,
}
#[derive(Clone, Debug, PartialEq)]
pub enum SvgClipGeometry {
    kCircle {
        cx: SvgClipLength,
        cy: SvgClipLength,
        r: SvgClipLength,
    },
    kEllipse {
        cx: SvgClipLength,
        cy: SvgClipLength,
        rx: SvgClipLength,
        ry: SvgClipLength,
    },
    kRect {
        x: SvgClipLength,
        y: SvgClipLength,
        width: SvgClipLength,
        height: SvgClipLength,
        rx: Option<SvgClipLength>,
        ry: Option<SvgClipLength>,
    },
    kPolygon {
        points: Vec<(SvgClipLength, SvgClipLength)>,
        close: bool,
    },
    kLine {
        x1: SvgClipLength,
        y1: SvgClipLength,
        x2: SvgClipLength,
        y2: SvgClipLength,
    },
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SvgClipTextAnchor {
    #[default]
    kStart,
    kMiddle,
    kEnd,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SvgClipTextPath {
    pub points: Vec<Offset>,
    pub start_offset: SvgClipLength,
    pub reverse_direction: bool,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SvgClipText {
    pub text: String,
    pub x: Vec<SvgClipLength>,
    pub y: Vec<SvgClipLength>,
    pub dx: Vec<SvgClipLength>,
    pub dy: Vec<SvgClipLength>,
    pub rotate: Vec<f64>,
    pub font_families: Vec<String>,
    pub font_size: f64,
    pub font_weight: f64,
    pub italic: bool,
    pub letter_spacing: f64,
    pub word_spacing: f64,
    pub rtl: bool,
    pub language: String,
    pub anchor: SvgClipTextAnchor,
    pub text_path: Option<SvgClipTextPath>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SvgClipPreserveAspectRatio {
    kNone,
    kMeet { align_x: f64, align_y: f64 },
    kSlice { align_x: f64, align_y: f64 },
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SvgClipViewport {
    pub view_box: [f64; 4],
    pub width: SvgClipLength,
    pub height: SvgClipLength,
    pub preserve: SvgClipPreserveAspectRatio,
}
#[derive(Clone, Debug, PartialEq)]
pub enum SvgClipTransformStep {
    kMatrix(SvgClipTransform),
    kViewport(SvgClipViewport),
}
#[derive(Clone, Debug, PartialEq)]
pub struct SvgClipPathChild {
    pub commands: Vec<PaintPathCommand>,
    pub geometry: Option<SvgClipGeometry>,
    pub text: Option<SvgClipText>,
    pub even_odd: bool,
    /// Ordered SVG transform list. Viewport steps remain semantic until
    /// PrePaint knows the clip reference viewport.
    pub transforms: Vec<SvgClipTransformStep>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct SvgClipPathGraph {
    pub id: String,
    pub units: SvgClipPathUnits,
    pub transform: SvgClipTransform,
    pub children: Vec<SvgClipPathChild>,
    pub unsupported: Option<String>,
}


#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaintFilterType {
    kReference,
    kBlur,
    kBrightness,
    kContrast,
    kGrayscale,
    kHueRotate,
    kLuminanceToAlpha,
    kColorMatrix,
    kInvert,
    kOpacity,
    kSaturate,
    kSepia,
    kDropShadow,
    kConvolveMatrix,
    kComponentTransfer,
    kTurbulence,
    /// `-webkit-box-reflect` is appended after the authored CSS filter list,
    /// matching PaintLayer::FilterOperationsIncludingReflection.  It remains
    /// semantic until PrePaint knows the fragment's used border-box size.
    kBoxReflect,
}

#[repr(i32)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PaintReflectionDirection {
    kAbove,
    #[default]
    kBelow,
    kLeft,
    kRight,
}

/// One draw from the private reflection-mask PaintRecord. The source image is
/// retained with the used container variant so Raster and Renderer do not
/// perform a second image-set/DPR selection.
#[derive(Clone, Debug, PartialEq)]
pub struct PaintReflectionMaskLayer {
    pub image: Option<PaintImage>,
    pub document_image_container_key: Option<image_resource::ContainerKey>,
    pub paint_shader: Option<PaintShader>,
    pub image_interpolation_quality: InterpolationQuality,
    pub dynamic_range_limit: foundation::DynamicRangeLimit,
    pub clip_origin: Offset,
    pub clip_size: Size,
    pub source_origin: Offset,
    pub source_size: Size,
    pub tile_origin: Offset,
    pub tile_size: Size,
    pub repeat_x: bool,
    pub repeat_y: bool,
    pub tile_spacing: Size,
}

impl Default for PaintReflectionMaskLayer {
    fn default() -> Self {
        Self {
            image: None,
            document_image_container_key: None,
            paint_shader: None,
            image_interpolation_quality: InterpolationQuality::kInterpolationMedium,
            dynamic_range_limit: foundation::DynamicRangeLimit::default(),
            clip_origin: Offset::default(),
            clip_size: Size::default(),
            source_origin: Offset::default(),
            source_size: Size::default(),
            tile_origin: Offset::default(),
            tile_size: Size::default(),
            repeat_x: false,
            repeat_y: false,
            tile_spacing: Size::default(),
        }
    }
}
/// One `<filter>` / primitive x, y, width or height after
/// SVGLength::ConvertToLength (svg_length.cc:140-150) against the element's
/// SVGLengthConversionData: Length preserves percentages, so a plain
/// percentage stays `percentage`, every absolute, font-, viewport- or
/// container-relative unit becomes user units in `value`, and a math
/// function that keeps a percentage dependence (calc(10% + 1em),
/// min(50%, 20px), ...) is carried as its kCalculated `Length` in
/// `calculated`, which LayoutSVGResourceContainer::ResolveRectangle
/// evaluates against the reference box or viewport
/// (layout_svg_resource_container.cc:46-64,94-137).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SvgFilterLength {
    pub value: f64,
    pub percentage: bool,
    pub calculated: Option<foundation::Length>,
}
impl SvgFilterLength {
    pub fn Fixed(value: f64) -> Self {
        Self {
            value,
            percentage: false,
            calculated: None,
        }
    }
    pub fn Percent(value: f64) -> Self {
        Self {
            value,
            percentage: true,
            calculated: None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SvgFilterUnits {
    kObjectBoundingBox,
    kUserSpaceOnUse,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SvgFilterRegion {
    pub x: Option<SvgFilterLength>,
    pub y: Option<SvgFilterLength>,
    pub width: Option<SvgFilterLength>,
    pub height: Option<SvgFilterLength>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SvgFilterInput {
    kSourceGraphic,
    kSourceAlpha,
    kFillPaint,
    kStrokePaint,
    kNamed(String),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SvgFilterEdgeMode {
    kNone,
    kDuplicate,
    kWrap,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SvgFilterChannel {
    kR,
    kG,
    kB,
    kA,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SvgMorphologyOperator {
    kErode,
    kDilate,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SvgTurbulenceType {
    kFractalNoise,
    kTurbulence,
}
#[derive(Clone, Debug, PartialEq)]
pub enum SvgLightSource {
    kDistant {
        azimuth: f64,
        elevation: f64,
    },
    kPoint {
        x: f64,
        y: f64,
        z: f64,
    },
    kSpot {
        x: f64,
        y: f64,
        z: f64,
        points_at_x: f64,
        points_at_y: f64,
        points_at_z: f64,
        specular_exponent: f64,
        limiting_cone_angle: f64,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SvgLightingType {
    kDiffuse,
    kSpecular,
}
#[derive(Clone, Debug, PartialEq)]
pub enum SvgTransferFunction {
    kIdentity,
    kTable(Vec<f64>),
    kDiscrete(Vec<f64>),
    kLinear {
        slope: f64,
        intercept: f64,
    },
    kGamma {
        amplitude: f64,
        exponent: f64,
        offset: f64,
    },
}

/// Canvas filter operations are FilterOperation value objects, not SVG
/// resource primitives. Keep their source payload distinct while reusing the
/// same backend-neutral scalar vocabulary at the Layout -> Paint boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaintConvolveEdgeMode {
    kUnknown,
    kDuplicate,
    kWrap,
    kNone,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaintComponentTransferType {
    kUnknown,
    kIdentity,
    kTable,
    kDiscrete,
    kLinear,
    kGamma,
}
#[derive(Clone, Debug, PartialEq)]
pub struct PaintComponentTransferFunction {
    pub r#type: PaintComponentTransferType,
    pub slope: f64,
    pub intercept: f64,
    pub amplitude: f64,
    pub exponent: f64,
    pub offset: f64,
    pub table_values: Vec<f64>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaintTurbulenceType {
    kUnknown,
    kFractalNoise,
    kTurbulence,
}
#[derive(Clone, Debug, PartialEq)]
pub enum PaintCanvasFilter {
    kConvolveMatrix {
        order_x: i32,
        order_y: i32,
        divisor: f64,
        bias: f64,
        target_x: i32,
        target_y: i32,
        edge_mode: PaintConvolveEdgeMode,
        preserve_alpha: bool,
        kernel: Vec<f64>,
    },
    kComponentTransfer {
        functions: [PaintComponentTransferFunction; 4],
    },
    kTurbulence {
        kind: PaintTurbulenceType,
        base_x: f64,
        base_y: f64,
        octaves: i32,
        seed: f64,
        stitch: bool,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SvgColorMatrixType {
    kMatrix,
    kSaturate,
    kHueRotate,
    kLuminanceToAlpha,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SvgBlendMode {
    kNormal,
    kMultiply,
    kScreen,
    kDarken,
    kLighten,
    kOverlay,
    kColorDodge,
    kColorBurn,
    kHardLight,
    kSoftLight,
    kDifference,
    kExclusion,
    kHue,
    kSaturation,
    kColor,
    kLuminosity,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SvgCompositeOperator {
    kOver,
    kIn,
    kOut,
    kAtop,
    kXor,
    kArithmetic,
    kLighter,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SvgPreserveAspectRatioAlign {
    kNone,
    kXMinYMin,
    kXMidYMin,
    kXMaxYMin,
    kXMinYMid,
    kXMidYMid,
    kXMaxYMid,
    kXMinYMax,
    kXMidYMax,
    kXMaxYMax,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SvgMeetOrSlice {
    kMeet,
    kSlice,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SvgPreserveAspectRatio {
    pub align: SvgPreserveAspectRatioAlign,
    pub meet_or_slice: SvgMeetOrSlice,
}
impl Default for SvgPreserveAspectRatio {
    fn default() -> Self {
        Self {
            align: SvgPreserveAspectRatioAlign::kXMidYMid,
            meet_or_slice: SvgMeetOrSlice::kMeet,
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub enum SvgFilterPrimitiveKind {
    kGaussianBlur {
        sigma_x: f64,
        sigma_y: f64,
    },
    kColorMatrix {
        kind: SvgColorMatrixType,
        values: Vec<f64>,
    },
    kOffset {
        dx: f64,
        dy: f64,
    },
    kDropShadow {
        sigma_x: f64,
        sigma_y: f64,
        dx: f64,
        dy: f64,
        color: Color,
    },
    kFlood {
        color: Color,
    },
    kBlend {
        mode: SvgBlendMode,
        input2: SvgFilterInput,
    },
    kComposite {
        operator: SvgCompositeOperator,
        input2: SvgFilterInput,
        k: [f64; 4],
    },
    kMerge {
        inputs: Vec<SvgFilterInput>,
    },
    kComponentTransfer {
        functions: [SvgTransferFunction; 4],
    },
    kMorphology {
        operator: SvgMorphologyOperator,
        radius_x: f64,
        radius_y: f64,
    },
    kDisplacementMap {
        input2: SvgFilterInput,
        scale: f64,
        x_channel: SvgFilterChannel,
        y_channel: SvgFilterChannel,
    },
    kTurbulence {
        base_x: f64,
        base_y: f64,
        octaves: i32,
        seed: f64,
        stitch: bool,
        kind: SvgTurbulenceType,
    },
    kTile,
    kImage {
        href: String,
        /// True only when a local IRI resolved to an SVG element whose layout
        /// subtree FEImage must record. A missing/non-SVG local target is the
        /// transparent-black image case, not a subtree.
        local_subtree: bool,
        preserve_aspect_ratio: SvgPreserveAspectRatio,
        resource_id: Option<u64>,
        width: u32,
        height: u32,
        orientation: image_resource::ImageOrientation,
        pixels: Arc<image_resource::PixelBuffer>,
    },
    kConvolveMatrix {
        order_x: u32,
        order_y: u32,
        kernel: Vec<f64>,
        divisor: f64,
        bias: f64,
        target_x: i32,
        target_y: i32,
        edge_mode: SvgFilterEdgeMode,
        preserve_alpha: bool,
    },
    kLighting {
        lighting_type: SvgLightingType,
        light: Option<SvgLightSource>,
        color: Color,
        surface_scale: f64,
        constant: f64,
        specular_exponent: f64,
    },
}
#[derive(Clone, Debug, PartialEq)]
pub struct SvgFilterPrimitive {
    pub input: SvgFilterInput,
    pub result: String,
    pub region: SvgFilterRegion,
    pub linear_rgb: bool,
    /// SVGFilterPrimitiveStandardAttributes::TaintsOrigin() before input
    /// taint is propagated through SVGFilterBuilder.
    pub origin_tainted: bool,
    pub kind: SvgFilterPrimitiveKind,
}
#[derive(Clone, Debug, PartialEq)]
pub struct SvgFilterGraph {
    /// Scoped DOM resource identity; detached fixtures may use zero.
    pub resource_node_id: u64,
    pub id: String,
    pub filter_units: SvgFilterUnits,
    pub primitive_units: SvgFilterUnits,
    pub region: SvgFilterRegion,
    pub primitives: Vec<SvgFilterPrimitive>,
    pub fill_paint: Option<Color>,
    pub stroke_paint: Option<Color>,
    /// SVGViewportResolver(filter_element).ResolveViewport(): the `<filter>`
    /// element's own viewport in user units. FilterEffectBuilder passes no
    /// viewport for a client without one (PaintLayer::FilterViewport is
    /// nullopt for a foreignObject, paint_layer.cc:164-173), and
    /// LayoutSVGResourceContainer::ResolveRectangle then resolves userSpaceOnUse
    /// percentages against this viewport
    /// (layout_svg_resource_container.cc:124-131,
    /// `override_viewport.value_or(viewport_resolver.ResolveViewport())`).
    /// Kept on LayoutSVGResourceFilter's graph and dropped with it when the
    /// viewport changes.
    pub viewport: Size,
    /// Unsupported primitive values and resource payloads remain explicit so
    /// Paint cannot reinterpret a partially lowered graph as `none`.
    pub unsupported: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PaintFilterOperation {
    pub r#type: PaintFilterType,
    pub amount: f64,
    /// Generic 4x5 color matrix values. Chromium accepts a vector and falls
    /// back to identity unless it contains exactly 20 entries.
    pub color_matrix: Vec<f64>,
    pub canvas_filter: Option<PaintCanvasFilter>,
    pub offset: Offset,
    pub blur_radius: f64,
    pub color: Color,
    /// Chromium FilterOperation::UsesCurrentColor before the resolved color is
    /// projected across the immutable Layout -> Paint boundary.
    pub uses_current_color: bool,
    pub reference_url: Option<String>,
    pub reference_graph: Option<Arc<SvgFilterGraph>>,
    pub reference_error: Option<String>,
    pub reflection_direction: PaintReflectionDirection,
    /// Fixed and percentage components of the computed reflection offset.
    /// PrePaint resolves the percentage against the physical box dimension.
    pub reflection_offset: f64,
    pub reflection_offset_percentage: f64,
    /// Expression-form `calc()`/`min()`/`max()`/`clamp()` stays typed until
    /// PrePaint knows the physical border-box dimension used by Blink.
    pub reflection_offset_calculation: Option<Arc<foundation::CalculationValue>>,
    /// A mask must never silently degrade to an unmasked reflection.  The
    /// NinePieceImage record is exported separately once its raster owner is
    /// available; until then Raster rejects this explicit state.
    pub reflection_has_mask: bool,
    /// Chromium NinePieceImage before Paint knows the concrete image/container.
    pub reflection_mask_image: Option<NinePieceImagePaint>,
    /// Private reflection-mask PaintRecord lowered to source/tile draws.
    pub reflection_mask_layers: Vec<PaintReflectionMaskLayer>,
}
impl Default for PaintFilterOperation {
    fn default() -> Self {
        Self {
            r#type: PaintFilterType::kBlur,
            amount: 0.0,
            color_matrix: Vec::new(),
            canvas_filter: None,
            offset: Offset::default(),
            blur_radius: 0.0,
            color: Color::default(),
            uses_current_color: false,
            reference_url: None,
            reference_graph: None,
            reference_error: None,
            reflection_direction: PaintReflectionDirection::kBelow,
            reflection_offset: 0.0,
            reflection_offset_percentage: 0.0,
            reflection_offset_calculation: None,
            reflection_has_mask: false,
            reflection_mask_image: None,
            reflection_mask_layers: Vec::new(),
        }
    }
}

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SvgStrokeLineCap {
    kButt,
    kRound,
    kSquare,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SvgStrokeLineJoin {
    kMiter,
    kRound,
    kBevel,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SvgPaintComponent {
    kFill,
    kStroke,
    kMarkers,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaintShaderKind {
    kLinearGradient,
    kRadialGradient,
    kConicGradient,
    kPattern,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaintSpreadMethod {
    kPad,
    kReflect,
    kRepeat,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaintRadialShape {
    kCircle,
    kEllipse,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaintRadialExtent {
    kExplicit,
    kClosestSide,
    kClosestCorner,
    kFarthestSide,
    kFarthestCorner,
}

#[repr(i32)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PaintColorInterpolationSpace {
    #[default]
    kNone,
    kSRGB,
    kSRGBLegacy,
    kSRGBLinear,
    kDisplayP3,
    kDisplayP3Linear,
    kHSL,
    kHWB,
    kA98RGB,
    kProPhotoRGB,
    kRec2020,
    kRec2100Linear,
    kLab,
    kLch,
    kOklab,
    kOklch,
    kXYZD50,
    kXYZD65,
}

#[repr(i32)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PaintHueInterpolationMethod {
    #[default]
    kShorter,
    kLonger,
    kIncreasing,
    kDecreasing,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PaintColorStop {
    pub offset: f64,
    pub color: Color,
    /// Original resolved CSS color coordinates. `kNone` means `color` is the
    /// source extended-sRGB value. The explicit representation retains CSS
    /// Color 4 missing components until adjacent-stop interpolation.
    pub source_color_space: PaintColorInterpolationSpace,
    pub source_components: [f32; 4],
    pub missing_components: u8,
    pub offset_length: f64,
    pub is_hint: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PaintShader {
    pub kind: PaintShaderKind,
    /// The SVG resource element belonged to an HTML canvas fallback subtree.
    /// Privacy-preserving paints may use only those paint-server resources.
    pub is_in_canvas_subtree: bool,
    /// Chromium's SVG gradient resource applies forced-dark stop filtering
    /// only when both the using element and the gradient resource element
    /// have ForceDark enabled. CSS gradients and SVG patterns leave this off.
    pub apply_dark_mode: bool,
    pub spread: PaintSpreadMethod,
    pub stops: Vec<PaintColorStop>,
    /// Source SVGGradient raw stop owner, before the using element's opacity.
    /// Context paint borrows this same resource even when source opacity is 0.
    pub svg_context_stops: Option<Arc<Vec<PaintColorStop>>>,
    pub start: Offset,
    pub end: Offset,
    pub linear_angle: Option<f64>,
    pub linear_corner: Option<[i8; 2]>,
    pub linear_start_offset: f64,
    pub linear_end_offset: f64,
    pub center: Offset,
    pub center_offset: Offset,
    pub focal: Offset,
    pub radius: f64,
    pub radius_y: Option<f64>,
    pub radius_offset: f64,
    pub radius_y_offset: f64,
    pub radial_shape: PaintRadialShape,
    pub radial_extent: PaintRadialExtent,
    pub radial_start_offset: f64,
    pub radial_end_offset: f64,
    pub focal_radius: f64,
    pub start_angle: f64,
    pub end_angle: f64,
    pub rotation_angle: f64,
    pub resource_id: u64,
    pub tile_offset: Offset,
    pub tile_width: f64,
    pub tile_height: f64,
    pub unit_coordinates: bool,
    pub object_bounding_box_coordinates: bool,
    pub interpolate_premultiplied: bool,
    pub color_interpolation_space: PaintColorInterpolationSpace,
    pub hue_interpolation_method: PaintHueInterpolationMethod,
    pub transform: TransformMatrix,
    /// Vector content for an SVG <pattern>. Style owns resource/href
    /// resolution, Paint resolves its coordinate systems for each use, and
    /// Raster materializes the tile. Keeping the content here avoids a
    /// document-global last-use-wins bitmap for objectBoundingBox patterns.
    pub pattern: Option<Arc<SvgPatternData>>,
}
impl Default for PaintShader {
    fn default() -> Self {
        Self {
            kind: PaintShaderKind::kLinearGradient,
            is_in_canvas_subtree: false,
            apply_dark_mode: false,
            spread: PaintSpreadMethod::kPad,
            svg_context_stops: None,
            stops: Vec::new(),
            start: Offset::default(),
            end: Offset::default(),
            linear_angle: None,
            linear_corner: None,
            linear_start_offset: 0.0,
            linear_end_offset: 1.0,
            center: Offset::default(),
            center_offset: Offset::default(),
            focal: Offset::default(),
            radius: 0.0,
            radius_y: None,
            radius_offset: 0.0,
            radius_y_offset: 0.0,
            radial_shape: PaintRadialShape::kEllipse,
            radial_extent: PaintRadialExtent::kExplicit,
            radial_start_offset: 0.0,
            radial_end_offset: 1.0,
            focal_radius: 0.0,
            start_angle: 0.0,
            end_angle: 360.0,
            rotation_angle: 0.0,
            resource_id: 0,
            tile_offset: Offset::default(),
            tile_width: 0.0,
            tile_height: 0.0,
            unit_coordinates: false,
            object_bounding_box_coordinates: false,
            interpolate_premultiplied: true,
            color_interpolation_space: PaintColorInterpolationSpace::kNone,
            hue_interpolation_method: PaintHueInterpolationMethod::kShorter,
            transform: TransformMatrix::default(),
            pattern: None,
        }
    }
}

pub type SvgPaintServer = PaintShader;

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackgroundRepeat {
    kRepeat,
    kRepeatX,
    kRepeatY,
    kNoRepeat,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackgroundRepeatRule {
    kRepeat,
    kNoRepeat,
    kRound,
    kSpace,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackgroundBox {
    kBorderBox,
    kPaddingBox,
    kContentBox,
    /// SVG/CSS mask geometry keywords retain their source identity until
    /// PrePaint has the concrete LayoutObject kind and reference geometry.
    kFillBox,
    kStrokeBox,
    kViewBox,
    kNoClip,
    /// The painted background is retained in an isolated layer and masked by
    /// the alpha coverage of this box's descendant text.
    kText,
    /// CSS Backgrounds 4 border-area clip.  Unlike border-box this is the
    /// geometry actually painted by the used border styles.
    kBorderArea,
    /// Union of the used border-area and descendant text geometry.
    kBorderAreaText,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackgroundSizeMode {
    kAuto,
    kExplicit,
    kContain,
    kCover,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaintImageTileRule {
    kStretch,
    kRepeat,
    kRound,
    kSpace,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaintBlendMode {
    kNormal,
    kMultiply,
    kScreen,
    kOverlay,
    kDarken,
    kLighten,
    kColorDodge,
    kColorBurn,
    kHardLight,
    kSoftLight,
    kDifference,
    kExclusion,
    kHue,
    kSaturation,
    kColor,
    kLuminosity,
    kPlusLighter,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PaintCornerRadius {
    pub x: f64,
    pub y: f64,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PaintCornerRadii {
    pub top_left: PaintCornerRadius,
    pub top_right: PaintCornerRadius,
    pub bottom_right: PaintCornerRadius,
    pub bottom_left: PaintCornerRadius,
}

/// Source: ContouredBorderGeometry::ComputeContouredBorderFromStyle.
/// Values are ContouredRect corner-curvature exponents in TL, TR, BR, BL
/// order. Chromium's ordinary round corner is exactly 2.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaintCornerCurvatures(pub [f64; 4]);
impl Default for PaintCornerCurvatures {
    fn default() -> Self {
        Self([2.0; 4])
    }
}
impl PaintCornerRadii {
    #[allow(non_snake_case)]
    pub fn HasRadius(&self) -> bool {
        (self.top_left.x > 0.0 && self.top_left.y > 0.0)
            || (self.top_right.x > 0.0 && self.top_right.y > 0.0)
            || (self.bottom_right.x > 0.0 && self.bottom_right.y > 0.0)
            || (self.bottom_left.x > 0.0 && self.bottom_left.y > 0.0)
    }
}

#[derive(Clone, PartialEq)]
pub struct BackgroundImageLayer {
    pub resource_id: u64,
    pub source_url: String,
    /// Per-use StyleImage scale (for example the selected image-set()
    /// resolution). This cannot be recovered from the resource catalog:
    /// several computed-style uses may select the same decoded resource with
    /// different resolution descriptors.
    pub image_resolution_scale: f64,
    pub shader: Option<Arc<PaintShader>>,
    /// StyleImage::CanRender() and HasIntrinsicSize() are invalidation inputs;
    /// neither can be reconstructed reliably from a decoded resource.
    pub can_render: bool,
    pub has_intrinsic_size: bool,
    pub size_mode: BackgroundSizeMode,
    pub width: Option<f64>,
    pub height: Option<f64>,
    pub width_percentage: Option<f64>,
    pub height_percentage: Option<f64>,
    /// Retains min/max/clamp and other calculated sizes that cannot be
    /// represented by a pixels-plus-percentage pair.
    pub width_calculation: Option<Arc<foundation::CalculationValue>>,
    pub height_calculation: Option<Arc<foundation::CalculationValue>>,
    pub position: Offset,
    pub position_offset: Offset,
    pub position_x_calculation: Option<Arc<foundation::CalculationValue>>,
    pub position_y_calculation: Option<Arc<foundation::CalculationValue>>,
    pub position_x_has_nonzero_percent: bool,
    pub position_y_has_nonzero_percent: bool,
    pub position_x_from_right: bool,
    pub position_y_from_bottom: bool,
    /// Raw FillLayer edge origins. The normalized position above is still
    /// used by drawing, while BoxPaintInvalidator needs the original edge.
    pub origin_x_from_right: bool,
    pub origin_y_from_bottom: bool,
    pub repeat: BackgroundRepeat,
    pub repeat_rule_x: Option<BackgroundRepeatRule>,
    pub repeat_rule_y: Option<BackgroundRepeatRule>,
    pub attachment: BackgroundAttachment,
    pub origin: BackgroundBox,
    pub clip: BackgroundBox,
    pub blend_mode: PaintBlendMode,
    /// FillLayer::ImageOccludesNextLayers(), evaluated while the source
    /// StyleImage and ComputedStyle are still available.
    pub image_occludes_next_layers: bool,
    /// The source FillLayer is the bottom layer, so its paint operation also
    /// owns the background color.  Keep this association across the immutable
    /// Style/Paint boundary: filtering out `image:none` layers must not make a
    /// higher image accidentally absorb the color.
    pub paints_background_color: bool,
}
impl Default for BackgroundImageLayer {
    fn default() -> Self {
        Self {
            resource_id: 0,
            source_url: String::new(),
            image_resolution_scale: 1.0,
            shader: None,
            can_render: false,
            has_intrinsic_size: false,
            size_mode: BackgroundSizeMode::kAuto,
            width: None,
            height: None,
            width_percentage: None,
            height_percentage: None,
            width_calculation: None,
            height_calculation: None,
            position: Offset::default(),
            position_offset: Offset::default(),
            position_x_calculation: None,
            position_y_calculation: None,
            position_x_has_nonzero_percent: false,
            position_y_has_nonzero_percent: false,
            position_x_from_right: false,
            position_y_from_bottom: false,
            origin_x_from_right: false,
            origin_y_from_bottom: false,
            repeat: BackgroundRepeat::kRepeat,
            repeat_rule_x: None,
            repeat_rule_y: None,
            attachment: BackgroundAttachment::kScroll,
            origin: BackgroundBox::kPaddingBox,
            clip: BackgroundBox::kBorderBox,
            blend_mode: PaintBlendMode::kNormal,
            image_occludes_next_layers: false,
            paints_background_color: false,
        }
    }
}

// Chromium: core/style/computed_style_constants.h (`EFillAttachment`).
// This package-owned value crosses the immutable Style/Paint boundary without
// leaking FillLayer ownership into paint.
#[repr(i32)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BackgroundAttachment {
    #[default]
    kScroll,
    kLocal,
    kFixed,
}

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaintMaskMode {
    kAlpha,
    kLuminance,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaintMaskComposite {
    kAdd,
    kSubtract,
    kIntersect,
    kExclude,
}
/// Immutable StyleImage lifecycle needed by mask painting. A failed or `none`
/// layer still participates as transparent black; a loading layer suppresses
/// the complete masked element until the resource reaches a terminal state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PaintMaskImageState {
    #[default]
    kReady,
    kLoading,
    kInvalid,
}
#[derive(Clone, Debug, PartialEq)]
pub struct SvgMaskReference {
    pub id: String,
    pub scope: layout_style::style::reference_clip_path_operation::SvgClipResourceScope,
    pub graph: Option<Arc<SvgMaskGraph>>,
    pub target_id: Option<u64>,
    pub viewport: Option<Size>,
}

#[derive(Clone, PartialEq)]
pub struct PaintMaskLayer {
    pub svg_reference: Option<SvgMaskReference>,
    pub match_source: bool,
    pub source_error: Option<String>,
    pub image_state: PaintMaskImageState,
    pub image: BackgroundImageLayer,
    pub mode: PaintMaskMode,
    pub composite: PaintMaskComposite,
}
impl Default for PaintMaskLayer {
    fn default() -> Self {
        Self {
            svg_reference: None,
            match_source: false,
            source_error: None,
            image: BackgroundImageLayer::default(),
            image_state: PaintMaskImageState::kReady,
            mode: PaintMaskMode::kAlpha,
            composite: PaintMaskComposite::kAdd,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PaintTransformOrigin {
    pub pixels: Offset,
    pub percentages: Offset,
    pub z: f64,
}

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaintTransformOperationKind {
    kMatrix,
    kTranslate,
    kTranslate3D,
    kRotate,
    kScale,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaintTransformOperation {
    pub kind: PaintTransformOperationKind,
    pub matrix: TransformMatrix,
    pub pixels: Offset,
    pub percentages: Offset,
    pub z: f64,
    /// Exact payload for independent rotate/scale properties. `matrix` is the
    /// resolved operation consumed by Paint; these values let the reciprocal
    /// source-style projection preserve the original property kind.
    pub vector: [f64; 3],
    pub angle: f64,
}
impl Default for PaintTransformOperation {
    fn default() -> Self {
        Self {
            kind: PaintTransformOperationKind::kMatrix,
            matrix: TransformMatrix::default(),
            pixels: Offset::default(),
            percentages: Offset::default(),
            z: 0.0,
            vector: [0.0; 3],
            angle: 0.0,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PaintTransform {
    pub operations: Vec<PaintTransformOperation>,
}
impl PaintTransform {
    pub fn from_matrix(value: &TransformMatrix) -> Self {
        Self {
            operations: vec![PaintTransformOperation {
                kind: PaintTransformOperationKind::kMatrix,
                matrix: *value,
                ..PaintTransformOperation::default()
            }],
        }
    }
    pub fn assign_matrix(&mut self, value: &TransformMatrix) -> &mut Self {
        self.operations = vec![PaintTransformOperation {
            kind: PaintTransformOperationKind::kMatrix,
            matrix: *value,
            ..PaintTransformOperation::default()
        }];
        self
    }
}

/// One `border-image-width` side retained until Paint knows the pixel-snapped
/// border-image area. Chromium resolves percentages and `auto` in
/// NinePieceImageGrid, after that area is known.
#[derive(Clone, Debug, PartialEq)]
pub enum NinePieceImageWidth {
    Number(f64),
    Auto,
    Length {
        pixels: f64,
        percentage: f64,
        calculation: Option<Arc<foundation::CalculationValue>>,
    },
}

impl Default for NinePieceImageWidth {
    fn default() -> Self {
        Self::Length {
            pixels: 0.0,
            percentage: 0.0,
            calculation: None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NinePieceImageWidths {
    pub top: NinePieceImageWidth,
    pub right: NinePieceImageWidth,
    pub bottom: NinePieceImageWidth,
    pub left: NinePieceImageWidth,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NinePieceImagePaint {
    pub resource_id: u64,
    /// StyleImage lifecycle state. A pending image suppresses fallback borders,
    /// while a loaded image that cannot render restores them.
    pub is_loaded: bool,
    pub can_render: bool,
    pub image_resolution_scale: f64,
    /// Source image dimensions in the coordinate space used by `slices`.
    /// Generated images use the border-image area, matching StyleImage::ImageSize.
    pub image_size: Size,
    /// Effective orientation after StyleImage::ForceOrientationIfNecessary.
    /// Source rectangles remain in this oriented coordinate space.
    pub image_orientation: image_resource::ImageOrientation,
    /// Generated border images cross the Style/Paint boundary as immutable
    /// shader data. Fetched images continue to use `resource_id`.
    pub shader: Option<Arc<PaintShader>>,
    pub slices: Edges,
    /// Unresolved width syntax plus the zoomed physical border widths used by
    /// numeric multipliers. Resolution belongs to NinePieceImageGrid.
    pub widths: NinePieceImageWidths,
    pub border_widths: Edges,
    pub outsets: Edges,
    pub horizontal_rule: PaintImageTileRule,
    pub vertical_rule: PaintImageTileRule,
    pub fill: bool,
}
impl Default for NinePieceImagePaint {
    fn default() -> Self {
        Self {
            resource_id: 0,
            is_loaded: false,
            can_render: false,
            image_resolution_scale: 1.0,
            image_size: Size::default(),
            image_orientation: image_resource::ImageOrientation::default(),
            shader: None,
            slices: Edges::default(),
            widths: NinePieceImageWidths::default(),
            border_widths: Edges::default(),
            outsets: Edges::default(),
            horizontal_rule: PaintImageTileRule::kStretch,
            vertical_rule: PaintImageTileRule::kStretch,
            fill: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SvgPaintServerReferenceBox {
    pub offset: Offset,
    pub size: Size,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SvgMarkerPrimitive {
    pub shape: SvgShapeData,
    pub fill: Option<Color>,
    pub stroke: Option<Color>,
    pub fill_server: Option<SvgPaintServer>,
    pub stroke_server: Option<SvgPaintServer>,
    /// A context-fill/context-stroke paint server keeps the geometry of the
    /// context element. It must not be rebound to the marker child bounds.
    pub fill_server_reference_box: Option<SvgPaintServerReferenceBox>,
    pub stroke_server_reference_box: Option<SvgPaintServerReferenceBox>,
    pub stroke_width: f64,
    pub stroke_dash_array: Vec<f64>,
    pub stroke_dash_offset: f64,
    pub stroke_line_cap: SvgStrokeLineCap,
    pub stroke_line_join: SvgStrokeLineJoin,
    pub stroke_miter_limit: f64,
    pub fill_even_odd: bool,
    pub non_scaling_stroke: bool,
    pub antialias: bool,
    /// SVGObjectPainter applies this color filter only while recording an SVG
    /// mask whose consuming style selects color-interpolation: linearRGB.
    pub apply_srgb_to_linear_color_filter: bool,
    pub transform: Option<TransformMatrix>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SvgPatternImage {
    pub resource_id: u64,
    pub image_interpolation_quality: InterpolationQuality,
    pub dynamic_range_limit: foundation::DynamicRangeLimit,
    pub destination_offset: Offset,
    pub destination_width: f64,
    pub destination_height: f64,
    pub source_offset: Offset,
    pub source_width: f64,
    pub source_height: f64,
    pub preserve_none: bool,
    pub align_x: i8,
    pub align_y: i8,
    pub slice: bool,
    pub transform: TransformMatrix,
    /// Exact document-image environment selected by Paint. Bitmap images
    /// leave this empty. Raster must never substitute another recorded
    /// container variant when the exact one has not been published yet.
    pub document_container_key: Option<image_resource::ContainerKey>,
    pub color_scheme_flags_is_normal: bool,
    pub used_dark_color_scheme: bool,
}

/// Unshaped SVG text retained until Paint owns the concrete FontFace catalog.
/// Paint replaces this command with one or more DrawGlyph outline commands;
/// raster never performs font selection or shaping.
#[derive(Clone, Debug, PartialEq)]
pub struct SvgPatternText {
    pub text: SvgClipText,
    pub paint: SvgMarkerPrimitive,
    pub reset_cursor: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SvgMaskUnits {
    kUserSpaceOnUse,
    kObjectBoundingBox,
}

/// Immutable local SVG <mask> resource. Style owns the hierarchical pattern
/// commands; Paint resolves unit geometry against the masked content bounds.
#[derive(Clone, Debug, PartialEq)]
pub struct SvgMaskGraph {
    pub id: String,
    pub mask_units: SvgMaskUnits,
    pub content_units: SvgMaskUnits,
    pub x: SvgClipLength,
    pub y: SvgClipLength,
    pub width: SvgClipLength,
    pub height: SvgClipLength,
    pub mode: PaintMaskMode,
    pub commands: Vec<SvgPatternCommand>,
    pub content_transform: TransformMatrix,
    pub resolved_clip: Option<[f64; 4]>,
    pub unsupported: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SvgPatternReferenceFilter {
    pub graph: Arc<SvgFilterGraph>,
    /// FilterEffectBuilder uses the client's local reference box and
    /// viewport. Its child record is played under this user-space transform.
    pub viewport: Option<Size>,
    pub transform: TransformMatrix,
    pub reference: Option<[f64; 4]>,
}

impl Default for SvgPatternImage {
    fn default() -> Self {
        Self {
            resource_id: 0,
            image_interpolation_quality: InterpolationQuality::kInterpolationMedium,
            dynamic_range_limit: foundation::DynamicRangeLimit::default(),
            destination_offset: Offset::default(),
            destination_width: 0.0,
            destination_height: 0.0,
            source_offset: Offset::default(),
            source_width: 0.0,
            source_height: 0.0,
            preserve_none: false,
            align_x: 0,
            align_y: 0,
            slice: false,
            transform: TransformMatrix::default(),
            document_container_key: None,
            color_scheme_flags_is_normal: true,
            used_dark_color_scheme: false,
        }
    }
}

/// Local geometry of a clip-path client whose draw commands have already
/// been transformed into the enclosing resource's coordinate space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SvgClipSpace {
    pub reference_box: crate::FragmentPaintRect,
    pub viewport: Size,
    pub to_resource: SvgClipTransform,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SvgPatternCommand {
    SaveLayerOpacity(f32),
    SaveLayerFilter(Vec<PaintFilterOperation>),
    SaveLayerReferenceFilter(Arc<SvgPatternReferenceFilter>),
    SaveLayerBlend(PaintBlendMode),
    SaveLayerClip(Arc<SvgClipPathGraph>, Option<SvgClipSpace>),
    SaveLayerMask(Arc<SvgMaskGraph>),
    Restore,
    DrawShape(SvgMarkerPrimitive),
    DrawText(SvgPatternText),
    DrawGlyph(SvgMarkerPrimitive),
    DrawImage(SvgPatternImage),
}

/// Immutable content inherited from the first <pattern> in an href chain
/// which owns children. Before Paint resolution `content_transform` is the
/// identity and the unit/viewBox fields are semantic. Afterwards the matrix
/// maps pattern-child user coordinates into the local tile rectangle.
#[derive(Clone, Debug, PartialEq)]
pub struct SvgPatternData {
    pub commands: Vec<SvgPatternCommand>,
    pub content_units_object_bounding_box: bool,
    pub view_box: Option<SvgViewBoxData>,
    pub content_transform: TransformMatrix,
    pub opacity: f32,
}
impl Default for SvgPatternData {
    fn default() -> Self {
        Self {
            commands: Vec::new(),
            content_units_object_bounding_box: false,
            view_box: None,
            content_transform: TransformMatrix::default(),
            opacity: 1.0,
        }
    }
}
impl Default for SvgMarkerPrimitive {
    fn default() -> Self {
        Self {
            shape: SvgShapeData::default(),
            fill: None,
            stroke: None,
            fill_server: None,
            stroke_server: None,
            fill_server_reference_box: None,
            stroke_server_reference_box: None,
            stroke_width: 1.0,
            stroke_dash_array: Vec::new(),
            stroke_dash_offset: 0.0,
            stroke_line_cap: SvgStrokeLineCap::kButt,
            stroke_line_join: SvgStrokeLineJoin::kMiter,
            stroke_miter_limit: 4.0,
            fill_even_odd: false,
            non_scaling_stroke: false,
            antialias: true,
            apply_srgb_to_linear_color_filter: false,
            transform: None,
        }
    }
}
/// Native SVGShapePainter marker selection. Geometry stays with Layout;
/// Paint borrows the existing resource client's resident subtree by identity.
#[derive(Clone, Copy, Debug)]
pub struct SvgMarkerPaint {
    pub resource_client_id: u64,
    pub transform: TransformMatrix,
    pub viewport_clip: Option<crate::FragmentPaintRect>,
}

/// The fragment-local box used to resolve percentage transforms and
/// transform-origin. Blink normalizes the SVG spellings of transform-box to
/// one of these two values before a layout box reaches Paint.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PaintTransformReferenceBox {
    kContentBox,
    #[default]
    kBorderBox,
}

