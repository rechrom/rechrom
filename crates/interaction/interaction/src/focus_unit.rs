//! ◆ FocusUnit (`crates/interaction/README.md`, "Units"), steps C4a/C4b: the
//! Page's one FocusController (Blink keeps it on Page, not on a frame) and
//! each frame's Document focus owners. The root frame's focus navigation
//! creates the controller; every frame and the Page reach it here instead of
//! through a Page-side slot.
//!
//! Per frame, [`FrameFocus`] keeps the current Document's focus transaction
//! owner (`DocumentFocus`: Document::SetFocusedElement and its leaves) and
//! its retained focus navigation, both constructed once per Document by
//! `Interaction::BindFocusNavigation`. A call lends them the turn's focus
//! event dispatcher; neither keeps one.

use std::{cell::RefCell, rc::Rc};

use interaction_focus::core::page::focus_controller::FocusController;

use crate::adapter::{
    page_focus_controller::DocumentFocus, page_focus_navigation::PageFocusNavigation,
};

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

/// The frame's part of the FocusUnit, for its current Document: the
/// Document's focus transaction owner and its focus navigation.
#[derive(Default)]
pub(crate) struct FrameFocus {
    /// The Document's one focus owner (document.cc:5896-6157). The frame's
    /// `FrameEventDispatcher`, focus navigation and mouse focus share it.
    pub(crate) document_focus: RefCell<Option<Rc<DocumentFocus>>>,
    /// The Document's retained FocusController / ScopedFocusNavigation
    /// assembly (focus_controller.cc:2043-2274).
    pub(crate) focus_navigation: RefCell<Option<Rc<PageFocusNavigation>>>,
}

impl FrameFocus {
    /// The current Document's focus owner.
    pub(crate) fn DocumentFocus(&self) -> Option<Rc<DocumentFocus>> {
        self.document_focus.borrow().clone()
    }

    /// The current Document's focus navigation.
    pub(crate) fn Navigation(&self) -> Option<Rc<PageFocusNavigation>> {
        self.focus_navigation.borrow().clone()
    }

    /// A new Document was bound: the previous Document's owners go.
    pub(crate) fn DidBindDocument(&self) {
        *self.document_focus.borrow_mut() = None;
        *self.focus_navigation.borrow_mut() = None;
    }

    /// `BindFocusNavigation`: the new Document's owners, built once.
    pub(crate) fn Bind(
        &self,
        document_focus: Rc<DocumentFocus>,
        navigation: Rc<PageFocusNavigation>,
    ) {
        *self.focus_navigation.borrow_mut() = Some(navigation);
        *self.document_focus.borrow_mut() = Some(document_focus);
    }
}
