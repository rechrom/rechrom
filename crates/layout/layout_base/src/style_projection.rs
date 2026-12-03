// Canonical ComputedStyle access: the borrowed layout input over the live
// ComputedStyle, resource bindings and the style facts fragments read.
// There is no full ComputedStyle conversion.

#![allow(non_snake_case)]

use crate::internal::layout_input::{
    ComputedStyle as LayoutComputedStyle, ExtendedStyle, ShapeCoordinate, ShapeOutsideGeometry,
    ShapeOutsideKind, ShapePoint, ShapeRadius, ShapeRadiusKind, ShapeReferenceBox,
};
use crate::internal::paint_input::PaintStyleData;
use foundation::{EDisplay, Length};
use layout_style::style::{
    basic_shapes::{
        BasicShape, BasicShapeCircle, BasicShapeEllipse, BasicShapeInset, BasicShapePolygon,
        BasicShapeRadius, BasicShapeWithCenterAndRadii, RadiusType, ShapeType,
    },
    computed_style::ComputedStyle,
    computed_style_constants::ShapeBox,
    shape_value::ShapeValueType,
    style_fetched_image::FetchedImage,
};

/// Resource graph bindings resolved by the document after computed style.
/// These values have no canonical home in ComputedStyle; keeping them separate
/// prevents the package boundary from growing into a second general style.
#[derive(Clone, Copy)]
pub struct StyleResourceBindings<'a> {
    pub(crate) svg_filter_graphs:
        &'a std::sync::Arc<Vec<crate::internal::paint_input::SvgFilterGraph>>,
    pub(crate) svg_clip_resources: &'a crate::internal::paint_input::SvgClipResourceBinding,
    pub(crate) svg_mask_resource:
        &'a Option<std::sync::Arc<crate::internal::paint_input::SvgMaskGraph>>,
    pub(crate) svg_pattern_content_target: Option<u64>,
    pub(crate) svg_fill_server: &'a Option<crate::internal::paint_input::SvgPaintServer>,
    pub(crate) svg_stroke_server: &'a Option<crate::internal::paint_input::SvgPaintServer>,
    pub(crate) svg_markers: &'a [crate::internal::paint_input::SvgMarkerInstance],
    pub(crate) replaced_image_shader:
        &'a Option<std::sync::Arc<crate::internal::paint_input::PaintShader>>,
}

impl<'a> StyleResourceBindings<'a> {
    pub(crate) fn FromData(
        resources: &'a crate::internal::layout_input::StyleResourceData,
    ) -> Self {
        Self {
            svg_filter_graphs: &resources.svg_filter_graphs,
            svg_clip_resources: &resources.svg_clip_resources,
            svg_mask_resource: &resources.svg_mask_resource,
            svg_pattern_content_target: resources.svg_pattern_content_target,
            svg_fill_server: &resources.svg_fill_server,
            svg_stroke_server: &resources.svg_stroke_server,
            svg_markers: resources.svg_markers.as_ref(),
            replaced_image_shader: &resources.replaced_image_shader,
        }
    }

    pub fn FromParts(
        svg_filter_graphs: &'a std::sync::Arc<Vec<crate::internal::paint_input::SvgFilterGraph>>,
        svg_clip_resources: &'a crate::internal::paint_input::SvgClipResourceBinding,
        svg_mask_resource: &'a Option<std::sync::Arc<crate::internal::paint_input::SvgMaskGraph>>,
        svg_pattern_content_target: Option<u64>,
        svg_fill_server: &'a Option<crate::internal::paint_input::SvgPaintServer>,
        svg_stroke_server: &'a Option<crate::internal::paint_input::SvgPaintServer>,
        svg_markers: &'a [crate::internal::paint_input::SvgMarkerInstance],
        replaced_image_shader: &'a Option<
            std::sync::Arc<crate::internal::paint_input::PaintShader>,
        >,
    ) -> Self {
        Self {
            svg_filter_graphs,
            svg_clip_resources,
            svg_mask_resource,
            svg_pattern_content_target,
            svg_fill_server,
            svg_stroke_server,
            svg_markers,
            replaced_image_shader,
        }
    }

    pub(crate) fn ToData(
        &self,
        image_resource_id: Option<u64>,
    ) -> crate::internal::layout_input::StyleResourceData {
        crate::internal::layout_input::StyleResourceData {
            image_resource_id,
            svg_filter_graphs: std::sync::Arc::clone(self.svg_filter_graphs),
            svg_clip_resources: self.svg_clip_resources.clone(),
            svg_mask_resource: self.svg_mask_resource.clone(),
            svg_pattern_content_target: self.svg_pattern_content_target,
            svg_fill_server: self.svg_fill_server.clone(),
            svg_stroke_server: self.svg_stroke_server.clone(),
            svg_markers: self.svg_markers.to_vec().into(),
            replaced_image_shader: self.replaced_image_shader.clone(),
        }
    }

    /// Whether `data` already holds exactly these bindings, so `ToData` would
    /// rebuild an equal value. A paint-only restyle normally keeps every
    /// resource edge; comparing first avoids the copy and its allocation.
    pub(crate) fn MatchesData(&self, data: &crate::internal::layout_input::StyleResourceData) -> bool {
        (std::sync::Arc::ptr_eq(self.svg_filter_graphs, &data.svg_filter_graphs)
            || **self.svg_filter_graphs == *data.svg_filter_graphs)
            && *self.svg_clip_resources == data.svg_clip_resources
            && *self.svg_mask_resource == data.svg_mask_resource
            && self.svg_pattern_content_target == data.svg_pattern_content_target
            && *self.svg_fill_server == data.svg_fill_server
            && *self.svg_stroke_server == data.svg_stroke_server
            && self.svg_markers == &*data.svg_markers
            && *self.replaced_image_shader == data.replaced_image_shader
    }

    /// Whether `style` already carries exactly the values `ApplyTo` would
    /// write. Reads the envelope's projection through `Deref` only: writing
    /// through `PaintStyle`'s `DerefMut` copy-on-writes the whole shared
    /// PaintStyleData, which a paint-only restyle that keeps every resource
    /// edge (Chromium leaves its resource clients untouched) must not pay.
    pub(crate) fn MatchesApplied(&self, style: &LayoutComputedStyle) -> bool {
        let paint: &crate::internal::paint_input::PaintStyleData = &style.paint;
        (std::sync::Arc::ptr_eq(self.svg_filter_graphs, &paint.svg_filter_graphs)
            || **self.svg_filter_graphs == *paint.svg_filter_graphs)
            && *self.svg_clip_resources == style.svg_clip_resources
            && *self.svg_mask_resource == paint.svg_mask_resource
            && *self.svg_fill_server == paint.svg_fill_server
            && *self.svg_stroke_server == paint.svg_stroke_server
            && self.svg_markers == paint.svg_markers.as_slice()
            && *self.replaced_image_shader == paint.replaced_image_shader
    }

    pub(crate) fn ApplyTo(&self, style: &mut LayoutComputedStyle) {
        style.paint.svg_filter_graphs = std::sync::Arc::clone(self.svg_filter_graphs);
        style.svg_clip_resources = self.svg_clip_resources.clone();
        style.paint.svg_mask_resource = self.svg_mask_resource.clone();
        style.paint.svg_fill_server = self.svg_fill_server.clone();
        style.paint.svg_stroke_server = self.svg_stroke_server.clone();
        style.paint.svg_markers = self.svg_markers.to_vec();
        style.paint.replaced_image_shader = self.replaced_image_shader.clone();
    }

    /// Whether ApplyTo writes a projected paint value that differs from
    /// `PaintStyleData::default()`. Every resource graph field defaults to
    /// empty, so bindings without any graph leave a default projection
    /// unchanged.
    fn HasPaintBindings(&self) -> bool {
        !self.svg_filter_graphs.is_empty()
            || self.svg_mask_resource.is_some()
            || self.svg_fill_server.is_some()
            || self.svg_stroke_server.is_some()
            || !self.svg_markers.is_empty()
            || self.replaced_image_shader.is_some()
    }
}

// cpp: core/layout/layout_object.cc:2991-2995 (LayoutObject::SetStyle)
// cpp: core/layout/layout_object.h:3518-3522 (LayoutObject::SetStyleInternal)
// Blink's LayoutObject retains the StyleEngine's ComputedStyle pointer as is.
// This envelope only pairs that pointer with the document resource handles
// Chromium keeps as resource-client edges. `PaintStyle`'s DerefMut
// copy-on-writes the whole PaintStyleData, so writing values equal to the
// defaults (an element with no SVG resource graph and no image) would deep
// copy the shared default projection once per restyled node for no
// observable change. Keep the shared default instead.
pub(crate) fn BorrowComputedStyle(
    computed_style: &ComputedStyle,
    resources: &StyleResourceBindings<'_>,
    image_resource_id: Option<u64>,
) -> LayoutComputedStyle {
    let mut input = LayoutComputedStyle {
        style: computed_style,
        ..Default::default()
    };
    if resources.HasPaintBindings() {
        resources.ApplyTo(&mut input);
    } else {
        input.svg_clip_resources = resources.svg_clip_resources.clone();
    }
    if image_resource_id.is_some() {
        input.paint.image_resource_id = image_resource_id;
    }
    input
}

#[derive(Default)]
struct ProjectedLength {
    pixels: Option<f64>,
    percent: Option<f64>,
    calculation: Option<std::sync::Arc<foundation::CalculationValue>>,
    calculated: bool,
    auto: bool,
}

// cpp: foundation/blink_geometry/geometry/length.h:213-280
// cpp: foundation/blink_geometry/geometry/length.cc:138-157
fn ProjectLength(value: &Length) -> ProjectedLength {
    if value.IsAuto() {
        return ProjectedLength {
            auto: true,
            ..Default::default()
        };
    }
    if value.IsFixed() {
        return ProjectedLength {
            pixels: Some(value.Pixels() as f64),
            ..Default::default()
        };
    }
    if value.IsPercent() {
        return ProjectedLength {
            percent: Some(value.PercentValue() as f64),
            ..Default::default()
        };
    }
    if value.IsCalculated() {
        let calculation = value.GetCalculationValue();
        if !calculation.IsExpression() {
            let pair = calculation.GetPixelsAndPercent();
            return ProjectedLength {
                pixels: pair.has_explicit_pixels.then_some(pair.pixels as f64),
                percent: pair.has_explicit_percent.then_some(pair.percent as f64),
                calculated: true,
                auto: false,
                calculation: None,
            };
        }
        return ProjectedLength {
            calculated: true,
            calculation: Some(calculation),
            ..Default::default()
        };
    }
    ProjectedLength::default()
}

// Blink stores ordinary computed lengths in zoomed CSS pixels. Rechrom's
// renderer-neutral layout snapshot stores author-space CSS pixels and applies
// `effective_zoom` once at the Layout boundary (see `css_zoom::ZoomedStyle`).
// Undo the computed style storage zoom while projecting; percentages stay dimensionless.
fn ProjectUnzoomedLength(value: &Length, effective_zoom: f32) -> ProjectedLength {
    let mut projected = ProjectLength(value);
    if effective_zoom > 0.0 && effective_zoom != 1.0 {
        if let Some(pixels) = &mut projected.pixels {
            *pixels /= effective_zoom as f64;
        }
        if let Some(calculation) = &mut projected.calculation {
            *calculation = calculation.Zoom(1.0 / effective_zoom as f64);
        }
    }
    projected
}

fn ProjectShapeCoordinate(value: &Length) -> ShapeCoordinate {
    // Basic-shape computed lengths already include EffectiveZoom in Blink.
    // Unlike the author-space box geometry below, Layout consumes this shape
    // payload directly and therefore must not apply zoom a second time.
    let value = ProjectLength(value);
    ShapeCoordinate {
        pixels: value.pixels.unwrap_or(0.0),
        percentage: value.percent.unwrap_or(0.0),
        calculation: value.calculation,
    }
}

fn ProjectShapePoint(value: &foundation::LengthPoint) -> ShapePoint {
    ShapePoint {
        x: ProjectShapeCoordinate(value.X()),
        y: ProjectShapeCoordinate(value.Y()),
    }
}

fn ProjectShapeRadius(value: &BasicShapeRadius) -> ShapeRadius {
    ShapeRadius {
        kind: match value.GetType() {
            RadiusType::kValue => ShapeRadiusKind::kLengthPercentage,
            RadiusType::kClosestSide => ShapeRadiusKind::kClosestSide,
            RadiusType::kFarthestSide => ShapeRadiusKind::kFarthestSide,
            RadiusType::kClosestCorner => ShapeRadiusKind::kClosestCorner,
            RadiusType::kFarthestCorner => ShapeRadiusKind::kFarthestCorner,
        },
        value: ProjectShapeCoordinate(value.Value()),
    }
}

fn ProjectShapeReferenceBox(value: ShapeBox) -> ShapeReferenceBox {
    match value {
        ShapeBox::kMarginBox => ShapeReferenceBox::kMarginBox,
        ShapeBox::kBorderBox => ShapeReferenceBox::kBorderBox,
        ShapeBox::kPaddingBox => ShapeReferenceBox::kPaddingBox,
        ShapeBox::kContentBox => ShapeReferenceBox::kContentBox,
    }
}

/// Project the computed style ShapeValue into Layout's retained, renderer-neutral
/// exclusion input. The computed style value remains canonical; this is the minimal
/// package boundary needed by the translated float-shape algorithm.
// cpp: core/layout/shapes/shape_outside_info.cc:194-236
pub(crate) fn ProjectShapeOutside(computed_style: &ComputedStyle, ext: &mut ExtendedStyle) {
    // shape-margin is stored zoomed in ComputedStyle while ExtendedStyle is
    // author-space and css_zoom applies EffectiveZoom exactly once.
    let margin =
        ProjectUnzoomedLength(computed_style.ShapeMargin(), computed_style.EffectiveZoom());
    ext.shape_margin = ShapeCoordinate {
        pixels: margin.pixels.unwrap_or(0.0),
        percentage: margin.percent.unwrap_or(0.0),
        calculation: margin.calculation,
    };
    ext.shape_image_threshold = computed_style.ShapeImageThreshold() as f64;

    let Some(value) = (unsafe { computed_style.ShapeOutside().as_ref() }) else {
        ext.shape_outside = None;
        return;
    };
    let mut output = ShapeOutsideGeometry {
        reference_box: ProjectShapeReferenceBox(value.CssBox()),
        ..ShapeOutsideGeometry::default()
    };
    match value.GetType() {
        ShapeValueType::kBox => {}
        ShapeValueType::kImage => {
            // Pending/failed and generated images are not usable shape images
            // in Chromium's ShapeOutsideInfo::IsEnabledFor. Do not publish an
            // invalid resource id into Layout's immutable image lookup.
            let Some(image) = (unsafe { value.GetImage().as_ref() }).and_then(FetchedImage) else {
                ext.shape_outside = None;
                return;
            };
            if image.ResourceId() == 0 {
                ext.shape_outside = None;
                return;
            }
            output.kind = ShapeOutsideKind::kImage;
            output.resource_id = image.ResourceId();
        }
        ShapeValueType::kShape => {
            let shape = value.Shape();
            match shape.GetType() {
                ShapeType::kBasicShapePolygonType => {
                    let polygon =
                        unsafe { &*(shape as *const dyn BasicShape as *const BasicShapePolygon) };
                    output.kind = ShapeOutsideKind::kPolygon;
                    output.contour = polygon
                        .Values()
                        .as_slice()
                        .chunks_exact(2)
                        .map(|point| ShapePoint {
                            x: ProjectShapeCoordinate(&point[0]),
                            y: ProjectShapeCoordinate(&point[1]),
                        })
                        .collect();
                }
                ShapeType::kBasicShapeCircleType => {
                    let circle =
                        unsafe { &*(shape as *const dyn BasicShape as *const BasicShapeCircle) };
                    output.kind = ShapeOutsideKind::kCircle;
                    output.center = ProjectShapePoint(circle.Center());
                    output.radius_x = ProjectShapeRadius(circle.Radius());
                    output.radius_y = output.radius_x.clone();
                }
                ShapeType::kBasicShapeEllipseType => {
                    let ellipse =
                        unsafe { &*(shape as *const dyn BasicShape as *const BasicShapeEllipse) };
                    output.kind = ShapeOutsideKind::kEllipse;
                    output.center = ProjectShapePoint(ellipse.Center());
                    output.radius_x = ProjectShapeRadius(ellipse.RadiusX());
                    output.radius_y = ProjectShapeRadius(ellipse.RadiusY());
                }
                ShapeType::kBasicShapeInsetType => {
                    let inset =
                        unsafe { &*(shape as *const dyn BasicShape as *const BasicShapeInset) };
                    output.kind = ShapeOutsideKind::kInset;
                    output.insets = [
                        ProjectShapeCoordinate(inset.Top()),
                        ProjectShapeCoordinate(inset.Right()),
                        ProjectShapeCoordinate(inset.Bottom()),
                        ProjectShapeCoordinate(inset.Left()),
                    ];
                    output.corner_radii = [
                        ShapePoint {
                            x: ProjectShapeCoordinate(inset.TopLeftRadius().Width()),
                            y: ProjectShapeCoordinate(inset.TopLeftRadius().Height()),
                        },
                        ShapePoint {
                            x: ProjectShapeCoordinate(inset.TopRightRadius().Width()),
                            y: ProjectShapeCoordinate(inset.TopRightRadius().Height()),
                        },
                        ShapePoint {
                            x: ProjectShapeCoordinate(inset.BottomRightRadius().Width()),
                            y: ProjectShapeCoordinate(inset.BottomRightRadius().Height()),
                        },
                        ShapePoint {
                            x: ProjectShapeCoordinate(inset.BottomLeftRadius().Width()),
                            y: ProjectShapeCoordinate(inset.BottomLeftRadius().Height()),
                        },
                    ];
                }
                ShapeType::kStylePathType | ShapeType::kStyleShapeType => {
                    // The exclusion owner borrows this same compiled style
                    // after its reference box is known; no path copy/projection.
                    output.kind = ShapeOutsideKind::kCompiledPath;
                }
                ShapeType::kStyleRayType => {
                    unreachable!("ray() is excluded by shape-outside grammar")
                }
            }
        }
    }
    ext.shape_outside = Some(output);
}

pub fn ReadShapeOutside(computed_style: &ComputedStyle) -> Option<ShapeOutsideGeometry> {
    let mut derived = ExtendedStyle::default();
    ProjectShapeOutside(computed_style, &mut derived);
    derived.shape_outside
}

pub fn ProjectListMarkerImage(
    computed_style: &ComputedStyle,
) -> Option<crate::internal::layout_input::ListMarkerImage> {
    let image = unsafe { computed_style.ListStyleImage().Get().as_ref() }?;
    if image.ErrorOccurred() {
        return None;
    }
    let (resource_id, shader, resolution_scale) = if let Some(fetched) = FetchedImage(image) {
        if fetched.ResourceId() == 0 {
            // Until the resource supplies an intrinsic size and paint id, use
            // list-style-type. Resource invalidation rebuilds this projection.
            return None;
        }
        (fetched.ResourceId(), None, fetched.ResolutionScale())
    } else {
        let shader = crate::internal::boundary::paint_style_export::ExportGeneratedImageShader(
            computed_style,
            image,
        )?;
        (0, Some(shader), 1.0)
    };

    let zoom = computed_style.EffectiveZoom();
    if !zoom.is_finite() || zoom <= 0.0 {
        return None;
    }
    let side = unsafe { computed_style.GetFont().as_ref() }
        .and_then(|font| unsafe { font.PrimaryFont().as_ref() })
        .map_or_else(
            || computed_style.GetFontDescription().ComputedSize() / 2.0,
            |primary| {
                primary
                    .GetFontMetrics()
                    .FixedAscent(font_engine::FontBaseline::kAlphabeticBaseline)
                    .ToFloat()
                    / 2.0
            },
        );
    let default_size = foundation::gfx::SizeF::new(side, side);
    let respect_orientation = computed_style.ImageOrientation();
    let size = image.ImageSize(zoom, &default_size, respect_orientation);
    let natural_width = f64::from(size.width()) / f64::from(zoom);
    let natural_height = f64::from(size.height()) / f64::from(zoom);
    if !natural_width.is_finite()
        || !natural_height.is_finite()
        || natural_width <= 0.0
        || natural_height <= 0.0
    {
        return None;
    }
    Some(crate::internal::layout_input::ListMarkerImage {
        resource_id,
        shader,
        natural_width,
        natural_height,
        resolution_scale,
        known_to_be_opaque: resource_id != 0 && image.KnownToBeOpaque(computed_style),
    })
}

pub(crate) fn ReadListStyleType(
    computed_style: &ComputedStyle,
) -> crate::internal::layout_input::ListStyleType {
    use crate::internal::layout_input::ListStyleType;
    let value = computed_style.ListStyleType().Get();
    if value.is_null() {
        return ListStyleType::kNone;
    }
    let value = unsafe { &*value };
    if !value.IsCounterStyle() {
        return ListStyleType::kDisc;
    }
    match value.GetCounterStyleName().Utf8().as_str() {
        "none" => ListStyleType::kNone,
        "circle" => ListStyleType::kCircle,
        "square" => ListStyleType::kSquare,
        "decimal" => ListStyleType::kDecimal,
        "lower-alpha" | "lower-latin" => ListStyleType::kLowerAlpha,
        _ => ListStyleType::kDisc,
    }
}

#[derive(Clone, Copy)]
pub(crate) struct FragmentStyleFacts {
    pub margin: crate::internal::layout_input::Edges,
    pub border: crate::internal::layout_input::Edges,
    pub border_styles: [crate::internal::layout_input::BorderLineStyle; 4],
    pub padding: crate::internal::layout_input::Edges,
    pub display: crate::internal::layout_input::Display,
    pub position: crate::internal::layout_input::Position,
    pub floating: crate::internal::layout_input::FloatSide,
    pub writing_mode: crate::internal::layout_input::WritingMode,
    pub direction: crate::internal::layout_input::TextDirection,
    pub overflow_x: crate::internal::layout_input::Overflow,
    pub overflow_y: crate::internal::layout_input::Overflow,
}

pub(crate) fn ReadFragmentStyleFacts(style: &ComputedStyle) -> FragmentStyleFacts {
    let zoom = style.EffectiveZoom();
    let edge = |value: &Length| ProjectUnzoomedLength(value, zoom).pixels.unwrap_or(0.0);
    FragmentStyleFacts {
        margin: FragmentStyleMargin(style),
        border: crate::internal::layout_input::Edges {
            top: f64::from(style.BorderTopWidth()) / f64::from(zoom),
            right: f64::from(style.BorderRightWidth()) / f64::from(zoom),
            bottom: f64::from(style.BorderBottomWidth()) / f64::from(zoom),
            left: f64::from(style.BorderLeftWidth()) / f64::from(zoom),
        },
        border_styles: FragmentStyleBorderStyles(style),
        padding: crate::internal::layout_input::Edges {
            top: edge(style.PaddingTop()),
            right: edge(style.PaddingRight()),
            bottom: edge(style.PaddingBottom()),
            left: edge(style.PaddingLeft()),
        },
        display: FragmentStyleDisplay(style),
        position: FragmentStylePosition(style),
        floating: FragmentStyleFloating(style),
        writing_mode: FragmentStyleWritingMode(style),
        direction: FragmentStyleDirection(style),
        overflow_x: FragmentStyleOverflow(style.OverflowX()),
        overflow_y: FragmentStyleOverflow(style.OverflowY()),
    }
}

// Per-fact projections shared by the export above and by the live
// PaintProperties getters (stage 2 of the Layout -> Paint export removal).
pub(crate) fn FragmentStyleMargin(style: &ComputedStyle) -> crate::internal::layout_input::Edges {
    let zoom = style.EffectiveZoom();
    let edge = |value: &Length| ProjectUnzoomedLength(value, zoom).pixels.unwrap_or(0.0);
    crate::internal::layout_input::Edges {
        top: edge(style.MarginTop()),
        right: edge(style.MarginRight()),
        bottom: edge(style.MarginBottom()),
        left: edge(style.MarginLeft()),
    }
}

pub(crate) fn FragmentStyleBorderStyles(
    style: &ComputedStyle,
) -> [crate::internal::layout_input::BorderLineStyle; 4] {
    let border = |value: foundation::EBorderStyle| {
        crate::internal::boundary::paint_style_export::BorderStyle(value)
    };
    [
        border(style.BorderTopStyle()),
        border(style.BorderRightStyle()),
        border(style.BorderBottomStyle()),
        border(style.BorderLeftStyle()),
    ]
}

pub(crate) fn FragmentStyleOverflow(
    value: foundation::EOverflow,
) -> crate::internal::layout_input::Overflow {
    use crate::internal::layout_input::Overflow as O;
    match value {
        foundation::EOverflow::kVisible => O::kVisible,
        foundation::EOverflow::kHidden => O::kHidden,
        foundation::EOverflow::kScroll => O::kScroll,
        foundation::EOverflow::kAuto | foundation::EOverflow::kOverlay => O::kAuto,
        foundation::EOverflow::kClip => O::kClip,
    }
}

pub(crate) fn FragmentStyleDisplay(style: &ComputedStyle) -> crate::internal::layout_input::Display {
    use crate::internal::layout_input::Display as D;
    match style.Display() {
            EDisplay::kInline => D::kInline,
            EDisplay::kBlock => D::kBlock,
            EDisplay::kInlineBlock => D::kInlineBlock,
            EDisplay::kListItem
            | EDisplay::kInlineListItem
            | EDisplay::kFlowRootListItem
            | EDisplay::kInlineFlowRootListItem => D::kListItem,
            EDisplay::kFlex | EDisplay::kWebkitBox => D::kFlex,
            EDisplay::kInlineFlex | EDisplay::kWebkitInlineBox => D::kInlineFlex,
            EDisplay::kGrid => D::kGrid,
            EDisplay::kInlineGrid => D::kInlineGrid,
            EDisplay::kTable => D::kTable,
            EDisplay::kInlineTable => D::kInlineTable,
            EDisplay::kTableRowGroup => D::kTableSection,
            EDisplay::kTableHeaderGroup => D::kTableHeaderGroup,
            EDisplay::kTableFooterGroup => D::kTableFooterGroup,
            EDisplay::kTableRow => D::kTableRow,
            EDisplay::kTableColumn => D::kTableColumn,
            EDisplay::kTableColumnGroup => D::kTableColumnGroup,
            EDisplay::kTableCell => D::kTableCell,
            EDisplay::kTableCaption => D::kTableCaption,
            EDisplay::kFlowRoot => D::kFlowRoot,
            EDisplay::kMath => D::kMath,
            EDisplay::kBlockMath => D::kBlockMath,
            EDisplay::kRuby => D::kRuby,
            EDisplay::kBlockRuby => D::kBlockRuby,
            EDisplay::kRubyText => D::kRubyText,
            EDisplay::kGridLanes | EDisplay::kInlineGridLanes => D::kGridLanes,
            EDisplay::kLayoutCustom | EDisplay::kInlineLayoutCustom => D::kCustom,
            EDisplay::kNone | EDisplay::kContents => D::kInline,
    }
}

pub(crate) fn FragmentStylePosition(
    style: &ComputedStyle,
) -> crate::internal::layout_input::Position {
    use crate::internal::layout_input::Position as P;
    match style.GetPosition() {
        foundation::EPosition::kStatic => P::kStatic,
        foundation::EPosition::kRelative => P::kRelative,
        foundation::EPosition::kAbsolute => P::kAbsolute,
        foundation::EPosition::kFixed => P::kFixed,
        foundation::EPosition::kSticky => P::kSticky,
    }
}

pub(crate) fn FragmentStyleFloating(
    style: &ComputedStyle,
) -> crate::internal::layout_input::FloatSide {
    use crate::internal::layout_input::FloatSide as F;
    match style.Floating() {
        foundation::EFloat::kNone => F::kNone,
        foundation::EFloat::kLeft => F::kLeft,
        foundation::EFloat::kRight => F::kRight,
        foundation::EFloat::kInlineStart => F::kInlineStart,
        foundation::EFloat::kInlineEnd => F::kInlineEnd,
    }
}

pub(crate) fn FragmentStyleWritingMode(
    style: &ComputedStyle,
) -> crate::internal::layout_input::WritingMode {
    use crate::internal::layout_input::WritingMode as W;
    match style.GetWritingMode() {
        foundation::WritingMode::kHorizontalTb => W::kHorizontalTb,
        foundation::WritingMode::kVerticalRl | foundation::WritingMode::kSidewaysRl => {
            W::kVerticalRl
        }
        foundation::WritingMode::kVerticalLr | foundation::WritingMode::kSidewaysLr => {
            W::kVerticalLr
        }
    }
}

pub(crate) fn FragmentStyleDirection(
    style: &ComputedStyle,
) -> crate::internal::layout_input::TextDirection {
    use crate::internal::layout_input::TextDirection as T;
    match style.Direction() {
        foundation::TextDirection::kLtr => T::kLtr,
        foundation::TextDirection::kRtl => T::kRtl,
    }
}
