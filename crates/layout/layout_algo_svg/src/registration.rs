#![allow(non_snake_case)]

use foundation::{MakeGarbageCollected};
use foundation::{Length};
use layout_base::fragment_items_builder::FragmentItemsBuilder;
use layout_base::internal::fragment_item_with_offset_fwd::FragmentItemWithOffsetList;
use layout_base::internal::inline_node::InlineNode;
use layout_base::internal::layout_input::NodeKind;
use layout_base::internal::layout_object_factory_set::LayoutObjectCreation;
use layout_base::internal::layout_object::{LayoutObject, LayoutObjectClass};
use layout_base::internal::svg_layout_info::{SVGLayoutInfo, SVGLayoutResult};
use layout_base::internal::svg_text_attributes_request::{
    SvgTextAttributesBuildRequest, SvgTextAttributesBuildResult,
};
use layout_base::internal::svg_resource_hooks::SvgResourceHooks;
use layout_base::layout_registry::LayoutRegistry;
use layout_style::style::computed_style::ComputedStyle;

use crate::block_style::{SquaredLocalSvgTextScale, UpdateSvgBlockStyle};
use crate::layout_svg_foreign_object::LayoutSVGForeignObject;
use crate::layout_svg_group::{LayoutSVGGroup, SvgGroupAddChild};
use crate::layout_svg_hidden_container::LayoutSVGHiddenContainer;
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
use crate::layout_svg_image::LayoutSVGImage;
use crate::layout_svg_shape::LayoutSVGShape;
use crate::layout_svg_text::{
    LayoutSVGText, SvgTextAddChild, SvgTextInsertedIntoTree, SvgTextRemoveChild,
    SvgTextSetNeedsMetricsUpdate, SvgTextWillBeRemovedFromTree,
};
use crate::layout_svg_text_path::LayoutSVGTextPath;
use crate::layout_svg_tspan::LayoutSVGTSpan;
use crate::layout_svg_viewport_container::LayoutSVGViewportContainer;
use crate::svg_length_functions::ValueForLengthWithStyle;
use crate::svg_text_layout_algorithm::SvgTextLayoutAlgorithm;
use crate::svg_text_layout_attributes_builder::SvgTextLayoutAttributesBuilder;
use crate::svg_text_scale::CalculateScreenFontSizeScalingFactor;

// cpp: layoutng_svg/assembly.cc:26-57
// Text::CreateTextLayoutObject inside SVG text and the SVG element classes'
// CreateLayoutObject overrides, over the real node.
fn CreateSvgObject(creation: &LayoutObjectCreation<'_>, _style: &ComputedStyle) -> *mut LayoutObject {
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

// cpp: layoutng_svg/assembly.cc:72-87
fn BuildSvgTextAttributes(
    request: &SvgTextAttributesBuildRequest<'_>,
    result: &mut SvgTextAttributesBuildResult,
) {
    let _trace = browser_tracing::span("layout", "layout_algo_svg.BuildTextAttributes");
    let mut builder = SvgTextLayoutAttributesBuilder::new(request.node);
    builder.Build(request.text, request.items);
    if request.include_ifc_offsets {
        result
            .ifc_text_content_offsets
            .reserve(builder.ResolvedCharacterCount());
        for index in 0..builder.ResolvedCharacterCount() {
            result
                .ifc_text_content_offsets
                .push(builder.IfcTextContentOffsetAt(index));
        }
    }
    result.data = builder.CreateSvgInlineNodeData();
}

// cpp: layoutng_svg/assembly.cc:99-104
fn LayoutSvgText(
    node: *const InlineNode,
    builder: *const FragmentItemsBuilder,
    items: *mut FragmentItemWithOffsetList,
) -> foundation::PhysicalSize {
    let _trace = browser_tracing::span("layout", "layout_algo_svg.TextLayout");
    let node = unsafe { &*node };
    let builder = unsafe { &*builder };
    let items = unsafe { &mut *items };
    SvgTextLayoutAlgorithm::new(node.clone(), builder.GetWritingMode()).Layout(builder, items)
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

// cpp: layoutng_svg/assembly.h:2-2
// cpp: layoutng_svg/assembly.cc:107-120
pub fn Register(registry: &mut LayoutRegistry) {
    registry.objects.svg_context_reference_box = Some(crate::svg_resources::ObjectBoundingBox);
    registry.objects.svg_marker_paints = Some(|object| {
        if object.RuntimeClass() != LayoutObjectClass::SvgShape {
            return Vec::new();
        }
        unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGShape>() }.MarkerPaints()
    });
    // SVGResources and the LayoutSVGResource* classes for base readers
    // (layout_base::internal::svg_resource_hooks).
    registry.objects.svg_resources = Some(SvgResourceHooks {
        client_style_did_change: crate::svg_resources::ClientStyleDidChange,
        client_will_be_destroyed: crate::svg_resources::ClientWillBeDestroyed,
        resource_invalidation: crate::svg_resources::ApplySVGResourceInvalidation,
        clip_path_content: |client, reference, reference_box| {
            crate::svg_resources::GetClipper(client, reference)?.ClipContent(reference_box)
        },
        clip_path_resource: |client, reference| {
            crate::svg_resources::GetClipper(client, reference).map_or(std::ptr::null(), |clipper| {
                let object: &LayoutObject = clipper;
                object as *const LayoutObject
            })
        },
        mask_resource: |client, mask| {
            crate::svg_resources::GetMasker(client, mask).map_or(std::ptr::null(), |masker| {
                let object: &LayoutObject = masker;
                object as *const LayoutObject
            })
        },
        mask_content: |client, mask, reference_box| {
            crate::svg_resources::GetMasker(client, mask)?.CreatePaintRecord(client, reference_box)
        },
        filter_data: |client, reference, reference_box| {
            crate::svg_resources::GetFilter(client, reference)?.FilterData(client, reference_box)
        },
        paint_server_shader: |client, slot, reference_box, opacity| {
            crate::svg_resources::GetPaintServer(client, slot)?
                .ShaderFor(client, reference_box, opacity)
        },
        marker: |client, slot| {
            crate::svg_resources::GetMarker(client, slot).map_or(std::ptr::null(), |marker| {
                let object: &LayoutObject = marker;
                object as *const LayoutObject
            })
        },
    });
    registry.algorithms.svg_support.performance_owner = Some("layout_algo_svg");
    let svg = &mut registry.algorithms.svg_support;
    svg.hit_test_reference_box = Some(crate::svg_resources::ReferenceBoxForEffects);
    svg.hit_test_resolve_clip = Some(|tree, object, reference| {
        crate::svg_resources::ResolveClipPathTarget(tree, object, reference)
            .map_or(std::ptr::null(), |clip| {
                clip as *const _ as *const LayoutObject
            })
    });
    svg.hit_test_clip_units = Some(|object| {
        assert!(object.RuntimeClass() == LayoutObjectClass::SvgResourceClipper);
        unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGResourceClipper>() }
            .UsesObjectBoundingBoxUnits()
    });
    svg.hit_test_clip_transform = Some(|object| {
        assert!(object.RuntimeClass() == LayoutObjectClass::SvgResourceClipper);
        unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGResourceClipper>() }
            .ElementTransformIncludingMotion()
    });
    svg.hit_test_path = Some(|object| {
        assert!(object.IsSVGShape());
        unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGShape>() }.GetPath()
    });
    svg.hit_test_shape_empty = Some(|object| {
        assert!(object.IsSVGShape());
        unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGShape>() }.IsShapeEmpty()
    });
    svg.hit_test_fill_geometry = Some(|object| {
        assert!(object.IsSVGShape());
        unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGShape>() }.FillGeometry()
    });
    svg.hit_test_stroke_geometry = Some(|object| {
        assert!(object.IsSVGShape());
        unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGShape>() }.StrokeGeometry()
    });
    svg.hit_test_stroke_bounds = Some(|object| {
        assert!(object.IsSVGShape());
        unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGShape>() }
            .HitTestStrokeBoundingBox()
    });
    svg.hit_test_stroke_width = Some(|object| {
        assert!(object.IsSVGShape());
        unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGShape>() }.StrokeWidth()
    });
    svg.hit_test_object_bounds_valid = Some(crate::svg_resources::IsObjectBoundingBoxValid);
    svg.hit_test_viewport = Some(|object| {
        let viewport =
            unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGViewportContainer>() };
        assert!(object.IsSVGViewportContainer());
        (viewport.Viewport(), viewport.LocalSVGTransform())
    });
    svg.hit_test_root_transform = Some(|object| {
        assert!(object.IsSVGRoot());
        unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGRoot>() }.ContentTransform()
    });
    svg.hit_test_filtered_bounds = Some(|tree, object| {
        crate::svg_resources::ApplyFiltersToRect(
            tree,
            object,
            crate::svg_resources::DecoratedBoundingBox(object),
        )
    });
    svg.hit_test_has_paint_server = Some(crate::svg_resources::HasPaintServer);
    registry.objects.svg = Some(CreateSvgObject);
    registry.objects.svg_quads_in_ancestor = Some(crate::svg_resources::QuadsInAncestor);
    registry.objects.svg_block_text_scale = Some(SquaredLocalSvgTextScale);
    registry.objects.update_svg_block_style = Some(UpdateSvgBlockStyle);
    registry.objects.svg_group_add_child = Some(SvgGroupAddChild);
    registry.objects.svg_shape_style_did_change =
        Some(crate::layout_svg_shape::SvgShapeStyleDidChange);
    registry.objects.svg_image_style_did_change =
        Some(crate::layout_svg_image::SvgImageStyleDidChange);
    registry.objects.svg_container_style_did_change =
        Some(crate::layout_svg_group::SvgContainerStyleDidChange);
    registry.objects.svg_is_child_allowed = Some(SvgIsChildAllowed);
    registry.objects.svg_text_add_child = Some(SvgTextAddChild);
    registry.objects.svg_text_remove_child = Some(SvgTextRemoveChild);
    registry.objects.svg_text_inserted_into_tree = Some(SvgTextInsertedIntoTree);
    registry.objects.svg_text_will_be_removed_from_tree = Some(SvgTextWillBeRemovedFromTree);
    registry.objects.svg_text_needs_metrics_update = Some(SvgTextSetNeedsMetricsUpdate);
    registry.objects.svg_inline_text_update_scaled_font = Some(SvgInlineTextUpdateScaledFont);
    registry.objects.svg_inline_text_scaled_font = Some(SvgInlineTextScaledFont);
    registry.objects.svg_inline_text_scaling_factor = Some(SvgInlineTextScalingFactor);
    registry.objects.svg_root_add_child = Some(SvgRootAddChild);
    registry.objects.svg_root_remove_child = Some(SvgRootRemoveChild);
    registry.objects.svg_root_children = Some(SvgRootChildren);
    registry.algorithms.svg_support.object_bounding_box =
        Some(crate::svg_resources::ObjectBoundingBox);
    registry
        .algorithms
        .svg_support
        .resize_observer_bbox_diagnostics =
        Some(crate::svg_resources::ResizeObserverBBoxDiagnostics);
    registry.algorithms.svg_support.stroke_bounding_box =
        Some(crate::svg_resources::StrokeBoundingBox);
    registry.algorithms.svg_support.retained_shape = Some(|object| {
        if !object.IsSVGShape() {
            return None;
        }
        unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGShape>() }.RetainedShape()
    });
    registry.algorithms.svg_support.retained_image = Some(|object| {
        if !object.IsSVGImage() {
            return None;
        }
        Some(unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGImage>() }.PaintData())
    });
    registry.algorithms.svg_support.image_changed = Some(|object| {
        assert!(object.IsSVGImage());
        unsafe { &mut *(object as *mut LayoutObject).cast::<LayoutSVGImage>() }.ImageChanged()
    });
    registry
        .algorithms
        .svg_support
        .foreign_object_physical_location = Some(|object| {
        unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGForeignObject>() }
            .PhysicalLocation()
    });
    registry.algorithms.svg_support.decorated_bounding_box =
        Some(crate::svg_resources::DecoratedBoundingBox);
    registry.algorithms.svg_support.root_add_visual_overflow = Some(|object| {
        unsafe { &mut *(object as *mut LayoutObject).cast::<LayoutSVGRoot>() }
            .AddSVGContentsVisualOverflow()
    });
    registry
        .algorithms
        .svg_support
        .root_visual_overflow_including_filters = Some(|object| {
        unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGRoot>() }
            .VisualOverflowRectIncludingFilters()
    });
    registry.algorithms.svg_support.update_object = Some(UpdateSvgObjectLayout);
    registry.algorithms.svg_support.map_to_visual_rect =
        Some(crate::svg_visual_rect_mapping::MapToVisualRectInAncestorSpaceInternal);
    registry.algorithms.svg_support.local_to_parent_transform = Some(SvgLocalToParentTransform);
    registry.algorithms.svg_support.paint_geometry = Some(SvgPaintGeometry);
    registry.algorithms.svg_support.text_object_bounding_box =
        Some(crate::svg_text_visual_rect::ObjectBoundingBox);
    registry.algorithms.svg_support.text_visual_rect =
        Some(crate::svg_text_visual_rect::VisualRectInLocalSVGCoordinates);
    registry.algorithms.svg_support.viewport_size = Some(crate::svg_viewport::ResolveViewport);
    registry.algorithms.svg_support.root_natural_dimensions = Some(SvgRootNaturalDimensions);
    registry.algorithms.svg_support.root_sizing_info = Some(QuerySvgRootSizing);
    registry.algorithms.svg_support.set_root_container_size =
        Some(crate::layout_svg_root::SvgRootSetContainerSize);
    registry.algorithms.svg_support.set_root_container_scale =
        Some(crate::layout_svg_root::SvgRootSetContainerScale);
    registry.algorithms.svg_support.layout_root = Some(SvgRootLayout);
    registry.algorithms.svg_support.compute_scaled_font = Some(ComputeScaledSvgFont);
    registry.algorithms.svg_support.screen_font_scale = Some(CalculateScreenFontSizeScalingFactor);
    registry.algorithms.svg_support.resolve_length = Some(ResolveSvgLength);
    registry.algorithms.svg_support.build_text_attributes = Some(BuildSvgTextAttributes);
    registry.algorithms.svg_support.layout_text = Some(LayoutSvgText);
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
        // LayoutSVGShape::LocalSVGTransform (the element's CalculateTransform
        // over its style transform, layout_svg_shape.cc UpdateSVGLayout). As
        // PaintPropertyTreeBuilder's NeedsTransformForSVGChild, an identity
        // transform needs no SVG local Transform node.
        LayoutObjectClass::SvgShape => {
            let transform = SvgLocalToParentTransform(object);
            (
                (!transform.IsIdentity()).then(|| crate::svg_viewport::Matrix(transform)),
                None,
                Some(crate::svg_resources::DecoratedBoundingBox(object)),
            )
        }
        // LayoutSVGImage::LocalSVGTransform and
        // VisualRectInLocalSVGCoordinates (its object bounding box,
        // layout_svg_image.h).
        LayoutObjectClass::SvgImage => {
            let transform = SvgLocalToParentTransform(object);
            (
                (!transform.IsIdentity()).then(|| crate::svg_viewport::Matrix(transform)),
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
