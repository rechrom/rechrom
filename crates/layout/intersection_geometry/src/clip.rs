//! Clip through the intermediate scrollers and finally the observation root.
use crate::bounds::{as_box, RootAndTarget};
use foundation::graphics_types::graphics::visual_rect_flags::{VisualRectFlag, VisualRectFlags};
use intersection_observer::{
    geometry_flags as F, ApplyMargin, CachedRects, RequiredIntersectionMechanism as Required,
};
use layout_base::internal::{
    layout_box::LayoutBox, layout_box_model_object::LayoutBoxModelObject,
    layout_object::LayoutObject,
};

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
