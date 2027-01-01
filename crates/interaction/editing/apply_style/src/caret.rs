// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! third_party/blink/renderer/core/editing/commands/apply_style_command.cc:1952-2105.
//! Rechrom's collapsed paragraph insertion uses the same resolved style
//! change as an inline run. The caret follows each newly inserted wrapper.
use super::*;

pub(super) fn Apply(context: CaretStyleContext<'_>) -> CaretStyleResult {
    let CaretStyleContext {
        command: c,
        style,
        position,
    } = context;
    let node = position.ComputeContainerNode(c).ok_or(EditingAborted)?;
    let change = c.ResolveStyleChange(node, &style)?;
    let mut insertion = position.clone();
    for tag in change.tags {
        let element = c.CreateApplyQualifiedElement(&tag)?;
        composite_edit_command::InsertNodeAt(c, element, &insertion)?;
        insertion = Position::FirstPositionInNode(element);
    }
    if !change.font_attributes.is_empty() {
        let font = c.CreateElement("font")?;
        for (name, value) in change.font_attributes {
            c.SetApplyAttribute(font, &name, Some(value))?;
        }
        composite_edit_command::InsertNodeAt(c, font, &insertion)?;
        insertion = Position::FirstPositionInNode(font);
    }
    if !change.style.declaration.SourceTextValue().empty() {
        let span = c.CreateElement("span")?;
        c.SetApplyInlineStyle(span, &change.style)?;
        composite_edit_command::InsertNodeAt(c, span, &insertion)?;
        insertion = Position::FirstPositionInNode(span);
    }
    c.SetTypingStyle(Some(style));
    Ok(insertion)
}
