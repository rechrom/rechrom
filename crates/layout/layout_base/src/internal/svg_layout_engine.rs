use super::{
    inline_node::InlineNode,
    layout_object::LayoutObject,
    layout_object_factory_set::ILayoutObjectFactory,
    svg_layout_info::{SVGLayoutInfo, SVGLayoutResult},
    svg_text_attributes_request::{SvgTextAttributesBuildRequest, SvgTextAttributesBuildResult},
};
use super::{
    layout_box_model_object::LayoutBoxModelObject,
    layout_input::{SvgImagePaintData, SvgShapeData},
    layout_object_builder::LayoutObjectTree,
};
use crate::fragment_items_builder::FragmentItemWithOffset;
use font_engine::description::Font;
use foundation::{
    blink_geometry::transforms::affine_transform::AffineTransform,
    graphics_types::graphics::visual_rect_flags::VisualRectFlags,
    native_path::{NativePath, ShapeFillGeometry, ShapeStrokeGeometry},
    PhysicalRect, PhysicalSize, TransformState,
};
use foundation::{LayoutUnit, Length};
use layout_style::style::computed_style::ComputedStyle;
use layout_style::style::{
    computed_style_constants::GeometryBox, natural_sizing_info::PhysicalNaturalSizingInfo,
    reference_clip_path_operation::ReferenceClipPathOperation,
};
use std::sync::Arc;

// cpp: layoutng/internal/layout_algorithm_set.h:189-194
#[derive(Clone, Copy)]
pub struct SvgRootSizingInfo {
    pub container_width: LayoutUnit,
    pub container_height: LayoutUnit,
    pub embedded_through_frame: bool,
    pub logical_size_scale_factor: f64,
}

impl Default for SvgRootSizingInfo {
    fn default() -> Self {
        Self {
            container_width: LayoutUnit::default(),
            container_height: LayoutUnit::default(),
            embedded_through_frame: false,
            logical_size_scale_factor: 1.0,
        }
    }
}

pub type SvgPaintGeometry = (
    Option<super::layout_input::TransformMatrix>,
    Option<crate::fragment_tree::SvgViewportGeometry>,
    Option<gfx::RectF>,
);

// Kept: LayoutSVGShape owns its native path and stroke geometry.
pub trait ISvgShape {
    fn GetPath(&self) -> Option<&dyn NativePath>;
    fn IsShapeEmpty(&self) -> bool;
    fn FillGeometry(&self) -> ShapeFillGeometry;
    fn StrokeGeometry(&self) -> ShapeStrokeGeometry;
    fn HitTestStrokeBoundingBox(&self) -> gfx::RectF;
    fn StrokeWidth(&self) -> f32;
    fn RetainedShape(&self) -> Option<&Arc<SvgShapeData>>;
}

// Kept: LayoutSVGModelObject and LayoutSVGBlock geometry virtuals shared by paint and hit testing.
pub trait ISvgGeometry {
    fn Shape<'a>(&self, object: &'a LayoutObject) -> &'a dyn ISvgShape;
    fn ObjectBoundingBox(&self, object: &LayoutObject) -> gfx::RectF;
    fn StrokeBoundingBox(&self, object: &LayoutObject) -> gfx::RectF;
    fn DecoratedBoundingBox(&self, object: &LayoutObject) -> gfx::RectF;
    fn IsObjectBoundingBoxValid(&self, object: &LayoutObject) -> bool;
    fn ResizeObserverBBoxDiagnostics(&self, object: &LayoutObject) -> (bool, bool);
    fn LocalToParentTransform(&self, object: &LayoutObject) -> AffineTransform;
    fn HasAdditionalTransform(&self, object: &LayoutObject) -> bool;
    fn TransformWithoutOrigin(
        &self,
        object: &LayoutObject,
        reference: gfx::RectF,
    ) -> super::layout_input::TransformMatrix;
    fn PaintGeometry(&self, object: &LayoutObject) -> SvgPaintGeometry;
    fn ImagePaintData(&self, object: &LayoutObject) -> Option<SvgImagePaintData>;
    fn ViewportSize(&self, object: &LayoutObject) -> gfx::SizeF;
    fn Viewport(&self, object: &LayoutObject) -> (gfx::RectF, AffineTransform);
    fn ForeignObjectLocation(&self, object: &LayoutObject) -> foundation::PhysicalOffset;
    fn TextObjectBoundingBox(&self, object: &LayoutObject) -> gfx::RectF;
    fn TextVisualRect(&self, object: &LayoutObject) -> gfx::RectF;
    fn RootVisualOverflowIncludingFilters(&self, object: &LayoutObject) -> PhysicalRect;
    /// Convert one SVG step, including the viewport when the parent is the root.
    fn MapLocalToParent(&self, object: &LayoutObject, state: &mut TransformState);
    /// Map through the outer CSS box and the inverse SVG transform chain.
    fn MapAncestorToLocal(
        &self,
        object: &LayoutObject,
        ancestor: *const LayoutBoxModelObject,
        state: &mut TransformState,
        mode: super::map_coordinates_flags::MapCoordinatesFlags,
    );
    fn MapToVisualRect(
        &self,
        object: &LayoutObject,
        ancestor: *const LayoutBoxModelObject,
        state: &mut TransformState,
        flags: VisualRectFlags,
    ) -> bool;
}

// Kept: SVGResources queries borrow the retained tree during NodeAtPoint.
pub trait ISvgResourceQueries {
    fn TransformReferenceBox(&self, object: &LayoutObject) -> gfx::RectF;
    fn ReferenceBox(&self, object: &LayoutObject, geometry: GeometryBox) -> gfx::RectF;
    fn ResolveClip(
        &self,
        tree: &LayoutObjectTree,
        object: &LayoutObject,
        reference: &ReferenceClipPathOperation,
    ) -> *const LayoutObject;
    fn ClipUsesObjectBoundingBox(&self, object: &LayoutObject) -> bool;
    fn ClipTransform(&self, object: &LayoutObject) -> AffineTransform;
    fn FilteredBounds(&self, tree: &LayoutObjectTree, object: &LayoutObject) -> gfx::RectF;
    fn HasPaintServer(&self, tree: &LayoutObjectTree, object: &LayoutObject, stroke: bool) -> bool;
}

// Kept: LayoutSVG construction, UpdateSVGLayout, root sizing and SVG text layout.
pub trait ISvgLayoutEngine:
    ILayoutObjectFactory
    + ISvgGeometry
    + ISvgResourceQueries
    + super::layout_object_factory_set::ISvgLayoutTree
    + super::svg_resource_hooks::ISvgResources
{
    fn CreateShapePath(
        &self,
        shape: &super::layout_input::SvgShapeData,
    ) -> std::sync::Arc<dyn foundation::native_path::NativePath>;
    fn PerformanceOwner(&self) -> &'static str;
    fn UpdateObject(&self, object: &mut LayoutObject, info: &SVGLayoutInfo) -> SVGLayoutResult;
    fn ImageChanged(&self, object: &mut LayoutObject);
    fn AddRootVisualOverflow(&self, object: &mut LayoutObject);
    fn RootNaturalDimensions(&self, object: &LayoutObject) -> PhysicalNaturalSizingInfo;
    fn RootSizingInfo(&self, object: &LayoutObject) -> SvgRootSizingInfo;
    fn SetRootContainer(
        &self,
        object: &mut LayoutObject,
        size: PhysicalSize,
        scale: gfx::Vector2dF,
    );
    fn LayoutRoot(&self, object: &mut LayoutObject, rect: &PhysicalRect);
    fn ResolveLength(&self, length: &Length, style: &ComputedStyle, dimension: f32) -> f32;
    fn ComputeScaledFont(&self, object: &LayoutObject, scale: &mut f32) -> *const Font;
    fn BuildTextAttributes(
        &self,
        request: &SvgTextAttributesBuildRequest<'_>,
    ) -> SvgTextAttributesBuildResult;
    fn LayoutText(
        &self,
        input: SvgTextLayoutInput<'_>,
        items: &mut [FragmentItemWithOffset],
    ) -> PhysicalSize;
}

/// The read-only part of FragmentItemsBuilder needed by SVG text layout.
/// The caller lends the disjoint physical items separately for writeback.
pub struct SvgTextLayoutInput<'a> {
    pub node: &'a InlineNode,
    pub writing_mode: foundation::WritingMode,
    pub text: &'a foundation::String,
    pub(crate) first_line_text: &'a foundation::String,
}

impl SvgTextLayoutInput<'_> {
    // cpp: layoutng_fragment_tree/fragment_items_builder.h:65-73
    pub fn TextContent(&self, first_line: bool) -> &foundation::String {
        if first_line && !self.first_line_text.IsNull() {
            self.first_line_text
        } else {
            self.text
        }
    }

    pub fn TextContentLengthMax(&self) -> u32 {
        self.text.length().max(self.TextContent(true).length()) as u32
    }
}
