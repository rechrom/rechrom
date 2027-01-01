// Copyright The Chromium Authors. BSD-style license. See Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/editing/frame_caret.cc:107-114,216-279
// and caret_display_item_client.cc:189-200.
//! FrameCaret geometry, visibility and blinking for a single frame update.
#![allow(non_snake_case)]

use interaction_editing_core::core::editing::local_frame_selection::PageFrameSelection;
use interaction_hit_testing::frame::{CaretQuery, QueryRequest};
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
        let mut page_focused = false;
        if has_text_control_selection || has_document_selection {
            binding.Query(QueryRequest::IsPageFocused {
                document: selection.SelectionView().document_root,
                result: &mut page_focused,
            });
        }
        let position = if page_focused {
            selection.Host().CaretGeometry(CaretQuery::Insertion { focused })
        } else {
            None
        };

        // FrameCaret::SetVisibleIfActive / the blink timer.
        let mut result = layout::values::CaretUpdate::default();
        state.Emit(layout::values::EditingMutation::UpdateCaret {
            position,
            now: Instant::now(),
            restart: restart_blink,
            result: &mut result,
        });
        let layout::values::CaretUpdate {
            changed, previous_node, current_node, block_text_invalidations,
            needs_pac_update, visible_if_active,
        } = result;
        let directly_updated = visible_if_active.is_some_and(|visible| {
            let mut direct = false;
            binding.Apply(interaction_hit_testing::frame::FrameMutation::CaretVisibility {
                visible, applied: &mut direct,
            });
            if !direct {
                state.Emit(layout::values::EditingMutation::InvalidateCaretPaint);
            }
            direct
        });
        if needs_pac_update {
            // CaretDisplayItemClient::UpdateStyleAndLayoutIfNeeded: "The caret
            // property tree space may have changed."
            binding.Apply(interaction_hit_testing::frame::FrameMutation::PaintArtifactCompositorUpdate);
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
