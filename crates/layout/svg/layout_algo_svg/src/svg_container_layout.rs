// Source: Chromium SVGContentContainer::Layout. The existing fragment ABI uses
// LayoutBox storage, but SVG descendants are independently updated in SVG user
// coordinates. They never enter BlockLayoutAlgorithm or CSS in-flow placement.
// As for LayoutSVGRoot, descendants retain their own fragments. The boundary
// exports those children; they are not CSS inline/block children of this box.
#![allow(non_snake_case)]
use foundation::blink_geometry::transforms::affine_transform::AffineTransform;
use foundation::LayoutUnit;
use layout_base::box_fragment_builder::BoxFragmentBuilder;
use layout_base::internal::block_node::BlockNode;
use layout_base::internal::constraint_space_builder::ConstraintSpaceBuilder;
use layout_base::internal::layout_box::LayoutBox;
use layout_base::internal::layout_object::{LayoutObject, MarkingBehavior};
use layout_base::internal::svg_layout_info::{SVGLayoutInfo, SVGLayoutResult};
use layout_geometry::geometry::{fragment_geometry::FragmentGeometry, logical_size::LogicalSize};

/// SVGTransformChangeDetector::ComputeChange == kFull
/// (core/layout/svg/transform_helper.h:74-94). Translation leaves the scale
/// unchanged, as does any change preserving both basis-vector lengths.
pub(crate) fn ScaleFactorChanged(old: AffineTransform, new: AffineTransform) -> bool {
    old != new
        && (old.XScaleSquared() != new.XScaleSquared()
            || old.YScaleSquared() != new.YScaleSquared())
}

/// SVGContentContainer::Layout and ShouldForceLayoutChild
/// (core/layout/svg/svg_content_container.cc:119-131,150-179).
/// Referenced markers are laid out before their client, even when the
/// client itself is clean. A skipped child retains its viewport dependency.
pub(crate) fn LayoutChild(child: &mut LayoutObject, info: &SVGLayoutInfo) -> bool {
    if info.force_layout
        || info.scale_factor_changed
        || (info.viewport_changed && child.HasViewportDependence())
    {
        child.SetNeedsLayoutWithMarking(
            &raw const layout_base::internal::layout_invalidation_reason::kSvgChanged,
            MarkingBehavior::kMarkOnlyThis,
        );
    }
    let marker_depends_on_viewport =
        crate::svg_resources::LayoutMarkerResourcesIfNeeded(child, info);
    if child.NeedsLayout() {
        let result = child.UpdateSVGLayout(info);
        child.SetHasViewportDependence(result.has_viewport_dependence);
    }
    marker_depends_on_viewport || child.HasViewportDependence()
}

pub(crate) fn LayoutContainer(
    object: &mut LayoutObject,
    info: &SVGLayoutInfo,
    width: f32,
    height: f32,
) -> SVGLayoutResult {
    let object_ptr = object as *mut LayoutObject;
    let style = object.StyleRef();
    let direction = style.GetWritingDirection();
    let mut constraints = ConstraintSpaceBuilder::new_without_parent_space(
        style.GetWritingMode(),
        direction,
        true,
        true,
        false,
    );
    let size = LogicalSize::new(
        LayoutUnit::FromFloatRound(width.max(0.0)),
        LayoutUnit::FromFloatRound(height.max(0.0)),
    );
    constraints.SetAvailableSize(size);
    let space = constraints.ToConstraintSpace();
    let node = BlockNode::new(object_ptr.cast());
    let geometry = FragmentGeometry {
        border_box_size: size,
        ..Default::default()
    };
    let mut builder =
        BoxFragmentBuilder::new(node.into(), style, &space, direction, std::ptr::null());
    builder.SetInitialFragmentGeometry(&geometry);
    builder.SetIsNewFormattingContext(true);
    let mut child = object.SlowFirstChild();
    let mut viewport_dependence = false;
    let mut affects_vector_effect = false;
    while let Some(child_object) = unsafe { child.as_mut() } {
        viewport_dependence |= LayoutChild(child_object, info);
        affects_vector_effect |= child_object.TransformAffectsVectorEffect();
        child = child_object.NextSibling();
    }
    // SVGContentContainer::Layout updates retained bounds after all children.
    let bounds_changed = unsafe {
        &mut *(object as *mut LayoutObject).cast::<crate::layout_svg_group::LayoutSVGGroup>()
    }
    .UpdateObjectBounds();
    // LayoutSVGContainer::UpdateAfterSVGLayout (layout_svg_container.cc:94-102).
    if object.EverHadLayout() && (object.SelfNeedsFullLayout() || bounds_changed) {
        crate::svg_resources::InvalidateEffects(object);
    }
    // A view-box relative transform can change even if all children
    // have fixed geometry (layout_svg_container.cc:81-88,102-107).
    if object.IsSVGTransformableContainer() {
        viewport_dependence |= crate::svg_viewport::UpdateTransformForReferenceBox(
            object, info.viewport_changed, bounds_changed,
        );
    }
    let result = builder.ToBoxFragment();
    unsafe { &mut *(object as *mut LayoutObject).cast::<LayoutBox>() }
        .SetCachedLayoutResult(result, 0);
    // layout_svg_container.cc:115-120. Fold the flag into the child walk.
    if !object.IsSVGHiddenContainer() {
        object.SetTransformAffectsVectorEffect(affects_vector_effect);
    }
    object.ClearNeedsLayout();
    SVGLayoutResult::new(true, viewport_dependence)
}

/// SVGContentContainer::ComputeVisualOverflowRectIncludingFilters, projected
/// at the existing Layout -> Paint boundary after child SVG layout has
/// completed.  SVG containers own an anonymous zero-sized NG fragment, so its
/// CSS ink overflow is not their SVG visual rect.
pub(crate) fn VisualRect(object: &LayoutObject) -> gfx::RectF {
    if object.IsSVGHiddenContainer() {
        return gfx::RectF::default();
    }
    if object.IsSVGShape() {
        return unsafe {
            &*(object as *const LayoutObject).cast::<crate::layout_svg_shape::LayoutSVGShape>()
        }
        .DecoratedBoundingBox();
    }
    if object.IsSVGImage() {
        return crate::svg_resources::DecoratedBoundingBox(object);
    }
    if object.IsSVGText() || object.IsSVGInline() || object.IsSVGInlineText() {
        return crate::svg_text_visual_rect::VisualRectInLocalSVGCoordinates(object);
    }
    if !object.IsSVGContainer() {
        return gfx::RectF::default();
    }
    let mut bounds = gfx::RectF::default();
    let mut child = object.SlowFirstChild();
    while let Some(child_object) = unsafe { child.as_ref() } {
        let child_bounds = VisualRect(child_object);
        if !child_bounds.IsEmpty() {
            bounds.Union(
                child_object
                    .LocalToSVGParentTransform()
                    .MapRect(child_bounds),
            );
        }
        child = child_object.NextSibling();
    }
    bounds
}

// SVGContentContainer::ComputeVisualOverflowRectIncludingFilters cc:225-240,
// and svg_content_container.cc:37-54. This is the source bounds traversal of
// native content, used by the SVGRoot virtual; no hit-test tree is projected.
pub(crate) fn ContentVisualOverflowIncludingFilters(root: &LayoutObject) -> gfx::RectF {
    let mut bounds = gfx::RectF::default();
    let mut child = root.SlowFirstChild();
    while let Some(object) = unsafe { child.as_ref() } {
        child = object.NextSibling();
        if !crate::svg_resources::IsObjectBoundingBoxValid(object) {
            continue;
        }
        let local = if object.IsSVGContainer() && !object.IsSVGForeignObject() {
            ContentVisualOverflowIncludingFilters(object)
        } else {
            crate::svg_resources::DecoratedBoundingBox(object)
        };
        let filtered =
            layout_base::internal::layout_pass_scope::LayoutPassScope::WithSVGResourceTree(
                |tree| crate::svg_resources::ApplyFiltersToRect(tree, object, local),
            )
            .unwrap_or_else(|| {
                assert!(
                    !object.StyleRef().HasFilter(),
                    "SVG filter bounds need the native resource query scope"
                );
                local
            });
        bounds.Union(object.LocalToSVGParentTransform().MapRect(filtered));
    }
    bounds
}
