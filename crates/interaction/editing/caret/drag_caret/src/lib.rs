// Copyright The Chromium Authors. BSD-style license. See Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/editing/drag_caret.cc:55-87.
//! Resolve the drag range against current Layout. Drop editing owns the range.
#![allow(non_snake_case)]

use dom::Document;
use interaction_editing_core::core::editing::{
    editing_position_context::{
        EditingPositionContext, FrameCaretPosition, VisibleDOMSelectionRootEditableElementForFocus,
    },
    local_frame_selection::PageFrameSelection,
};
use interaction_hit_testing::frame::LifecycleTarget;
use layout::{result::LayoutOutput, values::DOMSelection};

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
            binding
                .UpdateLifecycle(LifecycleTarget::StyleAndLayout)
                .ok()?;
            binding
                .ReadView(|view| {
                    if !std::rc::Rc::ptr_eq(view.document, frame.DocumentOwner()) {
                        return None;
                    }
                    DragCaretForSelection(
                        view.dom.GetDocument(),
                        view.LayoutOutput()?,
                        Some(selection),
                    )
                })
                .ok()
                .flatten()
        });

        let (previous, current) = {
            let mut drag = frame.Host().EditingState().drag_caret.borrow_mut();
            let previous = drag.paint_state().map(|paint| paint.node_id);
            if !drag.update(drag_position) {
                return false;
            }
            (previous, drag.paint_state().map(|paint| paint.node_id))
        };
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

/// DragCaret::UpdateStyleAndLayoutIfNeeded resolves the retained native range
/// against the same live resident fragments and canonical anchor style.
pub fn DragCaretForSelection(
    document: &Document,
    layout: LayoutOutput<'_>,
    selection: Option<DOMSelection>,
) -> Option<layout::values::TextCaret> {
    let _lifecycle = document.Lifecycle().DisallowTransition();
    let selection = selection?;
    VisibleDOMSelectionRootEditableElementForFocus(document, layout, Some(selection))?;
    let position = FrameCaretPosition(document, layout, Some(selection))?;
    let context = EditingPositionContext::ForLayout(document, layout);
    let source = context.SourceCaretPosition(position).position;
    let offset = source.ComputeEditingOffset(&context).min(u32::MAX as usize) as u32;
    let node = layout.Node(position.position.node_id?)?;
    let (node_id, native) = node.CaretPainterGeometryForComposition(
        &position,
        offset as i32,
        node.CaretBarWidth(),
        false,
    )?;
    Some(layout::values::TextCaret {
        node_id,
        text_control_host: None,
        utf16_offset: offset,
        empty: false,
        composition: None,
        selection: None,
        native: Some(native),
        control_block_text: false,
    })
}
