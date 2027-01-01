// Copyright 2026 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the Chromium LICENSE file.
// Source: third_party/blink/renderer/core/dom/node.cc:3018-3034
use crate::core::dom::node::NodeContext;
use crate::core::layout::hit_test_result::ElementKind;

pub fn EnclosingLinkEventParentOrSelf(
    document: &NodeContext,
    node: dom::Node,
) -> Option<dom::Element> {
    let mut current = Some(node);
    while let Some(node) = current {
        if let Some(element) = document.Element(node) {
            if document.IsLink(element) && document.Kind(element) != ElementKind::Image {
                return Some(element);
            }
        }
        current = document.FlatTreeParent(node);
    }
    None
}

/// Read-only Node::CanStartSelection facts. A caller encountering a locked
/// ancestor must prepare that source layout-tree update before retrying.
/// Source: node.cc:2038-2063.
// Kept: two real impls (SelectionStartNodeFacts here, interaction_editing's
// selection geometry node).
pub trait SelectionStartNode {
    /// Which override of the virtual Node::CanStartSelection the node's
    /// class runs (HTMLButtonElement, HTMLSelectElement, HTMLInputElement,
    /// HTMLAnchorElementBase, SVGAElement).
    fn CanStartSelectionOverride(&self) -> dom::persistent_document::CanStartSelectionOverride;
    fn LockedAncestorPreventingPaint(&self) -> bool;
    fn IsEditable(&self) -> bool;
    fn LayoutSelectionStyle(&self) -> Option<(style_values::EUserSelect, style_values::EUserDrag)>;
    /// Advance in the same borrowed tree. Only the node and layout handle change.
    fn FlatTreeParentForSelection(&self) -> Option<Self>
    where
        Self: Sized;
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectionStartNeedsLayoutTreeUpdate;
pub fn CanStartSelection(
    node: &impl SelectionStartNode,
) -> Result<bool, SelectionStartNeedsLayoutTreeUpdate> {
    use dom::persistent_document::CanStartSelectionOverride as O;
    match node.CanStartSelectionOverride() {
        O::Never => return Ok(false),
        O::LinkEditable => return Ok(node.IsEditable()),
        O::Node => {}
    }
    if node.LockedAncestorPreventingPaint() {
        return Err(SelectionStartNeedsLayoutTreeUpdate);
    }
    Ok(CanStartSelectionAfterLayoutTreeUpdate(node))
}
/// The caller has completed Node::CanStartSelection's synchronous locked
/// ancestor style-tree barrier. Walk up without boxing or recursing per node.
pub fn CanStartSelectionAfterLayoutTreeUpdate(node: &impl SelectionStartNode) -> bool {
    let mut parent = None;
    loop {
        let current = parent.as_ref().unwrap_or(node);
        if let Some(answer) = SelectionDecision(current) {
            return answer;
        }
        let Some(next) = current.FlatTreeParentForSelection() else {
            return true;
        };
        parent = Some(next);
    }
}

fn SelectionDecision(node: &dyn SelectionStartNode) -> Option<bool> {
    // The element overrides run first: Node::CanStartSelection's recursion
    // calls the parent's virtual CanStartSelection (node.cc:2038-2063), so a text
    // node inside a link or <button> ends at that element's override.
    use dom::persistent_document::CanStartSelectionOverride as O;
    match node.CanStartSelectionOverride() {
        O::Never => return Some(false),
        O::LinkEditable => return Some(node.IsEditable()),
        O::Node => {}
    }
    if node.IsEditable() {
        return Some(true);
    }
    if let Some((user_select, user_drag)) = node.LayoutSelectionStyle() {
        if user_select == style_values::EUserSelect::kNone {
            return Some(false);
        }
        if user_drag != style_values::EUserDrag::kElement
            && matches!(
                user_select,
                style_values::EUserSelect::kText | style_values::EUserSelect::kAll
            )
        {
            return Some(true);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use dom::persistent_document::CanStartSelectionOverride as Override;

    struct Node {
        depth: usize,
        locked: bool,
    }
    impl SelectionStartNode for Node {
        fn CanStartSelectionOverride(&self) -> Override {
            if self.depth == 0 {
                Override::Never
            } else {
                Override::Node
            }
        }
        fn LockedAncestorPreventingPaint(&self) -> bool {
            self.locked
        }
        fn IsEditable(&self) -> bool {
            false
        }
        fn LayoutSelectionStyle(
            &self,
        ) -> Option<(style_values::EUserSelect, style_values::EUserDrag)> {
            None
        }
        fn FlatTreeParentForSelection(&self) -> Option<Self> {
            Some(Self {
                depth: self.depth.checked_sub(1)?,
                locked: false,
            })
        }
    }

    #[test]
    fn selection_start_walk_reaches_a_deep_ancestor_override() {
        assert_eq!(
            CanStartSelection(&Node {
                depth: 65536,
                locked: false
            }),
            Ok(false)
        );
    }
    #[test]
    fn selection_start_respects_override_before_the_layout_barrier() {
        let locked = Node {
            depth: 2,
            locked: true,
        };
        assert_eq!(
            CanStartSelection(&locked),
            Err(SelectionStartNeedsLayoutTreeUpdate)
        );
        assert!(!CanStartSelectionAfterLayoutTreeUpdate(&locked));
        assert_eq!(
            CanStartSelection(&Node {
                depth: 0,
                locked: true
            }),
            Ok(false)
        );
    }
}
