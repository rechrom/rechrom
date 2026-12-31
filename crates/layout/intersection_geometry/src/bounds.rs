//! Resolve the target and root in the container chain and their local bounds.
use foundation::DynamicTo;
use intersection_observer::{geometry_flags as F, RequiredIntersectionMechanism as Required};
use layout_base::internal::{
    layout_box::LayoutBox,
    layout_inline::LayoutInline,
    layout_object::{AncestorSkipInfo, LayoutObject},
    layout_replaced::LayoutReplaced,
    layout_text::LayoutText,
    map_coordinates_flags::MapCoordinatesFlags,
};
use layout_geometry::geometry::physical_rect::PhysicalRectExt;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Relationship {
    Invalid,
    IntermediateClippers,
    NotScrollable,
    ScrollableByRootOnly,
}
pub(super) struct RootAndTarget<'a> {
    pub(super) root: &'a LayoutObject,
    pub(super) target: &'a LayoutObject,
    pub(super) relationship: Relationship,
    pub(super) root_scrolls_target: bool,
    pub(super) has_filter: bool,
    pub(super) intermediate_scrollers: Vec<&'a LayoutBox>,
}
fn clips_self(object: &LayoutObject) -> bool {
    object.HasCSSClip() || object.HasClipPath() || object.HasMask() || object.IsSVGChild()
}
fn clips_contents(object: &LayoutObject) -> bool {
    clips_self(object) || object.ShouldClipOverflowAlongEitherAxis()
}
pub(super) fn as_box(object: &LayoutObject) -> Option<&LayoutBox> {
    unsafe { DynamicTo::<LayoutBox>(object as *const _).as_ref() }
}
impl<'a> RootAndTarget<'a> {
    pub(super) fn new(
        root: &'a LayoutObject,
        target: &'a LayoutObject,
        scroll_margin: bool,
    ) -> Self {
        let mut result = Self {
            root,
            target,
            relationship: Relationship::Invalid,
            root_scrolls_target: false,
            has_filter: false,
            intermediate_scrollers: vec![],
        };
        if std::ptr::eq(root, target) {
            return result;
        }
        let mut clipping = clips_self(target);
        let mut container = target as *const LayoutObject;
        let mut previous = container;
        while container != root as *const _ {
            let object = unsafe { &*container };
            result.has_filter |= object.HasFilterInducingProperty();
            let mut skip = AncestorSkipInfo::new_with_filters(root, !result.has_filter);
            previous = container;
            container = object.ContainerWithSkipInfo(&mut skip);
            if !result.has_filter {
                result.has_filter = skip.FilterSkipped();
            }
            if skip.AncestorSkipped() || container.is_null() {
                return result;
            }
            let object = unsafe { &*container };
            if container != root as *const _ && clips_contents(object) {
                clipping = true;
            }
            if container != root as *const _ && scroll_margin && object.IsScrollContainer() {
                result
                    .intermediate_scrollers
                    .push(as_box(object).expect("native scroll container box"));
            }
        }
        result.root_scrolls_target = root.IsScrollContainer()
            && as_box(root).is_some_and(LayoutBox::HasScrollableOverflow)
            && !(root.IsLayoutView() && unsafe { &*previous }.IsFixedPositioned());
        result.relationship = if clipping {
            Relationship::IntermediateClippers
        } else if result.root_scrolls_target {
            Relationship::ScrollableByRootOnly
        } else {
            Relationship::NotScrollable
        };
        result
    }
}
pub(super) fn object_to_view(object: &LayoutObject) -> gfx::Transform {
    // The native visual-rect boundary currently runs the source TransformState
    // slow path (layout_object_fragment_queries.rs). This is that same source
    // ObjectToViewTransform fallback, not a DOM bounding-rect projection.
    object.LocalToAbsoluteTransform(MapCoordinatesFlags::default())
}
pub(super) fn root_rect(root: &LayoutObject) -> gfx::RectF {
    if let Some(box_) = as_box(root) {
        if root.IsLayoutView() || box_.ShouldClipOverflowAlongBothAxis() {
            gfx::RectF::from(box_.OverflowClipRect())
        } else {
            gfx::RectF::from(box_.PhysicalBorderBoxRect())
        }
    } else {
        gfx::RectF::default()
    }
}
pub(super) fn target_rect(target: &LayoutObject, flags: u32) -> Result<gfx::RectF, Required> {
    if flags & F::FRAME_VIEWPORT != 0 {
        // InitializeTargetRect, intersection_geometry.cc:114-116. The
        // FrameView caller supplies its LayoutEmbeddedContent owner, whose
        // translated replaced box retains this same content rect.
        let embedded = unsafe { DynamicTo::<LayoutReplaced>(target as *const _).as_ref() }
            .expect("frame-viewport intersection requires its native replaced owner");
        return Ok(gfx::RectF::from(embedded.ReplacedContentRect()));
    }
    if target.IsSVGChild() {
        return Ok(target.DecoratedBoundingBox());
    }
    if let Some(box_) = as_box(target) {
        let mut bounds = box_.PhysicalBorderBoxRect();
        if flags & F::OVERFLOW_CLIP_EDGE != 0 && box_.ShouldApplyOverflowClipMargin() {
            bounds.Unite(&box_.OverflowClipRect());
        }
        return Ok(gfx::RectF::from(bounds));
    }
    if let Some(inline) = unsafe { DynamicTo::<LayoutInline>(target as *const _).as_ref() } {
        return Ok(inline.LocalBoundingBoxRectF());
    }
    let text = unsafe { DynamicTo::<LayoutText>(target as *const _).as_ref() }
        .expect("source allowed target kind");
    Ok(gfx::RectF::from(text.PhysicalLinesBoundingBox()))
}
