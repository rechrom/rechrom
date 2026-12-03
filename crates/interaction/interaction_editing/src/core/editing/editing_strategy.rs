// Copyright 2015 The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: editing_strategy.h:20-60; editing_strategy.cc:18-32,84-104.
use super::position::PositionTree;
use foundation::EUserSelect;
// TODO(I2): one impl (EditingPositionContext or its call-scoped wrappers in
// editing_position_context/). The VisibleUnits / VisiblePosition /
// SelectionModifier translations are generic over these facets and the
// PositionTree Node; folding the ~30 facets into inherent methods needs a
// compiler pass (facets share method names such as IsEditable, and C::Node
// becomes u64 across ~40 files).
pub trait SelectionStyleContext: PositionTree {
    fn HasLayoutObject(&self, node: &Self::Node) -> bool;
    fn IsTextControlForUserSelect(&self, node: &Self::Node) -> bool;
    fn LayoutUsedValueOfUserSelect(&self, node: &Self::Node) -> Option<EUserSelect>;
}
pub fn RootUserSelectAllForNode<C: SelectionStyleContext>(
    ctx: &C,
    node: &C::Node,
) -> Option<C::Node> {
    let used = |node: &C::Node| {
        if ctx.IsTextControlForUserSelect(node) {
            EUserSelect::kText
        } else {
            ctx.LayoutUsedValueOfUserSelect(node)
                .unwrap_or(EUserSelect::kNone)
        }
    };
    if used(node) != EUserSelect::kAll {
        return None;
    }
    let mut root = node.clone();
    let mut parent = ctx.Parent(node);
    while let Some(node) = parent {
        if !ctx.HasLayoutObject(&node) {
            parent = ctx.Parent(&node);
            continue;
        }
        if used(&node) != EUserSelect::kAll {
            break;
        }
        parent = ctx.Parent(&node);
        root = node;
    }
    Some(root)
}

/// EditingStrategy / EditingInFlatTreeStrategy over the live Document
/// (editing_strategy.h:20-60): NodeTraversal, or FlatTreeTraversal when
/// `flat`, of the nodes the Document names by id. It borrows the Document for
/// one editing query and keeps no tree of its own.
#[derive(Clone, Copy)]
pub struct DocumentTree<'a> {
    pub document: &'a dom::Document,
    pub flat: bool,
}
impl<'a> DocumentTree<'a> {
    pub fn DOM(document: &'a dom::Document) -> Self {
        Self {
            document,
            flat: false,
        }
    }
    pub fn Flat(document: &'a dom::Document) -> Self {
        Self {
            document,
            flat: true,
        }
    }
    fn Index(&self, node: &u64) -> Option<usize> {
        self.document.FindNodeById(*node)
    }
}
impl PositionTree for DocumentTree<'_> {
    type Node = u64;
    fn Parent(&self, node: &u64) -> Option<u64> {
        let i = self.Index(node)?;
        let parent = if self.flat {
            self.document.FlatTreeParent(i)
        } else {
            self.document.Node(i).Parent()
        }?;
        Some(self.document.Node(parent).Id())
    }
    fn ChildAt(&self, node: &u64, index: usize) -> Option<u64> {
        let i = self.Index(node)?;
        let child = if self.flat {
            *self.document.FlatTreeChildren(i).get(index)?
        } else {
            *self.document.Node(i).Children().get(index)?
        };
        Some(self.document.Node(child).Id())
    }
    fn ChildCount(&self, node: &u64) -> usize {
        self.Index(node).map_or(0, |i| {
            if self.flat {
                self.document.FlatTreeChildren(i).len()
            } else {
                self.document.Node(i).Children().len()
            }
        })
    }
    fn NodeIndex(&self, node: &u64) -> usize {
        let Some(parent) = self.Parent(node) else {
            return 0;
        };
        let i = self.Index(node).expect("live child identity");
        let p = self.Index(&parent).expect("live parent identity");
        if self.flat {
            self.document
                .FlatTreeChildren(p)
                .iter()
                .position(|c| *c == i)
        } else {
            self.document
                .Node(p)
                .Children()
                .iter()
                .position(|c| *c == i)
        }
        .expect("source traversal child belongs to parent")
    }
    fn PreviousSibling(&self, node: &u64) -> Option<u64> {
        let parent = self.Parent(node)?;
        self.NodeIndex(node)
            .checked_sub(1)
            .and_then(|i| self.ChildAt(&parent, i))
    }
    fn NextSibling(&self, node: &u64) -> Option<u64> {
        self.ChildAt(&self.Parent(node)?, self.NodeIndex(node) + 1)
    }
    fn IsText(&self, node: &u64) -> bool {
        self.Index(node)
            .is_some_and(|i| self.document.Node(i).Type() == dom::DOMNodeType::kText)
    }
    fn CharacterDataLength(&self, node: &u64) -> Option<usize> {
        let i = self.Index(node)?;
        matches!(
            self.document.Node(i).Type(),
            dom::DOMNodeType::kText
                | dom::DOMNodeType::kComment
                | dom::DOMNodeType::kProcessingInstruction
        )
        .then(|| self.document.CharacterDataUTF16(i).len())
    }
}
