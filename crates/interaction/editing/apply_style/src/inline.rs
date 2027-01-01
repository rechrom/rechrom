// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! third_party/blink/renderer/core/editing/commands/apply_style_command.cc:675-1154.
use super::*;
impl ApplyStyleCommand {
    pub(super) fn ApplyInlineStyle(
        &mut self,
        c: &StructuralCommand,
        style: &NativeEditingStyle,
    ) -> EditResult {
        c.UpdateStyleAndLayout();
        let (s, e) = self.Sorted(c);
        self.start = s;
        self.end = e;
        if self.start.IsNull() || self.end.IsNull() {
            return Ok(());
        }
        let split_start = self.ValidTextCaret(c, &self.start);
        let mut start_dummy = None;
        if split_start {
            let split = self
                .start
                .AnchorNode()
                .and_then(|n| c.Parent(n))
                .filter(|n| c.ApplyIsHTMLElement(*n))
                .map(|n| self.RemoveFromElement(c, style, n, Removal::None, None))
                .transpose()?
                .unwrap_or(false);
            self.SplitStart(c, split)?;
            if split {
                start_dummy = self.DummyAncestor(c, &self.start);
            }
        }
        let split_end = self.ValidTextCaret(c, &self.end);
        let mut end_dummy = None;
        if split_end {
            let split = self
                .end
                .AnchorNode()
                .and_then(|n| c.Parent(n))
                .filter(|n| c.ApplyIsHTMLElement(*n))
                .map(|n| self.RemoveFromElement(c, style, n, Removal::None, None))
                .transpose()?
                .unwrap_or(false);
            self.SplitEnd(c, split)?;
            if split {
                end_dummy = self.DummyAncestor(c, &self.end);
            }
        }
        let remove_start = c.MostBackwardCaretPosition(&self.start);
        let direction = c.StyleDirection(style)?;
        let mut without = None;
        let mut embedding = None;
        if let Some(direction) = direction {
            let start_unsplit = self.SplitBidi(
                c,
                *self.start.AnchorNode().ok_or(EditingAborted)?,
                true,
                direction,
            )?;
            let end_unsplit = self.SplitBidi(
                c,
                *self.end.AnchorNode().ok_or(EditingAborted)?,
                false,
                direction,
            )?;
            self.RemoveEmbedding(
                c,
                *self.start.AnchorNode().ok_or(EditingAborted)?,
                start_unsplit,
            )?;
            self.RemoveEmbedding(
                c,
                *self.end.AnchorNode().ok_or(EditingAborted)?,
                end_unsplit,
            )?;
            let embedding_start = if let Some(n) =
                start_unsplit.filter(|n| self.Full(c, *n, &remove_start, &self.end))
            {
                After(c, n)
            } else {
                remove_start.clone()
            };
            let embedding_end = if let Some(n) =
                end_unsplit.filter(|n| self.Full(c, *n, &remove_start, &self.end))
            {
                c.MostForwardCaretPosition(&Before(c, n))
            } else {
                self.end.clone()
            };
            if embedding_end != remove_start || embedding_end != self.end {
                let (a, b) = c.SplitDirectionStyle(style)?;
                if !Less(c, &embedding_end, &embedding_start) {
                    self.RemoveInline(c, &a, &embedding_start, &embedding_end)?;
                }
                embedding = Some(a);
                without = Some(b);
            }
        }
        self.RemoveInline(
            c,
            without.as_ref().unwrap_or(style),
            &remove_start,
            &self.end.clone(),
        )?;
        if self.start.IsNull()
            || self.end.IsNull()
            || !self.start.IsConnected(c)
            || !self.end.IsConnected(c)
        {
            return Ok(());
        }
        if split_start {
            self.MergeStart(c)?;
        }
        if split_end {
            self.MergeEnd(c)?;
        }
        c.UpdateStyleAndLayout();
        let mut apply = style;
        if direction.is_some() {
            let start_embed =
                self.EmbeddingAncestor(c, *self.start.AnchorNode().ok_or(EditingAborted)?)?;
            let end_embed =
                self.EmbeddingAncestor(c, *self.end.AnchorNode().ok_or(EditingAborted)?)?;
            if start_embed.is_some() || end_embed.is_some() {
                let start = start_embed
                    .map(|n| After(c, n))
                    .unwrap_or(self.start.clone());
                let end = end_embed.map(|n| Before(c, n)).unwrap_or(self.end.clone());
                if embedding.is_none() {
                    let (a, b) = c.SplitDirectionStyle(style)?;
                    embedding = Some(a);
                    without = Some(b);
                }
                self.FixRange(c, embedding.as_ref().ok_or(EditingAborted)?, &start, &end)?;
                apply = without.as_ref().ok_or(EditingAborted)?;
            }
        }
        c.UpdateStyleAndLayout();
        self.FixRange(c, apply, &self.start.clone(), &self.end.clone())?;
        self.Cleanup(c, start_dummy)?;
        if start_dummy != end_dummy {
            self.Cleanup(c, end_dummy)?;
        }
        Ok(())
    }
    fn FixRange(
        &self,
        c: &StructuralCommand,
        style: &NativeEditingStyle,
        start: &Position<u64>,
        end: &Position<u64>,
    ) -> EditResult {
        let mut first = *start.AnchorNode().ok_or(EditingAborted)?;
        if start.ComputeEditingOffset(c) >= c.NodeFacts(first).caret_max {
            let Some(next) = NextNode(c, &first, None) else {
                return Ok(());
            };
            first = next;
            if Less(c, end, &First(c, first)) {
                return Ok(());
            }
        }
        let end_anchor = *end.AnchorNode().ok_or(EditingAborted)?;
        let mut past = Some(end_anchor);
        if end.ComputeEditingOffset(c) >= c.NodeFacts(end_anchor).caret_max {
            past = NextSkippingChildren(c, &end_anchor, None);
        }
        if start == end && c.Tag(end_anchor, "br") {
            past = NextNode(c, &end_anchor, None);
        }
        let root = c.RootEditable(first);
        if Some(first) != root {
            while let Some(parent) = c.Parent(&first).filter(|n| Some(*n) != root) {
                if !c.ApplyVisiblyContained(parent, start, end) {
                    break;
                }
                first = parent;
            }
        }
        self.ApplyToNodeRange(c, style, first, past)
    }
    fn ShouldApply(
        &self,
        c: &StructuralCommand,
        style: &NativeEditingStyle,
        first: u64,
        past: Option<u64>,
    ) -> EditResult<bool> {
        let mut node = Some(first);
        while let Some(n) = node.filter(|n| Some(*n) != past) {
            node = NextNode(c, &n, None);
            if c.ChildCount(&n) != 0 {
                continue;
            }
            if !c.StylePresent(n, style)? {
                return Ok(true);
            }
            if let Some(styled) = self.mode.Element() {
                let mut parent = c.Parent(&n);
                let mut found = false;
                while let Some(p) = parent {
                    if c.ApplySameTag(p, styled) {
                        found = true;
                        break;
                    }
                    parent = c.Parent(&p);
                }
                if !found {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
    fn ApplyToNodeRange(
        &self,
        c: &StructuralCommand,
        style: &NativeEditingStyle,
        first: u64,
        past: Option<u64>,
    ) -> EditResult {
        if self.mode.RemoveOnly() {
            return Ok(());
        }
        c.UpdateStyleAndLayout();
        let mut runs = Vec::new();
        let mut node = Some(first);
        while let Some(n) = node.filter(|n| Some(*n) != past) {
            node = NextNode(c, &n, None);
            let facts = c.NodeFacts(n);
            if !facts.has_layout || !c.Editable(n) {
                continue;
            }
            if !facts.richly_editable && c.ApplyIsHTMLElement(n) {
                if past.is_some_and(|p| text_offset_mapping::IsDescendantOf(c, &p, &n)) {
                    break;
                }
                node = NextSkippingChildren(c, &n, None);
                let mut merged = c.InlineStyleForApply(n)?;
                c.MergeStyleInto(&mut merged, style.clone())?;
                c.SetApplyInlineStyle(n, &merged)?;
                continue;
            }
            if facts.block {
                continue;
            }
            if c.ChildCount(&n) != 0 {
                if past.is_some_and(|p| Contains(c, n, p))
                    || !AllEditable(c, n)
                    || c.Parent(&n).is_none_or(|p| !c.Editable(p))
                {
                    continue;
                }
                if c.EditingIgnoresContent(&n) {
                    node = NextSkippingChildren(c, &n, None);
                    continue;
                }
            }
            let mut end = n;
            while let Some(next) = c.NextSibling(&end).filter(|s| {
                Some(*s) != past
                    && !past.is_some_and(|p| Contains(c, *s, p))
                    && (!c.NodeFacts(*s).block || c.Tag(*s, "br"))
                    && AllEditable(c, *s)
            }) {
                end = next;
            }
            node = NextSkippingChildren(c, &end, None);
            if self.ShouldApply(c, style, n, node)? {
                runs.push((n, end, node, Position::default(), None, None));
            }
        }
        for run in &mut runs {
            let mut n = Some(run.0);
            while let Some(current) = n.filter(|n| Some(*n) != run.2 && c.IsConnected(n)) {
                n = if c.EditingIgnoresContent(&current) {
                    NextSkippingChildren(c, &current, None)
                } else {
                    NextNode(c, &current, None)
                };
                if !c.ApplyIsHTMLElement(current) {
                    continue;
                }
                let previous = c.PreviousSibling(&current);
                let next = c.NextSibling(&current);
                let parent = c.Parent(&current);
                self.RemoveFromElement(c, style, current, Removal::Always, None)?;
                if !c.IsConnected(&current) {
                    if run.0 == current {
                        run.0 = previous
                            .and_then(|n| c.NextSibling(&n))
                            .or_else(|| parent.and_then(|p| c.ChildAt(&p, 0)))
                            .ok_or(EditingAborted)?;
                    }
                    if run.1 == current {
                        run.1 = next
                            .and_then(|n| c.PreviousSibling(&n))
                            .or_else(|| {
                                parent.and_then(|p| {
                                    c.ChildCount(&p)
                                        .checked_sub(1)
                                        .and_then(|i| c.ChildAt(&p, i))
                                })
                            })
                            .ok_or(EditingAborted)?;
                    }
                }
            }
            if c.IsConnected(&run.0) && c.IsConnected(&run.1) {
                let (p, dummy) = self.PositionForChange(c, run.0)?;
                run.3 = p;
                run.4 = dummy;
            }
        }
        c.UpdateStyleAndLayout();
        for run in &mut runs {
            if let Some(node) = run.3.AnchorNode() {
                run.5 = Some(c.ResolveStyleChange(*node, style)?);
            }
        }
        for run in runs {
            if let Some(dummy) = run.4 {
                c.Remove(dummy)?;
            }
            if c.IsConnected(&run.0) && c.IsConnected(&run.1) {
                if let Some(change) = run.5 {
                    self.ApplyChange(c, run.0, run.1, change, true)?;
                }
            }
        }
        Ok(())
    }
}
