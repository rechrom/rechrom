//! The one value an engine returns to `browser::Page` after changing its own
//! objects in place: which document lifecycle phases the change made dirty.
//!
//! Blink has no such value. Each owner marks its own dirty state
//! (Node::SetNeedsStyleRecalc, LayoutObject::SetNeedsLayout,
//! LayoutObject::SetShouldDoFullPaintInvalidation,
//! ScrollableArea::UpdateScrollOffset) and then schedules the frame through
//! Document::ScheduleLayoutTreeUpdate / LocalFrameView::ScheduleAnimation
//! (third_party/blink/renderer/core/dom/document.cc,
//! core/frame/local_frame_view.cc). The detailed dirty bits stay with their
//! owners in Rechrom too; this value carries only the facts Page's lifecycle
//! driver distinguishes (core/dom/document_lifecycle.h's phases) so the
//! owners never write Page's flags and Page never re-derives an owner's
//! decision. It replaces the `page_mutation::PageMutation` round trip.
//!
//! Page's mapping (crates/browser/README.md, "Lifecycle invalidation"):
//! every non-empty value except a bare `animation_frame` schedules a visual
//! update (Page `dirty`); `style`, `layout` and `paint` revoke the
//! retained scroll-only proof (Page `scroll_only`); `scroll_offset` alone
//! admits it; `paint_resources` admits the retained resource-only update
//! (Page `paint_resources_dirty`).
use std::ops::{BitOr, BitOrAssign};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct LifecycleInvalidation {
    /// Computed style is stale: Node::SetNeedsStyleRecalc ->
    /// Document::ScheduleLayoutTreeUpdate (document.cc), lifecycle rewinds to
    /// DocumentLifecycle::kVisualUpdatePending (document_lifecycle.h).
    /// Page: `styles_resolved = false`, `DocumentLifecycle::ScheduleVisualUpdate`.
    pub style: bool,
    /// Resident geometry is stale independent of a style diff:
    /// LayoutObject::SetNeedsLayout -> LocalFrameView::ScheduleRelayout
    /// (local_frame_view.cc), lifecycle rewinds to kStyleClean.
    /// Page: `InvalidateLayoutOutput` (published layout revision dropped).
    pub layout: bool,
    /// Recorded paint is stale while geometry is current:
    /// LayoutObject::SetShouldDoFullPaintInvalidation / PaintLayer::
    /// SetNeedsRepaint, then LocalFrameView::ScheduleAnimation. The owner has
    /// already marked the exact objects. Page: run Paint, revoke the
    /// scroll-only fast path.
    pub paint: bool,
    /// Image, video or canvas content changed under a stable resource id:
    /// ImageResourceObserver::ImageChanged ->
    /// LayoutObject::SetShouldDoFullPaintInvalidationWithoutLayoutChange
    /// (layout_object.cc). Page: `paint_resources_dirty`, eligible for the
    /// retained resource-only update (PublishPaintResources).
    pub paint_resources: bool,
    /// A ScrollableArea offset changed: ScrollableArea::SetScrollOffset ->
    /// PaintLayerScrollableArea::UpdateScrollOffset
    /// (paint_layer_scrollable_area.cc), which marks paint properties and
    /// schedules a frame without dirtying style or layout. Page: admits the
    /// `scroll_only` retained update when nothing else is pending, and drops
    /// the published layout revision so the offset reaches Layout's
    /// resident ScrollableArea in the next (retained) layout update.
    pub scroll_offset: bool,
    /// The owner already marked targeted dirty state of its own (a scrollbar
    /// part, a caret, a selection endpoint, a child frame) and needs only a
    /// rendering opportunity: LocalFrameView::ScheduleAnimation /
    /// Page::ScheduleVisualUpdate (local_frame_view.cc). Page: `dirty`
    /// without revoking a retained fast path.
    pub visual_update: bool,
    /// Only the next animation frame is requested, no phase is dirty:
    /// DocumentAnimations / PageAnimator::ScheduleVisualUpdate for a running
    /// animation (page_animator.cc). Page: request a BeginFrame only.
    pub animation_frame: bool,
    /// Qualifies `style`: the active style sheet set may have changed
    /// (StyleEngine::SetNeedsActiveStyleUpdate, style_engine.cc).
    /// Page: style-sheet resource discovery (ResourceReferenceDirty::
    /// STYLE_SHEETS).
    pub active_style_sheets: bool,
    /// Qualifies `style`: image source selection may have changed
    /// (ImageLoader::UpdateFromElement after media-query or attribute
    /// changes, image_loader.cc). Page: image resource discovery
    /// (ResourceReferenceDirty::IMAGES).
    pub image_sources: bool,
}

impl LifecycleInvalidation {
    pub const NONE: Self = Self {
        style: false,
        layout: false,
        paint: false,
        paint_resources: false,
        scroll_offset: false,
        visual_update: false,
        animation_frame: false,
        active_style_sheets: false,
        image_sources: false,
    };
    pub const STYLE: Self = Self {
        style: true,
        ..Self::NONE
    };
    pub const LAYOUT: Self = Self {
        layout: true,
        ..Self::NONE
    };
    pub const PAINT: Self = Self {
        paint: true,
        ..Self::NONE
    };
    pub const PAINT_RESOURCES: Self = Self {
        paint_resources: true,
        ..Self::NONE
    };
    pub const SCROLL_OFFSET: Self = Self {
        scroll_offset: true,
        ..Self::NONE
    };
    pub const VISUAL_UPDATE: Self = Self {
        visual_update: true,
        ..Self::NONE
    };
    pub const ANIMATION_FRAME: Self = Self {
        animation_frame: true,
        ..Self::NONE
    };
    /// Style recalc that may also change the active sheets and image
    /// sources: Page's former `InvalidateStylePreservingGeometry` default.
    pub const STYLE_AND_RESOURCES: Self = Self {
        style: true,
        active_style_sheets: true,
        image_sources: true,
        ..Self::NONE
    };

    pub fn is_empty(self) -> bool {
        self == Self::NONE
    }

    pub fn merge(self, other: Self) -> Self {
        Self {
            style: self.style | other.style,
            layout: self.layout | other.layout,
            paint: self.paint | other.paint,
            paint_resources: self.paint_resources | other.paint_resources,
            scroll_offset: self.scroll_offset | other.scroll_offset,
            visual_update: self.visual_update | other.visual_update,
            animation_frame: self.animation_frame | other.animation_frame,
            active_style_sheets: self.active_style_sheets | other.active_style_sheets,
            image_sources: self.image_sources | other.image_sources,
        }
    }

    /// The document lifecycle must run (Page `dirty`). A bare animation
    /// frame request only asks for the next BeginFrame.
    pub fn needs_lifecycle(self) -> bool {
        !Self {
            animation_frame: false,
            ..self
        }
        .is_empty()
    }

    /// The change revokes Page's retained scroll-only / resource-only proof.
    pub fn invalidates_retained_paint(self) -> bool {
        self.style || self.layout || self.paint
    }
}

impl BitOr for LifecycleInvalidation {
    type Output = Self;
    fn bitor(self, other: Self) -> Self {
        self.merge(other)
    }
}

impl BitOrAssign for LifecycleInvalidation {
    fn bitor_assign(&mut self, other: Self) {
        *self = self.merge(other);
    }
}
