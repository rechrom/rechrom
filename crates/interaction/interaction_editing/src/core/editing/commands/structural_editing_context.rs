// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Live host inputs for source-owned structural editing commands.
//! Interfaces retain native node and position identity.
use super::{
    edit_command::PasswordEchoBehavior,
    editing_document::EditingDocument,
    paragraph_editing_context::{EditResult, EditingAborted},
    simple_edit_commands::{
        AppendNodeCommand, DeleteFromTextNodeCommand, InsertIntoTextNodeCommand,
        InsertNodeBeforeCommand, RemoveNodeCommand, SetCharacterDataCommand,
        SetNodeAttributeCommand, SimpleEditCommand, SplitElementCommand, SplitTextNodeCommand,
    },
};
use crate::core::editing::position::{Position, PositionDOM};
use foundation::{AtomicString, QualifiedName};
use std::{cmp::Ordering, rc::Rc};

#[derive(Clone, Copy)]
pub enum StructuralPositionQuery {
    Visible,
    Backward,
    Forward,
    Previous,
    PreviousWithinEditable,
    PreviousCandidate,
    Next,
    NextWithinEditable,
    VisibleUpstream,
    ParagraphStart,
    ParagraphEnd,
    BlockStart,
    BlockEnd,
}
#[derive(Clone, Copy)]
pub enum StructuralBooleanQuery {
    RenderedCharacter,
    VisuallyEquivalentCandidate,
    RendersInDifferentPosition,
    StartOfLine,
    LineBreakExists,
}
#[derive(Clone, Copy, Default)]
pub struct StructuralNodeFacts {
    pub has_layout: bool,
    pub special_element: bool,
    pub richly_editable: bool,
    pub insignificant_text: bool,
    pub block: bool,
    pub block_flow: bool,
    pub list_item: bool,
    pub inline: bool,
    pub table_cell: bool,
    pub table_structure: bool,
    pub br: bool,
    pub atomic_block: bool,
    pub preserve_breaks: bool,
    pub preserve_spaces: bool,
    pub caret_min: usize,
    pub caret_max: usize,
    pub visible: bool,
}
// TODO(I2): one impl (StructuralCommand or a typing/structural wrapper). The
// CompositeEditCommand subclasses are generic over these facets with
// associated Node / Style types; fold them into StructuralCommand's inherent
// methods in one compiler-checked pass.
/// The command context of one composite editing command: the Document it
/// holds (EditCommand::GetDocument) and the composite's undo owner
/// (CompositeEditCommand::ApplyCommandToComposite). Tree, attribute, text
/// and editability reads are concrete reads of that Document, and the
/// elementary mutations are the elementary commands applied to the composite
/// (composite_edit_command.cc AppendNode / InsertNodeBefore / RemoveNode /
/// SplitTextNode / SplitElement / DeleteTextFromNode / InsertTextIntoNode /
/// ReplaceTextInNode / RemoveElementAttribute); only style, visible-position,
/// Layout and selection facts stay context methods.
pub trait StructuralEditingContext: PositionDOM<Node = u64> {
    type Tracked;
    type Style: Clone;
    /// EditCommand::GetDocument (edit_command.h:63).
    fn GetDocument(&self) -> &Rc<EditingDocument>;
    /// CompositeEditCommand::ApplyCommandToComposite.
    fn ApplyCommandToComposite(&self, command: Rc<dyn SimpleEditCommand>) -> EditResult;
    fn CaptureStyle(&self, position: &Position<u64>, in_effect: bool) -> EditResult<Self::Style>;
    fn MergeTypingStyle(&self, style: Self::Style) -> EditResult<Self::Style>;
    fn PrepareStyle(
        &self,
        style: &Self::Style,
        position: &Position<u64>,
    ) -> EditResult<Option<Self::Style>>;
    fn RemoveStyleAddedByElement(
        &self,
        style: &Self::Style,
        element: u64,
    ) -> EditResult<Self::Style>;
    fn SetTypingStyle(&self, style: Option<Self::Style>);
    fn ApplyStyle(
        &self,
        style: &Self::Style,
        position: &Position<u64>,
    ) -> EditResult<Position<u64>>;
    fn AttributeEquals(&self, node: u64, name: &str, value: &str) -> bool {
        self.GetDocument().AttributeEquals(node, name, value)
    }
    fn IsElement(&self, node: u64) -> bool {
        self.GetDocument().IsElement(node)
    }
    fn PositionBoolean(
        &self,
        position: &Position<u64>,
        other: Option<&Position<u64>>,
        query: StructuralBooleanQuery,
    ) -> bool;
    fn TextCodeUnit(&self, node: u64, offset: usize) -> Option<u16> {
        self.GetDocument().TextCodeUnit(node, offset)
    }
    fn OriginalPlainText(&self, start: &Position<u64>, end: &Position<u64>)
        -> EditResult<Vec<u16>>;
    /// CompositeEditCommand::ReplaceTextInNode.
    fn ReplaceText(&self, node: u64, offset: usize, count: usize, text: &[u16]) -> EditResult {
        self.ApplyCommandToComposite(Rc::new(SetCharacterDataCommand::new(
            self.GetDocument().clone(),
            node,
            offset,
            count,
            Rc::from(text),
            PasswordEchoBehavior::kDoNotEcho,
        )))
    }
    fn SetStartingSelection(&self, start: &Position<u64>, end: &Position<u64>);
    /// Document::UpdateStyleAndLayout(DocumentUpdateReason::kEditing).
    fn UpdateStyleAndLayout(&self) {
        self.GetDocument().UpdateStyleAndLayout();
    }
    fn QueryPosition(
        &self,
        position: &Position<u64>,
        query: StructuralPositionQuery,
    ) -> Position<u64>;
    fn NodeFacts(&self, node: u64) -> StructuralNodeFacts;
    fn EnclosingBlock(&self, position: &Position<u64>) -> Option<u64>;
    fn RootEditable(&self, node: u64) -> Option<u64> {
        self.GetDocument().RootEditable(node)
    }
    fn Editable(&self, node: u64) -> bool {
        self.GetDocument().IsEditable(&node)
    }
    fn Tag(&self, node: u64, tag: &str) -> bool {
        self.GetDocument().HasHTMLTag(node, tag)
    }
    fn HasAttributes(&self, node: u64) -> bool {
        self.GetDocument().HasAttributes(node)
    }
    /// ComparePositions over the Document's boundary points.
    fn Compare(&self, a: &Position<u64>, b: &Position<u64>) -> Option<Ordering> {
        self.GetDocument().Compare(a, b)
    }
    fn Track(&self, position: &Position<u64>) -> EditResult<Self::Tracked>;
    fn Tracked(&self, position: &Self::Tracked) -> Position<u64>;
    fn CreateElement(&self, tag: &str) -> EditResult<u64> {
        let document = self.GetDocument();
        let node = document.CreateElement(tag);
        document.Exists(node).then_some(node).ok_or(EditingAborted)
    }
    fn CreateDefaultParagraphElement(&self) -> EditResult<u64>;
    fn CloneWithoutChildren(&self, node: u64) -> EditResult<u64> {
        Ok(self.GetDocument().CloneWithoutChildren(node))
    }
    /// CompositeEditCommand::RemoveElementAttribute(element, kIdAttr).
    fn RemoveId(&self, node: u64) {
        let name = QualifiedName::new(
            Default::default(),
            AtomicString::from_str("id"),
            Default::default(),
        );
        let _ = self.ApplyCommandToComposite(Rc::new(SetNodeAttributeCommand::new(
            self.GetDocument().clone(),
            node,
            name,
            None,
        )));
    }
    fn Append(&self, node: u64, parent: u64) -> EditResult {
        self.ApplyCommandToComposite(Rc::new(AppendNodeCommand::new(
            self.GetDocument().clone(),
            parent,
            node,
        )))
    }
    fn InsertBefore(&self, node: u64, reference: u64) -> EditResult {
        self.ApplyCommandToComposite(Rc::new(InsertNodeBeforeCommand::new(
            self.GetDocument().clone(),
            node,
            reference,
            false,
        )))
    }
    fn Remove(&self, node: u64) -> EditResult {
        self.ApplyCommandToComposite(Rc::new(RemoveNodeCommand::new(
            self.GetDocument().clone(),
            node,
            false,
        )))
    }
    fn SplitText(&self, right: u64, offset: usize) -> EditResult {
        self.ApplyCommandToComposite(Rc::new(SplitTextNodeCommand::new(
            self.GetDocument().clone(),
            right,
            offset,
        )))
    }
    fn SplitElement(&self, right: u64, at: u64) -> EditResult {
        self.ApplyCommandToComposite(Rc::new(SplitElementCommand::new(
            self.GetDocument().clone(),
            right,
            at,
        )))
    }
    fn DeleteText(&self, node: u64, offset: usize, count: usize) -> EditResult {
        if count == 0 {
            return Ok(());
        }
        self.ApplyCommandToComposite(Rc::new(DeleteFromTextNodeCommand::new(
            self.GetDocument().clone(),
            node,
            offset,
            count,
        )))
    }
    fn InsertText(&self, node: u64, offset: usize, text: &[u16]) -> EditResult {
        if text.is_empty() {
            return Ok(());
        }
        self.ApplyCommandToComposite(Rc::new(InsertIntoTextNodeCommand::new(
            self.GetDocument().clone(),
            node,
            offset,
            Rc::from(text),
            PasswordEchoBehavior::kDoNotEcho,
        )))
    }
    fn SetEndingPosition(&self, position: &Position<u64>);
}
