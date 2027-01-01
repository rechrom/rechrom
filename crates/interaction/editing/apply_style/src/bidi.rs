// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! third_party/blink/renderer/core/editing/commands/apply_style_command.cc:541-674.
use super::*;
use foundation::TextDirection;
use style_values::CSSValueID as V;
impl ApplyStyleCommand {
    pub(super) fn SplitBidi(
        &self,
        c: &StructuralCommand,
        node: u64,
        before: bool,
        allowed: Option<TextDirection>,
    ) -> EditResult<Option<u64>> {
        let Some(block) = c.EnclosingBlock(&First(c, node)) else {
            return Ok(None);
        };
        let mut highest = None;
        let mut next_highest = None;
        let mut value = V::kInvalid;
        let mut runner = c.Parent(&node);
        while let Some(n) = runner.filter(|n| *n != block) {
            if c.IsElement(n) {
                let (v, _) = c.ComputedBidi(n)?;
                if v != V::kInvalid && v != V::kNormal {
                    value = v;
                    next_highest = highest;
                    highest = Some(n);
                }
            }
            runner = c.Parent(&n);
        }
        let Some(mut highest) = highest else {
            return Ok(None);
        };
        let mut unsplit = None;
        if allowed.is_some()
            && matches!(value, V::kEmbed | V::kIsolate)
            && c.ApplyIsHTMLElement(highest)
            && c.ComputedBidi(highest)?.1 == allowed
        {
            if let Some(next) = next_highest {
                unsplit = Some(highest);
                highest = next;
            } else {
                return Ok(Some(highest));
            }
        }
        let mut current = node;
        loop {
            let parent = c.Parent(&current).ok_or(EditingAborted)?;
            if let Some(at) = if before {
                c.PreviousSibling(&current).map(|_| current)
            } else {
                c.NextSibling(&current)
            } {
                c.SplitElement(parent, at)?;
            }
            if parent == highest {
                break;
            }
            current = parent;
        }
        Ok(unsplit)
    }
    pub(super) fn RemoveEmbedding(
        &self,
        c: &StructuralCommand,
        node: u64,
        unsplit: Option<u64>,
    ) -> EditResult {
        let block = c.EnclosingBlock(&First(c, node));
        let mut runner = c.Parent(&node);
        while let Some(n) = runner.filter(|n| Some(*n) != block && Some(*n) != unsplit) {
            runner = c.Parent(&n);
            if !c.IsElement(n) {
                continue;
            }
            let (v, _) = c.ComputedBidi(n)?;
            if v == V::kInvalid || v == V::kNormal {
                continue;
            }
            if c.ApplyHasAttribute(n, "dir") {
                c.RemoveApplyAttribute(n, "dir")?;
            } else {
                let style = c.WithNormalBidi(c.InlineStyleForApply(n)?)?;
                c.SetApplyInlineStyle(n, &style)?;
                if UnstyledSpan(c, n)? {
                    RemovePreserving(c, n)?;
                }
            }
        }
        Ok(())
    }
    pub(super) fn EmbeddingAncestor(
        &self,
        c: &StructuralCommand,
        node: u64,
    ) -> EditResult<Option<u64>> {
        let block = c.EnclosingBlock(&First(c, node));
        let mut runner = Some(node);
        while let Some(n) = runner.filter(|n| Some(*n) != block) {
            if c.ApplyIsHTMLElement(n) && matches!(c.ComputedBidi(n)?.0, V::kEmbed | V::kIsolate) {
                return Ok(Some(n));
            }
            runner = c.Parent(&n);
        }
        Ok(None)
    }
}
