//! ◆ HitTestingUnit (`crates/interaction/README.md`, "Units"): the cursor
//! the widget last set and EventHandler's cursor selection.
//!
//! - C2a: EventHandler::SelectCursor results, the middle-click panning
//!   cursors and forced re-hit-tests all set the cursor here; the embedder
//!   hears only changes (WebFrameWidgetImpl::SetCursor keeps the last cursor
//!   and drops repeats).
//! - The hit frame lends its resolved hit to ICursorEngine. CursorEngine
//!   owns Blink's CSS cursor selection (event_handler.cc:573-854).
//!
//! HitTestCache stays with its LayoutView (layout_view.h; per frame in
//! Rechrom's `LayoutViewHitTestState`), as in Blink.

use std::{cell::RefCell, rc::Rc};

/// EventHandler::SelectCursor / SelectAutoCursor over the resident owners.
pub mod cursor;
/// LayoutView::HitTest's prepared query built from one borrowed FrameView.
pub mod frame_hit_test;
/// Call-scoped PointerEventManager geometry leaves.
pub mod pointer_hit_test;

use crate::cursor::Cursor;
use crate::frame::Interaction;
use cursor::{
    CursorScreenInfo, ResidentCursorError, ResidentCursorHitResult, ResidentCursorImageFailure,
};

/// The embedder side of WebFrameWidgetImpl::SetCursor.
pub type CursorSink = Rc<dyn Fn(Cursor)>;

#[derive(Default)]
pub(crate) struct HitTestingUnit {
    cursor: RefCell<Cursor>,
    sink: RefCell<Option<CursorSink>>,
}

impl HitTestingUnit {
    pub fn SetCursorSink(&self, sink: CursorSink) {
        *self.sink.borrow_mut() = Some(sink);
    }

    /// The cursor the widget shows now.
    pub fn CurrentCursor(&self) -> Cursor {
        self.cursor.borrow().clone()
    }

    /// Sets the cursor; the embedder hears it only when it changed.
    pub fn SetCursor(&self, cursor: Cursor) {
        if *self.cursor.borrow() == cursor {
            return;
        }
        self.ForceCursor(cursor);
    }

    /// Sets the cursor and always tells the embedder (middle-click panning
    /// re-asserts its cursor on every direction update).
    pub fn ForceCursor(&self, cursor: Cursor) {
        *self.cursor.borrow_mut() = cursor.clone();
        let sink = self.sink.borrow().clone();
        if let Some(sink) = sink {
            sink(cursor);
        }
    }
}

impl crate::engine::components::IHitTestingEngine for crate::engine::components::HitTestingEngine {
    fn Traversal(&self) -> &Rc<interaction_hit_testing::HitTestEngines> {
        self.Traversal()
    }

    fn EditingPositions(
        &self,
        frame: &crate::Interaction<'_>,
    ) -> Option<std::rc::Rc<dyn crate::embedder::editing::ResidentEditingPositionQueries>> {
        Some(
            crate::editing_unit::frame_editing_positions::FrameEditingPositions::ForFrame(
                &frame.units,
            ),
        )
    }
    fn ScrollableContainerAt(
        &self,
        root: &crate::frame_host::FrameHostBinding,
        point_in_viewport: gfx::PointF,
    ) -> Result<Option<foundation::CompositorElementId>, ResidentCursorError> {
        self.ScrollableContainerAt(root, point_in_viewport)
    }
    fn NodesAtPoint(
        &self,
        frame: &crate::frame_host::FrameHostBinding,
        point: layout::values::Offset,
        list_based: bool,
    ) -> Result<Vec<u64>, ResidentCursorError> {
        self.NodesAtPoint(frame, point, list_based)
    }
    fn VisualNodeAtPoint(
        &self,
        view: &interaction_hit_testing::frame::FrameView<'_>,
        point: layout::values::Offset,
    ) -> Result<Option<u64>, ResidentCursorError> {
        self.VisualNodeAtPoint(view, point)
    }
    fn CaretPositionAtPoint(
        &self,
        frame: &crate::frame_host::FrameHostBinding,
        point: layout::values::Offset,
    ) -> Result<Option<(u64, usize)>, ResidentCursorError> {
        self.CaretPositionAtPoint(frame, point)
    }
    fn BlockBoundsAt(
        &self,
        root: &crate::frame_host::FrameHostBinding,
        point: layout::values::Offset,
    ) -> Result<gfx::Rect, ResidentCursorError> {
        self.BlockBoundsAt(root, point)
    }
    fn FrameScrollContainer(
        &self,
        frame: &crate::frame_host::FrameHostBinding,
        point: layout::values::Offset,
    ) -> Result<Option<foundation::CompositorElementId>, crate::output::InteractionError> {
        use crate::output::InteractionError;
        use interaction_hit_testing::FrameScrollError;
        self.FrameScrollContainer(frame, point)
            .map_err(|error| match error {
                FrameScrollError::LifecycleNotReady => InteractionError::LifecycleNotReady,
                FrameScrollError::DetachedFrame => InteractionError::DetachedFrame,
                FrameScrollError::Query(error) => {
                    InteractionError::SourceInput(format!("scroll container hit test: {error:?}"))
                }
            })
    }
}

impl HitTestingUnit {
    /// EventHandler::UpdateCursor's selection for the hit EventHandler already
    /// made (MouseEventManager's hover result): the same result, no second hit
    /// test. The frame's own ScrollManager answers the resize/autoscroll
    /// branches.
    pub fn SelectAndSetCursorForHitTestResult(
        &self,
        interaction: &Interaction<'_>,
        location: &interaction_hit_testing::core::layout::hit_test_location::HitTestLocation,
        result: &ResidentCursorHitResult,
        screen: CursorScreenInfo,
        image_failures: &mut Vec<ResidentCursorImageFailure>,
    ) -> Result<Option<Cursor>, ResidentCursorError> {
        let selected = cursor::SelectEventHandlerCursor(
            interaction,
            location,
            result,
            screen,
            image_failures,
        )?;
        if let Some(cursor) = &selected {
            self.SetCursor(cursor.clone());
        }
        Ok(selected)
    }
}
