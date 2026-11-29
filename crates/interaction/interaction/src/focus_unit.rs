//! ◆ FocusUnit (`crates/interaction/README.md`, "Units"), step C4a: the
//! Page's one FocusController (Blink keeps it on Page, not on a frame). The
//! root frame's focus navigation creates it; every frame and the Page reach it
//! here instead of through a Page-side slot.

use std::{cell::RefCell, rc::Rc};

use interaction_default::core::page::focus_controller::FocusController;

#[derive(Default)]
pub struct FocusUnit {
    controller: RefCell<Option<Rc<FocusController>>>,
}

impl FocusUnit {
    /// Page::Page constructs the FocusController; here the root document's
    /// focus navigation hands over the one it built.
    pub fn SetController(&self, controller: Option<Rc<FocusController>>) {
        *self.controller.borrow_mut() = controller;
    }

    pub fn Controller(&self) -> Option<Rc<FocusController>> {
        self.controller.borrow().clone()
    }
}
