// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! third_party/blink/renderer/core/editing/commands/apply_style_command.cc:1085-1317,1380-1631.
use super::*;
impl ApplyStyleCommand {
    fn StyledToRemove(&self, c: &StructuralCommand, node: u64) -> bool {
        self.mode
            .Element()
            .is_some_and(|original| c.ApplySameTag(original, node))
            || self.mode == Mode::RemoveFormat
                && [
                    "acronym", "b", "bdo", "big", "cite", "code", "dfn", "em", "font", "i", "ins",
                    "kbd", "nobr", "q", "s", "samp", "small", "strike", "strong", "sub", "sup",
                    "tt", "u", "var",
                ]
                .iter()
                .any(|tag| c.Tag(node, tag))
    }
    pub(super) fn Conflict(
        &self,
        c: &StructuralCommand,
        style: &NativeEditingStyle,
        node: u64,
        mode: Removal,
        extract: bool,
    ) -> EditResult<StyleConflict> {
        c.StyleConflicts(node, style, mode == Removal::Always, extract)
    }
    pub(super) fn RemoveFromElement(
        &self,
        c: &StructuralCommand,
        style: &NativeEditingStyle,
        node: u64,
        mode: Removal,
        extracted: Option<&mut NativeEditingStyle>,
    ) -> EditResult<bool> {
        c.UpdateStyleAndLayout();
        if c.Parent(&node).is_none_or(|n| !c.Editable(n)) {
            return Ok(false);
        }
        let mut extracted = extracted;
        if self.StyledToRemove(c, node) {
            if mode == Removal::None {
                return Ok(true);
            }
            if let Some(out) = extracted.as_deref_mut() {
                c.MergeStyleInto(out, c.InlineStyleForApply(node)?)?;
            }
            RemovePreserving(c, node)?;
            return Ok(true);
        }
        let result = self.Conflict(c, style, node, mode, extracted.is_some())?;
        if mode == Removal::None {
            return Ok(result.implicit_element
                || !result.attributes.is_empty()
                || !result.properties.is_empty());
        }
        if let Some(out) = extracted {
            c.MergeStyleInto(out, result.extracted)?;
        }
        let removed = result.implicit_element
            || !result.attributes.is_empty()
            || !result.properties.is_empty();
        if result.implicit_element {
            if NoAttrsOrEmptyStyle(c, node)? {
                RemovePreserving(c, node)?;
            } else {
                c.ReplaceApplyElementWithSpan(node)?;
            }
        } else {
            for name in result.attributes {
                c.SetApplyAttribute(node, &name, None)?;
            }
            if (c.Tag(node, "font") || c.Tag(node, "span")) && NoAttrsOrEmptyStyle(c, node)? {
                RemovePreserving(c, node)?;
            }
        }
        if !c.IsConnected(&node) {
            return Ok(removed);
        }
        if !result.properties.is_empty() {
            let style = c.RemoveStyleProperties(c.InlineStyleForApply(node)?, result.properties)?;
            c.SetApplyInlineStyle(node, &style)?;
            if UnstyledSpan(c, node)? {
                RemovePreserving(c, node)?;
            }
        }
        Ok(removed)
    }
    fn PushStyle(
        &self,
        c: &StructuralCommand,
        node: u64,
        style: &NativeEditingStyle,
    ) -> EditResult {
        c.UpdateStyleAndLayout();
        let facts = c.NodeFacts(node);
        if c.StylePropertyCount(style)? == 0 || !facts.has_layout || c.Tag(node, "iframe") {
            return Ok(());
        }
        let mut merged;
        let style = if c.ApplyIsHTMLElement(node) {
            merged = style.clone();
            c.MergeStyleInto(&mut merged, c.InlineStyleForApply(node)?)?;
            if facts.block_flow || c.ChildCount(&node) != 0 {
                return c.SetApplyInlineStyle(node, &merged);
            }
            &merged
        } else {
            style
        };
        if c.IsText(&node) && facts.insignificant_text {
            return Ok(());
        }
        self.AddInlineIfNeeded(c, style, node, node)
    }
    fn HighestConflicting(
        &self,
        c: &StructuralCommand,
        style: &NativeEditingStyle,
        node: u64,
    ) -> EditResult<Option<u64>> {
        let mut root = c.RootEditable(node);
        let mut n = Some(node);
        while let Some(current) = n {
            if c.NodeFacts(current).table_cell {
                root = Some(current);
                break;
            }
            if Some(current) == root {
                break;
            }
            n = c.Parent(&current);
        }
        let mut highest = None;
        let mut n = Some(node);
        while let Some(current) = n {
            if c.ApplyIsHTMLElement(current)
                && self.RemoveFromElement(c, style, current, Removal::None, None)?
            {
                highest = Some(current);
            }
            if Some(current) == root {
                break;
            }
            n = c.Parent(&current);
        }
        Ok(highest)
    }
    fn PushDown(
        &self,
        c: &StructuralCommand,
        style: &NativeEditingStyle,
        target: u64,
    ) -> EditResult {
        let Some(highest) = self.HighestConflicting(c, style, target)? else {
            return Ok(());
        };
        let filtered = c.WithoutContainerStyle(style)?;
        let mut current = highest;
        let mut elements = Vec::new();
        while current != target && Contains(c, current, target) {
            let children = Children(c, current);
            let styled = self.StyledToRemove(c, current);
            if styled {
                elements.push(current);
            }
            let mut pushed = c.EmptyStyle()?;
            if c.ApplyIsHTMLElement(current) {
                self.RemoveFromElement(
                    c,
                    if c.NodeFacts(current).block {
                        &filtered
                    } else {
                        style
                    },
                    current,
                    Removal::IfNeeded,
                    Some(&mut pushed),
                )?;
            }
            let mut next = None;
            for child in children {
                if c.Parent(&child).is_none() {
                    continue;
                }
                if !Contains(c, child, target) {
                    for original in &elements {
                        let wrapper = c.CloneWithoutChildren(*original)?;
                        c.RemoveApplyAttribute(wrapper, "style")?;
                        c.RemoveApplyAttribute(*original, "id")?;
                        if c.Tag(*original, "a") {
                            c.RemoveApplyAttribute(*original, "name")?;
                        }
                        self.Surround(c, child, child, wrapper, true)?;
                    }
                }
                if child != target || styled {
                    self.PushStyle(c, child, &pushed)?;
                }
                if Contains(c, child, target) {
                    next = Some(child);
                }
            }
            let Some(n) = next else {
                break;
            };
            current = n;
        }
        Ok(())
    }
    pub(super) fn RemoveInline(
        &mut self,
        c: &StructuralCommand,
        style: &NativeEditingStyle,
        start: &Position<u64>,
        end: &Position<u64>,
    ) -> EditResult {
        c.UpdateStyleAndLayout();
        let mut push_start = c.MostForwardCaretPosition(start);
        if push_start.ComputeContainerNode(c).is_some_and(|n| {
            c.IsText(&n)
                && c.CharacterDataLength(&n) == Some(push_start.ComputeOffsetInContainerNode(c))
        }) {
            push_start = c.ApplyDistinctCandidate(&push_start, true);
        }
        c.UpdateStyleAndLayout();
        let mut push_end = c.MostBackwardCaretPosition(end);
        if push_end
            .ComputeContainerNode(c)
            .is_some_and(|n| c.IsText(&n) && push_end.ComputeOffsetInContainerNode(c) == 0)
        {
            push_end = c.ApplyDistinctCandidate(&push_end, false);
        }
        if let Some(n) = push_start.AnchorNode() {
            self.PushDown(c, style, *n)?;
        }
        if let Some(n) = push_end.AnchorNode() {
            self.PushDown(c, style, *n)?;
        }
        let mut start = if start.IsConnected(c) {
            start.clone()
        } else {
            push_start
        };
        let mut end = if end.IsConnected(c) {
            end.clone()
        } else {
            push_end
        };
        if start.IsNull() || end.IsNull() {
            return Ok(());
        }
        let original_start = start.clone();
        let original_end = end.clone();
        let filtered = c.WithoutContainerStyle(style)?;
        let mut node = start.AnchorNode().copied();
        while let Some(n) = node {
            let next = if !c.EditingIgnoresContent(&n) {
                NextNode(c, &n, None)
            } else if end.AnchorNode().is_none_or(|end| !Contains(c, n, *end)) {
                NextSkippingChildren(c, &n, None)
            } else {
                None
            };
            if c.ApplyIsHTMLElement(n) && self.Full(c, n, &original_start, &original_end) {
                let before = PreviousPostOrder(c, n);
                let after = NextNode(c, &n, None);
                let children = if self.StyledToRemove(c, n) {
                    Children(c, n)
                } else {
                    Vec::new()
                };
                let mut pushed = c.EmptyStyle()?;
                self.RemoveFromElement(
                    c,
                    if c.NodeFacts(n).block {
                        &filtered
                    } else {
                        style
                    },
                    n,
                    Removal::IfNeeded,
                    (!children.is_empty()).then_some(&mut pushed),
                )?;
                if !c.IsConnected(&n) {
                    if start.AnchorNode() == Some(&n) {
                        if start == end {
                            start = after.map(|n| Before(c, n)).unwrap_or_default();
                            end = start.clone();
                        } else {
                            start = after.map(|n| First(c, n)).unwrap_or_default();
                        }
                    }
                    if end.AnchorNode() == Some(&n) {
                        end = before.map(|n| Last(c, n)).unwrap_or_default();
                    }
                }
                if !children.is_empty() {
                    let pushed = c.RemovePresentStyle(pushed, style)?;
                    for child in children {
                        self.PushStyle(c, child, &pushed)?;
                    }
                }
            }
            if original_end.AnchorNode() == Some(&n) {
                break;
            }
            node = next;
        }
        self.Update(c, start, end);
        Ok(())
    }
}
fn PreviousPostOrder<C: PositionTree<Node = u64>>(c: &C, node: u64) -> Option<u64> {
    if let Some(last) = c
        .ChildCount(&node)
        .checked_sub(1)
        .and_then(|i| c.ChildAt(&node, i))
    {
        return Some(last);
    }
    if let Some(previous) = c.PreviousSibling(&node) {
        return Some(previous);
    }
    let mut current = node;
    loop {
        let parent = c.Parent(&current)?;
        if let Some(previous) = c.PreviousSibling(&parent) {
            return Some(previous);
        }
        current = parent;
    }
}
