// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! third_party/blink/renderer/core/editing/commands/apply_style_command.cc:354-500,2106-2172.
use super::*;
use style_values::CSSPropertyID as P;
impl ApplyStyleCommand {
    fn JoinText(&mut self, c: &StructuralCommand, parent: u64) -> EditResult {
        let mut start = self.start.clone();
        let mut end = self.end.clone();
        let texts: Vec<_> = Children(c, parent)
            .into_iter()
            .filter(|n| c.IsText(n))
            .collect();
        for text in texts {
            let Some(next) = c.NextSibling(&text).filter(|n| c.IsText(n)) else {
                continue;
            };
            let length = c.CharacterDataLength(&text).unwrap_or(0);
            if self.start.IsOffsetInAnchor() && self.start.ComputeContainerNode(c) == Some(next) {
                start = Position::new(text, length + self.start.ComputeOffsetInContainerNode(c));
            }
            if self.end.IsOffsetInAnchor() && self.end.ComputeContainerNode(c) == Some(next) {
                end = Position::new(text, length + self.end.ComputeOffsetInContainerNode(c));
            }
            c.InsertText(text, length, &c.ApplyTextData(next))?;
            c.Remove(next)?;
        }
        self.Update(c, start, end);
        Ok(())
    }
    pub(super) fn ApplyRelativeFontStyleChange(
        &mut self,
        c: &StructuralCommand,
        style: &mut NativeEditingStyle,
    ) -> EditResult {
        let delta = c.TakeFontSizeDelta(style)?;
        if delta == 0.0 {
            return Ok(());
        }
        let (start, end) = self.Sorted(c);
        self.start = start;
        self.end = end;
        if let Some(parent) = self
            .start
            .AnchorNode()
            .filter(|n| c.IsText(n))
            .and_then(|n| c.Parent(n))
        {
            self.JoinText(c, parent)?;
        }
        if self.start.IsNull() || self.end.IsNull() {
            return Ok(());
        }
        if let Some(parent) = self
            .end
            .AnchorNode()
            .filter(|n| c.IsText(n))
            .and_then(|n| c.Parent(n))
            .filter(|p| self.start.AnchorNode().and_then(|n| c.Parent(n)) != Some(*p))
        {
            self.JoinText(c, parent)?;
        }
        if self.ValidTextCaret(c, &self.start) {
            self.SplitStart(c, false)?;
        }
        if self.ValidTextCaret(c, &self.end) {
            self.SplitEnd(c, false)?;
        }
        let past = self.end.NodeAsRangePastLastNode(c);
        let start = c.MostBackwardCaretPosition(&self.start);
        let Some(mut first) = start.AnchorNode().copied() else {
            return Ok(());
        };
        if Some(first) == past {
            return Ok(());
        }
        if c.IsText(&first) && start.ComputeOffsetInContainerNode(c) >= c.NodeFacts(first).caret_max
        {
            let Some(next) = NextNode(c, &first, None) else {
                return Ok(());
            };
            first = next;
        }
        let mut sizes = std::collections::HashMap::new();
        let mut node = Some(first);
        while let Some(n) = node.filter(|n| Some(*n) != past) {
            sizes.insert(n, c.ComputedFontSize(n)?);
            node = NextNode(c, &n, None);
        }
        let mut unstyled = Vec::new();
        let mut last_styled = None;
        let mut node = Some(first);
        while let Some(n) = node.filter(|n| Some(*n) != past) {
            let next = NextNode(c, &n, None);
            let element = if c.ApplyIsHTMLElement(n) {
                if !self.Full(c, n, &self.start, &self.end) {
                    node = next;
                    continue;
                }
                n
            } else if c.IsText(&n) && c.NodeFacts(n).has_layout && c.Parent(&n) != last_styled {
                let span = c.CreateElement("span")?;
                self.Surround(c, n, n, span, false)?;
                span
            } else {
                node = next;
                continue;
            };
            last_styled = Some(n);
            let inline = c.InlineStyleForApply(element)?;
            let original = c.ComputedFontSize(n)?;
            let desired = (sizes.get(&n).copied().unwrap_or(original) + delta).max(0.1);
            let stripped = c.RemoveStyleProperties(inline.clone(), vec![P::kFontSize])?;
            let current = if c.StylePropertyCount(&inline)? != c.StylePropertyCount(&stripped)? {
                c.SetApplyInlineStyle(element, &stripped)?;
                c.ComputedFontSize(n)?
            } else {
                original
            };
            let result = if current != desired {
                c.WithFontSize(inline, desired)?
            } else {
                stripped
            };
            c.SetApplyInlineStyle(element, &result)?;
            if c.StylePropertyCount(&result)? == 0 {
                c.RemoveApplyAttribute(element, "style")?;
                if UnstyledSpan(c, element)? {
                    unstyled.push(element);
                }
            }
            node = next;
        }
        for span in unstyled {
            RemovePreserving(c, span)?;
        }
        Ok(())
    }
}
