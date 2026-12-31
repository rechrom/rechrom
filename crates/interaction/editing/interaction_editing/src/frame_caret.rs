//! FrameCaret::UpdateAppearance, DragCaret and LayoutSelection::Commit's
//! paint invalidation for one LocalFrame (frame_caret.cc UpdateAppearance /
//! SetVisibleIfActive / CaretBlinkTimerFired, drag_caret.cc,
//! layout_selection.cc:287-337 Commit,
//! frame_selection.cc DidLayout / UpdateAppearance), run once per lifecycle
//! and per input for every frame, the main frame and each iframe.
//!
//! The caret, drag caret and selection paint state are the frame's
//! `LayoutEditingState` (only Interaction writes it; Paint reads it). Their
//! geometry comes from the frame's resident Layout through one borrowed
//! FrameView after Document::UpdateStyleAndLayout; the changed nodes go to
//! Layout's selection-paint invalidation through the FrameHost, and the
//! frame asks LocalFrameView::ScheduleAnimation for the paint.
//!
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! third_party/blink/renderer/core/editing/frame_caret.cc,
//! core/editing/drag_caret.cc, core/editing/layout_selection.cc,
//! core/editing/frame_selection.cc.
use std::collections::HashSet;

use crate::core::editing::editing_position_context::{
    DragCaretForSelection, FrameCaretForSelection,
};
use crate::core::editing::layout_selection_invalidation::SelectionPaintInvalidationNodes;
use crate::core::editing::{editing_owners::InteractionDocument};
use crate::{EditingEngine, LocalFrameEditing};
use interaction_hit_testing::frame::LifecycleTarget;
use layout::values::{DOMSelection, DocumentSelection};

// Kept: the current frame lends focus, drag and text input reads to
// FrameCaret without retaining Interaction or a Layout view.
pub trait ICaretFrame {
    fn FocusedElement(&self) -> Option<dom::Element>;
    fn DragCaretSelection(&self) -> Option<DOMSelection>;
    fn HasTextInputState(&self, document: &InteractionDocument) -> bool;
}

/// What the frame's last appearance update saw (FrameCaret's and
/// LayoutSelection's previous state): the SelectionState revision, the
/// document selection LayoutSelection committed and the focused element the
/// caret followed.
#[derive(Clone, Copy, Default)]
pub(crate) struct FrameCaretAppearance {
    pub(crate) selection_revision: u64,
    pub(crate) document_selection: Option<DocumentSelection>,
    pub(crate) focused_node: Option<dom::Element>,
}

impl EditingEngine {
    /// Whether the frame's caret appearance inputs changed since its last
    /// update: the caret blink timer fired, or the selection, focused
    /// element or drag caret moved (FrameCaret::CaretBlinkTimerFired,
    /// FrameSelection::DidSetSelectionDeprecated →
    /// ScheduleVisualUpdateForPaintInvalidationIfNeeded).
    pub fn NeedsCaretUpdate(&self, editing: &LocalFrameEditing, frame: &dyn ICaretFrame) -> bool {
        let Some(selection) = editing.FrameSelection() else {
            return false;
        };
        let state = selection.Host().EditingState();
        let last = editing.appearance.get();
        let focused = frame.FocusedElement();
        let needs_update = state
            .caret
            .borrow()
            .NextBlinkDeadline()
            .is_some_and(|deadline| deadline <= std::time::Instant::now())
            || editing.selections.Revision() != last.selection_revision
            || focused != last.focused_node
            || state.drag_caret.borrow().paint_state().is_some()
            || frame.DragCaretSelection().is_some();
        needs_update
    }

    /// FrameCaret::UpdateAppearance with the DragCaret and
    /// LayoutSelection::Commit's paint invalidation for this frame;
    /// `restart_blink` restarts the caret blink (FrameCaret::ResetBlinking).
    /// True when the frame's editing paint changed (its paint was
    /// invalidated and a visual update scheduled).
    pub fn UpdateCaret(
        &self,
        editing: &LocalFrameEditing,
        frame: &dyn ICaretFrame,
        restart_blink: bool,
    ) -> bool {
        let Some(selection) = editing.FrameSelection() else {
            return false;
        };
        let binding = selection.Host().Binding();
        let state = selection.Host().EditingState();
        // Caret geometry can boundary-reshape a ShapeResult even when Layout
        // is otherwise current (the first blink after activation).
        let mut heap_scope = foundation::LayoutHeapScope::new();
        heap_scope.DeferCollection();

        // DragCaret (drag_caret.cc): DragController's caret position over
        // the frame's Layout, after Document::UpdateStyleAndLayout.
        let drag_position = frame.DragCaretSelection().and_then(|selection| {
            binding
                .UpdateLifecycle(LifecycleTarget::StyleAndLayout)
                .ok()?;
            binding
                .ReadView(|view| {
                    DragCaretForSelection(
                        view.dom.GetDocument(),
                        view.LayoutOutput()?,
                        Some(selection),
                    )
                })
                .ok()
                .flatten()
        });
        let (drag_changed, drag_nodes) = {
            let mut drag = state.drag_caret.borrow_mut();
            let previous = drag.paint_state().map(|paint| paint.node_id);
            let changed = drag.update(drag_position);
            let current = drag.paint_state().map(|paint| paint.node_id);
            (
                changed,
                previous.into_iter().chain(current).collect::<HashSet<_>>(),
            )
        };
        if drag_changed {
            for node_id in drag_nodes {
                binding.ApplyLayout(layout::mutation::LayoutMutation::SelectionPaint { node_id });
            }
        }

        // FrameSelection::UpdateAppearance asks Layout for caret geometry
        // only while the frame's Page is focused and the frame owns an
        // editable or document selection (frame_caret.cc
        // ShouldShowCaret); flushing layout on every update would rebuild
        // paint inputs before a composited animation can update.
        let focused = frame.FocusedElement();
        let document = selection.DocumentOwner();
        // The canonical FrameSelection (SelectionEditor), which
        // FrameCaretForSelection reads; the text-paint projection is derived
        // later by LayoutSelection::Commit.
        let has_document_selection = editing.selections.DOMSelection().is_some();
        let has_text_control_selection = frame.HasTextInputState(document);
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
                        FrameCaretForSelection(
                            view.dom.GetDocument(),
                            view.LayoutOutput()?,
                            &editing.selections,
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

        // LayoutSelection::Commit's invalidation set (layout_selection.cc
        // :287-337) over the frame's resident fragments.
        let revision = editing.selections.Revision();
        let current_selection = editing.selections.Document();
        let last = editing.appearance.get();
        let selection_changed = last.selection_revision != revision;
        editing.appearance.set(FrameCaretAppearance {
            selection_revision: revision,
            document_selection: current_selection,
            focused_node: focused,
        });
        if selection_changed || previous_node != current_node {
            // A synchronous focus or edit dispatch can invalidate Layout
            // after the frame's last paint: the fragments then have no
            // committed paint input and the walk waits for the next
            // lifecycle.
            let affected = binding
                .ReadView(|view| {
                    let retained = view.LayoutResult();
                    let fragments = retained.as_ref().and_then(|retained| {
                        layout::result::PaintFragmentCursor::TryFromHandle(retained.Handle())
                    });
                    SelectionPaintInvalidationNodes(
                        fragments,
                        last.document_selection,
                        current_selection,
                        previous_node,
                        current_node,
                    )
                })
                .unwrap_or_default();
            for node_id in affected {
                binding.ApplyLayout(layout::mutation::LayoutMutation::SelectionPaint { node_id });
            }
        }

        if directly_updated && !selection_changed && !drag_changed && previous_node == current_node
        {
            // The directly updated opacity rides the commit the update
            // requested; nothing is repainted.
            selection.Host().ScheduleVisualUpdate();
            return true;
        }
        if changed || selection_changed || drag_changed {
            // FrameCaret and the CaretDisplayItemClient invalidate paint;
            // moving or hiding the caret does not make the text control need
            // layout (control value mutations invalidate geometry through
            // the DOM).
            document.borrow_mut().InvalidatePaint();
            selection.Host().ScheduleVisualUpdate();
            return true;
        }
        false
    }
}
