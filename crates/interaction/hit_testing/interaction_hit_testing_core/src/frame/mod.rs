//! One borrowed, read-only view of a LocalFrame as Blink core/input,
//! core/editing and core/page read it directly (LocalFrameView, its Document,
//! LayoutView and PaintLayers), and the frame's upward doors for what a view
//! cannot do. The embedder implements exactly these four traits:
//!
//! - [`FrameHost`]: the FrameTree, the lifecycle door, the view door, Layout
//!   and Style mutation, SetScrollOffset, scroll routing, scrollbar paint
//!   invalidation, editing-style computation and drag-image paint;
//! - [`ChromeClient`]: Page-level synchronous answers (drag start, focus
//!   handoff, keyboard modifiers, clipboard, AX, plugins, directory drops);
//! - `LocalFrameClient` (navigation and loading; it names FrameLoadRequest,
//!   so it lives with it in `interaction_default::core::frame`);
//! - [`FrameScheduler`]: handle-only tasks, clocks, the visual-update and
//!   animation requests and the compositor input queue.
//!
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! core/frame/local_frame_view.h/.cc, core/frame/visual_viewport.cc,
//! core/page/frame_tree.h, core/page/chrome_client.h,
//! platform/scheduler/public/frame_scheduler.h.
//!
//! Borrowing rule (Blink's "take a view per query, never hold one across
//! dispatch"): a [`FrameView`] exists only inside the closure the embedder
//! lends it to ([`FrameHost::WithFrameView`], [`FrameHost::WithFrame`]);
//! results leave as owned values (`dom::Node`, geometry, identities). While a
//! view is open no lifecycle, mutation or dispatch door may run
//! ([`FrameViewScope`], [`AssertNoFrameViewOpen`]).
#![allow(non_snake_case)]

pub mod chrome_client;
pub mod conversions;
pub mod frame_host;
pub use interaction_query::{
    focus, CaretQuery, FocusNavigationNode, FocusQuery, HitPositionSource, IFrameQueryProvider, ISelectionTextQuery,
    QueryRequest, ReadingFlowItem, SelectionQuery, InteractionFrameId,
    RevealExtentOption,
};
mod frame_mutation;
pub use frame_mutation::{FrameMutation, ScrollIntoView, ScrollQuery};
pub mod frame_scheduler;
pub mod frame_tree;
pub mod frame_view;

pub use chrome_client::{ChromeClient, FocusType};
pub use frame_host::{
    DragImageRequest, DragImageResult, EditingStyleAnswer, EditingStyleQuery, FrameHost,
    FrameHostBinding, LifecycleTarget, PaintedDragImage, ScrollOffsetMutation,
    ScrollbarPaintInvalidation,
};
pub use frame_scheduler::{FrameScheduler, FrameTaskHandle, FrameTaskType, ScrollbarGesture};
pub use frame_tree::{FrameRef, FrameTreeChildFrames, FrameViewLifecycle};
// The values the doors and the view carry (crate `interaction_output`).
pub use interaction_output::core::editing::clipboard_values::{
    ClipboardAccessPolicy, ClipboardHostError, ClipboardHtml, PrimaryClipboardSnapshot,
};
pub use interaction_output::core::editing::editing_behavior::{
    EditingBehaviorType, InteractionTextSettings,
};
pub use interaction_output::core::input::cursor_values::{
    CursorScreenInfo, ResidentCursorHostMetrics,
};
pub use interaction_output::core::page::system_drag::{SystemDragRequest, SystemDragSupport};
pub use interaction_output::core::page::color_chooser::{
    ColorChooserReply, ColorChooserRequest, ColorSuggestion,
};
pub use interaction_output::core::page::file_chooser::{
    FileChooserMode, FileChooserParams, FileChooserProbe, FileChooserRequest,
    FileChooserResult, NativeFileInfo,
};
pub use interaction_output::core::page::popup_menu::{
    PopupMenuAnchor, PopupMenuClose, PopupMenuItem, PopupMenuItemType, PopupMenuRequest,
    PopupMenuShowEventType,
};
pub use frame_view::{
    FrameView, FrameViewError, FrameViewProof, FrameViewState, PageViewState, WidgetScreenGeometry,
};

use std::cell::Cell;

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
