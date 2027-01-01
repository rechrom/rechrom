// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! third_party/blink/renderer/core/editing/commands/apply_style_command.cc:501-540,1632-1902.
use super::*;
impl ApplyStyleCommand {
    pub(super) fn ValidTextCaret(&self, c: &StructuralCommand, p: &Position<u64>) -> bool {
        p.IsOffsetInAnchor()
            && p.ComputeContainerNode(c).is_some_and(|n| {
                let f = c.NodeFacts(n);
                c.IsText(&n)
                    && p.ComputeOffsetInContainerNode(c) > f.caret_min
                    && p.ComputeOffsetInContainerNode(c) < f.caret_max
            })
    }
    fn SplitContaining(&self, c: &StructuralCommand, text: u64, offset: usize) -> EditResult {
        c.SplitText(text, offset)?;
        let Some(mut parent) = c.Parent(&text).filter(|n| c.IsElement(*n)) else {
            return Ok(());
        };
        if c.Parent(&parent)
            .is_none_or(|n| !c.IsElement(n) || !c.Editable(n))
        {
            return Ok(());
        }
        let facts = c.NodeFacts(parent);
        if !facts.has_layout || !facts.inline {
            let dummy = c.CreateElement("span")?;
            for child in Children(c, parent) {
                c.Remove(child)?;
                c.Append(child, dummy)?;
            }
            c.Append(dummy, parent)?;
            parent = dummy;
        }
        c.SplitElement(parent, text)
    }
    pub(super) fn SplitStart(&mut self, c: &StructuralCommand, element: bool) -> EditResult {
        let node = self.start.ComputeContainerNode(c).ok_or(EditingAborted)?;
        let offset = self.start.ComputeOffsetInContainerNode(c);
        let end = if self.end.IsOffsetInAnchor() && self.end.ComputeContainerNode(c) == Some(node) {
            Position::new(node, self.end.ComputeOffsetInContainerNode(c) - offset)
        } else {
            self.end.clone()
        };
        if element {
            self.SplitContaining(c, node, offset)?;
        } else {
            c.SplitText(node, offset)?;
        }
        self.Update(
            c,
            if element {
                Position::BeforeNode(node)
            } else {
                Position::FirstPositionInNode(node)
            },
            end,
        );
        Ok(())
    }
    pub(super) fn SplitEnd(&mut self, c: &StructuralCommand, element: bool) -> EditResult {
        let node = self.end.ComputeContainerNode(c).ok_or(EditingAborted)?;
        let offset = self.end.ComputeOffsetInContainerNode(c);
        let same = self.start.ComputeContainerNode(c) == Some(node);
        if element {
            self.SplitContaining(c, node, offset)?;
        } else {
            c.SplitText(node, offset)?;
        }
        let previous = if element {
            c.Parent(&node)
                .and_then(|p| c.PreviousSibling(&p))
                .and_then(|p| {
                    c.ChildCount(&p)
                        .checked_sub(1)
                        .and_then(|i| c.ChildAt(&p, i))
                })
        } else {
            c.PreviousSibling(&node)
        };
        let Some(previous) = previous.filter(|n| c.IsText(n)) else {
            return Ok(());
        };
        let start = if same {
            Position::new(previous, self.start.ComputeOffsetInContainerNode(c))
        } else {
            self.start.clone()
        };
        let end = if element {
            Position::AfterNode(previous)
        } else {
            Position::LastPositionInNode(c, &previous)
        };
        self.Update(c, start, end);
        Ok(())
    }
    pub(super) fn DummyAncestor(&self, c: &StructuralCommand, p: &Position<u64>) -> Option<u64> {
        let mut node = p.AnchorNode().copied();
        while let Some(n) = node {
            if StyleSpan(c, n) {
                return c.Parent(&n);
            }
            node = c.Parent(&n);
        }
        None
    }
    pub(super) fn Cleanup(&self, c: &StructuralCommand, parent: Option<u64>) -> EditResult {
        if let Some(parent) = parent {
            for child in Children(c, parent) {
                if UnstyledSpan(c, child)? {
                    RemovePreserving(c, child)?;
                }
            }
        }
        Ok(())
    }
    pub(super) fn MergeStart(&mut self, c: &StructuralCommand) -> EditResult {
        let Some(mut node) = self.start.ComputeContainerNode(c) else {
            return Ok(());
        };
        if self.start.ComputeOffsetInContainerNode(c) != 0 {
            return Ok(());
        }
        if c.IsText(&node) || c.EditingIgnoresContent(&node) {
            if c.PreviousSibling(&node).is_some() {
                return Ok(());
            }
            node = c.Parent(&node).ok_or(EditingAborted)?;
        }
        if !c.IsElement(node) {
            return Ok(());
        }
        if let Some(previous) = c
            .PreviousSibling(&node)
            .filter(|p| c.ApplyIdenticalElements(node, *p))
        {
            let first = c.ChildAt(&node, 0).ok_or(EditingAborted)?;
            c.MergeApplyIdenticalElements(previous, node)?;
            let adjustment = c.NodeIndex(&first);
            let end = Position::new(
                *self.end.AnchorNode().ok_or(EditingAborted)?,
                self.end.ComputeEditingOffset(c)
                    + if self.end.AnchorNode() == Some(&node) {
                        adjustment
                    } else {
                        0
                    },
            );
            self.Update(c, Position::new(node, adjustment), end);
        }
        Ok(())
    }
    pub(super) fn MergeEnd(&mut self, c: &StructuralCommand) -> EditResult {
        let Some(mut node) = self.end.ComputeContainerNode(c) else {
            return Ok(());
        };
        if c.IsText(&node) || c.EditingIgnoresContent(&node) {
            if self.end.ComputeOffsetInContainerNode(c)
                < c.CharacterDataLength(&node).unwrap_or(c.ChildCount(&node))
                || self
                    .end
                    .AnchorNode()
                    .and_then(|n| c.NextSibling(n))
                    .is_some()
            {
                return Ok(());
            }
            node = c.Parent(&node).ok_or(EditingAborted)?;
        }
        if !c.IsElement(node) || c.Tag(node, "br") {
            return Ok(());
        }
        if let Some(next) = c
            .NextSibling(&node)
            .filter(|n| c.ApplyIdenticalElements(node, *n))
        {
            let first = c.ChildAt(&next, 0);
            c.MergeApplyIdenticalElements(node, next)?;
            let offset = first
                .map(|n| c.NodeIndex(&n))
                .unwrap_or(c.ChildCount(&next));
            let start = if self.start.ComputeContainerNode(c) == Some(node) {
                Position::new(next, self.start.ComputeOffsetInContainerNode(c))
            } else {
                self.start.clone()
            };
            self.Update(c, start, Position::new(next, offset));
        }
        Ok(())
    }
}
