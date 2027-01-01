// Copyright The Chromium Authors. BSD-style license. See Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/editing/drag_caret.cc:55-87.
//! Resolve the drag range against current Layout. Drop editing owns the range.
#![allow(non_snake_case)]

use interaction_editing_core::core::editing::local_frame_selection::PageFrameSelection;
use interaction_hit_testing::frame::CaretQuery;
use layout::values::DOMSelection;

// Kept: a page can replace drag caret presentation without changing drop
// handling, the insertion caret, or the text selection.
pub trait IDragCaretEngine {
    fn Update(&self, frame: &PageFrameSelection, target: Option<DOMSelection>) -> bool;
}

pub struct DragCaretEngine;

impl IDragCaretEngine for DragCaretEngine {
    fn Update(&self, frame: &PageFrameSelection, target: Option<DOMSelection>) -> bool {
        let binding = frame.Host().Binding();
        let drag_position = target.and_then(|selection| {
            frame.Host().CaretGeometry(CaretQuery::Drag(selection))
        });

        let mut changed = None;
        frame.Host().EditingState().Emit(layout::values::EditingMutation::UpdateDragCaret {
            position: drag_position,
            changed: &mut changed,
        });
        let Some((previous, current)) = changed else { return false };
        // At most two display-item clients changed. Moving within one
        // owner invalidates it once. The borrow ends before layout runs.
        for node_id in previous
            .into_iter()
            .chain(current.filter(|node| Some(*node) != previous))
        {
            binding.ApplyLayout(layout::mutation::LayoutMutation::SelectionPaint { node_id });
        }
        true
    }
}
