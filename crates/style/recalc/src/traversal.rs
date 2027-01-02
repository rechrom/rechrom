// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! StyleEngine::RecalcStyle (style_engine.cc:4073-4100) and
//! ContainerNode::RecalcDescendantStyles (container_node.cc:1588-1621).
//! Keep one stack per update. No node borrow spans an element commit.

use crate::engine::{IStyleRecalcEngine, RecalcChildrenContext, RecalcTraversal};
use style_contracts::style_document::StyleRelation;
use style_contracts::style_document::{DirtyType, StyleNodeState};
use style_contracts::{values::DOMNodeType, style_document::StyleDocument};
use style_invalidation::style_recalc_root::StyleRecalcRoot;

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

// Keep exits on the existing stack, only for marked ancestors. Clean
// children and leaves do not need a second traversal or a second query.
enum Visit {
    Enter(usize, RecalcParent),
    Exit(usize),
}

pub struct RecalcWalk<'a> {
    engine: &'a dyn IStyleRecalcEngine,
    ensuring: bool,
    stack: Vec<Visit>,
    entry: Option<usize>,
    pub children_probed: usize,
}

impl<'a> RecalcWalk<'a> {
    pub fn new(
        engine: &'a dyn IStyleRecalcEngine,
        document: &StyleDocument,
        entry: usize,
        style_parent: Option<usize>,
        ensuring: bool,
    ) -> Self {
        // StyleRecalcContext::FromAncestors. Read only two inherited flags
        // without clearing ancestor marks before the subtree is complete.
        let mut parent = RecalcParent {
            parent_index: style_parent,
            ..Default::default()
        };
        let mut ancestor = style_parent;
        while let Some(i) = ancestor {
            let view = document.Query(i);
            if let Some(resolved) = view.style {
                // A hidden SVG container still generates its own box.
                parent.ancestor_none |=
                    !resolved.own_generates_box && !resolved.own_display_contents;
                parent.has_scroller_ancestor_with_scroll_marker_group |=
                    resolved.ComputedStyle().is_some_and(|style| {
                        !style.ScrollMarkerGroupNone()
                            && (style.IsScrollContainer() || document.DocumentElement() == Some(i))
                    });
            }
            ancestor = document.FlatTreeParentElement(i);
        }
        Self {
            engine,
            ensuring,
            stack: vec![Visit::Enter(entry, parent)],
            entry: Some(entry),
            children_probed: 0,
        }
    }

    pub fn Pop(&mut self, document: &mut StyleDocument) -> Option<(usize, RecalcParent)> {
        while let Some(visit) = self.stack.pop() {
            match visit {
                Visit::Enter(index, change) => return Some((index, change)),
                Visit::Exit(index) => document.ClearDirty(index, DirtyType::ChildStyleRecalc),
            }
        }
        if let Some(entry) = self.entry.take() {
            StyleRecalcRoot::ClearAncestors(document, entry);
        }
        None
    }

    // cpp: flat_tree_traversal.cc:104-123,161-191. Enqueue groups in reverse
    // so active children run in tree order before any parentless content.
    pub fn RecalcDescendantStyles(
        &mut self,
        document: &StyleDocument,
        index: usize,
        change: RecalcParent,
    ) {
        let view = document.Query(index);
        let node = view.node;
        let flags = document.DirtyFlags(index);
        let marked = node.Type() != DOMNodeType::kElement || flags.ChildNeedsStyleRecalc();
        if flags.ChildNeedsStyleRecalc() {
            self.stack.push(Visit::Exit(index));
        }
        let children = document.Traverse(index, StyleRelation::Children);
        let children = children.AsSlice();
        if node.Type() == DOMNodeType::kElement {
            let parentless = RecalcParent {
                subtree: change.subtree,
                ..Default::default()
            };
            if let Some(shadow) = document.Traverse(index, StyleRelation::ShadowRoot).First() {
                // Assigned light children are reached through their own slot.
                self.PushChildren(document, index, children, parentless, true, marked);
                self.PushChildren(
                    document,
                    shadow,
                    document.Traverse(shadow, StyleRelation::Children).AsSlice(),
                    change,
                    false,
                    marked,
                );
                return;
            }
            if view.Has(StyleNodeState::Slot) {
                let assigned = document.Traverse(index, StyleRelation::AssignedNodes);
                let assigned = assigned.AsSlice();
                if !assigned.is_empty() {
                    self.PushChildren(document, index, children, parentless, false, marked);
                    self.PushChildren(document, index, assigned, change, false, marked);
                    return;
                }
            }
        }
        self.PushChildren(document, index, children, change, false, marked);
    }

    fn PushChildren(
        &mut self,
        document: &StyleDocument,
        container: usize,
        children: &[usize],
        mut change: RecalcParent,
        unassigned_only: bool,
        marked: bool,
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
        // style_recalc_change.cc:14-28,56-66. The scheduler may widen
        // traversal for inherited differences, even on an unmarked child.
        if traversal == RecalcTraversal::Marked && !marked {
            return;
        }
        for &child in children.iter().rev() {
            if unassigned_only
                && document
                    .Traverse(child, StyleRelation::AssignedSlot)
                    .First()
                    .is_some()
            {
                continue;
            }
            self.children_probed += 1;
            if traversal != RecalcTraversal::Marked
                || document.DirtyFlags(child).IsDirtyForStyleRecalc()
            {
                self.stack.push(Visit::Enter(child, change));
            }
        }
    }
}
