// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: selection_controller.cc:189-207,712-826,955-1053,1321-1356.
// Source: selection_controller.h:132-153. The frame owns these fields
// inside SelectionControllerState. Input transactions borrow them together.
use super::{
    frame_selection_positions::FrameSelectionPosition as P, selection_controller::SelectionState,
};
use std::cell::{Cell, RefCell};

/// Source fields, retained by the original SelectionController owner. Endpoints
/// in this state are only the source's optional bidi anchor, never a selection.
pub struct GestureSelectionState {
    pub selection_state: Cell<SelectionState>,
    pub original_anchor: RefCell<Option<P>>,
    pub mouse_down_was_single_click_on_caret: Cell<bool>,
    pub mouse_down_allows_multi_click: Cell<bool>,
}
impl Default for GestureSelectionState {
    fn default() -> Self {
        Self {
            selection_state: Cell::new(SelectionState::kHaveNotStartedSelection),
            original_anchor: RefCell::new(None),
            mouse_down_was_single_click_on_caret: Cell::new(false),
            mouse_down_allows_multi_click: Cell::new(false),
        }
    }
}
