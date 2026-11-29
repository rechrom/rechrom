//! ◆ EditingUnit (`crates/interaction/README.md`, "Units"), step C5a: the root
//! frame's FrameSelection, reached here instead of through a Page-side slot.
//! The frame's `Interaction` owns the selection; the unit names it for the
//! Page (hit testing asks whether a point is inside the selection).

use std::{cell::RefCell, rc::{Rc, Weak}};

use crate::adapter::page_frame_selection::PageFrameSelection;

#[derive(Default)]
pub struct EditingUnit {
    frame_selection: RefCell<Weak<PageFrameSelection>>,
}

impl EditingUnit {
    pub fn SetFrameSelection(&self, selection: &Rc<PageFrameSelection>) {
        *self.frame_selection.borrow_mut() = Rc::downgrade(selection);
    }

    pub fn FrameSelection(&self) -> Option<Rc<PageFrameSelection>> {
        self.frame_selection.borrow().upgrade()
    }
}
