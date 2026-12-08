//! One borrowed, read-only view of a LocalFrame as Blink core/input,
//! core/editing and core/page read it directly (LocalFrameView, its Document,
//! LayoutView and PaintLayers), the frame tree it is reached through, and the
//! one upward host for what a view cannot do (lifecycle, Layout mutation,
//! scroll routing, editing-style computation, drag-image paint).
//!
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! core/frame/local_frame_view.h/.cc, core/frame/visual_viewport.cc,
//! core/page/frame_tree.h.
//!
//! Borrowing rule (Blink's "take a view per query, never hold one across
//! dispatch"): a [`FrameView`] exists only inside the closure the embedder
//! lends it to ([`FrameHost::WithFrameView`], [`FrameTreeView::WithFrame`]);
//! results leave as owned values (`dom::Node`, geometry, identities). While a
//! view is open no lifecycle, mutation or dispatch door may run
//! ([`FrameViewScope`], [`AssertNoFrameViewOpen`]).
#![allow(non_snake_case)]

pub mod conversions;
pub mod frame_host;
pub mod frame_tree;
pub mod frame_view;

pub use frame_host::{
    DragImageRequest, DragImageResult, EditingStyleAnswer, EditingStyleQuery, FrameHost,
    LifecycleTarget, PaintedDragImage,
};
pub use frame_tree::{FrameRef, FrameTreeChildFrames, FrameTreeView, FrameViewLifecycle};
pub use frame_view::{
    FrameView, FrameViewError, FrameViewProof, FrameViewState, PageViewState, WidgetScreenGeometry,
};

use std::cell::Cell;

/// Identity of one LocalFrame: the Page frame tree's frame token.
pub type InteractionFrameId = u64;

thread_local! {
    /// How many [`FrameView`]s are open on this sequence (nested child-frame
    /// views count once each).
    static FRAME_VIEW_DEPTH: Cell<u32> = const { Cell::new(0) };
}

/// The open-view marker the embedder holds for as long as it lends a
/// [`FrameView`]: Blink runs hit testing and the other view reads with no
/// script (EventDispatchForbiddenScope, event_dispatch_forbidden_scope.h).
#[must_use = "the frame view stays open only while the scope lives"]
pub struct FrameViewScope(());

impl FrameViewScope {
    pub fn Enter() -> Self {
        FRAME_VIEW_DEPTH.with(|depth| depth.set(depth.get() + 1));
        Self(())
    }
}

impl Drop for FrameViewScope {
    fn drop(&mut self) {
        FRAME_VIEW_DEPTH.with(|depth| depth.set(depth.get() - 1));
    }
}

/// Whether a [`FrameView`] is open on this sequence.
pub fn IsFrameViewOpen() -> bool {
    FRAME_VIEW_DEPTH.with(Cell::get) != 0
}

/// The doors that change owners (lifecycle, Layout mutation, scroll routing,
/// editing style, dispatch) are never entered from inside a view.
#[inline]
pub fn AssertNoFrameViewOpen(door: &'static str) {
    debug_assert!(
        !IsFrameViewOpen(),
        "{door} entered while a FrameView is open; read the view, drop it, then call the door"
    );
}
