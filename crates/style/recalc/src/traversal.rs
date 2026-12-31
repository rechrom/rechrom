// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! StyleEngine::RecalcStyle (style_engine.cc:4073-4100) and
//! ContainerNode::RecalcDescendantStyles (container_node.cc:1588-1621).
//! Keep one stack per update. No node borrow spans an element commit.

use crate::engine::{IStyleRecalcEngine, RecalcChildrenContext, RecalcTraversal};
use dom::{persistent_document::DOMNodeType, Document};
use style_invalidation::dirty_path_visit_set::DirtyPathVisitSet;

#[derive(Clone, Copy, Default)]
pub struct RecalcParent {
    pub parent_index: Option<usize>,
    pub ancestor_none: bool,
    pub inherited: bool,
    pub inherited_custom: bool,
    pub explicit: bool,
    pub subtree: bool,
    pub has_scroller_ancestor_with_scroll_marker_group: bool,
}

pub struct RecalcWalk<'a> {
    engine: &'a dyn IStyleRecalcEngine,
    visit: &'a DirtyPathVisitSet,
    ensuring: bool,
    stack: Vec<(usize, RecalcParent)>,
    pub children_probed: usize,
}

impl<'a> RecalcWalk<'a> {
    pub fn new(
        engine: &'a dyn IStyleRecalcEngine,
        document: &Document,
        visit: &'a DirtyPathVisitSet,
        ensuring: bool,
    ) -> Self {
        Self {
            engine,
            visit,
            ensuring,
            stack: vec![(document.Root(), RecalcParent::default())],
            children_probed: 0,
        }
    }

    pub fn Pop(&mut self) -> Option<(usize, RecalcParent)> {
        self.stack.pop()
    }

    // cpp: flat_tree_traversal.cc:104-123,161-191. Enqueue groups in reverse
    // so active children run in tree order before any parentless content.
    pub fn RecalcDescendantStyles(
        &mut self,
        document: &Document,
        index: usize,
        change: RecalcParent,
    ) {
        let node = document.Node(index);
        let children = node.Children();
        if node.Type() == DOMNodeType::kElement {
            let parentless = RecalcParent {
                subtree: change.subtree,
                ..Default::default()
            };
            if let Some(shadow) = document.ShadowRoot(index) {
                // Assigned light children are reached through their own slot.
                self.PushChildren(document, index, children, parentless, true);
                self.PushChildren(
                    document,
                    shadow,
                    document.Node(shadow).Children(),
                    change,
                    false,
                );
                return;
            }
            if document.IsSlotSupportingAssignment(index) {
                let assigned = document.AssignedNodes(index);
                if !assigned.is_empty() {
                    self.PushChildren(document, index, children, parentless, false);
                    self.PushChildren(document, index, &assigned, change, false);
                    return;
                }
            }
        }
        self.PushChildren(document, index, children, change, false);
    }

    fn PushChildren(
        &mut self,
        document: &Document,
        container: usize,
        children: &[usize],
        mut change: RecalcParent,
        unassigned_only: bool,
    ) {
        if children.is_empty() {
            return;
        }
        // Element::EnsureComputedStyle (element.cc:10249-10346) never
        // widens a script query to siblings, even for a full-tree engine.
        let traversal = if self.ensuring {
            RecalcTraversal::Marked
        } else {
            self.engine.TraverseChildren(&RecalcChildrenContext {
                document,
                container: document.NodeHandle(container),
                style_parent: change.parent_index.and_then(|i| document.ElementHandle(i)),
                inherited: change.inherited,
                inherited_custom: change.inherited_custom,
                explicit_inheritance: change.explicit,
                subtree: change.subtree,
            })
        };
        if traversal == RecalcTraversal::RecalcSubtree {
            change.subtree = true;
        }
        for &child in children.iter().rev() {
            if unassigned_only && document.AssignedSlot(child).is_some() {
                continue;
            }
            self.children_probed += 1;
            if traversal != RecalcTraversal::Marked || self.visit.contains(&child) {
                self.stack.push((child, change));
            }
        }
    }
}
