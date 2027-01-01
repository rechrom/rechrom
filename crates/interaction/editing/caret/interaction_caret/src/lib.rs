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
#![allow(non_snake_case)]

pub use drag_caret::{DragCaretEngine, DragCaretForSelection, IDragCaretEngine};
pub use frame_caret::{
    FrameCaretChange, FrameCaretEngine, FrameCaretForSelection, FrameCaretInput, IFrameCaretEngine,
};
pub use selection_paint::{
    ISelectionPaintEngine, SelectionPaintChange, SelectionPaintEngine,
    SelectionPaintInvalidationNodes,
};

use interaction_editing_core::core::editing::{
    editing_owners::InteractionDocument, local_frame_selection::PageFrameSelection,
};
use layout::values::{DOMSelection, DocumentSelection};
use std::{cell::Cell, time::Instant};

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
pub struct CaretAppearance {
    pub selection_revision: u64,
    pub document_selection: Option<DocumentSelection>,
    pub focused_node: Option<dom::Element>,
}

/// The editor owns the previous appearance for this document. The page
/// owns the engines. No child retains the frame or its view.
pub struct CaretContext<'a> {
    pub selection: &'a PageFrameSelection,
    pub frame: &'a dyn ICaretFrame,
    pub appearance: &'a Cell<CaretAppearance>,
}

// Kept: the editor receives its appearance engine through the same
// constructor as commands and input. Deferred turns and paint use it alike.
pub trait ICaretEngine {
    fn NextBlinkDeadline(&self, selection: &PageFrameSelection) -> Option<Instant>;
    fn NeedsUpdate(&self, ctx: &CaretContext<'_>) -> bool;
    fn Update(&self, ctx: &CaretContext<'_>, restart_blink: bool) -> bool;
}

pub struct CaretEngine {
    frame: Box<dyn IFrameCaretEngine>,
    drag: Box<dyn IDragCaretEngine>,
    paint: Box<dyn ISelectionPaintEngine>,
}

impl Default for CaretEngine {
    fn default() -> Self {
        Self::new(
            Box::new(FrameCaretEngine),
            Box::new(DragCaretEngine),
            Box::new(SelectionPaintEngine),
        )
    }
}

impl CaretEngine {
    pub fn new(
        frame: Box<dyn IFrameCaretEngine>,
        drag: Box<dyn IDragCaretEngine>,
        paint: Box<dyn ISelectionPaintEngine>,
    ) -> Self {
        Self { frame, drag, paint }
    }
}

impl ICaretEngine for CaretEngine {
    fn NextBlinkDeadline(&self, selection: &PageFrameSelection) -> Option<Instant> {
        self.frame.NextBlinkDeadline(selection)
    }

    fn NeedsUpdate(&self, ctx: &CaretContext<'_>) -> bool {
        let last = ctx.appearance.get();
        let host = ctx.selection.Host();
        self.NextBlinkDeadline(ctx.selection)
            .is_some_and(|deadline| deadline <= Instant::now())
            || host.Selections().Revision() != last.selection_revision
            || ctx.frame.FocusedElement() != last.focused_node
            || host
                .EditingState()
                .drag_caret
                .borrow()
                .paint_state()
                .is_some()
            || ctx.frame.DragCaretSelection().is_some()
    }

    fn Update(&self, ctx: &CaretContext<'_>, restart_blink: bool) -> bool {
        let selection = ctx.selection;
        let binding = selection.Host().Binding();
        let selections = selection.Host().Selections();
        // Caret geometry can boundary-reshape a ShapeResult even when Layout
        // is otherwise current (the first blink after activation).
        let mut heap_scope = foundation::LayoutHeapScope::new();
        heap_scope.DeferCollection();

        // Drag geometry can run layout. Resolve focus and text state only
        // after the drag update returns, before computing insertion geometry.
        let drag_changed = self.drag.Update(selection, ctx.frame.DragCaretSelection());
        let focused = ctx.frame.FocusedElement();
        let document = selection.DocumentOwner();
        let FrameCaretChange {
            changed,
            directly_updated,
            previous_node,
            current_node,
        } = self.frame.Update(FrameCaretInput {
            selection,
            focused,
            has_text_control_selection: ctx.frame.HasTextInputState(document),
            restart_blink,
        });

        // LayoutSelection::Commit's invalidation set (layout_selection.cc
        // :287-337) over the frame's resident fragments.
        let revision = selections.Revision();
        let current_selection = selections.Document();
        let last = ctx.appearance.get();
        let selection_changed = last.selection_revision != revision;
        ctx.appearance.set(CaretAppearance {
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
                    if !std::rc::Rc::ptr_eq(view.document, document) {
                        return Vec::new();
                    }
                    let retained = view.LayoutResult();
                    let fragments = retained.as_ref().and_then(|retained| {
                        layout::result::PaintFragmentCursor::TryFromHandle(retained.Handle())
                    });

                    self.paint.InvalidationNodes(SelectionPaintChange {
                        fragments,
                        previous_selection: last.document_selection,
                        current_selection,
                        previous_caret_node: previous_node,
                        current_caret_node: current_node,
                    })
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
