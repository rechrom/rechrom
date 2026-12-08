//! ◆ HitTestingUnit (`crates/interaction/README.md`, "Units"): the cursor
//! the widget last set and EventHandler's cursor selection.
//!
//! - C2a: EventHandler::SelectCursor results, the middle-click panning
//!   cursors and forced re-hit-tests all set the cursor here; the embedder
//!   hears only changes (WebFrameWidgetImpl::SetCursor keeps the last cursor
//!   and drops repeats).
//! - C2b: cursor selection (EventHandler::SelectCursor / SelectAutoCursor,
//!   event_handler.cc:525-854) runs here over interaction_hit_testing's
//!   concrete DOM node handles. Page only routes: it picks the frame whose
//!   document holds the hit node and lends the frame's input owners and the
//!   resident Layout/Paint owners for one query.
//!
//! HitTestCache stays with its LayoutView (layout_view.h; per frame in
//! Rechrom's `LayoutViewHitTestState`), as in Blink.

use std::{cell::RefCell, rc::Rc};

/// EventHandler::SelectCursor / SelectAutoCursor over the resident owners.
pub mod cursor;
/// Call-scoped PointerEventManager geometry leaves.
pub mod pointer_hit_test;
/// LayoutView::HitTest's prepared query built from one borrowed FrameView.
pub mod frame_hit_test;

use crate::frame::Interaction;
use cursor::{
    CursorScreenInfo, PreparedResidentCursorHit, PreparedResidentCursorQuery,
    ResidentCursorError, ResidentCursorHitResult, ResidentCursorImageFailure,
    ResidentCursorScrollOwner,
};
use crate::cursor::Cursor;

/// The embedder side of WebFrameWidgetImpl::SetCursor.
pub type CursorSink = Rc<dyn Fn(Cursor)>;

#[derive(Default)]
pub struct HitTestingUnit {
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

    /// EventHandler::SelectCursor's read-only hit test at `point` over the
    /// borrowed resident owners (event_handler.cc:525-535). The returned hit
    /// holds only DOM and native identities; every loan ends here.
    pub fn HitTestForCursor(
        &self,
        document: &crate::ownership::InteractionDocument,
        point: layout::values::Offset,
        query: PreparedResidentCursorQuery<'_>,
    ) -> Result<PreparedResidentCursorHit, ResidentCursorError> {
        cursor::PrepareResidentCursor(document, point, query)
    }

    /// EventHandler::SelectCursor then WebFrameWidgetImpl::SetCursor
    /// (event_handler.cc:573-854). `None` keeps the current cursor, matching
    /// Blink's resize, autoscroll and LayoutObject "do not set cursor"
    /// branches.
    pub fn SelectAndSetCursor(
        &self,
        interaction: &Interaction<'_>,
        hit: PreparedResidentCursorHit,
        scroll: &ResidentCursorScrollOwner,
        screen: CursorScreenInfo,
        image_failures: &mut Vec<ResidentCursorImageFailure>,
    ) -> Result<Option<Cursor>, ResidentCursorError> {
        let selected =
            cursor::SelectPreparedResidentCursor(interaction, hit, scroll, screen, image_failures)?;
        if let Some(cursor) = &selected {
            self.SetCursor(cursor.clone());
        }
        Ok(selected)
    }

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
