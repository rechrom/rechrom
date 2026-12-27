// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source core/editing/selection_editor.cc:106-115,123-137,597-648.
//! SelectionEditor's retained derived bounds. The FrameSelection owner keeps
//! this cache beside its existing canonical selection; it stores no positions.
use gfx::Rect;
use std::cell::Cell;

pub struct SelectionEditorAbsoluteBounds {
    dirty: Cell<bool>,
    has_bounds: Cell<bool>,
    anchor: Cell<Rect>,
    focus: Cell<Rect>,
}
impl Default for SelectionEditorAbsoluteBounds {
    fn default() -> Self {
        Self {
            dirty: Cell::new(true),
            has_bounds: Cell::new(false),
            anchor: Cell::new(Rect::default()),
            focus: Cell::new(Rect::default()),
        }
    }
}
impl SelectionEditorAbsoluteBounds {
    pub fn MarkCacheDirty(&self) {
        if !self.dirty.replace(true) {
            self.has_bounds.set(false);
            self.anchor.set(Rect::default());
            self.focus.set(Rect::default());
        }
    }
}

/// SelectionEditor::NodeWillBeRemoved (selection_editor.cc, a
/// SynchronousMutationObserver; Document::NodeWillBeRemoved notifies it
/// before the node leaves its parent): each endpoint of the frame's DOM
/// selection becomes ComputePositionForNodeRemoval(endpoint, node), and the
/// cached derived state is dirtied when either changed.
pub fn NodeWillBeRemoved(
    document: &dom::Document,
    selections: &layout::values::SelectionState,
    node: usize,
) {
    let Some(selection) = selections.DOMSelection() else {
        return;
    };
    let anchor = ComputePositionForNodeRemoval(document, selection.anchor, node);
    let focus = ComputePositionForNodeRemoval(document, selection.focus, node);
    if anchor == selection.anchor && focus == selection.focus {
        return;
    }
    let adjusted = layout::values::DOMSelection {
        anchor,
        focus,
        affinity: selection.affinity,
    };
    selections.AdjustDOMSelectionForMutation(adjusted);
    RefreshActiveControlSelection(document, selections, adjusted);
}

/// editing_utilities.cc:1493-1532 (ComputePositionForNodeRemoval) over a
/// selection endpoint: an offset past the removed child of its container
/// shifts down by one; a position anchored in (or before / after) the removed
/// node's shadow-including inclusive descendants moves to
/// Position::InParentBeforeNode(node).
fn ComputePositionForNodeRemoval(
    document: &dom::Document,
    position: layout::values::EditingPosition,
    node: usize,
) -> layout::values::EditingPosition {
    use layout::values::{EditingPosition, EditingPositionAnchorType as Anchor};
    let Some(anchor) = position.node_id.and_then(|id| document.FindNodeById(id)) else {
        return position;
    };
    let Some(parent) = document.Node(node).Parent() else {
        return position;
    };
    let index = document
        .Node(parent)
        .Children()
        .iter()
        .position(|&child| child == node)
        .unwrap_or(0);
    if position.anchor == Anchor::OffsetInAnchor && anchor == parent && position.offset > index {
        return EditingPosition::new(position.node_id.expect("resolved above"), position.offset - 1);
    }
    // Node::IsShadowIncludingInclusiveAncestorOf(anchor).
    let mut current = Some(anchor);
    while let Some(candidate) = current {
        if candidate == node {
            return EditingPosition::new(document.Node(parent).Id(), index);
        }
        current = document
            .Node(candidate)
            .Parent()
            .or_else(|| document.ShadowHost(candidate));
    }
    position
}

/// SelectionEditor::DidUpdateCharacterData (selection_editor.cc): each
/// endpoint in the replaced CharacterData follows
/// UpdatePositionAfterAdoptingTextReplacement.
pub fn DidUpdateCharacterData(
    document: &dom::Document,
    selections: &layout::values::SelectionState,
    node: usize,
    offset: usize,
    old_length: usize,
    new_length: usize,
) {
    let Some(selection) = selections.DOMSelection() else {
        return;
    };
    let id = document.Node(node).Id();
    let length = document.CharacterDataUTF16(node).len();
    let update = |position: layout::values::EditingPosition| {
        UpdatePositionAfterAdoptingTextReplacement(position, id, length, offset, old_length, new_length)
    };
    let anchor = update(selection.anchor);
    let focus = update(selection.focus);
    if anchor == selection.anchor && focus == selection.focus {
        return;
    }
    let adjusted = layout::values::DOMSelection {
        anchor,
        focus,
        affinity: selection.affinity,
    };
    selections.AdjustDOMSelectionForMutation(adjusted);
    RefreshActiveControlSelection(document, selections, adjusted);
}

/// selection_editor.cc UpdatePositionAfterAdoptingTextReplacement (DOM
/// Level 2 Range mutation rules): an offset inside the replaced units moves
/// to its start, one after them shifts by the length change, and the result
/// is clamped to the new length.
fn UpdatePositionAfterAdoptingTextReplacement(
    position: layout::values::EditingPosition,
    node_id: u64,
    node_length: usize,
    offset: usize,
    old_length: usize,
    new_length: usize,
) -> layout::values::EditingPosition {
    use layout::values::{EditingPosition, EditingPositionAnchorType as Anchor};
    if position.node_id != Some(node_id) || position.anchor != Anchor::OffsetInAnchor {
        return position;
    }
    let mut position_offset = position.offset;
    if position_offset >= offset && position_offset <= offset + old_length {
        position_offset = offset;
    }
    if position_offset > offset + old_length {
        position_offset = position_offset - old_length + new_length;
    }
    position_offset = position_offset.min(node_length);
    EditingPosition::new(node_id, position_offset)
}

/// A focused TextControlElement computes selectionStart / selectionEnd from
/// FrameSelection (TextControlElement::ComputeSelectionStart / End); Rechrom
/// keeps them as the active control's cached offsets, so they follow the
/// adjusted endpoints, projected as FrameSelection's text-control cache is.
fn RefreshActiveControlSelection(
    document: &dom::Document,
    selections: &layout::values::SelectionState,
    selection: layout::values::DOMSelection,
) {
    let Some(control) = selections.ActiveControl() else {
        return;
    };
    let Some(index) = document.FindNodeById(control) else {
        return;
    };
    let offset = |position: layout::values::EditingPosition| {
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

/// SelectionEditor::DidSplitTextNode (selection_editor.cc): an endpoint in
/// the split Text past its new length moves into the new next sibling
/// (UpdatePostionAfterAdoptingTextNodeSplit).
pub fn DidSplitTextNode(
    document: &dom::Document,
    selections: &layout::values::SelectionState,
    old: usize,
) {
    use layout::values::{EditingPosition, EditingPositionAnchorType as Anchor};
    let Some(selection) = selections.DOMSelection() else {
        return;
    };
    let old_id = document.Node(old).Id();
    let old_length = document.CharacterDataUTF16(old).len();
    let Some(next) = document
        .Node(old)
        .Parent()
        .and_then(|parent| {
            let children = document.Node(parent).Children();
            let index = children.iter().position(|&child| child == old)?;
            children.get(index + 1).copied()
        })
    else {
        return;
    };
    let next_id = document.Node(next).Id();
    let update = |position: EditingPosition| {
        if position.node_id != Some(old_id)
            || position.anchor != Anchor::OffsetInAnchor
            || position.offset <= old_length
        {
            return position;
        }
        EditingPosition::new(next_id, position.offset - old_length)
    };
    let anchor = update(selection.anchor);
    let focus = update(selection.focus);
    if anchor == selection.anchor && focus == selection.focus {
        return;
    }
    let adjusted = layout::values::DOMSelection {
        anchor,
        focus,
        affinity: selection.affinity,
    };
    selections.AdjustDOMSelectionForMutation(adjusted);
    RefreshActiveControlSelection(document, selections, adjusted);
}

/// SelectionEditor::DidMergeTextNodes (selection_editor.cc,
/// UpdatePostionAfterAdoptingTextNodesMerged): an endpoint in the removed
/// Text moves into the merged one after its old data, and the boundary just
/// before the removed node becomes the merged node's old end.
pub fn DidMergeTextNodes(
    document: &dom::Document,
    selections: &layout::values::SelectionState,
    merged: usize,
    removed: usize,
    removed_index: usize,
    old_length: usize,
) {
    use layout::values::{EditingPosition, EditingPositionAnchorType as Anchor};
    let Some(selection) = selections.DOMSelection() else {
        return;
    };
    let merged_id = document.Node(merged).Id();
    let merged_length = document.CharacterDataUTF16(merged).len();
    let removed_id = document.Node(removed).Id();
    let parent_id = document.Node(removed).Parent().map(|parent| document.Node(parent).Id());
    let update = |position: EditingPosition| match position.anchor {
        Anchor::BeforeAnchor if position.node_id == Some(removed_id) => {
            EditingPosition::new(merged_id, merged_length)
        }
        Anchor::AfterAnchor if position.node_id == Some(removed_id) => {
            EditingPosition::new(merged_id, merged_length)
        }
        Anchor::AfterAnchor if position.node_id == Some(merged_id) => {
            EditingPosition::new(merged_id, old_length)
        }
        Anchor::OffsetInAnchor if position.node_id == Some(removed_id) => {
            EditingPosition::new(merged_id, old_length + position.offset)
        }
        Anchor::OffsetInAnchor
            if position.node_id.is_some()
                && position.node_id == parent_id
                && position.offset == removed_index =>
        {
            EditingPosition::new(merged_id, old_length)
        }
        _ => position,
    };
    let anchor = update(selection.anchor);
    let focus = update(selection.focus);
    if anchor == selection.anchor && focus == selection.focus {
        return;
    }
    let adjusted = layout::values::DOMSelection {
        anchor,
        focus,
        affinity: selection.affinity,
    };
    selections.AdjustDOMSelectionForMutation(adjusted);
    RefreshActiveControlSelection(document, selections, adjusted);
}