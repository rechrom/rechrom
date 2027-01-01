// Copyright (C) 2005, 2006, 2007, 2008 Apple Inc. All rights reserved.
// This library is free software under the GNU Library General Public License,
// version 2 or (at your option) any later version; see Chromium COPYING.LIB.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/editing/selection_controller.h:55-62,116-123,132-153
// Source: third_party/blink/renderer/core/editing/selection_controller.cc:72-84,468-479,1430-1436,1495-1524.
// The frame retains this state across input turns and selection notifications.
use super::frame_selection_positions::PointerHitResult as H;
use interaction_input::public::common::input::{
    web_input_event::WebInputEvent, web_mouse_event::WebMouseEvent,
};
use std::cell::Cell;

pub struct MouseEventWithSelectionHit<'a> {
    pub event: &'a WebMouseEvent,
    pub hit: &'a H,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SelectionState {
    kHaveNotStartedSelection,
    kPlacedCaret,
    kExtendedSelection,
}
#[derive(Clone, Copy)]
pub enum SelectionContextMenu {
    Touch,
    AdjustSelectionReset,
}

/// Call-scoped projection of the original MouseEventObject's immutable fields.
#[derive(Clone, Copy)]
pub struct SelectionContextMenuEvent {
    pub click_count: i32,
    pub from_touch: bool,
    pub menu_source: interaction_input::ui::base::mojom::menu_source_type::MenuSourceType,
}
// Kept: two impls (FrameMouseSelection, FrameSelectionPositions).
pub trait PreparedSelectionGeometry {
    fn Prepare(&self, preparation: SelectionGeometryPreparation);
}
#[derive(Clone, Copy)]
pub enum SelectionGeometryPreparation {
    StyleAndLayoutForSelection,
    StyleAndLayoutForInput,
    StyleAndLayoutTree,
}

// Source: selection_controller.h:132-138; selection_controller.cc:72-84,1430-1436.
// Shared native input state, retained by both the full controller and facade.
#[derive(Default)]
pub struct SelectionControllerState {
    pub mouse_down_may_start_select: Cell<bool>,
    pub mouse_down_was_single_click_in_selection: Cell<bool>,
    /// The controller's gesture and bidi-anchor fields (selection_controller.h:
    /// 132-153), shared with the per-call controller ports; never a second
    /// selection endpoint store.
    pub gesture_state: super::gesture_selection::GestureSelectionState,
}
impl SelectionControllerState {
    pub fn SetMouseDownMayStartSelect(&self, may_start: bool) {
        self.mouse_down_may_start_select.set(may_start);
    }
    pub fn MouseDownMayStartSelect(&self) -> bool {
        self.mouse_down_may_start_select.get()
    }
    // Source: selection_controller.cc:1162-1163,1467-1469.
    pub fn ResetSingleClickInSelection(&self) {
        self.mouse_down_was_single_click_in_selection.set(false);
    }
    pub fn MouseDownWasSingleClickInSelection(&self) -> bool {
        self.mouse_down_was_single_click_in_selection.get()
    }
    // Source: selection_controller.cc:468-479. The original FrameSelection
    // owner supplies Contains; the input owner retains only the source flag.
    pub fn RecordSingleClickInSelection(&self, extend_selection: bool, contains: bool) -> bool {
        if extend_selection || !contains {
            return false;
        }
        self.mouse_down_was_single_click_in_selection.set(true);
        true
    }
}

// Source selection_controller.cc:1495-1524. Both the mouse manager and
// EventHandler use this exact event-modifier predicate.
pub fn IsSelectionOverLink(event: &WebMouseEvent, is_over_link: bool) -> bool {
    event.GetModifiers() & WebInputEvent::kAltKey != 0 && is_over_link
}
pub fn IsExtendingSelection(
    event: &WebMouseEvent,
    is_over_link: bool,
    has_image: bool,
    is_user_node_draggable: bool,
) -> bool {
    event.GetModifiers() & WebInputEvent::kShiftKey != 0
        && !is_over_link
        && !has_image
        && !is_user_node_draggable
}
