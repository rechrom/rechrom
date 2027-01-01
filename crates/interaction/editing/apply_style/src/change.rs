// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! third_party/blink/renderer/core/editing/commands/apply_style_command.cc:1318-1379,1903-2105.
use super::*;
impl ApplyStyleCommand {
    pub(super) fn Surround(
        &self,
        c: &StructuralCommand,
        start: u64,
        end: u64,
        wrapper: u64,
        merge: bool,
    ) -> EditResult {
        c.InsertBefore(wrapper, start)?;
        c.UpdateStyleAndLayout();
        let mut node = Some(start);
        while let Some(n) = node {
            let next = c.NextSibling(&n);
            if c.Editable(n) {
                c.Remove(n)?;
                c.Append(n, wrapper)?;
            }
            if n == end {
                break;
            }
            node = next;
        }
        if !merge {
            return Ok(());
        }
        let next = c.NextSibling(&wrapper);
        let previous = c.PreviousSibling(&wrapper);
        if let Some(next) = next
            .filter(|n| c.IsElement(*n) && c.Editable(*n) && c.ApplyIdenticalElements(wrapper, *n))
        {
            c.MergeApplyIdenticalElements(wrapper, next)?;
        }
        if let Some(previous) = previous.filter(|n| c.IsElement(*n) && c.Editable(*n)) {
            if let Some(merged) = c.NextSibling(&previous).filter(|n| {
                c.IsElement(*n) && c.Editable(*n) && c.ApplyIdenticalElements(previous, *n)
            }) {
                c.MergeApplyIdenticalElements(previous, merged)?;
            }
        }
        Ok(())
    }
    pub(super) fn ApplyChange(
        &self,
        c: &StructuralCommand,
        mut start: u64,
        mut end: u64,
        change: StyleChange,
        add_styled: bool,
    ) -> EditResult {
        if !c.IsConnected(&start) || !c.IsConnected(&end) {
            return Ok(());
        }
        let mut font = None;
        let mut style_container = None;
        let mut container = Some(start);
        while let Some(n) = container.filter(|_| start == end) {
            if c.Tag(n, "font") {
                font = Some(n);
            }
            if c.ApplyIsHTMLElement(n)
                && (c.Tag(n, "span")
                    || style_container.is_none_or(|x| !c.Tag(x, "span")) && c.ChildCount(&n) != 0)
            {
                style_container = Some(n);
            }
            if c.ChildCount(&n) == 0 {
                break;
            }
            start = c.ChildAt(&n, 0).ok_or(EditingAborted)?;
            end = c.ChildAt(&n, c.ChildCount(&n) - 1).ok_or(EditingAborted)?;
            container = Some(start);
        }
        if !change.font_attributes.is_empty() {
            let node = match font {
                Some(n) => n,
                None => c.CreateElement("font")?,
            };
            for (name, value) in change.font_attributes {
                c.SetApplyAttribute(node, &name, Some(value))?;
            }
            if font.is_none() {
                self.Surround(c, start, end, node, true)?;
            }
        }
        if c.StylePropertyCount(&change.style)? != 0 {
            if let Some(container) = style_container {
                let mut merged = c.InlineStyleForApply(container)?;
                c.MergeStyleInto(&mut merged, change.style)?;
                c.SetApplyInlineStyle(container, &merged)?;
            } else {
                let span = c.CreateElement("span")?;
                c.SetApplyInlineStyle(span, &change.style)?;
                self.Surround(c, start, end, span, true)?;
            }
        }
        // StyleChange returns outside-to-inside tags; source surrounds in the
        // reverse order, leaving each later source tag outside the same run.
        for name in change.tags.iter().rev() {
            let node = c.CreateApplyQualifiedElement(name)?;
            self.Surround(c, start, end, node, true)?;
        }
        if add_styled {
            if let Some(element) = self.mode.Element() {
                let clone = c.CloneWithoutChildren(element)?;
                self.Surround(c, start, end, clone, true)?;
            }
        }
        Ok(())
    }
    pub(super) fn PositionForChange(
        &self,
        c: &StructuralCommand,
        start: u64,
    ) -> EditResult<(Position<u64>, Option<u64>)> {
        if c.IsElement(start) {
            return Ok((First(c, start), None));
        }
        let dummy = c.CreateElement("span")?;
        composite_edit_command::InsertNodeAt(c, dummy, &Position::BeforeNode(start))?;
        Ok((Position::BeforeNode(dummy), Some(dummy)))
    }
    pub(super) fn AddInlineIfNeeded(
        &self,
        c: &StructuralCommand,
        style: &NativeEditingStyle,
        start: u64,
        end: u64,
    ) -> EditResult {
        if !c.IsConnected(&start) || !c.IsConnected(&end) {
            return Ok(());
        }
        let (p, dummy) = self.PositionForChange(c, start)?;
        c.UpdateStyleAndLayout();
        let change = c.ResolveStyleChange(*p.AnchorNode().ok_or(EditingAborted)?, style)?;
        if let Some(dummy) = dummy {
            c.Remove(dummy)?;
        }
        self.ApplyChange(c, start, end, change, false)
    }
}
