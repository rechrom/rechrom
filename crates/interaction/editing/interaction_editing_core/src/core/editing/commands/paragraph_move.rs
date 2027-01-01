// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! third_party/blink/renderer/core/editing/commands/composite_edit_command.h:233-239,282-337.
//! Paragraph moves inside a live composite edit. The caller selects the
//! operation according to the node identity and selection it needs to keep.
use super::{
    paragraph_editing_context::{EditResult, MovingParagraphHost},
    structural_editing_context::StructuralCommand,
};
use crate::core::editing::position::Position;

pub type ParagraphMoveResult<T = ()> = EditResult<T>;

/// The inserted DOM range used by callers that continue editing the paste.
pub struct MovedParagraph {
    pub start: Position<u64>,
    pub end: Position<u64>,
}

pub struct ParagraphMoveContext<'a> {
    pub command: &'a StructuralCommand<'a>,
    pub start: &'a Position<u64>,
    pub end: &'a Position<u64>,
    pub destination: &'a Position<u64>,
    pub source_block: u64,
}

pub struct ParagraphCloneContext<'a> {
    pub command: &'a StructuralCommand<'a>,
    pub start: &'a Position<u64>,
    pub end: &'a Position<u64>,
    pub block: u64,
    pub outer: u64,
}

/// The host provides the active command, serializer, fragment insertion
/// and selection indexing for this frame. All references are call scoped.
pub struct ParagraphTransferContext<'a, 'host, 'scope> {
    pub host: &'a MovingParagraphHost<'a, 'host, 'scope>,
    pub start: &'a Position<u64>,
    pub end: &'a Position<u64>,
    pub destination: &'a Position<u64>,
    pub preserve_style: bool,
    pub constraining_ancestor: Option<u64>,
}

// Kept: a host can replace structural moves across deletion, insertion,
// block formatting and lists without replacing any editor command policy.
pub trait IParagraphMoveEngine {
    fn MoveNodes(&self, context: ParagraphMoveContext<'_>) -> ParagraphMoveResult<MovedParagraph>;
    fn MoveWithClones(&self, context: ParagraphCloneContext<'_>) -> ParagraphMoveResult;
    fn MoveWithFragment(
        &self,
        context: ParagraphTransferContext<'_, '_, '_>,
    ) -> ParagraphMoveResult;
}
