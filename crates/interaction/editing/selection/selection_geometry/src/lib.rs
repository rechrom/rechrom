// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! core/layout/hit_test_result.cc:203-280,387-394 and
//! core/editing/frame_selection.cc:931-970,1390-1402.
//! Resolve positions inside one live frame read. Selection containment
//! performs its own local hit test outside that read.
#![allow(non_snake_case)]

mod containment;
pub use containment::ContainsPoint;

use foundation::PhysicalOffset;
use interaction_editing_core::core::editing::{
    editing_behavior::InteractionTextSettings, editing_position_context::WithLayoutSelection,
    frame_selection::RevealExtentOption, frame_selection_positions::SelectionPositionsError,
};
pub use interaction_editing_core::core::editing::{
    editing_position_context::{NonLocatedCaret, NonLocatedSelection, NonLocatedSelectionFlags},
    local_frame_selection::{CaretBoundsQuery, PageFrameSelection},
};
use interaction_hit_testing::core::layout::hit_test_result::{
    CaretPositionQuery, HitTestPositionData,
};
use interaction_hit_testing::frame::{
    FrameHostBinding, HitPositionSource, QueryRequest, SelectionQuery,
};
use std::rc::Rc;

/// Local physical coordinates and the DOM arena + node number. This
/// value never keeps a layout box or document alive.
#[derive(Clone, Copy)]
pub struct SelectionHit {
    pub node: dom::Node,
    pub point: PhysicalOffset,
}

pub struct SelectionPositionContext<'a> {
    pub document: dom::Node,
    binding: &'a FrameHostBinding,
    settings: &'a InteractionTextSettings,
}

impl<'a> SelectionPositionContext<'a> {
    pub fn new(
        document: dom::Node,
        binding: &'a FrameHostBinding,
        settings: &'a InteractionTextSettings,
    ) -> Self {
        Self {
            document,
            binding,
            settings,
        }
    }

    pub fn Query(&self, node: dom::Node, source: HitPositionSource) -> Option<HitTestPositionData> {
        let mut result = None;
        self.binding.Query(QueryRequest::Selection {
            document: self.document,
            query: SelectionQuery::HitPosition {
                node,
                source,
                locale: &self.settings.ui_locale,
                result: &mut result,
            },
        });
        result
    }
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
        hit: SelectionHit,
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
        hit: SelectionHit,
    ) -> Option<HitTestPositionData> {
        ctx.Query(
            hit.node,
            HitPositionSource::Point {
                point: hit.point,
                move_to_horizontal_boundary: ctx
                    .settings
                    .editing_behavior
                    .ShouldMoveCaretToHorizontalBoundaryWhenPastTopOrBottom(),
            },
        )
    }
    fn CaretPosition(
        &self,
        ctx: SelectionPositionContext<'_>,
        node: dom::Node,
        query: CaretPositionQuery,
    ) -> Option<HitTestPositionData> {
        ctx.Query(node, HitPositionSource::Caret(query))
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
            CaretBoundsQuery::VisibleFocus(visible) => {
                (visible.0, RevealExtentOption::kRevealExtent)
            }
        };
        frame.SelectionView().CaretBounds(selection, extent)
    }
    fn ContextMenuSelection(&self, frame: &PageFrameSelection) -> Option<NonLocatedSelection> {
        let current = frame.Current();
        frame
            .SelectionView()
            .WithEditingPositions(frame.DocumentOwner(), |ctx| {
                ctx.NonLocatedSelection(current)
            })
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
        frame.SelectionView().CommittedSelectionBounds()
    }
}
