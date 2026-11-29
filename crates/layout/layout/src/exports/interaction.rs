//! Layout items named by interaction, interaction_hit_testing, interaction_default and interaction_event_dispatch.
//!
//! Each submodule feeds the public topic module of the same name in
//! `lib.rs` (`layout::<topic>::Item`). Seeded from the 2026-11-22 consumer
//! inventory; consumer migrations edit only this group's file.

pub mod registry {}

pub mod lifecycle {}

pub mod mutation {}

pub mod input {
    pub use layout_base::internal::layout_input::{
        Display, FloatSide, NodeKind, Offset, Position, Size,
    };
    pub use layout_base::internal::layout_node_metadata::Node;
}

pub mod output {
    pub use layout_base::layout_engine::{
        FragmentCursor, LayoutFocusNavigationFacts, LayoutNode, LayoutOutput, NativeHitTestCursor,
        NativeHitTestInlineItem, NativeHitTestTarget, TableFocusgroupCursor,
    };
}

pub mod fragment {
    pub use layout_base::fragment_item::FragmentItem;
    pub use layout_base::fragment_tree::{FragmentKind, ResidentBoxGeometry};
    pub use layout_base::inline_cursor::{InlineBackwardCursor, InlineCursor};
    pub use layout_base::physical_box_fragment::PhysicalBoxFragment;
    pub use layout_base::physical_fragment::PhysicalFragment;
}

pub mod paint {
    pub use layout_base::fragment_tree::{FragmentPaintData, FragmentPaintRect};
    pub use layout_base::layout_engine::PaintFragmentCursor;
}

pub mod paint_input {
    pub use layout_base::internal::paint_input::ECursor;
}

pub mod editing {
    pub use layout_base::caret::TextCaret;
    pub use layout_base::editing_state::{
        DOMSelection, DocumentCompositionMarker, DocumentSelectionPosition, Selection,
        SelectionState,
    };
    pub use layout_base::layout_engine::{
        EditingBidiRangeAdjustment, EditingInlineContentsBlockIdentity, EditingLinePositionResult,
        EditingTextIteratorBehavior, EditingTextRunCursor, VisualCaretMoveDirection,
    };
    pub use layout_base::layout_selection::LayoutSelectionRange;
    pub use layout_base::password_echo::{
        PasswordEchoLayoutSettings, PasswordEchoTimerScheduler, PasswordEchoTimerToken,
    };
    pub use layout_base::{
        EditingPosition, EditingPositionAnchorType, EditingPositionOptions,
        EditingPositionWithAffinity, EditingTextAffinity,
    };
}

pub mod scroll {
    pub use layout_base::internal::layout_scrollable_area::{
        NativeScrollbarActivity, NativeScrollbarActivityKind, NativeUserSnapScrollKind,
        OverflowControlHit, PaintLayerScrollableArea, ResizerHitTestType,
    };
    pub use layout_base::internal::scrollbar::Scrollbar;
    pub use layout_base::internal::scrollbar_orientation::ScrollbarOrientation;
    pub use layout_base::internal::scrollbar_part::ScrollbarPart;
    pub use layout_base::layout_engine::SuppressScrollAnchorScope;
    pub use layout_base::engine::scroll::autoscroll_source::{
        NativeAutoscrollLayout, NativeLogicalScrollArea, NativeLogicalScrollBoxFacts,
        NativeLogicalScrollNodeFacts, NativeLogicalScrollingArea,
    };
    pub use layout_base::engine::pointer::mouse_coordinates::NativeMouseCoordinateLayout;
    pub use layout_base::engine::pointer::pointer_scroll_controls::{
        NativePointerResizeArea, NativeScrollbarInteraction,
    };
    pub use layout_base::engine::scroll::scroll_source::{
        NativeLayoutSnapPlan, NativeSnapAnimationState,
    };
    pub use layout_base::engine::scroll::user_scroll_source::{
        NativeScrollCompletionMode, NativeScrollConsumption, NativeScrollFinishedPlan,
        NativeUserScrollAnimationRequest, NativeUserScrollAnimationState,
        NativeUserScrollAreaFacts, NativeUserScrollGranularity, NativeUserScrollPlan,
    };
    pub use layout_base::engine::scroll::wheel_scrollable_traversal::NativeWheelScrollableArea;
}

// Hit-test owners and values moved to `layout::views::hit_test`.
pub mod object {}
