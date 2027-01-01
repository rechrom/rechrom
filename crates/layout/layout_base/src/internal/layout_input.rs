#![allow(non_camel_case_types, non_upper_case_globals)]


pub use foundation::{
    BorderLineStyle, LayoutEdges as Edges, LayoutOffset as Offset, LayoutSize as Size,
    TransformMatrix,
};

use super::form_control_types::{AutofillState, FormControlType};
use super::layout_input_types::{Color, ControlThemeMetrics, IntSize, ScrollbarThemeMetrics};

// The public input declarations and their in-header behavior map from
// layout_input.h. Referenced paint and custom-layout interfaces are supplied
// by their owning packages or later files in this package.

// cpp: layoutng/internal/layout_input.h:24-29
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    kBlock,
    kFlex,
    kInlineFlex,
    kGrid,
    kInlineGrid,
    kInline,
    kTable,
    kInlineTable,
    kTableRow,
    kTableCell,
    kFlowRoot,
    kInlineBlock,
    kTableSection,
    kTableHeaderGroup,
    kTableFooterGroup,
    kTableCaption,
    kTableColumnGroup,
    kTableColumn,
    kGridLanes,
    kCustom,
    kListItem,
    kMath,
    kBlockMath,
    kRuby,
    kBlockRuby,
    kRubyText,
}

// cpp: layoutng/internal/layout_input.h:30-43
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlexDirection {
    kRow,
    kColumn,
    kRowReverse,
    kColumnReverse,
}

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlignItems {
    kNormal,
    kStretch,
    kBaseline,
    kLastBaseline,
    kCenter,
    kStart,
    kEnd,
    kSelfStart,
    kSelfEnd,
    kFlexStart,
    kFlexEnd,
}

// cpp: layoutng/internal/layout_input.h:44-53
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
    kBox,
    kText,
    kLineBreak,
    kWordBreak,
    kReplaced,
    kFieldset,
    kLegend,
    kFormControl,
    kFrameSet,
    kFrame,
    kListItem,
    kListMarker,
    kRuby,
    kRubyBase,
    kRubyAnnotation,
    kSvgRoot,
    kSvgGroup,
    kSvgHiddenContainer,
    kSvgResourceClipper,
    kSvgResourceMasker,
    kSvgResourceGradient,
    kSvgResourcePattern,
    kSvgResourceFilter,
    kSvgResourceMarker,
    kSvgForeignObject,
    kSvgText,
    kSvgInline,
    kSvgTSpan,
    kSvgTextPath,
    kSvgShape,
    kMathRow,
    kMathFraction,
    kMathSquareRoot,
    kMathRoot,
    kMathPadded,
    kMathSpace,
    kMathToken,
    kMathOperator,
    kMathSub,
    kMathSup,
    kMathSubSup,
    kMathUnder,
    kMathOver,
    kMathUnderOver,
    kMathTableCell,
    kMathMultiscripts,
    kMathPrescripts,
    kMathNone,
    kMathContainer,
    kSliderThumb,
    kMarquee,
    kMathTable,
    kSvgViewportContainer,
    // SVGImageElement::CreateLayoutObject -> LayoutSVGImage
    // (core/svg/svg_image_element.cc).
    kSvgImage,
}

// cpp: layoutng/internal/layout_input.h:54-57
pub use paint_input_types::layout_input::TextDirection;
pub use foundation::LayoutPaintWritingMode as WritingMode;
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Position {
    kStatic,
    kAbsolute,
    kRelative,
    kFixed,
    kSticky,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FloatSide {
    kNone,
    kLeft,
    kRight,
    kInlineStart,
    kInlineEnd,
}

// cpp: layoutng/internal/layout_input.h:66-74
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IntrinsicSizing {
    kAuto,
    kMinContent,
    kMaxContent,
    kFitContent,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlexBasisSizing {
    kAuto,
    kContent,
    kMinContent,
    kMaxContent,
    kFitContent,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverflowAlignment {
    kDefault,
    kUnsafe,
    kSafe,
}

// cpp: layoutng/internal/layout_input.h:75-119
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JustifyContent {
    kNormal,
    kStart,
    kEnd,
    kFlexStart,
    kFlexEnd,
    kCenter,
    kLeft,
    kRight,
    kSpaceBetween,
    kSpaceAround,
    kSpaceEvenly,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContentAlignment {
    kNormal,
    kBaseline,
    kLastBaseline,
    kStart,
    kEnd,
    kFlexStart,
    kFlexEnd,
    kCenter,
    kLeft,
    kRight,
    kSpaceBetween,
    kSpaceAround,
    kSpaceEvenly,
    kStretch,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelfAlignment {
    kAuto,
    kNormal,
    kStretch,
    kBaseline,
    kLastBaseline,
    kCenter,
    kStart,
    kEnd,
    kSelfStart,
    kSelfEnd,
    kFlexStart,
    kFlexEnd,
    kLeft,
    kRight,
}

// cpp: layoutng/internal/layout_input.h:120-172
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WhiteSpace {
    kNormal,
    kNowrap,
    kPre,
    kPreLine,
    kPreWrap,
    kBreakSpaces,
    // CSS Text exposes white-space-collapse and text-wrap-mode separately.
    // These two combinations have no legacy white-space keyword spelling but
    // remain valid computed values.
    kPreserveBreaksNowrap,
    kBreakSpacesNowrap,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextAlign {
    kStart,
    kEnd,
    kLeft,
    kRight,
    kCenter,
    kJustify,
    kMatchParent,
    kWebkitLeft,
    kWebkitRight,
    kWebkitCenter,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextAlignLast {
    kAuto,
    kStart,
    kEnd,
    kLeft,
    kRight,
    kCenter,
    kJustify,
    kMatchParent,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerticalAlign {
    kBaseline,
    kMiddle,
    kSub,
    kSuper,
    kTextTop,
    kTextBottom,
    kTop,
    kBottom,
    kBaselineMiddle,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverflowWrap {
    kNormal,
    kBreakWord,
    kAnywhere,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WordBreak {
    kNormal,
    kBreakAll,
    kKeepAll,
    kAutoPhrase,
    kBreakWord,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineBreak {
    kAuto,
    kLoose,
    kNormal,
    kStrict,
    kAnywhere,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hyphens {
    kNone,
    kManual,
    kAuto,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextOrientation {
    kMixed,
    kUpright,
    kSideways,
}
pub use font_engine::description::FontSmoothing;
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextCombine {
    kNone,
    kAll,
}

// cpp: layoutng/internal/layout_input.h:182-204
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MathStyle {
    kNormal,
    kCompact,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MathShift {
    kNormal,
    kCompact,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RubyPosition {
    kOver,
    kUnder,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RubyAlign {
    kCenter,
    kStart,
    kSpaceBetween,
    kSpaceAround,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RubyOverhang {
    kNone,
    kAuto,
    kSpaces,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextWrapMode {
    kFromWhiteSpace,
    kWrap,
    kNowrap,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextWrapStyle {
    kAuto,
    kPretty,
    kBalance,
    kStable,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SvgLengthAdjust {
    kUnknown,
    kSpacing,
    kSpacingAndGlyphs,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnicodeBidi {
    kNormal,
    kEmbed,
    kOverride,
    kIsolate,
    kIsolateOverride,
    kPlaintext,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BreakRule {
    kAuto,
    kAvoid,
    kAlways,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColumnWrap {
    kAuto,
    kNowrap,
    kWrap,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InitialLetterSink {
    kOmitted,
    kInteger,
    kDrop,
    kRaise,
}

// cpp: layoutng/internal/layout_input.h:205-211
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InitialLetter {
    pub size: f64,
    pub sink_type: InitialLetterSink,
    pub sink: u32,
}
impl Default for InitialLetter {
    fn default() -> Self {
        Self {
            size: 0.0,
            sink_type: InitialLetterSink::kOmitted,
            sink: 0,
        }
    }
}

// cpp: layoutng/internal/layout_input.h:212-247
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShapeReferenceBox {
    kMarginBox,
    kBorderBox,
    kPaddingBox,
    kContentBox,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShapeCoordinate {
    pub pixels: f64,
    pub percentage: f64,
    /// Retains min/max/clamp and other computed length expressions which
    /// cannot be represented by a single pixels-plus-percentage pair.
    pub calculation: Option<std::sync::Arc<foundation::CalculationValue>>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShapePoint {
    pub x: ShapeCoordinate,
    pub y: ShapeCoordinate,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShapeOutsideKind {
    kCompiledPath,
    kReferenceBox,
    kPolygon,
    kCircle,
    kEllipse,
    kInset,
    kImage,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShapeRadiusKind {
    kLengthPercentage,
    kClosestSide,
    kFarthestSide,
    kClosestCorner,
    kFarthestCorner,
}
#[derive(Clone, Debug, PartialEq)]
pub struct ShapeRadius {
    pub kind: ShapeRadiusKind,
    pub value: ShapeCoordinate,
}
impl Default for ShapeRadius {
    fn default() -> Self {
        Self {
            kind: ShapeRadiusKind::kClosestSide,
            value: ShapeCoordinate::default(),
        }
    }
}

// cpp: layoutng/internal/layout_input.h:249-266
#[derive(Clone, Debug, PartialEq)]
pub struct ShapeOutsideGeometry {
    pub kind: ShapeOutsideKind,
    pub reference_box: ShapeReferenceBox,
    pub contour: Vec<ShapePoint>,
    pub center: ShapePoint,
    pub radius_x: ShapeRadius,
    pub radius_y: ShapeRadius,
    pub insets: [ShapeCoordinate; 4],
    pub corner_radii: [ShapePoint; 4],
    pub resource_id: u64,
}
impl Default for ShapeOutsideGeometry {
    fn default() -> Self {
        Self {
            kind: ShapeOutsideKind::kReferenceBox,
            reference_box: ShapeReferenceBox::kMarginBox,
            contour: Vec::new(),
            center: ShapePoint {
                x: ShapeCoordinate {
                    pixels: 0.0,
                    percentage: 50.0,
                    calculation: None,
                },
                y: ShapeCoordinate {
                    pixels: 0.0,
                    percentage: 50.0,
                    calculation: None,
                },
            },
            radius_x: ShapeRadius::default(),
            radius_y: ShapeRadius::default(),
            insets: std::array::from_fn(|_| ShapeCoordinate::default()),
            corner_radii: std::array::from_fn(|_| ShapePoint::default()),
            resource_id: 0,
        }
    }
}

// cpp: layoutng/internal/layout_input.h:267-300
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClearSide {
    kNone,
    kLeft,
    kRight,
    kInlineStart,
    kInlineEnd,
    kBoth,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptionSide {
    kTop,
    kBottom,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmptyCells {
    kHide,
    kShow,
}
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MarginTrim(pub u8);
impl MarginTrim {
    pub const kNone: Self = Self(0);
    pub const kBlockStart: Self = Self(1 << 0);
    pub const kBlockEnd: Self = Self(1 << 1);
    pub const kBlock: Self = Self(3);
}
impl std::ops::BitOr for MarginTrim {
    type Output = Self;
    fn bitor(self, right: Self) -> Self {
        Self(self.0 | right.0)
    }
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoxDecorationBreak {
    kSlice,
    kClone,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Overflow {
    kVisible,
    kHidden,
    kScroll,
    kAuto,
    kClip,
}
pub use paint_input_types::layout_input::OverscrollBehavior;
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverflowClipReferenceBox {
    kBorderBox,
    kPaddingBox,
    kContentBox,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverflowClipMargin {
    pub reference_box: OverflowClipReferenceBox,
    pub margin: f64,
}
impl Default for OverflowClipMargin {
    fn default() -> Self {
        Self {
            reference_box: OverflowClipReferenceBox::kPaddingBox,
            margin: 0.0,
        }
    }
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollbarWidth {
    kAuto,
    kThin,
    kNone,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollbarGutter {
    kAuto,
    kStable,
    kStableBothEdges,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldSizing {
    kFixed,
    kContent,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoxSizing {
    kContentBox,
    kBorderBox,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListStyleType {
    kDisc,
    kCircle,
    kSquare,
    kDecimal,
    kLowerAlpha,
    kNone,
}

// cpp: layoutng/internal/layout_input.h:301-303
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListStylePosition {
    kOutside,
    kInside,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompatibilityMode {
    kStandards,
    kLimitedQuirks,
    kQuirks,
}
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocumentRole {
    kNone,
    kDocumentElement,
    kBody,
    kDocumentElementAndBody,
}

// Immutable StyleImage projection used by the anonymous replaced child of a
/// normal `::marker`.  The dimensions are unzoomed CSS pixels: StyleImage
/// applies image-set density and effective zoom first, and the layout boundary
/// removes that zoom so LayoutReplaced can apply it exactly once.
#[derive(Clone, Debug, PartialEq)]
pub struct ListMarkerImage {
    pub resource_id: u64,
    pub shader: Option<std::sync::Arc<super::paint_input::PaintShader>>,
    pub natural_width: f64,
    pub natural_height: f64,
    pub resolution_scale: f64,
    /// Image::IsOpaque from the loaded StyleImage resource. Generated shaders
    /// remain false because LayoutImage requires a loaded CachedImage.
    pub known_to_be_opaque: bool,
}
// cpp: layoutng/internal/layout_input.h:620-621
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MathTokenKind {
    kIdentifier,
    kNumber,
    kText,
    kString,
}

// cpp: layoutng/internal/layout_input.h:623-633
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameDimensionType {
    kRelative,
    kPercentage,
    kAbsolute,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameDimension {
    pub value: f64,
    pub r#type: FrameDimensionType,
}
impl Default for FrameDimension {
    fn default() -> Self {
        Self {
            value: 0.0,
            r#type: FrameDimensionType::kRelative,
        }
    }
}
impl FrameDimension {
    pub fn from_weight(weight: f64) -> Self {
        Self {
            value: weight,
            ..Self::default()
        }
    }
    pub fn new(value: f64, dimension_type: FrameDimensionType) -> Self {
        Self {
            value,
            r#type: dimension_type,
        }
    }
}

// cpp: layoutng/internal/layout_input.h:655-732
// ObjectFit, PaintShadow, text decoration, path, SVG shape and viewBox values
// are plain paint values owned by `paint_input_types`.
pub use paint_input_types::layout_input::{
    ObjectFit, PaintClipPathChild, PaintPathCommand, PaintPathVerb, PaintShadow,
    SvgImagePaintData, SvgShapeData, SvgShapeGeometry, SvgViewBoxData, TextDecorationPaint,
    TextDecorationStyle,
};

// cpp: core/svg/svg_viewport_container_element.cc (Chromium
// 6c1d401fcca5e1b0030563a90c2f2bba168e0c15). Nested SVG viewport geometry is
// SVGLength input, independent of the CSS replaced sizing used by an SVG root.
// The supported literal subset is user units, CSS absolute lengths normalized
// to user units, and percentages. Relative units and expressions must reach an
// explicit unsupported-layout path rather than losing their units in DOM.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SvgViewportLength {
    kUserUnits(f64),
    kPercentage(f64),
    kUnsupported,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SvgViewportData {
    pub x: SvgViewportLength,
    pub y: SvgViewportLength,
    pub width: SvgViewportLength,
    pub height: SvgViewportLength,
}

impl Default for SvgViewportData {
    fn default() -> Self {
        Self {
            x: SvgViewportLength::kUserUnits(0.0),
            y: SvgViewportLength::kUserUnits(0.0),
            width: SvgViewportLength::kPercentage(100.0),
            height: SvgViewportLength::kPercentage(100.0),
        }
    }
}

// cpp: layoutng/internal/layout_input.h:756-767
pub use foundation::{
    LayoutOverscrollType as OverscrollType, LayoutViewportGeometry as ViewportGeometry,
};

// cpp: layoutng/internal/layout_input.h:769-778
// DOM-owned node facts (DisplayLockContext, HTMLVideoElement, media UA
// children) are declared with their producer in `dom_node`; LayoutObject
// reads them from its node as Blink does.
pub use dom_node::node_layout_facts::{ContentLockState, MediaChildKind, VideoLayoutState};

// The borrowed DOM node (Blink's `Node&` from LayoutObject::GetNode) and
// the SVG element values the layout_algo_* packages read from it; they
// name no DOM package themselves.
pub use dom_node::live_node::LiveNode;
// Blink's `Node*` / `Member<Node>` identity, as the layout_algo_* packages
// store it in their containers (reading-flow nodes, anchor keys).
pub use dom_node::Node as DOMNode;
pub use dom_node::persistent_document::{DOMAutofillState, DOMInputType, SVGUseInstanceStatus};
pub use dom_node::svg_element_layout::{
    SVGMarkerOrientValue, SVGNaturalSizing, SVGTextPathGeometry, SVGViewportLengthValue,
};

// cpp: layoutng/internal/layout_input.h:780-789
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextFieldSizing {
    pub preferred_size: i32,
    pub includes_decoration: bool,
}
impl Default for TextFieldSizing {
    fn default() -> Self {
        Self {
            preferred_size: 20,
            includes_decoration: false,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextAreaSizing {
    pub columns: u32,
    pub rows: u32,
}
impl Default for TextAreaSizing {
    fn default() -> Self {
        Self {
            columns: 20,
            rows: 2,
        }
    }
}
// cpp: layoutng/internal/layout_input.h:791-942
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SvgTextPathData {
    pub points: Vec<Offset>,
    pub start_offset: f64,
    pub reverse_direction: bool,
}
// SVGUseElement's semantic input, independent of DOM objects and Paint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SvgUseData {
    Local,
    UnsupportedReference,
    UnsupportedViewport,
    UnsupportedSwitch,
    UnbuiltInstance,
}

/// HTMLAreaElement's parsed shape. The focused-area relation is resolved by
/// DOM, while LayoutImage supplies the container geometry and effective zoom.
/// Source: core/html/html_area_element.cc:52-84,111-191.
pub use foundation::native_path::ImageMapAreaShape;

/// Immutable focused image-map input published on the associated HTML image.
/// Paint must not traverse DOM or reconstruct the map/image relation.
#[derive(Clone, Debug, PartialEq)]
pub struct FocusedImageMapArea {
    pub shape: ImageMapAreaShape,
    pub coordinates: Vec<f64>,
    pub has_outline: bool,
    pub outline_style_is_auto: bool,
    pub outline_color: Color,
    /// FocusRingStrokeWidth consumes the focused area's computed zoom, while
    /// HTMLAreaElement::GetPath consumes the LayoutImage container zoom.
    pub effective_zoom: f32,
}

// platform/graphics/paint/tracked_element_data.h values: plain paint values
// owned by `paint_input_types`, so the DOM element that stores them names
// them without depending on Layout.
pub use paint_input_types::layout_input::{
    TrackedElementFrameToken, TrackedElementRelativeRect, TrackedElementSubRect,
    TrackedElementSubRectType,
};

/// Source LayoutIFrame/LayoutEmbeddedObject most-derived identities. They
/// share the retained LayoutReplaced representation at this package boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmbeddedContentKind {
    Frame,
    Object,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SvgMarkerOrient {
    Angle(f32),
    Auto,
    AutoStartReverse,
}
#[derive(Clone, Debug, PartialEq)]
pub struct SvgMarkerData {
    pub lengths: std::sync::Arc<layout_style::css::svg_length_value::SVGMarkerLengthValues>,
    pub container_sizes: Option<layout_style::css::css_to_length_conversion_data::ContainerSizes>,
    pub stroke_width_units: bool,
    pub orient: SvgMarkerOrient,
}
/// Main-frame view facts consumed by LayoutMedia::ComputePanelWidth. The
/// current frame's scrollbar modes are queried on its resident LayoutView.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaPanelMainFrame {
    Remote,
    NoLocalView,
    CurrentLocalFrame,
    OtherLocalFrame {
        horizontal_scrollbar_mode: super::scrollbar_mode::mojom::blink::ScrollbarMode,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MediaPanelPageFacts {
    pub main_frame: MediaPanelMainFrame,
    /// VisualViewport::VisibleWidth (layout pixels, excluding scrollbars).
    /// This must come from the original viewport owner, never layout width.
    pub visual_viewport_visible_width: Option<foundation::LayoutUnit>,
}

mod layout_invalidation_computed_style_equivalence;
pub(crate) use layout_invalidation_computed_style_equivalence::{
    AttachedStyleLayoutEquivalent,
};

/// Document/resource objects associated with a canonical ComputedStyle.
/// Chromium keeps these as client edges outside ComputedStyle; Layout retains
/// only the small handles it needs after the synchronous DOM attachment call.
#[derive(Clone, Default, PartialEq)]
pub struct StyleResourceData {
    pub image_resource_id: Option<u64>,
    pub replaced_image_shader: Option<std::sync::Arc<super::paint_input::PaintShader>>,
}

impl Default for NodeKind {
    fn default() -> Self {
        Self::kBox
    }
}

// Catalog types are owned by the platform-neutral font engine.
pub use font_engine::description::{FontFace, FontUnicodeRange};
pub use font_engine::description::{FontFallbackRole, FontVariation};

// cpp: layoutng/internal/layout_input.h:1054-1064
pub use image_resource::PaintImage;

// cpp: layoutng/internal/layout_input.h:1066-1088
// The platform hyphenation and phrase-break embedder services belong to
// platform/text (`text_break`), which consumes them; the layout input only
// carries them. No host implementation is wired yet.
pub use text_break::hyphenation::HyphenationProvider;
pub use text_break::phrase_break_services::PhraseBreakProvider;

/// Explicit viewport for the isolated SVG document image's root. Ordinary
/// inline SVG roots never receive this SVGImage::SetContainerSize input.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DocumentImageContainer {
    pub root_node_id: u64,
    pub size: Size,
    pub scale: [f32; 2],
}

/// LocalFrameView::SetBaseBackgroundColor / SetBaseBackgroundColorOverride
/// Transparent facts (core/frame/local_frame_view.cc): the backdrop the
/// painters read from the frame view (`LayoutMutation::SetBaseBackgroundColor`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BaseBackgroundFacts {
    pub color: foundation::PaintColor,
    pub paints_opaque: bool,
    pub clear: bool,
}

/// HTML printing modes used by Blink core/layout/pagination_utils.cc:29-37.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrintScalingOption {
    kSourceSize,
    kCenterShrinkToFitPaper,
}

/// Printed frame inputs in physical CSS pixels. Blink public/web/web_print_params.h.
/// With multiple pages on one sheet, the output backend protects the paper edges.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PrintParams {
    pub default_page_size: Size,
    pub printable_area: gfx::RectF,
    pub print_scaling_option: PrintScalingOption,
    pub pages_per_sheet: u32,
}

impl PrintParams {
    /// Source-sized output with no unprintable edges.
    pub fn new(default_page_size: Size) -> Self {
        Self {
            default_page_size,
            printable_area: gfx::RectF::new(
                gfx::PointF::default(),
                gfx::SizeF::new(default_page_size.width as f32, default_page_size.height as f32),
            ),
            print_scaling_option: PrintScalingOption::kSourceSize,
            pages_per_sheet: 1,
        }
    }
}

// cpp: layoutng/internal/layout_input.h:1114-1145
/// Layout's own copy of the frame facts its LayoutObjects read through
/// GetDocument() / GetFrameView() / GetFrame()->GetPage() in Blink: the
/// LocalFrameView's layout size and base background
/// (core/frame/local_frame_view.h `layout_size_`, `base_background_color_`),
/// the Document's compatibility mode and fullscreen element
/// (core/dom/document.h `compatibility_mode_`, Fullscreen), the Page's
/// device scale and Settings (one shared [`FrameEnvironment`]), the
/// SVGImage container size, and the FontCache, image and canvas catalogs.
///
/// It is not a host-assembled input bag: the engine owns it and each field
/// is written through its typed frame update. `SetLayoutSize` and
/// `SetPrintParams` supply the frame's geometry directly. Other inputs use
/// `LayoutMutation` (`SetFrameEnvironment`, `CompatibilityModeChanged`,
/// `FullscreenElementChanged`, `ImagesChanged`, `CanvasesChanged`,
/// `SetBaseBackgroundColor`, `FontCatalogChanged`,
/// `SetDocumentImageContainer`, `SetRootBackgroundBehavior`), which
/// invalidates exactly the clients of that field. Nothing outside
/// `crates/layout` names it.
#[derive(Clone)]
pub struct FrameLayoutState {
    /// Retained across layout updates, independent of frame geometry.
    pub(crate) object_tree_allocator: memory_allocator::MemoryAllocator,
    pub(crate) fragment_paint_allocator: memory_allocator::MemoryAllocator,
    /// The local root LocalFrameView's base background, once the embedder
    /// set it; None keeps the opaque white default.
    pub base_background: Option<BaseBackgroundFacts>,
    pub available_size: Size,
    /// Sheet and printer geometry for the printed frame, if paginated.
    pub print_params: Option<PrintParams>,
    pub compatibility_mode: CompatibilityMode,
    pub printing: bool,
    /// ViewPainter::ShouldApplyRootBackgroundBehavior. HTML and XHTML
    /// documents transfer the selected root/body background to LayoutView;
    /// isolated SVG/XML documents paint their root element locally.
    pub should_apply_root_background_behavior: bool,
    /// Settings::GetShouldPrintBackgrounds(). Print-economy foreground and
    /// background rewriting must consume the same host preference.
    pub should_print_backgrounds: bool,
    pub vertical_scroll_enforced: bool,
    /// Fullscreen::FullscreenElementFrom(document) exists and is not the
    /// document element. PaintLayerScrollableArea::UserInputScrollable uses
    /// this document-owned fact to disable LayoutView user scrolling.
    pub fullscreen_element_blocks_layout_view_scroll: bool,
    pub scrollbar_theme: Option<ScrollbarThemeMetrics>,
    pub minimum_font_physical_size: Option<f32>,
    pub device_pixel_ratio: f64,
    /// Immutable host preference for SVG embedding, forwarded to Paint.
    /// Uses ContainerKey encoding: 0 is light, 1 is dark.
    pub preferred_color_scheme: u8,
    /// Immutable host accessibility preference consumed by CSS media queries
    /// and Window.matchMedia before the document's first script runs.
    pub prefers_reduced_motion: bool,
    pub document_image_container: Option<DocumentImageContainer>,
    /// Page/layout zoom in Blink's layout coordinate space. This is distinct
    /// from the host device scale factor even when both happen to be 2.
    pub layout_zoom_factor: f64,
    pub canvas_draw_element_enabled: bool,
    /// Source: platform/runtime_enabled_features.json5:4756-4759.
    pub prefer_non_composited_scrolling_enabled: bool,
    pub viewport: Option<ViewportGeometry>,
    pub media_panel_page: Option<MediaPanelPageFacts>,
    pub control_theme: ControlThemeMetrics,
    pub theme: style_values::RendererTheme,
    pub raster_inducing_scroll: bool,
    pub hyphenation: Option<std::sync::Arc<dyn HyphenationProvider>>,
    pub phrase_break: Option<std::sync::Arc<dyn PhraseBreakProvider>>,
    pub font_components: font_engine::embedder::FontComponents,
    /// Pure font-discovery outbox; the embedding drains it between passes.
    pub font_queries: Option<font_engine::system::FontQueryCollector>,
    /// Retained document-agnostic font computation service assembled by Page.
    /// Standalone callers may omit it and use the catalog compatibility path.
    pub font_engine: Option<font_engine::FontEngineHandle>,
    /// Shared immutable font resources. Clones retain the same snapshot;
    /// mutation creates a new catalog generation through copy-on-write.
    pub fonts: font_engine::description::FontFaceCatalog,
    /// Shared with each published PaintResources by reference count.
    pub images: std::sync::Arc<[PaintImage]>,
    /// Immutable front-buffer snapshots supplied by the Canvas package for
    /// this lifecycle. Layout carries identity/geometry; Paint consumes bytes.
    pub canvases: std::sync::Arc<[paint_input_types::paint_resources::CanvasPaintResource]>,
}
impl Default for FrameLayoutState {
    fn default() -> Self {
        Self::new(Default::default())
    }
}

impl FrameLayoutState {
    pub fn new(font_components: font_engine::embedder::FontComponents) -> Self {
        Self {
            object_tree_allocator: Default::default(),
            fragment_paint_allocator: Default::default(),
            base_background: None,
            available_size: Size::default(),
            print_params: None,
            compatibility_mode: CompatibilityMode::kStandards,
            printing: false,
            should_apply_root_background_behavior: true,
            should_print_backgrounds: false,
            vertical_scroll_enforced: false,
            fullscreen_element_blocks_layout_view_scroll: false,
            scrollbar_theme: None,
            minimum_font_physical_size: None,
            device_pixel_ratio: 1.0,
            preferred_color_scheme: 0,
            prefers_reduced_motion: false,
            document_image_container: None,
            layout_zoom_factor: 1.0,
            canvas_draw_element_enabled: false,
            prefer_non_composited_scrolling_enabled: false,
            viewport: None,
            media_panel_page: None,
            control_theme: ControlThemeMetrics::default(),
            theme: Default::default(),
            raster_inducing_scroll: false,
            hyphenation: None,
            phrase_break: None,
            font_components,
            font_engine: None,
            font_queries: None,
            fonts: font_engine::description::FontFaceCatalog::default(),
            images: Default::default(),
            canvases: Default::default(),
        }
    }
}

#[allow(non_snake_case)]
impl FrameLayoutState {
    /// Whether `environment` carries exactly the values (and service
    /// identities) this state already reads, so installing it changes no
    /// layout input. Provider identity is part of the comparison: replacing
    /// a service is a real input change even when its answer matches.
    pub fn MatchesFrameEnvironment(&self, environment: &FrameEnvironment) -> bool {
        fn same_arc<T: ?Sized>(
            a: &Option<std::sync::Arc<T>>,
            b: &Option<std::sync::Arc<T>>,
        ) -> bool {
            match (a, b) {
                (Some(a), Some(b)) => std::sync::Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
        }
        let same_font_engine = match (&self.font_engine, &environment.font_engine) {
            (Some(current), Some(next)) => current.ptr_eq(next),
            (None, None) => true,
            _ => false,
        };
        self.device_pixel_ratio == environment.device_pixel_ratio
            && self.layout_zoom_factor == environment.layout_zoom_factor
            && self.preferred_color_scheme == environment.preferred_color_scheme
            && self.prefers_reduced_motion == environment.prefers_reduced_motion
            && self.printing == environment.printing
            && self.should_print_backgrounds == environment.should_print_backgrounds
            && self.vertical_scroll_enforced == environment.vertical_scroll_enforced
            && self.scrollbar_theme == environment.scrollbar_theme
            && self.control_theme == environment.control_theme
            && self.theme == environment.theme
            && self.raster_inducing_scroll == environment.raster_inducing_scroll
            && self.minimum_font_physical_size == environment.minimum_font_physical_size
            && self.canvas_draw_element_enabled == environment.canvas_draw_element_enabled
            && self.prefer_non_composited_scrolling_enabled
                == environment.prefer_non_composited_scrolling_enabled
            && same_arc(&self.hyphenation, &environment.hyphenation)
            && same_arc(&self.phrase_break, &environment.phrase_break)
            && self.font_components.ptr_eq(&environment.font_components)
            && self.font_queries == environment.font_queries
            && same_font_engine
    }

    /// Write the page-level environment `environment` carries into this
    /// state in place (the `LayoutMutation::SetFrameEnvironment` door).
    pub fn ApplyFrameEnvironment(&mut self, environment: &FrameEnvironment) {
        self.device_pixel_ratio = environment.device_pixel_ratio;
        self.layout_zoom_factor = environment.layout_zoom_factor;
        self.preferred_color_scheme = environment.preferred_color_scheme;
        self.prefers_reduced_motion = environment.prefers_reduced_motion;
        self.printing = environment.printing;
        self.should_print_backgrounds = environment.should_print_backgrounds;
        self.vertical_scroll_enforced = environment.vertical_scroll_enforced;
        self.scrollbar_theme = environment.scrollbar_theme.clone();
        self.control_theme = environment.control_theme.clone();
        self.theme = environment.theme;
        self.raster_inducing_scroll = environment.raster_inducing_scroll;
        self.minimum_font_physical_size = environment.minimum_font_physical_size;
        self.canvas_draw_element_enabled = environment.canvas_draw_element_enabled;
        self.prefer_non_composited_scrolling_enabled =
            environment.prefer_non_composited_scrolling_enabled;
        self.hyphenation = environment.hyphenation.clone();
        self.phrase_break = environment.phrase_break.clone();
        self.font_components = environment.font_components.clone();
        self.font_queries = environment.font_queries.clone();
        self.font_engine = environment.font_engine.clone();
    }
}

/// The page-level environment every LocalFrameView's Layout reads, written
/// once at its Blink writer and shared by every frame of the Page through one
/// `Arc` (`LayoutMutation::SetFrameEnvironment`):
/// - ChromeClient ScreenInfo: the device scale factor
///   (Page::SetDeviceScaleFactor, core/page/page.cc) and the page zoom
///   (WebViewImpl::SetZoomLevel -> LocalFrame::SetLayoutZoomFactor);
/// - Settings and WebViewImpl renderer preferences: preferred color scheme,
///   reduced motion, printing and print backgrounds, minimum font size,
///   scrollbar and control theme (Page::GetSettings, settings.json5; the
///   theme parts are WebThemeEngine / LayoutTheme facts);
/// - RuntimeEnabledFeatures read by Layout (CanvasDrawElement,
///   PreferNonCompositedScrolling);
/// - the platform/text services (hyphenation, phrase break) and the
///   FontCache handles (FontCache::Get with its platform backend factory and
///   the system-font query outbox).
///
/// Viewport size, document compatibility mode, fullscreen, image and canvas
/// catalogs are per-frame facts with their own doors.
#[derive(Clone)]
pub struct FrameEnvironment {
    /// cc/input/scroll_utils.h:23-27, inherited from the owning widget.
    pub page_overlap_limit: Option<u32>,
    pub device_pixel_ratio: f64,
    pub layout_zoom_factor: f64,
    /// ContainerKey encoding: 0 is light, 1 is dark.
    pub preferred_color_scheme: u8,
    pub prefers_reduced_motion: bool,
    pub printing: bool,
    pub should_print_backgrounds: bool,
    pub vertical_scroll_enforced: bool,
    pub scrollbar_theme: Option<ScrollbarThemeMetrics>,
    pub control_theme: ControlThemeMetrics,
    pub screen_info: Option<display_values::ScreenInfo>,
    pub theme: style_values::RendererTheme,
    pub raster_inducing_scroll: bool,
    pub minimum_font_physical_size: Option<f32>,
    pub canvas_draw_element_enabled: bool,
    pub prefer_non_composited_scrolling_enabled: bool,
    pub hyphenation: Option<std::sync::Arc<dyn HyphenationProvider>>,
    pub phrase_break: Option<std::sync::Arc<dyn PhraseBreakProvider>>,
    pub font_components: font_engine::embedder::FontComponents,
    pub font_queries: Option<font_engine::system::FontQueryCollector>,
    pub font_engine: Option<font_engine::FontEngineHandle>,
    /// The platform's native system colors the Page's ColorProvider maps
    /// onto the CSS system colors (ui/color/win/
    /// css_system_color_mixer_win.cc:14-35); None where Chromium has no
    /// native mapping. Style reads them through the frame's media facts
    /// (LayoutTheme::SystemColorFromColorProvider); Layout does not.
    pub native_system_colors: Option<style_values::NativeSystemColors>,
}

impl Default for FrameEnvironment {
    /// A Page with default Settings and no platform services: device scale
    /// and zoom 1, light color scheme, no scrollbar theme, no FontCache.
    fn default() -> Self {
        Self::new(Default::default())
    }
}

impl FrameEnvironment {
    pub fn new(font_components: font_engine::embedder::FontComponents) -> Self {
        Self {
            page_overlap_limit: None,
            device_pixel_ratio: 1.0,
            layout_zoom_factor: 1.0,
            preferred_color_scheme: 0,
            prefers_reduced_motion: false,
            printing: false,
            should_print_backgrounds: false,
            vertical_scroll_enforced: false,
            scrollbar_theme: None,
            control_theme: ControlThemeMetrics::default(),
            screen_info: None,
            theme: Default::default(),
            raster_inducing_scroll: false,
            minimum_font_physical_size: None,
            canvas_draw_element_enabled: false,
            prefer_non_composited_scrolling_enabled: false,
            hyphenation: None,
            phrase_break: None,
            font_components,
            font_queries: None,
            font_engine: None,
            native_system_colors: None,
        }
    }
}

#[allow(non_snake_case)]
impl FrameEnvironment {
    /// Builder for an embedder without a Page-wide FontCache (isolated
    /// documents, fixtures): FontCache::Get over `faces`, with this
    /// environment's backend factory, metric scale (device scale over layout
    /// zoom) and system-font query outbox, exactly as Layout's standalone
    /// font resolver builds it. Call it after the scale fields are set.
    /// Layout reads the catalog from the handle (`SetFrameEnvironment`,
    /// `FontCatalogChanged`); nobody copies faces into Layout.
    pub fn WithFontFaces(mut self, faces: &[FontFace]) -> Self {
        let metric_scale =
            self.device_pixel_ratio / self.layout_zoom_factor.max(f64::MIN_POSITIVE);
        let mut engine = font_engine::FontEngine::FromFacesWithDeviceScaleFactor(
            faces,
            self.font_components.clone(),
            metric_scale as f32,
        );
        engine
            .Apply(font_engine::mutation::FontMutation::BindQueryCollector(
                self.font_queries.clone(),
            ))
            .expect("binding the query collector cannot fail");
        self.font_engine = Some(font_engine::FontEngineHandle::new(engine));
        self
    }
}

#[cfg(test)]
mod shared_image_pixels_tests {
    use super::{FrameLayoutState, PaintImage};
    use std::sync::Arc;

    #[test]
    fn catalog_clones_share_admitted_pixels_and_keep_them_alive() {
        let bytes = vec![1, 2, 3, 255];
        let decoded_pointer = bytes.as_ptr();
        let image = PaintImage {
            id: 1,
            width: 1,
            height: 1,
            content: image_resource::PaintImageContent::bitmap(bytes),
            ..Default::default()
        };
        let image_pixels = image.BitmapPixels().unwrap();
        assert_eq!(
            decoded_pointer,
            image_pixels.as_ptr(),
            "admission moves the decoded allocation"
        );
        let mut original = FrameLayoutState::default();
        original.images = Arc::from(vec![image]);
        let clone = original.clone();
        let paint_catalog = original.images.clone();
        assert!(Arc::ptr_eq(
            original.images[0].BitmapPixels().unwrap(),
            clone.images[0].BitmapPixels().unwrap()
        ));
        assert!(Arc::ptr_eq(
            original.images[0].BitmapPixels().unwrap(),
            paint_catalog[0].BitmapPixels().unwrap()
        ));
        drop(original);
        drop(clone);
        assert_eq!(
            decoded_pointer,
            paint_catalog[0].BitmapPixels().unwrap().as_ptr()
        );
        assert_eq!(
            paint_catalog[0].BitmapPixels().unwrap().as_slice(),
            &[1, 2, 3, 255]
        );
    }
}
