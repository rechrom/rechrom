// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source core/editing/selection_editor.cc:106-247,360-524,597-660.
//! SelectionEditor publishes the frame's existing SelectionState and owns
//! the Document's cached Range. Layout owns the selection bounds.
use super::local_frame_selection::{
    FrameSelectionHost, FrameSelectionSettings, FrameSelectionValue, SelectionTextOverflowOwner,
};
use super::frame_selection::FrameSelection;
use layout::values::{DOMSelection, EditingPosition};
use std::{cell::Cell, rc::Rc};

/// SelectionEditor: the canonical selection owner (selection_editor.cc).
pub(super) struct SelectionEditor {
    pub(super) host: Rc<FrameSelectionHost>,
    document_cached_range: Cell<Option<DocumentRange>>,
}

// An explicit DOM Range tracks text mutations. A range derived from visible
// positions depends on the tree even when its offsets equal the raw ones.
#[derive(Clone, Copy)]
enum DocumentRange {
    Explicit(DOMSelection),
    Visible {
        source: DOMSelection,
        range: DOMSelection,
    },
}

impl SelectionEditor {
    pub(super) fn new(host: Rc<FrameSelectionHost>) -> Self {
        Self {
            host,
            document_cached_range: Cell::new(None),
        }
    }

    pub(super) fn MarkCacheDirty(&self) {
        if matches!(
            self.document_cached_range.get(),
            Some(DocumentRange::Visible { .. })
        ) {
            self.document_cached_range.set(None);
        }
    }

    // selection_editor.cc:650-660. A range belongs to this publication,
    // even if a later user selection returns to the very same endpoints.
    pub(super) fn CacheRangeOfDocument(&self, selection: DOMSelection) {
        self.document_cached_range
            .set(Some(DocumentRange::Explicit(selection)));
    }
    pub(super) fn SelectionForDocumentRange(&self) -> Option<DOMSelection> {
        let current = self.Current().0?;
        match self.document_cached_range.get() {
            Some(DocumentRange::Explicit(source)) if source == current => return Some(current),
            Some(DocumentRange::Visible { source, range }) if source == current => {
                return Some(range)
            }
            _ => {}
        }
        let range = self.host.view.CreateVisibleSelection(Some(current))?;
        self.document_cached_range.set(Some(DocumentRange::Visible {
            source: current,
            range,
        }));
        Some(range)
    }

    pub(super) fn Current(&self) -> FrameSelectionValue {
        FrameSelectionValue(self.host.CurrentDOMSelection())
    }
    pub(super) fn SetSelectionAndEndTyping(
        &self,
        old: &FrameSelectionValue,
        selection: &FrameSelectionValue,
    ) {
        if let Some(selection) = selection.0 {
            let owner = self.host.DocumentOwner().borrow();
            let document = owner.GetDocument();
            for position in [selection.anchor, selection.focus] {
                let node = position.node_id.and_then(|id| document.FindNodeById(id));
                assert!(
                    node.is_some_and(
                        |node| document.NodeDocumentHandle(node) == document.RootHandle()
                    ),
                    "selection positions belong to the live Document"
                );
            }
        }
        // selection_editor.cc:140-150. No callback runs between the
        // FrameSelection comparison and this commit.
        self.document_cached_range.set(None);
        self.host.Selections().SetDOMSelection(selection.0, None);
        if FrameSelectionSettings::FromRuntimeFeatures().text_overflow_clip_with_selection {
            let old_style_owner = old
                .0
                .and_then(|value| value.focus.node_id)
                .and_then(|node| self.ContainingBlockForTextOverflow(node));
            let new_focus = selection.0.and_then(|value| value.focus.node_id);
            let new_focus_is_editable = new_focus.is_some_and(|node| {
                let owner = self.host.DocumentOwner().borrow();
                dom_values::editable::IsEditable(
                    &dom::persistent_document::DOMEditableFacts(owner.GetDocument()),
                    node,
                    dom_values::editable::EditableFeatures::default(),
                )
            });
            let new_style_owner = new_focus
                .filter(|_| new_focus_is_editable)
                .and_then(|node| self.ContainingBlockForTextOverflow(node));
            if old_style_owner != new_style_owner {
                if let Some(owner) = old_style_owner {
                    self.SetContainsSelectionFocus(owner, false);
                }
                if let Some(owner) = new_style_owner {
                    self.SetContainsSelectionFocus(owner, true);
                }
            }
        }
    }
    /// selection_editor.cc:172-212. During hit testing we can change the flag
    /// but must defer invalidating the block and its cached child layouts.
    fn SetContainsSelectionFocus(&self, owner: SelectionTextOverflowOwner, contains_focus: bool) {
        let node = self
            .host
            .Binding()
            .MutateLayout(|layout| {
                layout
                    .SelectionMut()
                    .SetContainsSelectionFocusByIdentity(owner.0, contains_focus)
            })
            .flatten();
        let Some(node_id) = node else { return };
        let Some(client) = self.host.Client() else {
            return;
        };
        // The frame runner cancels tasks on detach. Keep only a weak Document
        // binding and let Layout resolve the node again when the task runs.
        let host = Rc::downgrade(&self.host);
        let _ = client.PostInternalDefaultTask(Box::new(move || {
            let Some(host) = host.upgrade() else { return };
            host.Binding().ApplyLayout(layout::mutation::LayoutMutation::Selection(
                layout::queries::selection::SelectionMutation::InvalidateTextOverflowLayoutForNode {
                    node_id,
                },
            ));
        }));
    }
    pub(super) fn CaretSelectionForContentsPoint(&self, point: (i32, i32)) -> FrameSelectionValue {
        FrameSelectionValue(self.host.view.CaretSelectionForContentsPoint(
            self.host.DocumentOwner(),
            self.host.Selections(),
            self.host.InteractionTextSettings(),
            point,
        ))
    }
    pub(super) fn DocumentIdentity(&self) -> u128 {
        self.host
            .DocumentOwner()
            .borrow()
            .GetDocument()
            .RootHandle()
            .Identity()
    }
    pub(super) fn IsAvailable(&self) -> bool {
        // frame_selection.cc:156,839-854. A replacement Document can be
        // active on this frame while the old selection is still on the stack.
        self.host.view.HasFrame(self.host.DocumentOwner())
    }
    fn ContainingBlockForTextOverflow(&self, node: u64) -> Option<SelectionTextOverflowOwner> {
        self.host.view.ContainingBlockForTextOverflow(node)
    }
}

impl SelectionEditor {
    /// Use the observer's Document while the DOM writer holds its mutable
    /// borrow. A removal adjusts the same endpoints without a text event.
    fn AdjustForMutation(
        &self,
        document: &dom::Document,
        old: DOMSelection,
        anchor: EditingPosition,
        focus: EditingPosition,
    ) -> Option<DOMSelection> {
        if anchor == old.anchor && focus == old.focus {
            return None;
        }
        let adjusted = DOMSelection {
            anchor,
            focus,
            ..old
        };
        // The API Range follows its live endpoints. A derived visible range
        // must be recomputed against the changed tree on the next read.
        if let Some(DocumentRange::Explicit(source)) = self.document_cached_range.take() {
            if source == old {
                self.document_cached_range
                    .set(Some(DocumentRange::Explicit(adjusted)));
            }
        }
        let selections = self.host.Selections();
        selections.AdjustDOMSelectionForMutation(adjusted);
        RefreshActiveControlSelection(document, selections, adjusted);
        Some(adjusted)
    }
}

impl FrameSelection {
    /// selection_editor.cc:226-247. Only a change to the actual endpoints
    /// posts selectionchange. Resolve the target in the same Document.
    pub fn DidFinishTextChange(
        &self,
        document: &dom::Document,
        old: DOMSelection,
        anchor: EditingPosition,
        focus: EditingPosition,
    ) {
        if let Some(adjusted) = self
            .selection_editor
            .AdjustForMutation(document, old, anchor, focus)
        {
            let target = Self::SelectionchangeTarget(document, Some(adjusted));
            if let Some(client) = self.Host().Client() {
                client.ScheduleSelectionchange(target);
            }
        }
    }

    /// NodeWillBeRemoved runs while the node is still attached. Update
    /// the caches without scheduling a text selectionchange event.
    pub fn AdjustForNodeRemoval(
        &self,
        document: &dom::Document,
        old: DOMSelection,
        anchor: EditingPosition,
        focus: EditingPosition,
    ) {
        self.selection_editor
            .AdjustForMutation(document, old, anchor, focus);
    }
}

/// A focused TextControlElement computes selectionStart / selectionEnd from
/// FrameSelection (TextControlElement::ComputeSelectionStart / End); Rechrom
/// keeps them as the active control's cached offsets, so they follow the
/// adjusted endpoints, projected as FrameSelection's text-control cache is.
fn RefreshActiveControlSelection(
    document: &dom::Document,
    selections: &layout::values::SelectionState,
    selection: DOMSelection,
) {
    let Some(control) = selections.ActiveControl() else {
        return;
    };
    let Some(index) = document.FindNodeById(control) else {
        return;
    };
    let offset = |position: EditingPosition| {
        let point = crate::core::editing::local_frame_selection::NativeEditingBoundaryPoint(
            document, position,
        )?;
        document.TextControlInnerEditorOffset(index, point)
    };
    if let Some((anchor, focus)) = offset(selection.anchor).zip(offset(selection.focus)) {
        selections.SetActiveControlSelection(
            document,
            control,
            layout::values::Selection { anchor, focus },
        );
    }
}
