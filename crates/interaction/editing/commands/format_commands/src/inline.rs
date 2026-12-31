// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! create_link_command.cc, unlink_command.cc and remove_format_command.cc.
//! These enter ApplyStyle's existing split/pushdown/run implementation.
use foundation::{AtomicString, QualifiedName};
use interaction_editing_core::core::editing::commands::structural_editing_context::StructuralCommand;
use interaction_editing_core::core::editing::commands::{
    apply_style_command::{self, ApplyStyleQuery as Q, ApplyStyleResult as R},
    composite_edit_command,
    paragraph_editing_context::{
        EditResult, EditingAborted, MovingParagraphHost, ParagraphEdit, UndoSelection,
    },
    structural_editing_context::StructuralPositionQuery,
};
use interaction_editing_core::core::editing::position::Position;
use style_values::{CSSPropertyID as P, CSSValueID as V};

use std::rc::Rc;

pub(super) enum InlineEdit {
    CreateLink(Rc<[u16]>),
    Unlink,
    RemoveFormat,
}

impl ParagraphEdit for InlineEdit {
    fn UndoSelection(&self) -> UndoSelection {
        UndoSelection::Dom
    }
    fn PreservesTypingStyle(&self) -> bool {
        false
    }
    fn TextDataForInputEvent(&self) -> Option<&[u16]> {
        match self {
            Self::CreateLink(url) => Some(url),
            _ => None,
        }
    }
    fn Apply(
        &self,
        host: &MovingParagraphHost<'_, '_, '_>,
        start: Position<u64>,
        end: Position<u64>,
    ) -> EditResult {
        let c = host.Context();
        match self {
            Self::CreateLink(url) => CreateLink(c, url, &start, &end),
            Self::Unlink => Unlink(c, &start, &end),
            Self::RemoveFormat => RemoveFormat(c, &start, &end),
        }
    }
}

// create_link_command.cc:41-84. The href command retains the same UTF-16
// data the event borrows, including the caret-only text insertion path.
fn CreateLink(
    c: &StructuralCommand,
    url: &Rc<[u16]>,
    start: &Position<u64>,
    end: &Position<u64>,
) -> EditResult {
    let element = c.CreateElement("a")?;
    c.SetApplyAttribute(
        element,
        &QualifiedName::new(
            Default::default(),
            AtomicString::from_str("href"),
            Default::default(),
        ),
        Some(Rc::clone(url)),
    )?;
    if start != end {
        apply_style_command::ApplyStyledElement(c, element, start, end)?;
    } else {
        composite_edit_command::InsertNodeAt(
            c,
            element,
            &c.QueryPosition(start, StructuralPositionQuery::Visible),
        )?;
        let text = c.CreateCommandText(url)?;
        c.Append(text, element)?;
        c.SetEndingRange(
            &Position::FirstPositionInNode(element),
            &Position::LastPositionInNode(c, &element),
        );
    }
    Ok(())
}
// unlink_command.cc:36-49.
fn Unlink(c: &StructuralCommand, start: &Position<u64>, end: &Position<u64>) -> EditResult {
    // Chromium intentionally leaves caret-only links unchanged.
    if start == end {
        return Ok(());
    }
    let element = c.CreateElement("a")?;
    apply_style_command::RemoveStyledElement(c, element, start, end)
}
// remove_format_command.cc:64-93.
fn RemoveFormat(c: &StructuralCommand, start: &Position<u64>, end: &Position<u64>) -> EditResult {
    let root = start
        .ComputeContainerNode(c)
        .and_then(|node| c.RootEditable(node))
        .ok_or(EditingAborted)?;
    let default = c.CaptureStyle(&Position::FirstPositionInNode(root), false)?;
    let transparent = c
        .CreateCommandStyle(vec![(
            P::kBackgroundColor,
            cssom::editing_style::EditingStylePropertyValue::Identifier(V::kTransparent),
        )])?
        .ok_or(EditingAborted)?;
    let R::Style(style) = c.ApplyStyleQuery(Q::Merge(default, transparent))? else {
        return Err(EditingAborted);
    };
    apply_style_command::RemoveFormatRange(c, style, start, end)
}
