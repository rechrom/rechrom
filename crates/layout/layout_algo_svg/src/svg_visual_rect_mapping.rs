//! SVG overrides of LayoutObject::MapToVisualRectInAncestorSpaceInternal and
//! their shared SVGLayoutSupport::MapToVisualRectInAncestorSpace, Chromium
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! core/layout/svg/layout_svg_model_object.cc:110-122,
//! core/layout/svg/layout_svg_block.cc:191-207 and
//! core/layout/svg/svg_layout_support.cc:86-178.
//! Installed as `svg_support.map_to_visual_rect` and reached from
//! LayoutObject's visual-rect virtual dispatch for every SVG child that is
//! not a LayoutInline or LayoutText (those keep their own HTML bodies, as
//! LayoutSVGInline and LayoutSVGInlineText do not override it).

use foundation::blink_geometry::transforms::affine_transform::AffineTransform;
use foundation::graphics_types::graphics::visual_rect_flags::{VisualRectFlag, VisualRectFlags};
use foundation::{DynamicTo, PhysicalRect, TransformState};
use layout_base::internal::layout_box::LayoutBox;
use layout_base::internal::layout_box_model_object::LayoutBoxModelObject;
use layout_base::internal::layout_object::{LayoutObject, LayoutObjectClass};
use layout_geometry::geometry::physical_rect::PhysicalRectExt;

use crate::layout_svg_foreign_object::LayoutSVGForeignObject;
use crate::layout_svg_root::LayoutSVGRoot;

/// LayoutSVGModelObject::MapToVisualRectInAncestorSpaceInternal
/// (layout_svg_model_object.cc:110-122) and
/// LayoutSVGBlock::MapToVisualRectInAncestorSpaceInternal
/// (layout_svg_block.cc:191-207), selected by the most-derived class.
pub(crate) fn MapToVisualRectInAncestorSpaceInternal(
    object: &LayoutObject,
    ancestor: *const LayoutBoxModelObject,
    transform_state: &mut TransformState,
    visual_rect_flags: VisualRectFlags,
) -> bool {
    transform_state.Flatten();
    let mut rect =
        PhysicalRect::FastAndLossyFromRectF(&transform_state.LastPlanarQuad().BoundingBox());
    // LayoutSVGBlock: convert from local HTML coordinates to local SVG
    // coordinates (layout_svg_block.cc:199-200).
    match object.RuntimeClass() {
        LayoutObjectClass::SvgForeignObject => {
            let foreign = unsafe {
                &*(object as *const LayoutObject).cast::<LayoutSVGForeignObject>()
            };
            rect.Move(&foreign.PhysicalLocation());
        }
        LayoutObjectClass::SvgText => {
            let box_ = unsafe { DynamicTo::<LayoutBox>(object as *const LayoutObject).as_ref() }
                .expect("LayoutSVGText is a LayoutSVGBlock");
            rect.Move(&box_.PhysicalLocation());
        }
        _ => {}
    }
    // Apply other mappings on local SVG coordinates.
    let local = gfx::RectF::from(rect);
    let retval =
        MapToVisualRectInAncestorSpace(object, ancestor, &local, &mut rect, visual_rect_flags);
    transform_state.SetQuad(gfx::QuadF::from(gfx::RectF::from(rect)));
    retval
}

/// SVGLayoutSupport::ApplyFiltersToRect (svg_layout_support.cc:86-102) on
/// the object's native effect-bounds owner.
fn ApplyFiltersToRect(object: &LayoutObject, rect: gfx::RectF) -> gfx::RectF {
    if !object.StyleRef().HasFilter() {
        return rect;
    }
    layout_base::internal::layout_pass_scope::LayoutPassScope::WithSVGResourceTree(|tree| {
        crate::svg_resources::ApplyFiltersToRect(tree, object, rect)
    })
    .unwrap_or_else(|| gfx::RectF::from(foundation::InfiniteIntRect()))
}

/// svg_layout_support.cc:104-118.
fn MapToSVGRootIncludingFilter(object: &LayoutObject, local_visual_rect: &gfx::RectF) -> gfx::RectF {
    debug_assert!(object.IsSVGChild());
    let mut visual_rect = *local_visual_rect;
    let mut parent = object;
    while !parent.IsSVGRoot() {
        visual_rect = ApplyFiltersToRect(parent, visual_rect);
        visual_rect = parent.LocalToSVGParentTransform().MapRect(visual_rect);
        parent = unsafe { &*parent.Parent() };
    }
    root(parent).ContentTransform().MapRect(visual_rect)
}

/// svg_layout_support.cc:120-137.
fn ComputeTransformToSVGRoot<'a>(
    object: &'a LayoutObject,
    root_border_box_transform: &mut AffineTransform,
    filter_skipped: &mut bool,
) -> &'a LayoutSVGRoot {
    debug_assert!(object.IsSVGChild());
    let mut parent = object;
    while !parent.IsSVGRoot() {
        if parent.StyleRef().HasFilter() {
            *filter_skipped = true;
        }
        root_border_box_transform.PostConcat(parent.LocalToSVGParentTransform());
        parent = unsafe { &*parent.Parent() };
    }
    let svg_root = root(parent);
    // LayoutSVGRoot::LocalToBorderBoxTransform: the root's content
    // transform (BuildLocalToBorderBoxTransform, layout_svg_root.cc:434-454).
    root_border_box_transform.PostConcat(svg_root.ContentTransform());
    svg_root
}

fn root(object: &LayoutObject) -> &LayoutSVGRoot {
    assert!(object.RuntimeClass() == LayoutObjectClass::SvgRoot);
    unsafe { &*(object as *const LayoutObject).cast::<LayoutSVGRoot>() }
}

/// SVGLayoutSupport::MapToVisualRectInAncestorSpace,
/// svg_layout_support.cc:139-178.
fn MapToVisualRectInAncestorSpace(
    object: &LayoutObject,
    ancestor: *const LayoutBoxModelObject,
    local_visual_rect: &gfx::RectF,
    result_rect: &mut PhysicalRect,
    visual_rect_flags: VisualRectFlags,
) -> bool {
    let mut root_border_box_transform = AffineTransform::default();
    let mut filter_skipped = false;
    let svg_root =
        ComputeTransformToSVGRoot(object, &mut root_border_box_transform, &mut filter_skipped);

    let adjusted_rect =
        if filter_skipped && !visual_rect_flags.Has(VisualRectFlag::kIgnoreFilters) {
            MapToSVGRootIncludingFilter(object, local_visual_rect)
        } else {
            root_border_box_transform.MapRect(*local_visual_rect)
        };

    *result_rect = if adjusted_rect.IsEmpty() {
        PhysicalRect::default()
    } else {
        // Use ToEnclosingRect because we cannot properly apply subpixel offset
        // of the SVGRoot since we don't know the desired subpixel accumulation
        // at this point.
        PhysicalRect::from(gfx::ToEnclosingRect(adjusted_rect))
    };

    // Apply initial viewport clip.
    if svg_root.ClipsToContentBox() {
        let clip_rect = svg_root.OverflowClipRect();
        if visual_rect_flags.Has(VisualRectFlag::kEdgeInclusive) {
            if !result_rect.InclusiveIntersect(&clip_rect) {
                return false;
            }
        } else {
            result_rect.Intersect(&clip_rect);
        }
    }
    let svg_root: &LayoutObject = svg_root;
    svg_root.MapToVisualRectInAncestorSpacePhysical(ancestor, result_rect, visual_rect_flags)
}
