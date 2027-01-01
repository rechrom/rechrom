// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! third_party/blink/renderer/core/editing/commands/apply_style_command.h:42-192
//! and apply_style_command.cc:125-166,206-240. The active structural
//! command owns the document and undo group. The child applies a
//! resolved declaration or a styled element to the caller's live range.
use super::{paragraph_editing_context::EditResult, structural_editing_context::StructuralCommand};
use crate::core::editing::{editing_owners::NativeEditingStyle, position::Position};
use foundation::QualifiedName;
use style_values::CSSPropertyID;

/// A resolved style is moved into the command. Element operations retain
/// node identity and use the current document's visible caret boundaries.
pub enum StyleApplication {
    Range(NativeEditingStyle),
    Paragraph(NativeEditingStyle),
    Wrap(u64),
    Unwrap(u64),
    RemoveFormat(NativeEditingStyle),
}

pub struct ApplyStyleContext<'a> {
    pub command: &'a StructuralCommand<'a>,
    pub operation: StyleApplication,
    pub start: &'a Position<u64>,
    pub end: &'a Position<u64>,
}

pub struct CaretStyleContext<'a> {
    pub command: &'a StructuralCommand<'a>,
    pub style: NativeEditingStyle,
    pub position: &'a Position<u64>,
}

pub type StyleApplicationResult = EditResult;
pub type CaretStyleResult = EditResult<Position<u64>>;

// Kept: embedders can replace structural styling for formatting, typing,
// fragment insertion and paragraph edits without replacing command routing.
pub trait IApplyStyleEngine {
    fn Apply(&self, context: ApplyStyleContext<'_>) -> StyleApplicationResult;
    fn ApplyAtCaret(&self, context: CaretStyleContext<'_>) -> CaretStyleResult;
}

pub struct StyleConflict {
    pub implicit_element: bool,
    pub attributes: Vec<QualifiedName>,
    pub properties: Vec<CSSPropertyID>,
    pub extracted: NativeEditingStyle,
}
pub struct StyleChange {
    pub style: NativeEditingStyle,
    pub tags: Vec<QualifiedName>,
    pub font_attributes: Vec<(QualifiedName, std::rc::Rc<[u16]>)>,
}
