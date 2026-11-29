//! ◆ HitTestingUnit (`crates/interaction/README.md`, "Units"), step C2a: the
//! cursor the widget last set. EventHandler::SelectCursor results, the
//! middle-click panning cursors and forced re-hit-tests all set it here; the
//! embedder hears only changes (WebFrameWidgetImpl::SetCursor keeps the last
//! cursor and drops repeats).
//!
//! C2b moves the hit-test cache and cursor selection in, over concrete DOM
//! nodes instead of the `HitTest*` port traits.

use std::{cell::RefCell, rc::Rc};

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
}
