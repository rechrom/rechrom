// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! core/layout/hit_test_result.cc:203-280,387-394 and
//! core/editing/frame_selection.cc:931-970,1390-1402.
//! Resolve positions inside one live frame read. Selection containment
//! performs its own local hit test outside that read.
#![allow(non_snake_case)]

mod containment;
pub use containment::ContainsPoint;

use foundation::{Persistent, PhysicalOffset};
pub use interaction_editing_core::core::editing::{
    editing_position_context::{NonLocatedCaret, NonLocatedSelection, NonLocatedSelectionFlags},
    local_frame_selection::{CaretBoundsQuery, PageFrameSelection},
};
use interaction_editing_core::core::editing::{
    editing_behavior::InteractionTextSettings,
    editing_position_context::resident_editing_positions::{
        QueryCaretPosition, QueryPositionForPoint,
    },
    editing_position_context::WithLayoutSelection,
    frame_selection::RevealExtentOption,
    frame_selection_positions::SelectionPositionsError,
};
use interaction_hit_testing::core::layout::hit_test_result::{
    CaretPositionQuery, HitTestPositionData,
};
use layout::{queries::hit_test::LayoutObject, result::LayoutOutput};
use std::rc::Rc;

/// One hit in the object's local coordinates. A selection implementation
/// can read the live node identity without retaining a layout owner.
pub struct SelectionHit<'a> {
    object: &'a Persistent<LayoutObject>,
    pub point: &'a PhysicalOffset,
}

impl<'a> SelectionHit<'a> {
    pub fn new(object: &'a Persistent<LayoutObject>, point: &'a PhysicalOffset) -> Self {
        Self { object, point }
    }

    fn Object(&self) -> Option<&LayoutObject> {
        // The hit result roots this object for the entire synchronous call.
        unsafe { self.object.Get().as_ref() }
    }

    pub fn Node(&self) -> Option<dom::Node> {
        self.Object()?.DOMNodeHandle()
    }
}

pub struct SelectionPositionContext<'a> {
    pub document: &'a dom::Document,
    pub layout: LayoutOutput<'a>,
    pub settings: &'a InteractionTextSettings,
}

pub struct SelectionContainment<'a> {
    pub frame: &'a Rc<PageFrameSelection>,
    pub settings: &'a InteractionTextSettings,
}

pub type SelectionContainmentResult = Result<bool, SelectionPositionsError>;

// Kept: embedders can replace position and bounds queries independently
// of focus binding, DOM selection mutation and controller state.
pub trait ISelectionGeometryEngine {
    fn PositionForPoint(
        &self,
        ctx: SelectionPositionContext<'_>,
        hit: SelectionHit<'_>,
    ) -> Option<HitTestPositionData>;
    fn CaretPosition(
        &self,
        ctx: SelectionPositionContext<'_>,
        node: dom::Node,
        query: CaretPositionQuery,
    ) -> Option<HitTestPositionData>;
    fn ContainsPoint(
        &self,
        ctx: SelectionContainment<'_>,
        point: &PhysicalOffset,
    ) -> SelectionContainmentResult;
    /// Returning None skips the reveal without falling back to native shaping.
    fn CaretBounds(
        &self,
        frame: &PageFrameSelection,
        query: CaretBoundsQuery<'_>,
    ) -> Option<gfx::Rect>;
    /// Read both endpoints from the layout prepared by EventHandler.
    /// An empty selection is a valid result. None signals unavailable geometry.
    fn ContextMenuSelection(&self, frame: &PageFrameSelection) -> Option<NonLocatedSelection>;
    /// Returning None skips whole-range scrolling. Delegate to
    /// SelectionGeometryEngine for native bounds. Calling the frame's
    /// public query here would enter this same method again.
    fn AbsoluteSelectionBounds(&self, frame: &PageFrameSelection) -> Option<gfx::Rect>;
}

pub struct SelectionGeometryEngine;

impl ISelectionGeometryEngine for SelectionGeometryEngine {
    fn PositionForPoint(
        &self,
        ctx: SelectionPositionContext<'_>,
        hit: SelectionHit<'_>,
    ) -> Option<HitTestPositionData> {
        let options = layout::values::EditingPositionOptions {
            move_caret_to_horizontal_boundary_when_past_top_or_bottom: ctx
                .settings
                .editing_behavior
                .ShouldMoveCaretToHorizontalBoundaryWhenPastTopOrBottom(),
            ..Default::default()
        };
        QueryPositionForPoint(
            ctx.document,
            ctx.layout,
            hit.Object()?,
            hit.point,
            options,
            &ctx.settings.ui_locale,
        )
    }
    fn CaretPosition(
        &self,
        ctx: SelectionPositionContext<'_>,
        node: dom::Node,
        query: CaretPositionQuery,
    ) -> Option<HitTestPositionData> {
        QueryCaretPosition(
            ctx.document,
            ctx.layout,
            node,
            query,
            &ctx.settings.ui_locale,
        )
    }
    fn ContainsPoint(
        &self,
        ctx: SelectionContainment<'_>,
        point: &PhysicalOffset,
    ) -> SelectionContainmentResult {
        ContainsPoint(ctx.frame, ctx.settings, *point)
    }
    fn CaretBounds(
        &self,
        frame: &PageFrameSelection,
        query: CaretBoundsQuery<'_>,
    ) -> Option<gfx::Rect> {
        let (selection, extent) = match query {
            CaretBoundsQuery::Current => (frame.Current(), RevealExtentOption::kDoNotRevealExtent),
            CaretBoundsQuery::VisibleFocus(visible) => (visible.0, RevealExtentOption::kRevealExtent),
        };
        frame.SelectionView().CaretBounds(selection, extent)
    }
    fn ContextMenuSelection(&self, frame: &PageFrameSelection) -> Option<NonLocatedSelection> {
        let current = frame.Current();
        frame
            .SelectionView()
            .WithEditingPositions(frame.DocumentOwner(), |ctx| ctx.NonLocatedSelection(current))
            .flatten()
    }
    fn AbsoluteSelectionBounds(&self, frame: &PageFrameSelection) -> Option<gfx::Rect> {
        // Prepare Layout before borrowing either the Document or the
        // layout engine. A lifecycle callback can detach this frame.
        let binding = frame.Host().Binding();
        let _ = binding
            .UpdateLifecycle(interaction_hit_testing::frame::LifecycleTarget::StyleAndLayout);
        if !frame.IsAvailable() {
            return None;
        }
        let selection = frame.Current();
        let owner = frame.DocumentOwner().borrow();
        WithLayoutSelection(owner.GetDocument(), selection, |range| {
            binding.ApplyLayout(layout::mutation::LayoutMutation::Selection(
                layout::queries::selection::SelectionMutation::CommitLayoutSelection {
                    range,
                    hidden: false,
                },
            ));
        });
        drop(owner);
        binding.host.ReadLayout(binding.frame, |_, layout| {
            layout.Query().AbsoluteLayoutSelectionBounds()
        }).ok()
    }
}
