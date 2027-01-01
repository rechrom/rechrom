// Copyright The Chromium Authors. BSD-style license. See Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/editing/frame_selection.cc:231-251,1572-1625
// and third_party/blink/renderer/core/editing/granularity_strategy.cc:72-88.
//! Resolve viewport handle movements on the current frame. The parent
//! publishes the result after geometry and editing-boundary queries finish.
#![allow(non_snake_case)]

use interaction_editing_core::core::editing::local_frame_selection::PageFrameSelection;
use layout::values::DOMSelection;

/// Widget selection commands carry viewport coordinates, never DOM offsets.
/// Source: ui/touch_selection/touch_selection_controller.cc:477-505.
#[derive(Clone, Copy, Debug)]
pub enum SelectionEdit {
    SelectBetween {
        base: (i32, i32),
        extent: (i32, i32),
    },
    MoveExtent((i32, i32)),
    MoveCaret((i32, i32)),
}

/// Missing geometry leaves the selection alone. A completed caret query
/// in an editable root can explicitly clear it.
pub enum SelectionHandleUpdate {
    Unchanged,
    Clear,
    Select(DOMSelection),
}

// Kept: the embedder can change handle movement independently of mouse
// selection, drag caret hit testing and the frame's publication policy.
pub trait ISelectionHandleEngine {
    fn Resolve(&self, frame: &PageFrameSelection, edit: SelectionEdit) -> SelectionHandleUpdate;
}

pub struct SelectionHandleEngine;

impl ISelectionHandleEngine for SelectionHandleEngine {
    fn Resolve(&self, frame: &PageFrameSelection, edit: SelectionEdit) -> SelectionHandleUpdate {
        use SelectionHandleUpdate::{Clear, Select, Unchanged};
        match edit {
            SelectionEdit::MoveCaret(point) => {
                // WebLocalFrameImpl::MoveCaretSelection maps through the live
                // viewport before FrameSelection checks the editable root.
                let Some(point) = frame.ViewportToContentsPoint(point) else {
                    return Unchanged;
                };
                if frame
                    .SelectionView()
                    .VisibleSelectionRootEditableElement(frame.Current())
                    .is_none()
                {
                    return Unchanged;
                }
                frame
                    .CaretSelectionForContentsPoint(point)
                    .map_or(Clear, Select)
            }
            SelectionEdit::SelectBetween { base, extent } => {
                Self::Extend(frame, frame.CaretSelectionForViewportPoint(base), extent)
            }
            SelectionEdit::MoveExtent(point) => Self::Extend(frame, frame.Current(), point),
        }
    }
}

impl SelectionHandleEngine {
    // CharacterGranularityStrategy keeps the anchor when crossing it and
    // skips the coincident position instead of collapsing the selection.
    fn Extend(
        frame: &PageFrameSelection,
        base: Option<DOMSelection>,
        point: (i32, i32),
    ) -> SelectionHandleUpdate {
        let Some(mut selection) = base else {
            return SelectionHandleUpdate::Unchanged;
        };
        let Some(extent) = frame.CaretSelectionForViewportPoint(point) else {
            return SelectionHandleUpdate::Unchanged;
        };
        if selection.anchor == extent.focus {
            return SelectionHandleUpdate::Unchanged;
        }
        selection.focus = extent.focus;
        SelectionHandleUpdate::Select(selection)
    }
}
