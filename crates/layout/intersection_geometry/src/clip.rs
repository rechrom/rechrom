//! Clip through the intermediate scrollers and finally the observation root.
use crate::bounds::{as_box, object_to_view, root_rect, Relationship, RootAndTarget};
use foundation::graphics_types::graphics::visual_rect_flags::{VisualRectFlag, VisualRectFlags};
use foundation::{DynamicTo, PhysicalRect};
use intersection_observer::{
    geometry_flags as F, ApplyMargin, CachedRects, RequiredIntersectionMechanism as Required,
};
use layout_base::internal::layout_view::LayoutView;
use layout_base::internal::{
    layout_box::LayoutBox, layout_box_model_object::LayoutBoxModelObject,
    layout_object::LayoutObject,
};
use layout_base::layout_engine::NativeIntersectionFrames;
use layout_geometry::geometry::physical_rect::PhysicalRectExt;

fn offset_scrolled_contents(box_: &LayoutBox, rect: &mut gfx::RectF) {
    let area = unsafe { box_.GetScrollableArea().as_ref() }.expect("native scroll container area");
    let position = area.ScrollPosition().OffsetFromOrigin();
    rect.Offset(-position.x(), -position.y());
}
fn apply_clip(
    target: &LayoutObject,
    ancestor: &LayoutBox,
    root: &LayoutObject,
    root_rect: gfx::RectF,
    unclipped: &mut gfx::RectF,
    intersection: &mut gfx::RectF,
    scroll_margin: &[foundation::Length],
    ignore_local_clip_path: bool,
    root_scrolls_target: bool,
    use_cache: bool,
    cache: &mut CachedRects,
    flags: u32,
) -> Result<bool, Required> {
    let mut visual = VisualRectFlags::default();
    for flag in [
        VisualRectFlag::kEdgeInclusive,
        VisualRectFlag::kDontApplyMainFrameOverflowClip,
        VisualRectFlag::kUsePreciseClipPath,
    ] {
        visual.Add(flag);
    }
    if flags & F::RESPECT_FILTERS == 0 {
        visual.Add(VisualRectFlag::kIgnoreFilters);
    }
    if ignore_local_clip_path {
        visual.Add(VisualRectFlag::kIgnoreLocalClipPath);
    }
    let mut intersects = if use_cache {
        cache.does_intersect
    } else {
        target.MapToVisualRectInAncestorSpaceFloat(
            ancestor as *const LayoutBox as *const LayoutBoxModelObject,
            unclipped,
            visual,
        )
    };
    if !use_cache && ancestor.IsScrollContainer() && !root_scrolls_target {
        offset_scrolled_contents(ancestor, unclipped);
    }
    cache.unscrolled_unclipped_intersection_rect = *unclipped;
    cache.does_intersect = intersects;
    *intersection = gfx::RectF::default();
    if intersects {
        if root_scrolls_target {
            offset_scrolled_contents(ancestor, unclipped);
        } else {
            // SVG viewport replacement transforms need their canonical paint
            // property projection; never silently treat that transform as identity.
            if ancestor.IsSVGRoot() {
                return Err(Required::ReplacedContentTransform);
            }
        }
        let mut clip = root_rect;
        if !scroll_margin.is_empty() && root.IsScrollContainer() {
            let reference = clip.size();
            ApplyMargin(
                &mut clip,
                scroll_margin,
                root.StyleRef().EffectiveZoom(),
                reference,
            );
        }
        *intersection = *unclipped;
        intersects &= intersection.InclusiveIntersect(&clip);
    }
    Ok(intersects)
}
pub(super) fn clip_to_root(
    relation: &RootAndTarget,
    root_rect: gfx::RectF,
    unclipped: &mut gfx::RectF,
    intersection: &mut gfx::RectF,
    scroll_margin: &[foundation::Length],
    use_cache: bool,
    cache: &mut CachedRects,
    flags: u32,
) -> Result<bool, Required> {
    let Some(root_box) = as_box(relation.root) else {
        return Ok(false);
    };
    let mut target = relation.target;
    let mut ignore_local = false;
    for scroller in &relation.intermediate_scrollers {
        // intersection_geometry.cc:729-733 also intersects the scroller rect
        // with ClipPathClipper::LocalClipPathBoundingBox. That core/paint
        // clipper lives in PrePaint, above this Layout query, so the scroller
        // is clipped by its overflow clip only, as the slow visual-rect path
        // (no kUseGeometryMapper) ignores clip-path everywhere else.
        let rect = gfx::RectF::from(scroller.OverflowClipRect());
        if !apply_clip(
            target,
            scroller,
            scroller,
            rect,
            unclipped,
            intersection,
            scroll_margin,
            ignore_local,
            true,
            use_cache,
            cache,
            flags,
        )? {
            return Ok(false);
        }
        *unclipped = *intersection;
        target = scroller;
        ignore_local = true;
    }
    apply_clip(
        target,
        root_box,
        relation.root,
        root_rect,
        unclipped,
        intersection,
        scroll_margin,
        ignore_local,
        relation.root_scrolls_target,
        use_cache,
        cache,
        flags,
    )
}

/// LayoutView::MapToVisualRectInAncestorSpaceInternal, layout_view.cc:501-527.
/// A scroll margin can enlarge the scroller clip, but the embedded view
/// still clips at the frame boundary before the owner's border is added.
fn embedded_rect(view: &LayoutObject, rect: gfx::RectF) -> Option<PhysicalRect> {
    let view = unsafe { DynamicTo::<LayoutView>(view).as_ref() }?;
    let mut rect = PhysicalRect::EnclosingRect(&rect);
    if !rect.InclusiveIntersect(&view.ViewRect()) {
        return None;
    }
    rect.ExpandEdgesToPixelBoundaries();
    Some(rect)
}

/// Split Blink's container walk at each document boundary. ApplyClip still
/// maps the actual target rect through each document's own scrollers and
/// transforms. Only the outermost view receives the implicit root margin.
/// intersection_geometry.cc:378-407, 712-759 and layout_view.cc:322-380.
pub(super) fn clip_through_frames(
    frames: &dyn NativeIntersectionFrames,
    relation: &RootAndTarget,
    outer_rect: gfx::RectF,
    unclipped: &mut gfx::RectF,
    intersection: &mut gfx::RectF,
    scroll_margin: &[foundation::Length],
    cache: &mut CachedRects,
    flags: u32,
) -> Result<Option<gfx::Transform>, Required> {
    if !clip_to_root(
        relation,
        root_rect(relation.root),
        unclipped,
        intersection,
        scroll_margin,
        false,
        cache,
        flags,
    )? {
        return Ok(None);
    }
    let Some(mut rect) = embedded_rect(relation.root, *intersection) else {
        return Ok(None);
    };
    let mut target_to_root = gfx::Transform::default();
    let mut status = Ok(false);
    let reached_root = frames.VisitOwners(|tree, owner_id, outermost| {
        let Some(owner) = tree.GetLayoutObjectForNode(owner_id) else {
            return false;
        };
        let Some(owner_box) = as_box(owner) else {
            return false;
        };
        let root = tree.Root();
        let relation = RootAndTarget::new(root, owner, !scroll_margin.is_empty());
        if relation.relationship == Relationship::Invalid {
            return false;
        }
        let offset = owner_box.PhysicalContentBoxRect().offset;
        rect.Move(&offset);
        *unclipped = gfx::RectF::from(rect);
        let clip = if outermost {
            outer_rect
        } else {
            root_rect(root)
        };
        status = clip_to_root(
            &relation,
            clip,
            unclipped,
            intersection,
            scroll_margin,
            false,
            cache,
            flags,
        );
        if !matches!(status, Ok(true)) {
            return false;
        }
        let mut owner_to_view = object_to_view(owner);
        owner_to_view.Translate(offset.left.ToFloat(), offset.top.ToFloat());
        target_to_root.PostConcat(&owner_to_view);
        if !outermost {
            let Some(next) = embedded_rect(root, *intersection) else {
                return false;
            };
            rect = next;
        }
        true
    });
    status?;
    Ok(reached_root.then(|| target_to_root.InverseOrIdentity()))
}
