//! Synchronous changes to the frame's selection and caret paint inputs.
//! Blink core/editing/frame_selection.cc, frame_caret.cc and drag_caret.cc.
//! A bound frame lends results to its receiver. Only a standalone owner
//! without an emitter applies changes locally.
use super::*;
use std::time::Instant;

pub type EditingEmitter = Rc<dyn Fn(EditingOutput<'_>)>;

/// Only an emitted mutation can enter the receiver's apply path.
pub struct EditingOutput<'a> {
    owner: &'a SelectionState,
    pub mutation: EditingMutation<'a>,
}

impl EditingOutput<'_> {
    pub fn Apply(self, current: &LayoutEditingState) {
        if std::ptr::eq(self.owner, &*current.selections) {
            current.Apply(self.mutation);
        }
    }
}

pub enum SelectionMutation<'a> {
    Markers(Rc<[DocumentCompositionMarker]>),
    Control(&'a Document, u64, Selection),
    CachedControl(&'a Document, u64, Selection),
    ActiveControl(&'a Document, u64, Selection),
    Clear,
    Composition(u64, Option<Selection>),
    ClearCompositions,
    Endpoints(Option<DOMSelection>, Option<DocumentSelection>),
    Adjust(DOMSelection),
    Handles(bool),
    Pending,
}

pub enum EditingMutation<'a> {
    Selection(SelectionMutation<'a>),
    EnableCaret(bool, &'a mut bool),
    StopBlink(&'a mut bool),
    SuspendBlink(bool),
    UpdateCaret {
        position: Option<TextCaret>,
        now: Instant,
        restart: bool,
        result: &'a mut CaretUpdate,
    },
    UpdateDragCaret {
        position: Option<TextCaret>,
        changed: &'a mut Option<(Option<u64>, Option<u64>)>,
    },
    InvalidateCaretPaint,
}

#[derive(Default)]
pub struct CaretUpdate {
    pub changed: bool,
    pub previous_node: Option<u64>,
    pub current_node: Option<u64>,
    pub block_text_invalidations: Vec<u64>,
    pub needs_pac_update: bool,
    pub visible_if_active: Option<bool>,
}

impl SelectionState {
    pub(super) fn Emit(&self, change: SelectionMutation<'_>) {
        let output = self.output.borrow().clone();
        if let Some(output) = output {
            output(EditingOutput {
                owner: self,
                mutation: EditingMutation::Selection(change),
            });
        } else {
            self.ApplySelection(change);
        }
    }

    pub fn SetHasPendingSelection(&self) {
        self.Emit(SelectionMutation::Pending);
    }

    fn ApplySelection(&self, change: SelectionMutation<'_>) {
        use SelectionMutation as M;
        match change {
            M::Markers(ranges) => self.ApplySetDocumentCompositionMarkers(ranges),
            M::Control(dom, id, selection) => self.ApplySet(dom, id, selection),
            M::CachedControl(dom, id, selection) => {
                self.ApplySetCachedControlSelection(dom, id, selection)
            }
            M::ActiveControl(dom, id, selection) => {
                self.ApplySetActiveControlSelection(dom, id, selection)
            }
            M::Clear => self.ApplyClear(),
            M::Composition(id, range) => self.ApplySetComposition(id, range),
            M::ClearCompositions => self.ApplyClearCompositions(),
            M::Endpoints(selection, paint) => self.ApplySetDOMSelection(selection, paint),
            M::Adjust(selection) => self.ApplyAdjustDOMSelectionForMutation(selection),
            M::Handles(visible) => self.ApplySetSelectionHandlesVisible(visible),
            M::Pending => self.layout_selection.borrow_mut().SetHasPendingSelection(),
        }
    }
}

impl LayoutEditingState {
    pub fn BindOutput(&self, output: EditingEmitter) {
        self.selections.output.replace(Some(output));
    }

    pub fn NextBlinkDeadline(&self) -> Option<Instant> {
        self.caret.borrow().NextBlinkDeadline()
    }

    pub fn HasDragCaret(&self) -> bool {
        self.drag_caret.borrow().paint_state().is_some()
    }

    pub fn Emit(&self, change: EditingMutation<'_>) {
        let output = self.selections.output.borrow().clone();
        if let Some(output) = output {
            output(EditingOutput {
                owner: &self.selections,
                mutation: change,
            });
        } else {
            self.Apply(change);
        }
    }

    fn Apply(&self, change: EditingMutation<'_>) {
        use EditingMutation as M;
        match change {
            M::Selection(change) => self.selections.ApplySelection(change),
            M::EnableCaret(enabled, result) => {
                *result = self.caret.borrow_mut().SetCaretEnabled(enabled)
            }
            M::StopBlink(result) => *result = self.caret.borrow_mut().StopCaretBlinkTimer(),
            M::SuspendBlink(suspended) => {
                self.caret.borrow_mut().SetCaretBlinkingSuspended(suspended)
            }
            M::InvalidateCaretPaint => self
                .caret
                .borrow()
                .display_item_client()
                .InvalidateForCaretPaint(),
            M::UpdateCaret {
                position,
                now,
                restart,
                result,
            } => {
                let mut caret = self.caret.borrow_mut();
                result.previous_node = caret.paint_state().map(|paint| paint.node_id);
                result.changed = caret.update(position, now, restart);
                result.current_node = caret.paint_state().map(|paint| paint.node_id);
                result.block_text_invalidations = caret.TakeBlockCaretTextInvalidations();
                result.needs_pac_update = caret.TakePaintArtifactCompositorNeedsUpdate();
                result.visible_if_active = caret.TakeVisibleIfActiveUpdate();
            }
            M::UpdateDragCaret { position, changed } => {
                let mut drag = self.drag_caret.borrow_mut();
                let previous = drag.paint_state().map(|paint| paint.node_id);
                *changed = drag
                    .update(position)
                    .then(|| (previous, drag.paint_state().map(|paint| paint.node_id)));
            }
        }
    }
}
