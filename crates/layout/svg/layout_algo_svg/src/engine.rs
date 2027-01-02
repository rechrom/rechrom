#![allow(non_snake_case)]

use font_engine::description::Font;
use foundation::Length;
use foundation::MakeGarbageCollected;
use layout_base::fragment_items_builder::FragmentItemWithOffset;
use layout_base::internal::svg_layout_engine::SvgTextLayoutInput;
use layout_base::internal::layout_block::LayoutBlock;
use layout_base::internal::layout_block_flow::LayoutBlockFlow;
use layout_base::internal::layout_input::NodeKind;
use layout_base::internal::layout_object::StyleChangeContext;
use layout_base::internal::layout_object::{LayoutObject, LayoutObjectClass};
use layout_base::internal::layout_object_factory_set::{
    ILayoutObjectFactory, LayoutObjectCreation,
};
use layout_base::internal::svg_layout_info::{SVGLayoutInfo, SVGLayoutResult};
use layout_base::internal::svg_resource_hooks::ISvgResources;
use layout_base::internal::svg_text_attributes_request::{
    SvgTextAttributesBuildRequest, SvgTextAttributesBuildResult,
};
use layout_style::style::computed_style::ComputedStyle;
use layout_style::style::style_difference::StyleDifference;

use crate::block_style::{SquaredLocalSvgTextScale, UpdateSvgBlockStyle};
use crate::layout_svg_foreign_object::LayoutSVGForeignObject;
use crate::layout_svg_group::{LayoutSVGGroup, SvgGroupAddChild};
use crate::layout_svg_hidden_container::LayoutSVGHiddenContainer;
use crate::layout_svg_image::LayoutSVGImage;
use crate::layout_svg_inline::LayoutSVGInline;
use crate::layout_svg_inline_text::{
    ComputeScaledSvgFont, LayoutSVGInlineText, SvgInlineTextScaledFont, SvgInlineTextScalingFactor,
    SvgInlineTextUpdateScaledFont,
};
use crate::layout_svg_resource_clipper::LayoutSVGResourceClipper;
use crate::layout_svg_resource_filter::LayoutSVGResourceFilter;
use crate::layout_svg_resource_linear_gradient::LayoutSVGResourceLinearGradient;
use crate::layout_svg_resource_marker::LayoutSVGResourceMarker;
use crate::layout_svg_resource_masker::LayoutSVGResourceMasker;
use crate::layout_svg_resource_paint_server::LayoutSVGResourcePaintServer;
use crate::layout_svg_resource_pattern::LayoutSVGResourcePattern;
use crate::layout_svg_resource_radial_gradient::LayoutSVGResourceRadialGradient;
use crate::layout_svg_root::LayoutSVGRoot;
use crate::layout_svg_root::{
    QuerySvgRootSizing, SvgRootAddChild, SvgRootChildren, SvgRootLayout, SvgRootNaturalDimensions,
    SvgRootRemoveChild,
};
use crate::layout_svg_shape::LayoutSVGShape;
use crate::layout_svg_text::{
    LayoutSVGText, SvgTextAddChild, SvgTextInsertedIntoTree, SvgTextRemoveChild,
    SvgTextSetNeedsMetricsUpdate, SvgTextWillBeRemovedFromTree,
};
use crate::layout_svg_text_path::LayoutSVGTextPath;
use crate::layout_svg_tspan::LayoutSVGTSpan;
use crate::layout_svg_viewport_container::LayoutSVGViewportContainer;
use crate::svg_length_functions::ValueForLengthWithStyle;
use crate::{ISvgTextAttributesEngine, ISvgTextLayoutEngine};

// cpp: layoutng_svg/assembly.cc:26-57
// Text::CreateTextLayoutObject inside SVG text and the SVG element classes'
// CreateLayoutObject overrides, over the real node.
fn CreateSvgObject(
    creation: &LayoutObjectCreation<'_>,
    _style: &ComputedStyle,
) -> *mut LayoutObject {
    if creation.kind == NodeKind::kText {
        return MakeGarbageCollected(LayoutSVGInlineText::new(
            creation.node,
            creation.text.clone(),
        ))
        .cast();
    }
    let element = creation.node;
    match creation.kind {
        NodeKind::kSvgViewportContainer => {
            MakeGarbageCollected(LayoutSVGViewportContainer::new(element)).cast()
        }
        NodeKind::kSvgRoot => MakeGarbageCollected(LayoutSVGRoot::new(element)).cast(),
        NodeKind::kSvgGroup => MakeGarbageCollected(LayoutSVGGroup::new(element)).cast(),
        NodeKind::kSvgHiddenContainer => {
            MakeGarbageCollected(LayoutSVGHiddenContainer::new(element)).cast()
        }
        // SVGLinearGradientElement / SVGRadialGradientElement::
        // CreateLayoutObject; the DOM classifies both as kSvgResourceGradient.
        NodeKind::kSvgResourceGradient
            if creation
                .LiveNode()
                .is_some_and(|node| node.LocalName() == "radialGradient") =>
        {
            MakeGarbageCollected(LayoutSVGResourceRadialGradient::new(element)).cast()
        }
        NodeKind::kSvgResourceGradient => {
            MakeGarbageCollected(LayoutSVGResourceLinearGradient::new(element)).cast()
        }
        NodeKind::kSvgResourcePattern => {
            MakeGarbageCollected(LayoutSVGResourcePattern::new(element)).cast()
        }
        NodeKind::kSvgResourceFilter => {
            MakeGarbageCollected(LayoutSVGResourceFilter::new(element)).cast()
        }
        NodeKind::kSvgResourceMarker => {
            MakeGarbageCollected(LayoutSVGResourceMarker::new(element)).cast()
        }
        NodeKind::kSvgResourceMasker => {
            MakeGarbageCollected(LayoutSVGResourceMasker::new(element)).cast()
        }
        NodeKind::kSvgResourceClipper => {
            MakeGarbageCollected(LayoutSVGResourceClipper::new(element)).cast()
        }
        NodeKind::kSvgForeignObject => {
            MakeGarbageCollected(LayoutSVGForeignObject::new(element)).cast()
        }
        NodeKind::kSvgText => MakeGarbageCollected(LayoutSVGText::new(element)).cast(),
        NodeKind::kSvgInline => MakeGarbageCollected(LayoutSVGInline::new(element)).cast(),
        NodeKind::kSvgTSpan => MakeGarbageCollected(LayoutSVGTSpan::new(element)).cast(),
        NodeKind::kSvgTextPath => {
            // The LayoutSVGText the attachment created above this textPath.
            let mut ancestor = creation.parent;
            while let Some(object) = unsafe { ancestor.as_ref() } {
                if object.IsSVGText() {
                    return MakeGarbageCollected(LayoutSVGTextPath::new(element)).cast();
                }
                ancestor = object.Parent() as *const LayoutObject;
            }
            panic!("SVG textPath must be a descendant of SVG text");
        }
        NodeKind::kSvgShape => MakeGarbageCollected(LayoutSVGShape::new(element)).cast(),
        // SVGImageElement::CreateLayoutObject (svg_image_element.cc).
        NodeKind::kSvgImage => MakeGarbageCollected(LayoutSVGImage::new(element)).cast(),
        other => panic!("unsupported SVG node kind: {other:?}"),
    }
}

// cpp: layoutng_svg/assembly.cc:58-62
fn ResolveSvgLength(length: &Length, style: &ComputedStyle, dimension: f32) -> f32 {
    ValueForLengthWithStyle(length, style, dimension)
}

// The C++ vtable owns this selection. Rust's base-first object representation
// uses the runtime class to select the translated derived method.
fn UpdateSvgObjectLayout(object: &mut LayoutObject, info: &SVGLayoutInfo) -> SVGLayoutResult {
    let _trace = browser_tracing::span("layout", "layout_algo_svg.ObjectLayout");
    match object.RuntimeClass() {
        LayoutObjectClass::SvgResourceMarker => {
            unsafe { &mut *(object as *mut LayoutObject).cast::<LayoutSVGResourceMarker>() }
                .UpdateSVGLayout(info)
        }
        LayoutObjectClass::SvgResourceFilter => {
            unsafe { &mut *(object as *mut LayoutObject).cast::<LayoutSVGResourceFilter>() }
                .UpdateSVGLayout(info)
        }

        LayoutObjectClass::SvgHiddenContainer => {
            unsafe { &mut *(object as *mut LayoutObject).cast::<LayoutSVGHiddenContainer>() }
                .UpdateSVGLayout(info)
        }
        // LayoutSVGResourceContainer::UpdateSVGLayout
        // (layout_svg_resource_container.cc:73-92): clears the completed
        // invalidations and drops the caches on a viewport change the
        // resource depends on.
        LayoutObjectClass::SvgResourceClipper
        | LayoutObjectClass::SvgResourceMasker
        | LayoutObjectClass::SvgResourceLinearGradient
        | LayoutObjectClass::SvgResourceRadialGradient
        | LayoutObjectClass::SvgResourcePattern => unsafe {
            &mut *(object as *mut LayoutObject)
                .cast::<crate::layout_svg_resource_container::LayoutSVGResourceContainer>()
        }
        .UpdateSVGLayout(info),
        LayoutObjectClass::SvgViewportContainer => {
            unsafe { &mut *(object as *mut LayoutObject).cast::<LayoutSVGViewportContainer>() }
                .UpdateSVGLayout(info)
        }
        LayoutObjectClass::SvgGroup => {
            unsafe { &mut *(object as *mut LayoutObject).cast::<LayoutSVGGroup>() }
                .UpdateSVGLayout(info)
        }
        LayoutObjectClass::SvgForeignObject => {
            unsafe { &mut *(object as *mut LayoutObject).cast::<LayoutSVGForeignObject>() }
                .UpdateSVGLayout(info)
        }
        LayoutObjectClass::SvgShape => {
            unsafe { &mut *(object as *mut LayoutObject).cast::<LayoutSVGShape>() }
                .UpdateSVGLayout(info)
        }
        LayoutObjectClass::SvgImage => {
            unsafe { &mut *(object as *mut LayoutObject).cast::<LayoutSVGImage>() }
                .UpdateSVGLayout(info)
        }
        LayoutObjectClass::SvgText => {
            unsafe { &mut *(object as *mut LayoutObject).cast::<LayoutSVGText>() }
                .UpdateSVGLayout(info)
        }
        other => panic!("SVG UpdateSVGLayout is not installed for {other:?}"),
    }
}

fn SvgIsChildAllowed(
    object: &LayoutObject,
    child: *mut LayoutObject,
    style: &ComputedStyle,
) -> bool {
    match object.RuntimeClass() {
        LayoutObjectClass::SvgResourceMarker => {
            unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGResourceMarker>() }
                .IsChildAllowed(child, style)
        }
        LayoutObjectClass::SvgResourceFilter => {
            unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGResourceFilter>() }
                .IsChildAllowed(child, style)
        }
        LayoutObjectClass::SvgResourceLinearGradient
        | LayoutObjectClass::SvgResourceRadialGradient
        | LayoutObjectClass::SvgResourcePattern => {
            unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGResourcePaintServer>() }
                .IsChildAllowed(child, style)
        }

        LayoutObjectClass::SvgGroup
        | LayoutObjectClass::SvgViewportContainer
        | LayoutObjectClass::SvgHiddenContainer
        | LayoutObjectClass::SvgResourceClipper
        | LayoutObjectClass::SvgResourceMasker => {
            unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGGroup>() }
                .IsChildAllowed(child, style)
        }
        LayoutObjectClass::SvgForeignObject => {
            unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGForeignObject>() }
                .IsChildAllowed(child, style)
        }
        LayoutObjectClass::SvgRoot => {
            unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGRoot>() }
                .IsChildAllowed(child, style)
        }
        LayoutObjectClass::SvgInline => {
            unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGInline>() }
                .IsChildAllowed(child, style)
        }
        LayoutObjectClass::SvgTSpan => {
            unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGTSpan>() }
                .IsChildAllowed(child, style)
        }
        LayoutObjectClass::SvgTextPath => {
            unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGTextPath>() }
                .IsChildAllowed(child, style)
        }
        LayoutObjectClass::SvgText => {
            unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGText>() }
                .IsChildAllowed(child, style)
        }
        other => panic!("SVG IsChildAllowed is not installed for {other:?}"),
    }
}

impl layout_base::internal::layout_object_factory_set::ISvgLayoutTree for SvgLayoutEngine {
    fn SvgQuadsInAncestor(
        &self,
        object: &LayoutObject,
        quads: &mut foundation::Vector<gfx::QuadF>,
        ancestor: *const LayoutBoxModelObject,
        mode: layout_base::internal::map_coordinates_flags::MapCoordinatesFlags,
        box_type: layout_base::internal::layout_object::BoxQuadType,
    ) {
        crate::svg_resources::QuadsInAncestor(object, quads, ancestor, mode, box_type)
    }
    fn SvgBlockTextScale(&self, block: &LayoutBlock) -> f64 {
        SquaredLocalSvgTextScale(block)
    }
    fn UpdateSvgBlockStyle(
        &self,
        block: &mut LayoutBlock,
        scale: f64,
        old_style: *const ComputedStyle,
        new_style: &ComputedStyle,
    ) {
        UpdateSvgBlockStyle(block, scale, old_style, new_style)
    }
    fn SvgGroupAddChild(
        &self,
        group: &mut LayoutBlockFlow,
        child: *mut LayoutObject,
        before: *mut LayoutObject,
    ) {
        SvgGroupAddChild(group, child, before)
    }
    fn SvgShapeStyleDidChange(
        &self,
        shape: &mut LayoutBlockFlow,
        difference: StyleDifference,
        old_style: *const ComputedStyle,
        new_style: &ComputedStyle,
        context: &StyleChangeContext,
    ) {
        crate::layout_svg_shape::SvgShapeStyleDidChange(
            shape, difference, old_style, new_style, context,
        )
    }
    fn SvgImageStyleDidChange(
        &self,
        image: &mut LayoutBlockFlow,
        difference: StyleDifference,
        old_style: *const ComputedStyle,
        new_style: &ComputedStyle,
        context: &StyleChangeContext,
    ) {
        crate::layout_svg_image::SvgImageStyleDidChange(
            image, difference, old_style, new_style, context,
        )
    }
    fn SvgContainerStyleDidChange(
        &self,
        container: &mut LayoutBlockFlow,
        difference: StyleDifference,
        old_style: *const ComputedStyle,
        new_style: &ComputedStyle,
        context: &StyleChangeContext,
    ) {
        crate::layout_svg_group::SvgContainerStyleDidChange(
            container, difference, old_style, new_style, context,
        )
    }
    fn SvgIsChildAllowed(
        &self,
        object: &LayoutObject,
        child: *mut LayoutObject,
        style: &ComputedStyle,
    ) -> bool {
        SvgIsChildAllowed(object, child, style)
    }
    fn SvgTextAddChild(
        &self,
        text: &mut LayoutBlockFlow,
        child: *mut LayoutObject,
        before: *mut LayoutObject,
    ) {
        SvgTextAddChild(text, child, before)
    }
    fn SvgTextRemoveChild(&self, text: &mut LayoutBlockFlow, child: *mut LayoutObject) {
        SvgTextRemoveChild(text, child)
    }
    fn SvgTextInsertedIntoTree(&self, text: &mut LayoutBlockFlow) {
        SvgTextInsertedIntoTree(text)
    }
    fn SvgTextWillBeRemovedFromTree(&self, text: &mut LayoutBlockFlow) {
        SvgTextWillBeRemovedFromTree(text)
    }
    fn SvgTextNeedsMetricsUpdate(&self, object: &mut LayoutObject) {
        SvgTextSetNeedsMetricsUpdate(object)
    }
    fn SvgTextPositioningValuesChanged(&self, object: &mut LayoutObject) {
        crate::layout_svg_text::SvgTextPositioningValuesChanged(object)
    }
    fn SvgInlineTextUpdateScaledFont(&self, object: &mut LayoutObject) {
        SvgInlineTextUpdateScaledFont(object)
    }
    fn SvgInlineTextScaledFont(
        &self,
        object: &LayoutObject,
    ) -> *const font_engine::description::Font {
        SvgInlineTextScaledFont(object)
    }
    fn SvgInlineTextScalingFactor(&self, object: &LayoutObject) -> f32 {
        SvgInlineTextScalingFactor(object)
    }
    fn SvgRootAddChild(
        &self,
        root: &mut LayoutObject,
        child: *mut LayoutObject,
        before: *mut LayoutObject,
    ) {
        SvgRootAddChild(root, child, before)
    }
    fn SvgRootRemoveChild(&self, root: &mut LayoutObject, child: *mut LayoutObject) {
        SvgRootRemoveChild(root, child)
    }
    fn SvgRootChildren(
        &self,
        root: &LayoutObject,
    ) -> *mut layout_base::internal::layout_object_child_list::LayoutObjectChildList {
        SvgRootChildren(root)
    }
    fn SvgMarkerPaints(
        &self,
        object: &LayoutObject,
    ) -> Vec<(
        layout_base::internal::paint_input::SvgMarkerPaint,
        *const LayoutObject,
    )> {
        if object.RuntimeClass() != LayoutObjectClass::SvgShape {
            return Vec::new();
        }
        unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGShape>() }.MarkerPaints()
    }
}
impl ISvgResources for SvgLayoutEngine {
    fn ClientStyleDidChange(
        &self,
        object: &LayoutObject,
        old_style: *const ComputedStyle,
        new_style: &ComputedStyle,
    ) {
        crate::svg_resources::ClientStyleDidChange(object, old_style, new_style)
    }
    fn ClientWillBeDestroyed(&self, object: &LayoutObject) {
        crate::svg_resources::ClientWillBeDestroyed(object)
    }
    fn ResourceInvalidation(
        &self,
        document: &layout_base::internal::svg_resource_hooks::SVGResourceDocument,
        invalidation: &layout_base::internal::svg_resource_hooks::SVGResourceInvalidation,
    ) -> bool {
        crate::svg_resources::ApplySVGResourceInvalidation(document, invalidation)
    }
    fn ClipPathContent(
        &self,
        client: &LayoutObject,
        reference: &ReferenceClipPathOperation,
        reference_box: gfx::RectF,
    ) -> Option<Arc<layout_base::internal::paint_input::SvgClipPathGraph>> {
        crate::svg_resources::GetClipper(client, reference)?.ClipContent(reference_box)
    }
    fn ClipPathResource(
        &self,
        client: &LayoutObject,
        reference: &ReferenceClipPathOperation,
    ) -> *const LayoutObject {
        crate::svg_resources::GetClipper(client, reference).map_or(std::ptr::null(), |clipper| {
            let object: &LayoutObject = clipper;
            object as *const LayoutObject
        })
    }
    fn MaskResource(
        &self,
        client: &LayoutObject,
        mask: &layout_style::style::style_mask_source_image::StyleMaskSourceImage,
    ) -> *const LayoutObject {
        crate::svg_resources::GetMasker(client, mask).map_or(std::ptr::null(), |masker| {
            let object: &LayoutObject = masker;
            object as *const LayoutObject
        })
    }
    fn MaskContent(
        &self,
        client: &LayoutObject,
        mask: &layout_style::style::style_mask_source_image::StyleMaskSourceImage,
        reference_box: gfx::RectF,
    ) -> Option<Arc<layout_base::internal::paint_input::SvgMaskGraph>> {
        crate::svg_resources::GetMasker(client, mask)?.CreatePaintRecord(client, reference_box)
    }
    fn FilterData(
        &self,
        client: &LayoutObject,
        reference: &layout_style::style::filter_operation::ReferenceFilterOperation,
        reference_box: gfx::RectF,
    ) -> Option<Arc<layout_base::internal::paint_input::SvgFilterGraph>> {
        crate::svg_resources::GetFilter(client, reference)?.FilterData(client, reference_box)
    }
    fn PaintServerShader(
        &self,
        client: &LayoutObject,
        slot: layout_base::internal::svg_resource_hooks::SvgPaintSlot,
        reference_box: gfx::RectF,
        opacity: f32,
    ) -> Option<Arc<layout_base::internal::paint_input::PaintShader>> {
        crate::svg_resources::GetPaintServer(client, slot)?.ShaderFor(
            client,
            reference_box,
            opacity,
        )
    }
    fn Marker(
        &self,
        client: &LayoutObject,
        slot: layout_base::internal::svg_resource_hooks::SvgMarkerSlot,
    ) -> *const LayoutObject {
        crate::svg_resources::GetMarker(client, slot).map_or(std::ptr::null(), |marker| {
            let object: &LayoutObject = marker;
            object as *const LayoutObject
        })
    }
}

fn SvgLocalToParentTransform(
    object: &LayoutObject,
) -> foundation::blink_geometry::transforms::affine_transform::AffineTransform {
    match object.RuntimeClass() {
        LayoutObjectClass::SvgResourceMarker => {
            unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGResourceMarker>() }
                .LocalToSVGParentTransform()
        }
        LayoutObjectClass::SvgResourceFilter => {
            unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGResourceFilter>() }
                .LocalToSVGParentTransform()
        }

        LayoutObjectClass::SvgViewportContainer => {
            unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGViewportContainer>() }
                .LocalToSVGParentTransform()
        }
        LayoutObjectClass::SvgGroup => {
            unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGGroup>() }
                .LocalToSVGParentTransform()
        }
        LayoutObjectClass::SvgForeignObject => {
            unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGForeignObject>() }
                .LocalToSVGParentTransform()
        }
        LayoutObjectClass::SvgRoot => {
            unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGRoot>() }.ContentTransform()
        }
        LayoutObjectClass::SvgShape
        | LayoutObjectClass::SvgImage
        | LayoutObjectClass::SvgText
        | LayoutObjectClass::SvgHiddenContainer
        | LayoutObjectClass::SvgResourceClipper
        | LayoutObjectClass::SvgResourceMasker
        | LayoutObjectClass::SvgResourceLinearGradient
        | LayoutObjectClass::SvgResourceRadialGradient
        | LayoutObjectClass::SvgResourcePattern => crate::svg_viewport::LocalTransform(object),
        _ => foundation::blink_geometry::transforms::affine_transform::AffineTransform::default(),
    }
}
fn SvgPaintGeometry(
    object: &LayoutObject,
) -> (
    Option<layout_base::internal::layout_input::TransformMatrix>,
    Option<layout_base::fragment_tree::SvgViewportGeometry>,
    Option<gfx::RectF>,
) {
    match object.RuntimeClass() {
        // LayoutSVGText owns the transform for its whole subtree, just as
        // shapes and images own theirs. Only the inline text runs are excluded
        // by NeedsTransformForSVGChild. Keep the visual rect in local space.
        // core/layout/svg/layout_svg_text.cc:267-280,329-337 and
        // core/paint/paint_property_tree_builder.cc:1215-1228,1263-1286.
        LayoutObjectClass::SvgShape
        | LayoutObjectClass::SvgImage
        | LayoutObjectClass::SvgText
        | LayoutObjectClass::SvgForeignObject => {
            let transform = SvgLocalToParentTransform(object);
            (
                // NeedsTransformForSVGChild (paint_property_tree_builder.cc:
                // 1215-1228). A curve can start at the identity matrix.
                (!transform.IsIdentity() || object.StyleRef().HasCurrentTransformAnimation())
                    .then(|| crate::svg_viewport::Matrix(transform)),
                None,
                Some(crate::svg_resources::DecoratedBoundingBox(object)),
            )
        }
        LayoutObjectClass::SvgResourceMarker | LayoutObjectClass::SvgResourceFilter => (
            Some(crate::svg_viewport::Matrix(SvgLocalToParentTransform(
                object,
            ))),
            None,
            Some(crate::svg_container_layout::VisualRect(object)),
        ),
        LayoutObjectClass::SvgViewportContainer => {
            let viewport =
                unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGViewportContainer>() };
            (
                Some(crate::svg_viewport::Matrix(
                    viewport.LocalToSVGParentTransform(),
                )),
                Some(viewport.PaintGeometry()),
                Some(crate::svg_container_layout::VisualRect(object)),
            )
        }
        LayoutObjectClass::SvgGroup => (
            Some(crate::svg_viewport::Matrix(SvgLocalToParentTransform(
                object,
            ))),
            None,
            Some(crate::svg_container_layout::VisualRect(object)),
        ),
        LayoutObjectClass::SvgRoot => (
            None,
            Some(
                unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGRoot>() }
                    .PaintGeometry(),
            ),
            None,
        ),
        _ => (None, None, None),
    }
}

/// LayoutSVGShape retains the returned native path until its geometry changes
/// (core/layout/svg/layout_svg_shape.cc:141-152,365-380).
// Kept: embedder service for SVGGeometryElement::AsPath, impl in paint_skia.
pub trait ISvgShapePathEngine: Send + Sync {
    fn CreateShapePath(&self, shape: &SvgShapeData) -> Arc<dyn NativePath>;
}

impl<F> ISvgShapePathEngine for F
where
    F: Fn(&SvgShapeData) -> Arc<dyn NativePath> + Send + Sync,
{
    fn CreateShapePath(&self, shape: &SvgShapeData) -> Arc<dyn NativePath> {
        self(shape)
    }
}

/// Shared by the objects it constructs, including during nested layout.
/// Document state stays on those objects and the collecting InlineNode.
pub struct SvgLayoutEngine {
    paths: Box<dyn ISvgShapePathEngine>,
    attributes: Box<dyn ISvgTextAttributesEngine>,
    text: Box<dyn ISvgTextLayoutEngine>,
}

impl SvgLayoutEngine {
    pub fn new(
        paths: Box<dyn ISvgShapePathEngine>,
        attributes: Box<dyn ISvgTextAttributesEngine>,
        text: Box<dyn ISvgTextLayoutEngine>,
    ) -> Self {
        Self { paths, attributes, text }
    }
}

impl ILayoutObjectFactory for SvgLayoutEngine {
    fn Create(
        &self,
        creation: &LayoutObjectCreation<'_>,
        style: &ComputedStyle,
    ) -> *mut LayoutObject {
        CreateSvgObject(creation, style)
    }
}

use foundation::{
    blink_geometry::transforms::affine_transform::AffineTransform,
    graphics_types::graphics::visual_rect_flags::VisualRectFlags,
    native_path::{NativePath, ShapeFillGeometry, ShapeStrokeGeometry},
    PhysicalRect, PhysicalSize, TransformState,
};
use layout_base::internal::svg_layout_engine::{
    ISvgGeometry, ISvgLayoutEngine, ISvgResourceQueries, ISvgShape, SvgPaintGeometry,
    SvgRootSizingInfo,
};
use layout_base::internal::{
    layout_box_model_object::LayoutBoxModelObject,
    layout_input::{SvgImagePaintData, SvgShapeData},
    layout_object_builder::LayoutObjectTree,
};
use layout_style::style::{
    computed_style_constants::GeometryBox, natural_sizing_info::PhysicalNaturalSizingInfo,
    reference_clip_path_operation::ReferenceClipPathOperation,
};
use std::sync::Arc;

impl ISvgShape for LayoutSVGShape {
    fn GetPath(&self) -> Option<&dyn NativePath> {
        LayoutSVGShape::GetPath(self)
    }
    fn IsShapeEmpty(&self) -> bool {
        LayoutSVGShape::IsShapeEmpty(self)
    }
    fn FillGeometry(&self) -> ShapeFillGeometry {
        LayoutSVGShape::FillGeometry(self)
    }
    fn StrokeGeometry(&self) -> ShapeStrokeGeometry {
        LayoutSVGShape::StrokeGeometry(self)
    }
    fn HitTestStrokeBoundingBox(&self) -> gfx::RectF {
        LayoutSVGShape::HitTestStrokeBoundingBox(self)
    }
    fn StrokeWidth(&self) -> f32 {
        LayoutSVGShape::StrokeWidth(self)
    }
    fn RetainedShape(&self) -> Option<&Arc<SvgShapeData>> {
        LayoutSVGShape::RetainedShape(self)
    }
}

impl ISvgGeometry for SvgLayoutEngine {
    fn Shape<'a>(&self, object: &'a LayoutObject) -> &'a dyn ISvgShape {
        assert!(object.IsSVGShape());
        unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGShape>() }
    }
    fn ObjectBoundingBox(&self, object: &LayoutObject) -> gfx::RectF {
        crate::svg_resources::ObjectBoundingBox(object)
    }
    fn StrokeBoundingBox(&self, object: &LayoutObject) -> gfx::RectF {
        crate::svg_resources::StrokeBoundingBox(object)
    }
    fn DecoratedBoundingBox(&self, object: &LayoutObject) -> gfx::RectF {
        crate::svg_resources::DecoratedBoundingBox(object)
    }
    fn IsObjectBoundingBoxValid(&self, object: &LayoutObject) -> bool {
        crate::svg_resources::IsObjectBoundingBoxValid(object)
    }
    fn ResizeObserverBBoxDiagnostics(&self, object: &LayoutObject) -> (bool, bool) {
        crate::svg_resources::ResizeObserverBBoxDiagnostics(object)
    }
    fn LocalToParentTransform(&self, object: &LayoutObject) -> AffineTransform {
        SvgLocalToParentTransform(object)
    }
    fn HasAdditionalTransform(&self, object: &LayoutObject) -> bool {
        match object.RuntimeClass() {
            LayoutObjectClass::SvgGroup => {
                let group = unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGGroup>() };
                group.HasAdditionalTransform()
            }
            LayoutObjectClass::SvgViewportContainer => {
                // layout_svg_viewport_container.h:64-67.
                let viewport = unsafe {
                    &*(object as *const LayoutObject).cast::<LayoutSVGViewportContainer>()
                };
                viewport.LocalToSVGParentTransform() != viewport.LocalSVGTransform()
            }
            _ => false,
        }
    }
    fn TransformWithoutOrigin(
        &self,
        object: &LayoutObject,
        reference: gfx::RectF,
    ) -> layout_base::internal::layout_input::TransformMatrix {
        use layout_style::style::style_transform::ApplyTransformOrigin;
        crate::svg_viewport::Matrix(crate::svg_viewport::ComputeTransform(
            object,
            reference,
            ApplyTransformOrigin::kExcludeTransformOrigin,
        ))
    }
    fn PaintGeometry(&self, object: &LayoutObject) -> SvgPaintGeometry {
        SvgPaintGeometry(object)
    }
    fn ImagePaintData(&self, object: &LayoutObject) -> Option<SvgImagePaintData> {
        if !object.IsSVGImage() {
            return None;
        }
        Some(unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGImage>() }.PaintData())
    }
    fn ViewportSize(&self, object: &LayoutObject) -> gfx::SizeF {
        crate::svg_viewport::ResolveViewport(object)
    }
    fn Viewport(&self, object: &LayoutObject) -> (gfx::RectF, AffineTransform) {
        let viewport =
            unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGViewportContainer>() };
        assert!(object.IsSVGViewportContainer());
        (viewport.Viewport(), viewport.LocalSVGTransform())
    }
    fn ForeignObjectLocation(&self, object: &LayoutObject) -> foundation::PhysicalOffset {
        unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGForeignObject>() }
            .PhysicalLocation()
    }
    fn TextObjectBoundingBox(&self, object: &LayoutObject) -> gfx::RectF {
        crate::svg_text_visual_rect::ObjectBoundingBox(object)
    }
    fn TextVisualRect(&self, object: &LayoutObject) -> gfx::RectF {
        crate::svg_text_visual_rect::VisualRectInLocalSVGCoordinates(object)
    }
    fn RootVisualOverflowIncludingFilters(&self, object: &LayoutObject) -> PhysicalRect {
        unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGRoot>() }
            .VisualOverflowRectIncludingFilters()
    }
    fn MapLocalToParent(&self, object: &LayoutObject, state: &mut TransformState) {
        crate::svg_visual_rect_mapping::MapLocalToParent(object, state);
    }
    fn MapAncestorToLocal(
        &self,
        object: &LayoutObject,
        ancestor: *const LayoutBoxModelObject,
        state: &mut TransformState,
        mode: layout_base::internal::map_coordinates_flags::MapCoordinatesFlags,
    ) {
        crate::svg_visual_rect_mapping::MapAncestorToLocal(object, ancestor, state, mode);
    }
    fn MapToVisualRect(
        &self,
        object: &LayoutObject,
        ancestor: *const LayoutBoxModelObject,
        state: &mut TransformState,
        flags: VisualRectFlags,
    ) -> bool {
        crate::svg_visual_rect_mapping::MapToVisualRectInAncestorSpaceInternal(
            object, ancestor, state, flags,
        )
    }
}

impl ISvgResourceQueries for SvgLayoutEngine {
    fn TransformReferenceBox(&self, object: &LayoutObject) -> gfx::RectF {
        crate::svg_viewport::ComputeReferenceBox(object)
    }
    fn ReferenceBox(&self, object: &LayoutObject, geometry: GeometryBox) -> gfx::RectF {
        crate::svg_resources::ReferenceBoxForEffects(object, geometry)
    }
    fn ResolveClip(
        &self,
        tree: &LayoutObjectTree,
        object: &LayoutObject,
        reference: &ReferenceClipPathOperation,
    ) -> *const LayoutObject {
        crate::svg_resources::ResolveClipPathTarget(tree, object, reference)
            .map_or(std::ptr::null(), |clip| {
                clip as *const _ as *const LayoutObject
            })
    }
    fn ClipUsesObjectBoundingBox(&self, object: &LayoutObject) -> bool {
        assert!(object.RuntimeClass() == LayoutObjectClass::SvgResourceClipper);
        unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGResourceClipper>() }
            .UsesObjectBoundingBoxUnits()
    }
    fn ClipTransform(&self, object: &LayoutObject) -> AffineTransform {
        assert!(object.RuntimeClass() == LayoutObjectClass::SvgResourceClipper);
        unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGResourceClipper>() }
            .ElementTransformIncludingMotion()
    }
    fn FilteredBounds(&self, tree: &LayoutObjectTree, object: &LayoutObject) -> gfx::RectF {
        crate::svg_resources::ApplyFiltersToRect(
            tree,
            object,
            crate::svg_resources::DecoratedBoundingBox(object),
        )
    }
    fn HasPaintServer(&self, tree: &LayoutObjectTree, object: &LayoutObject, stroke: bool) -> bool {
        crate::svg_resources::HasPaintServer(tree, object, stroke)
    }
}

impl ISvgLayoutEngine for SvgLayoutEngine {
    fn CreateShapePath(&self, shape: &SvgShapeData) -> Arc<dyn NativePath> {
        self.paths.CreateShapePath(shape)
    }
    fn PerformanceOwner(&self) -> &'static str {
        "layout_algo_svg"
    }
    fn UpdateObject(&self, object: &mut LayoutObject, info: &SVGLayoutInfo) -> SVGLayoutResult {
        UpdateSvgObjectLayout(object, info)
    }
    fn ImageChanged(&self, object: &mut LayoutObject) {
        assert!(object.IsSVGImage());
        unsafe { &mut *(object as *mut LayoutObject).cast::<LayoutSVGImage>() }.ImageChanged()
    }
    fn AddRootVisualOverflow(&self, object: &mut LayoutObject) {
        unsafe { &mut *(object as *mut LayoutObject).cast::<LayoutSVGRoot>() }
            .AddSVGContentsVisualOverflow()
    }
    fn RootNaturalDimensions(&self, object: &LayoutObject) -> PhysicalNaturalSizingInfo {
        SvgRootNaturalDimensions(object)
    }
    fn RootSizingInfo(&self, object: &LayoutObject) -> SvgRootSizingInfo {
        QuerySvgRootSizing(object)
    }
    fn SetRootContainer(
        &self,
        object: &mut LayoutObject,
        size: PhysicalSize,
        scale: gfx::Vector2dF,
    ) {
        crate::layout_svg_root::SvgRootSetContainerSize(object, size);
        crate::layout_svg_root::SvgRootSetContainerScale(object, scale);
    }
    fn LayoutRoot(&self, object: &mut LayoutObject, rect: &PhysicalRect) {
        SvgRootLayout(object, rect)
    }
    fn ResolveLength(&self, length: &Length, style: &ComputedStyle, dimension: f32) -> f32 {
        ResolveSvgLength(length, style, dimension)
    }
    fn ComputeScaledFont(&self, object: &LayoutObject, scale: &mut f32) -> *const Font {
        ComputeScaledSvgFont(object, scale)
    }
    fn BuildTextAttributes(
        &self,
        request: &SvgTextAttributesBuildRequest<'_>,
    ) -> SvgTextAttributesBuildResult {
        self.attributes.Build(request)
    }
    fn LayoutText(
        &self,
        input: SvgTextLayoutInput<'_>,
        items: &mut [FragmentItemWithOffset],
    ) -> PhysicalSize {
        self.text.Layout(input, items)
    }
}
