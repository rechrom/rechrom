//! Synchronous outputs from Blink's LocalFrame clients. Only the owner of
//! the frame can apply them. A borrowed reply is written before returning,
//! never retained across dispatch. A detached frame leaves it unchanged.
//!
//! Chromium core/frame/local_frame_view.cc, core/editing/frame_selection.cc,
//! core/scroll/scrollable_area.cc and core/scroll/scroll_manager.cc.
use layout::queries::{NativeAutoscrollLayout, NativeLogicalScrollArea};
use layout::values::{
    NativeLayoutSnapPlan, NativeScrollFinishedPlan, NativeScrollbarActivity,
    NativeSnapAnimationState, NativeUserScrollAnimationState, NativeUserScrollGranularity,
    NativeUserScrollPlan, NativeUserSnapScrollKind, ScrollIntoViewOptions, ScrollIntoViewParams,
};

use super::{ScrollOffsetMutation, ScrollbarPaintInvalidation};

pub enum FrameMutation<'a> {
    Layout(layout::mutation::LayoutMutation<'a>),
    Style(style::mutation::StyleMutation<'a>),
    ScrollOffset(ScrollOffsetMutation),
    ScrollAnimation(scroll_animation::compositor_mutation::ScrollAnimationMutation),
    ScrollbarPaint(ScrollbarPaintInvalidation),
    PaintArtifactCompositorUpdate,
    CaretVisibility {
        visible: bool,
        applied: &'a mut bool,
    },
    SelectionFocus {
        owner: usize,
        contains: bool,
        changed: &'a mut Option<u64>,
    },
    InvalidateSelection,
    /// scroll_anchor.cc:933-945. The deletion keeps the original scroller's
    /// suppression count alive even if a listener replaces the document.
    SuppressScrollAnchoring {
        document: dom::Node,
        node: Option<u64>,
        scope: &'a mut Option<layout::queries::SuppressScrollAnchorScope>,
    },
    FocusSnapAreas(&'a [u64]),
    ScrollIntoView {
        node: u64,
        request: ScrollIntoView,
    },
    ScrollOption {
        container: u64,
        option: u64,
    },
    Autoscroll {
        object: &'a NativeAutoscrollLayout,
        point: (f64, f64),
        moved: &'a mut bool,
    },
    TakeScrollbarActivities(&'a mut Option<Vec<NativeScrollbarActivity>>),
    UserScroll {
        area: &'a NativeLogicalScrollArea,
        granularity: NativeUserScrollGranularity,
        delta: gfx::Vector2dF,
        source: scroll_snap::scroll_source_type::ScrollSourceType,
        animation: NativeUserScrollAnimationState,
        plan: &'a mut Option<NativeUserScrollPlan>,
    },
    Snap {
        area: &'a NativeLogicalScrollArea,
        kind: NativeUserSnapScrollKind,
        direction: foundation::PhysicalDirection,
        line_step: f32,
        animation: NativeSnapAnimationState,
        plan: &'a mut Option<(bool, NativeLayoutSnapPlan)>,
    },
    ScrollFinished {
        area: &'a NativeLogicalScrollArea,
        enqueue_scrollend: bool,
        plan: &'a mut Option<NativeScrollFinishedPlan>,
    },
}

/// ScrollRectToVisible and friends. The frame applies the native scroll
/// result after releasing Layout, including scroll events and smooth scrolls.
pub enum ScrollIntoView {
    Focus,
    IfNeeded,
    Options(ScrollIntoViewOptions),
    Marker { group: u64, include_self: bool },
    Rect(layout::result::LayoutRect, ScrollIntoViewParams),
}

/// Some resident scroll sources need exclusive access during construction.
/// Only a shared source, never the writable LayoutEngine, crosses the boundary.
pub enum ScrollQuery<'a> {
    Autoscroll(
        &'a NativeAutoscrollLayout,
        &'a mut dyn FnMut(&layout::queries::NativeAutoscrollSource<'_>),
    ),
    User(
        &'a NativeLogicalScrollArea,
        &'a mut dyn FnMut(&layout::queries::NativeUserScrollSource<'_>),
    ),
    Offset {
        node: u64,
        result: &'a mut Option<(foundation::CompositorElementId, gfx::Vector2dF)>,
    },
    Origin {
        node: u64,
        element: foundation::CompositorElementId,
        result: &'a mut Option<gfx::PointF>,
    },
}
