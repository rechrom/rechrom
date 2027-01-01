// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! third_party/blink/renderer/core/editing/commands/apply_style_command.cc:125-240.
#![allow(non_snake_case)]

mod bidi;
mod block;
mod boundaries;
mod caret;
mod change;
mod font;
mod inline;
mod remove;

pub use interaction_editing_core::core::editing::commands::apply_style_command::{
    ApplyStyleContext, CaretStyleContext, CaretStyleResult, IApplyStyleEngine, StyleApplication,
    StyleApplicationResult,
};
use interaction_editing_core::core::editing::{
    commands::{
        apply_style_command::{StyleChange, StyleConflict},
        composite_edit_command,
        paragraph_editing_context::{EditResult, EditingAborted},
        structural_editing_context::{Contains, StructuralCommand},
    },
    editing_owners::NativeEditingStyle,
    position::{Position, PositionDOM, PositionTree},
    text_offset_mapping::{self, NextNode, NextSkippingChildren},
};
use std::cmp::Ordering;

pub struct ApplyStyleEngine;

impl IApplyStyleEngine for ApplyStyleEngine {
    fn Apply(&self, context: ApplyStyleContext<'_>) -> StyleApplicationResult {
        let ApplyStyleContext {
            command,
            operation,
            start,
            end,
        } = context;
        let (style, mode) = match operation {
            StyleApplication::Range(style) => (style, Mode::Range),
            StyleApplication::Paragraph(style) => (style, Mode::Paragraph),
            StyleApplication::Wrap(node) => (command.EmptyStyle()?, Mode::Wrap(node)),
            StyleApplication::Unwrap(node) => (command.EmptyStyle()?, Mode::Unwrap(node)),
            StyleApplication::RemoveFormat(style) => (style, Mode::RemoveFormat),
        };
        // Explicit range and paragraph requests keep their endpoints.
        // Element and remove-format commands start at visible caret edges.
        let (start, end) = match mode {
            Mode::Range | Mode::Paragraph => (start.clone(), end.clone()),
            _ => (
                command.MostForwardCaretPosition(start),
                command.MostBackwardCaretPosition(end),
            ),
        };
        ApplyStyleCommand { start, end, mode }.DoApply(command, style)
    }

    fn ApplyAtCaret(&self, context: CaretStyleContext<'_>) -> CaretStyleResult {
        caret::Apply(context)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Range,
    Paragraph,
    Wrap(u64),
    Unwrap(u64),
    RemoveFormat,
}
impl Mode {
    fn Element(self) -> Option<u64> {
        match self {
            Self::Wrap(node) | Self::Unwrap(node) => Some(node),
            _ => None,
        }
    }
    fn RemoveOnly(self) -> bool {
        matches!(self, Self::Unwrap(_) | Self::RemoveFormat)
    }
}

struct ApplyStyleCommand {
    start: Position<u64>,
    end: Position<u64>,
    mode: Mode,
}
fn First<C: PositionDOM<Node = u64>>(c: &C, n: u64) -> Position<u64> {
    Position::FirstPositionInOrBeforeNode(c, &n)
}
fn Last<C: PositionDOM<Node = u64>>(c: &C, n: u64) -> Position<u64> {
    Position::LastPositionInOrAfterNode(c, &n)
}
fn Before<C: PositionTree<Node = u64>>(c: &C, n: u64) -> Position<u64> {
    Position::BeforeNode(n).ToOffsetInAnchor(c)
}
fn After<C: PositionTree<Node = u64>>(c: &C, n: u64) -> Position<u64> {
    Position::AfterNode(n).ToOffsetInAnchor(c)
}
fn Less(c: &StructuralCommand, a: &Position<u64>, b: &Position<u64>) -> bool {
    c.Compare(a, b) == Some(Ordering::Less)
}
fn Children<C: PositionTree<Node = u64>>(c: &C, n: u64) -> Vec<u64> {
    (0..c.ChildCount(&n))
        .filter_map(|i| c.ChildAt(&n, i))
        .collect()
}
fn RemovePreserving(c: &StructuralCommand, n: u64) -> EditResult {
    for child in Children(c, n) {
        c.Remove(child)?;
        c.InsertBefore(child, n)?;
    }
    c.Remove(n)
}
fn NoAttrsOrEmptyStyle(c: &StructuralCommand, n: u64) -> EditResult<bool> {
    Ok(c.ApplyAttributeCount(n) == 0
        || (c.ApplyAttributeCount(n) == 1
            && c.ApplyHasAttribute(n, "style")
            && c.StylePropertyCount(&c.InlineStyleForApply(n)?)? == 0))
}
fn StyleSpan(c: &StructuralCommand, n: u64) -> bool {
    c.Tag(n, "span")
        && (c.ApplyAttributeCount(n) == 0
            || c.ApplyAttributeCount(n) == 1 && c.ApplyHasAttribute(n, "style"))
}
fn UnstyledSpan(c: &StructuralCommand, n: u64) -> EditResult<bool> {
    Ok(c.Tag(n, "span") && NoAttrsOrEmptyStyle(c, n)?)
}
fn AllEditable(c: &StructuralCommand, n: u64) -> bool {
    let past = NextSkippingChildren(c, &n, None);
    let mut node = Some(n);
    while let Some(n) = node.filter(|n| Some(*n) != past) {
        if !c.Editable(n) {
            return false;
        }
        node = NextNode(c, &n, None);
    }
    true
}
#[derive(Clone, Copy, PartialEq)]
enum Removal {
    IfNeeded,
    Always,
    None,
}
impl ApplyStyleCommand {
    fn Update(&mut self, c: &StructuralCommand, start: Position<u64>, end: Position<u64>) {
        c.UpdateStyleAndLayout();
        c.SetApplyStyleSelection(&start, &end);
        self.start = start;
        self.end = end;
    }
    fn DoApply(&mut self, c: &StructuralCommand, mut style: NativeEditingStyle) -> EditResult {
        if !style::editing_style::ENABLED || self.start.IsNull() || self.end.IsNull() {
            return Err(EditingAborted);
        }
        if self.mode == Mode::Paragraph {
            return self.ApplyBlockStyle(c, &style);
        }
        let block = c.ExtractBlockStyle(&mut style)?;
        if c.StylePropertyCount(&block)? != 0 {
            self.ApplyBlockStyle(c, &block)?;
        }
        if c.StylePropertyCount(&style)? != 0
            || self.mode.Element().is_some()
            || self.mode == Mode::RemoveFormat
        {
            self.ApplyRelativeFontStyleChange(c, &mut style)?;
            self.ApplyInlineStyle(c, &style)?;
        }
        Ok(())
    }
    fn Sorted(&self, c: &StructuralCommand) -> (Position<u64>, Position<u64>) {
        if Less(c, &self.end, &self.start) {
            (self.end.clone(), self.start.clone())
        } else {
            (self.start.clone(), self.end.clone())
        }
    }
    fn Full(
        &self,
        c: &StructuralCommand,
        n: u64,
        start: &Position<u64>,
        end: &Position<u64>,
    ) -> bool {
        c.UpdateStyleAndLayout();
        !Less(c, &First(c, n), start) && !Less(c, end, &c.MostBackwardCaretPosition(&Last(c, n)))
    }
}
