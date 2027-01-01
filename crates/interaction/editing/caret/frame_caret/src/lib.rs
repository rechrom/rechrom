// Copyright The Chromium Authors. BSD-style license. See Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/editing/frame_caret.cc:107-114,216-279
// and caret_display_item_client.cc:189-200.
//! FrameCaret geometry, visibility and blinking for a single frame update.
#![allow(non_snake_case)]

use dom::Document;
use interaction_editing_core::core::editing::{
    editing_position_context::{CompositionSelectionOffsets, CurrentDOMSelectionForFocus},
    visible_position::VisiblePosition,
};
use interaction_editing_core::core::editing::{
    editing_position_context::{
        EditingPositionContext, FrameCaretPosition, VisibleDOMSelectionRootEditableElementForFocus,
    },
    local_frame_selection::PageFrameSelection,
};
use interaction_hit_testing::frame::LifecycleTarget;
use layout::result::LayoutOutput;
use layout::values::EditingPositionWithAffinity;
use std::time::Instant;

pub struct FrameCaretInput<'a> {
    pub selection: &'a PageFrameSelection,
    pub focused: Option<dom::Element>,
    pub has_text_control_selection: bool,
    pub restart_blink: bool,
}

#[derive(Default)]
pub struct FrameCaretChange {
    pub changed: bool,
    pub directly_updated: bool,
    pub previous_node: Option<u64>,
    pub current_node: Option<u64>,
}

// Kept: the same installed implementation owns the deadline queried by
// the scheduler and the blink transition that consumes it.
pub trait IFrameCaretEngine {
    fn NextBlinkDeadline(&self, selection: &PageFrameSelection) -> Option<Instant>;
    fn Update(&self, input: FrameCaretInput<'_>) -> FrameCaretChange;
}

pub struct FrameCaretEngine;

impl IFrameCaretEngine for FrameCaretEngine {
    fn NextBlinkDeadline(&self, selection: &PageFrameSelection) -> Option<Instant> {
        selection
            .Host()
            .EditingState()
            .caret
            .borrow()
            .NextBlinkDeadline()
    }
    fn Update(&self, input: FrameCaretInput<'_>) -> FrameCaretChange {
        let FrameCaretInput {
            selection,
            focused,
            has_text_control_selection,
            restart_blink,
        } = input;
        let binding = selection.Host().Binding();
        let state = selection.Host().EditingState();
        // FrameSelection::UpdateAppearance asks Layout for caret geometry
        // only while the frame's Page is focused and the frame owns an
        // editable or document selection (frame_caret.cc
        // ShouldShowCaret); flushing layout on every update would rebuild
        // paint inputs before a composited animation can update.
        let has_document_selection = selection.Host().Selections().DOMSelection().is_some();
        let page_focused = binding
            .ReadView(|view| view.page.page_focused)
            .unwrap_or(false);
        let position = if page_focused && (has_text_control_selection || has_document_selection) {
            if binding
                .UpdateLifecycle(LifecycleTarget::StyleAndLayout)
                .is_ok()
            {
                binding
                    .ReadView(|view| {
                        if !std::rc::Rc::ptr_eq(view.document, selection.DocumentOwner()) {
                            return None;
                        }
                        FrameCaretForSelection(
                            view.dom.GetDocument(),
                            view.LayoutOutput()?,
                            selection.Host().Selections(),
                            focused.map(dom::Element::Id),
                        )
                    })
                    .ok()
                    .flatten()
            } else {
                None
            }
        } else {
            None
        };

        // FrameCaret::SetVisibleIfActive / the blink timer.
        let (
            changed,
            previous_node,
            current_node,
            block_text_invalidations,
            needs_pac_update,
            visible_if_active,
        ) = {
            let mut caret = state.caret.borrow_mut();
            let previous_node = caret.paint_state().map(|paint| paint.node_id);
            let changed = caret.update(position, std::time::Instant::now(), restart_blink);
            let current_node = caret.paint_state().map(|paint| paint.node_id);
            (
                changed,
                previous_node,
                current_node,
                caret.TakeBlockCaretTextInvalidations(),
                caret.TakePaintArtifactCompositorNeedsUpdate(),
                caret.TakeVisibleIfActiveUpdate(),
            )
        };
        // FrameCaret::SetVisibleIfActive (frame_caret.cc:254-279): the
        // composited caret opacity is updated directly; otherwise the caret's
        // display item client repaints (SetNeedsNonCompositedPaintInvalidation).
        let directly_updated = visible_if_active.is_some_and(|visible| {
            let direct = binding.host.SetCaretVisibleIfActive(binding.frame, visible);
            if !direct {
                state
                    .caret
                    .borrow()
                    .display_item_client()
                    .InvalidateForCaretPaint();
            }
            direct
        });
        if needs_pac_update {
            // CaretDisplayItemClient::UpdateStyleAndLayoutIfNeeded: "The caret
            // property tree space may have changed."
            binding
                .host
                .SetPaintArtifactCompositorNeedsUpdate(binding.frame);
        }
        if !block_text_invalidations.is_empty() {
            binding.ApplyLayout(layout::mutation::LayoutMutation::Selection(
                layout::queries::selection::SelectionMutation::InvalidateBlockCaretText {
                    anchors: &block_text_invalidations,
                },
            ));
        }

        FrameCaretChange {
            changed,
            previous_node,
            current_node,
            directly_updated,
        }
    }
}

/// Source FrameCaret::ShouldShowCaret and CaretDisplayItemClient's native
/// painter update. Read canonical selection and live resident geometry only.
pub fn FrameCaretForSelection(
    document: &Document,
    layout: LayoutOutput<'_>,
    selections: &layout::values::SelectionState,
    focused: Option<u64>,
) -> Option<layout::values::TextCaret> {
    let _lifecycle = document.Lifecycle().DisallowTransition();
    let focused = focused?;
    let context = EditingPositionContext::ForLayout(document, layout);
    if let Some(control) = selections.ActiveControl().filter(|id| *id == focused) {
        let index = document.FindNodeById(control)?;
        let node = document.Node(index);
        if node.FindAttribute("disabled").is_some() || node.FindAttribute("readonly").is_some() {
            return None;
        }
        let raw_selection = CurrentDOMSelectionForFocus(document, selections)?;
        let position = FrameCaretPosition(document, layout, Some(raw_selection))?;
        let source_position = context.SourceCaretPosition(position);
        let editing_offset = source_position
            .position
            .ComputeEditingOffset(&context)
            .min(i32::MAX as usize) as i32;
        let layout_node = layout.Node(position.position.node_id?)?;
        let composing = selections.Composition(control).is_some();
        let (node_id, native) = layout_node.CaretPainterGeometryForComposition(
            &position,
            editing_offset,
            layout_node.CaretBarWidth(),
            composing,
        )?;
        let mut caret =
            selections.CaretForUTF16Value(document, control, &document.ControlValueUTF16(index))?;
        caret.node_id = node_id;
        caret.native = Some(native);
        caret.control_block_text = caret.composition.is_none()
            && layout
                .Node(control)
                .is_some_and(|node| node.HasBlockCaretTextOverride());
        return Some(caret);
    }
    let raw_selection = selections.DOMSelection()?;
    let root =
        VisibleDOMSelectionRootEditableElementForFocus(document, layout, Some(raw_selection))?;
    let composition = selections.Composition(root);
    let position = FrameCaretPosition(document, layout, Some(raw_selection)).or_else(|| {
        // A selected preedit has no visible insertion bar, but retains the
        // native focus rectangle for the platform candidate window.
        composition?;
        let visible = VisiblePosition::Create(
            &context,
            context.SourceCaretPosition(EditingPositionWithAffinity {
                position: raw_selection.focus,
                affinity: raw_selection.affinity,
            }),
        );
        context.NativeCaretPosition(visible.ToPositionWithAffinity())
    })?;
    let source_position = context.SourceCaretPosition(position);
    context.RootEditableElementOf(&source_position.position)?;
    let offset = source_position
        .position
        .ComputeEditingOffset(&context)
        .min(i32::MAX as usize) as i32;
    if !context.CaretHasFocus(source_position, focused) {
        return None;
    }
    let node = layout.Node(position.position.node_id?)?;
    let (node_id, native) = node.CaretPainterGeometryForComposition(
        &position,
        offset,
        node.CaretBarWidth(),
        composition.is_some(),
    )?;
    let selected_offsets = if raw_selection.anchor != raw_selection.focus && composition.is_some() {
        let range = CompositionSelectionOffsets(&context, root, raw_selection)?;
        Some((range.start as u32, range.end as u32))
    } else {
        None
    };
    Some(layout::values::TextCaret {
        node_id,
        text_control_host: None,
        utf16_offset: offset as u32,
        empty: false,
        composition: composition.map(|range| {
            (
                range.Start().min(u32::MAX as usize) as u32,
                range.End().min(u32::MAX as usize) as u32,
            )
        }),
        selection: selected_offsets,
        native: Some(native),
        control_block_text: false,
    })
}
