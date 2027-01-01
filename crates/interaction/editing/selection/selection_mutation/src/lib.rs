// Copyright The Chromium Authors. BSD-style license. See Chromium LICENSE.
//! Blink core/editing/selection_editor.cc:226-247,360-524 and
//! core/editing/editing_utilities.cc:1493-1532.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! The synchronous observer lends its Document while the writer holds the
//! DOM borrow. Node indices and offsets are valid only during this call.

#![allow(non_snake_case)]

use layout::values::{EditingPosition, EditingPositionAnchorType as Anchor};

/// Character offsets and text lengths count UTF-16 code units.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionMutation {
    CharacterData {
        node: usize,
        offset: usize,
        old_length: usize,
        new_length: usize,
    },
    SplitText {
        old: usize,
    },
    MergeText {
        merged: usize,
        removed: usize,
        removed_index: usize,
        old_length: usize,
    },
    /// The node is still attached when the observer runs.
    RemoveNode {
        node: usize,
    },
}

/// Directional positions. Affinity and the live Range stay with FrameSelection.
pub struct SelectionEndpoints {
    pub anchor: EditingPosition,
    pub focus: EditingPosition,
}

impl SelectionEndpoints {
    fn Update(&mut self, update: impl Fn(EditingPosition) -> EditingPosition) {
        let collapsed = self.anchor == self.focus;
        self.anchor = update(self.anchor);
        self.focus = if collapsed {
            self.anchor
        } else {
            update(self.focus)
        };
    }
}

// Kept: the parent owns the observer and the commit. A replacement can
// adjust either endpoint or leave both unchanged without a native fallback.
pub trait ISelectionMutationEngine {
    fn AdjustEndpoints(
        &self,
        document: &dom::Document,
        mutation: &SelectionMutation,
        endpoints: &mut SelectionEndpoints,
    );
}

pub struct SelectionMutationEngine;

impl ISelectionMutationEngine for SelectionMutationEngine {
    fn AdjustEndpoints(
        &self,
        document: &dom::Document,
        mutation: &SelectionMutation,
        endpoints: &mut SelectionEndpoints,
    ) {
        match *mutation {
            SelectionMutation::CharacterData {
                node,
                offset,
                old_length,
                new_length,
            } => {
                let id = document.Node(node).Id();
                let length = document.CharacterDataUTF16Slice(node).len();
                endpoints.Update(|position| {
                    UpdatePositionAfterAdoptingTextReplacement(
                        position, id, length, offset, old_length, new_length,
                    )
                });
            }
            SelectionMutation::SplitText { old } => {
                // Only positions beyond the split move to the next sibling.
                let old_id = document.Node(old).Id();
                let old_length = document.CharacterDataUTF16Slice(old).len();
                let Some(next) = document.Node(old).Parent().and_then(|parent| {
                    let children = document.Node(parent).Children();
                    let index = children.iter().position(|&child| child == old)?;
                    children.get(index + 1).copied()
                }) else {
                    return;
                };
                let next_id = document.Node(next).Id();

                endpoints.Update(|position| {
                    if position.node_id != Some(old_id)
                        || position.anchor != Anchor::OffsetInAnchor
                        || position.offset <= old_length
                    {
                        return position;
                    }
                    EditingPosition::new(next_id, position.offset - old_length)
                });
            }
            SelectionMutation::MergeText {
                merged,
                removed,
                removed_index,
                old_length,
            } => {
                // The boundary before the removed node moves to the old end
                // of the merged Text. Offsets in that node follow its data.
                let merged_id = document.Node(merged).Id();
                let merged_length = document.CharacterDataUTF16Slice(merged).len();
                let removed_id = document.Node(removed).Id();
                let parent_id = document
                    .Node(removed)
                    .Parent()
                    .map(|parent| document.Node(parent).Id());

                endpoints.Update(|position| match position.anchor {
                    Anchor::BeforeAnchor | Anchor::AfterAnchor
                        if position.node_id == Some(removed_id) =>
                    {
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
                });
            }
            SelectionMutation::RemoveNode { node } => {
                let Some(parent) = document.Node(node).Parent() else {
                    return;
                };
                let index = document
                    .Node(parent)
                    .Children()
                    .iter()
                    .position(|&child| child == node)
                    .unwrap_or(0);
                endpoints.Update(|position| {
                    ComputePositionForNodeRemoval(document, position, node, parent, index)
                });
            }
        }
    }
}

/// editing_utilities.cc:1493-1532 (ComputePositionForNodeRemoval) over a
/// selection endpoint: an offset past the removed child of its container
/// shifts down by one; a position anchored in (or before / after) the removed
/// node's shadow-including inclusive descendants moves to
/// Position::InParentBeforeNode(node).
fn ComputePositionForNodeRemoval(
    document: &dom::Document,
    position: EditingPosition,
    node: usize,
    parent: usize,
    index: usize,
) -> EditingPosition {
    let Some(anchor) = position.node_id.and_then(|id| document.FindNodeById(id)) else {
        return position;
    };
    if position.anchor == Anchor::OffsetInAnchor && anchor == parent && position.offset > index {
        return EditingPosition::new(
            position.node_id.expect("resolved above"),
            position.offset - 1,
        );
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

/// selection_editor.cc UpdatePositionAfterAdoptingTextReplacement (DOM
/// Level 2 Range mutation rules): an offset inside the replaced units moves
/// to its start, one after them shifts by the length change, and the result
/// is clamped to the new length.
fn UpdatePositionAfterAdoptingTextReplacement(
    position: EditingPosition,
    node_id: u64,
    node_length: usize,
    offset: usize,
    old_length: usize,
    new_length: usize,
) -> EditingPosition {
    if position.node_id != Some(node_id) {
        return position;
    }
    // selection_editor.cc:397-408. Convert neighbor positions before
    // applying the replacement to the old offsets.
    let mut position_offset = match position.anchor {
        Anchor::BeforeAnchor => 0,
        Anchor::AfterAnchor => old_length,
        Anchor::OffsetInAnchor => position.offset,
        Anchor::AfterChildren => return position,
    };
    if position_offset >= offset && position_offset <= offset + old_length {
        position_offset = offset;
    }
    if position_offset > offset + old_length {
        position_offset = position_offset - old_length + new_length;
    }
    position_offset = position_offset.min(node_length);
    EditingPosition::new(node_id, position_offset)
}
