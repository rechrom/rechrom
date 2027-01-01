// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! third_party/blink/renderer/core/editing/commands/apply_style_command.cc:242-353.
use super::*;
impl ApplyStyleCommand {
    fn NewParagraphIfNecessary(
        &self,
        c: &StructuralCommand,
        p: &Position<u64>,
    ) -> EditResult<Option<u64>> {
        let visible = c.VisibleDeepEquivalent(p);
        if visible.IsNull() {
            return Err(EditingAborted);
        }
        let start = c.StartOfParagraph(&visible);
        let end = c.EndOfParagraph(&visible);
        let next = c.NextPosition(&end);
        let visible_end = if next.IsNull() { end.clone() } else { next };
        let upstream_start = c.MostBackwardCaretPosition(&start);
        let upstream_end = c.MostBackwardCaretPosition(&visible_end);
        if Less(c, p, &upstream_start) {
            return Ok(None);
        }
        let mut move_contents = true;
        if let Some(start_node) = upstream_start
            .AnchorNode()
            .filter(|n| c.NodeFacts(**n).block)
        {
            if c.RootEditable(*start_node) == Some(*start_node) {
                move_contents = c.ApplyHasRenderedDescendants(*start_node);
            } else if let Some(end_node) =
                upstream_end.AnchorNode().filter(|n| c.NodeFacts(**n).block)
            {
                if !text_offset_mapping::IsDescendantOf(c, end_node, start_node) {
                    return Ok(None);
                }
            } else if c.EnclosingBlock(&upstream_end) != Some(*start_node)
                || c.NextPositionWithinEditable(&visible_end).IsNull()
            {
                return Ok(None);
            }
        }
        if end.IsNull() {
            return Ok(None);
        }
        let block = c.CreateApplyDefaultParagraph()?;
        let placeholder = c.CreateElement("br")?;
        c.Append(placeholder, block)?;
        composite_edit_command::InsertNodeAt(c, block, &upstream_start)?;
        if !move_contents {
            return Ok(Some(block));
        }
        let end_was_br = end.AnchorNode().is_some_and(|n| c.Tag(*n, "br"));
        c.UpdateStyleAndLayout();
        let destination = c.VisibleDeepEquivalent(&Position::FirstPositionInNode(block));
        if destination.IsNull() {
            return Err(EditingAborted);
        }
        let origin = c.VisibleDeepEquivalent(p);
        if origin.IsNull() {
            return Err(EditingAborted);
        }
        let first = c.StartOfParagraph(&origin);
        let last = c.EndOfParagraph(&origin);
        let source = c.EnclosingBlock(&first).ok_or(EditingAborted)?;
        c.MoveParagraph(&first, &last, &destination, source)?;
        if let Some(last) = c
            .ChildCount(&block)
            .checked_sub(1)
            .and_then(|i| c.ChildAt(&block, i))
            .filter(|n| c.Tag(*n, "br") && !end_was_br)
        {
            c.Remove(last)?;
        }
        Ok(Some(block))
    }
    pub(super) fn ApplyBlockStyle(
        &mut self,
        c: &StructuralCommand,
        style: &NativeEditingStyle,
    ) -> EditResult {
        c.UpdateStyleAndLayout();
        let (start, end) = self.Sorted(c);
        let start = c.VisibleDeepEquivalent(&start);
        let end = c.VisibleDeepEquivalent(&end);
        if start.IsNull() || end.IsNull() || !start.IsConnected(c) || !end.IsConnected(c) {
            return Ok(());
        }
        let mut scope = *start.AnchorNode().ok_or(EditingAborted)?;
        while let Some(parent) = c.Parent(&scope) {
            scope = parent;
        }
        let indices = c.StyleTextIndices(scope, &start, &end)?;
        let mut paragraph = c.StartOfParagraph(&start);
        let beyond = c.NextPosition(&c.EndOfParagraph(&end));
        let beyond = if beyond.IsNull() {
            None
        } else {
            Some(c.Track(&beyond)?)
        };
        while !paragraph.IsNull() {
            if let Some(beyond) = &beyond {
                let p = c.Tracked(beyond);
                if !p.IsNull() && !Less(c, &paragraph, &p) {
                    break;
                }
            }
            let next = c.NextPosition(&c.EndOfParagraph(&paragraph));
            let next = if next.IsNull() {
                None
            } else {
                Some(c.Track(&next)?)
            };
            let change =
                c.ResolveStyleChange(*paragraph.AnchorNode().ok_or(EditingAborted)?, style)?;
            if c.StylePropertyCount(&change.style)? != 0 || self.mode.RemoveOnly() {
                let mut block = c.EnclosingBlock(&paragraph);
                if !self.mode.RemoveOnly() && paragraph.AnchorNode().is_some_and(|n| c.Editable(*n))
                {
                    if let Some(new) = self.NewParagraphIfNecessary(c, &paragraph)? {
                        block = Some(new);
                    }
                }
                if let Some(block) = block.filter(|n| c.ApplyIsHTMLElement(*n)) {
                    let conflict = self.Conflict(c, style, block, Removal::IfNeeded, false)?;
                    let stripped = c.RemoveStyleProperties(
                        c.InlineStyleForApply(block)?,
                        conflict.properties,
                    )?;
                    c.SetApplyInlineStyle(block, &stripped)?;
                    if !self.mode.RemoveOnly() {
                        let mut merged = change.style;
                        c.MergeStyleInto(&mut merged, stripped)?;
                        c.SetApplyInlineStyle(block, &merged)?;
                    }
                }
                c.UpdateStyleAndLayout();
            }
            paragraph = next
                .as_ref()
                .map(|p| c.VisibleDeepEquivalent(&c.Tracked(p)))
                .unwrap_or_default();
        }
        c.UpdateStyleAndLayout();
        if let Some((start, end)) = c.StylePositionsAtIndices(scope, indices)? {
            self.Update(c, start, end);
        }
        Ok(())
    }
}
