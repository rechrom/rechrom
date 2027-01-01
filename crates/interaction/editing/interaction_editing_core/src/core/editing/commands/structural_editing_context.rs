// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Live host inputs for source-owned structural editing commands.
//! Interfaces retain native node and position identity.
use super::{
    edit_command::PasswordEchoBehavior,
    paragraph_editing_context::{EditResult, EditingAborted},
    simple_edit_commands::{
        AppendNodeCommand, DeleteFromTextNodeCommand, InsertIntoTextNodeCommand,
        InsertNodeBeforeCommand, RemoveNodeCommand, SetCharacterDataCommand,
        SetNodeAttributeCommand, SplitElementCommand, SplitTextNodeCommand,
    },
};
/// The command context of every structural editing command (one per
/// composite: its Document and CompositeEditCommand undo owner).
pub use crate::core::editing::frame_editing::StructuralCommand;
use crate::core::editing::position::{Position, PositionTree};
use foundation::{AtomicString, QualifiedName};
use std::{cmp::Ordering, rc::Rc};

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
/// The command context of one composite editing command: the Document it
/// holds (EditCommand::GetDocument) and the composite's undo owner
/// (CompositeEditCommand::ApplyCommandToComposite). Tree, attribute, text
/// and editability reads are concrete reads of that Document, and the
/// elementary mutations are the elementary commands applied to the composite
/// (composite_edit_command.cc AppendNode / InsertNodeBefore / RemoveNode /
/// SplitTextNode / SplitElement / DeleteTextFromNode / InsertTextIntoNode /
/// ReplaceTextInNode / RemoveElementAttribute); only style, visible-position,
/// Layout and selection facts stay context methods.
/// StructuralCommand is that context (typing/structural.rs); these are its
/// Document-backed members.
impl StructuralCommand<'_> {
    pub fn AttributeEquals(&self, node: u64, name: &str, value: &str) -> bool {
        self.GetDocument().AttributeEquals(node, name, value)
    }
    pub fn IsElement(&self, node: u64) -> bool {
        self.GetDocument().IsElement(node)
    }
    pub fn TextCodeUnit(&self, node: u64, offset: usize) -> Option<u16> {
        self.GetDocument().TextCodeUnit(node, offset)
    }
    /// CompositeEditCommand::ReplaceTextInNode.
    pub fn ReplaceText(&self, node: u64, offset: usize, count: usize, text: &[u16]) -> EditResult {
        self.ApplyCommandToComposite(Rc::new(SetCharacterDataCommand::new(
            self.GetDocument().clone(),
            node,
            offset,
            count,
            Rc::from(text),
            PasswordEchoBehavior::kDoNotEcho,
        )))
    }
    /// Document::UpdateStyleAndLayout(DocumentUpdateReason::kEditing).
    pub fn UpdateStyleAndLayout(&self) {
        self.GetDocument().UpdateStyleAndLayout();
    }
    pub fn RootEditable(&self, node: u64) -> Option<u64> {
        self.GetDocument().RootEditable(node)
    }
    pub fn Editable(&self, node: u64) -> bool {
        self.GetDocument().IsEditable(&node)
    }
    pub fn Tag(&self, node: u64, tag: &str) -> bool {
        self.GetDocument().HasHTMLTag(node, tag)
    }
    pub fn HasAttributes(&self, node: u64) -> bool {
        self.GetDocument().HasAttributes(node)
    }
    /// ComparePositions over the Document's boundary points.
    pub fn Compare(&self, a: &Position<u64>, b: &Position<u64>) -> Option<Ordering> {
        self.GetDocument().Compare(a, b)
    }
    pub fn CreateElement(&self, tag: &str) -> EditResult<u64> {
        let document = self.GetDocument();
        let node = document.CreateElement(tag);
        document.Exists(node).then_some(node).ok_or(EditingAborted)
    }
    pub fn CloneWithoutChildren(&self, node: u64) -> EditResult<u64> {
        Ok(self.GetDocument().CloneWithoutChildren(node))
    }
    /// CompositeEditCommand::RemoveElementAttribute(element, kIdAttr).
    pub fn RemoveId(&self, node: u64) {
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
    pub fn Append(&self, node: u64, parent: u64) -> EditResult {
        self.ApplyCommandToComposite(Rc::new(AppendNodeCommand::new(
            self.GetDocument().clone(),
            parent,
            node,
        )))
    }
    pub fn InsertBefore(&self, node: u64, reference: u64) -> EditResult {
        self.ApplyCommandToComposite(Rc::new(InsertNodeBeforeCommand::new(
            self.GetDocument().clone(),
            node,
            reference,
            false,
        )))
    }
    pub fn Remove(&self, node: u64) -> EditResult {
        self.ApplyCommandToComposite(Rc::new(RemoveNodeCommand::new(
            self.GetDocument().clone(),
            node,
            false,
        )))
    }
    pub fn SplitText(&self, right: u64, offset: usize) -> EditResult {
        self.ApplyCommandToComposite(Rc::new(SplitTextNodeCommand::new(
            self.GetDocument().clone(),
            right,
            offset,
        )))
    }
    pub fn SplitElement(&self, right: u64, at: u64) -> EditResult {
        self.ApplyCommandToComposite(Rc::new(SplitElementCommand::new(
            self.GetDocument().clone(),
            right,
            at,
        )))
    }
    pub fn DeleteText(&self, node: u64, offset: usize, count: usize) -> EditResult {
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
    pub fn InsertText(&self, node: u64, offset: usize, text: &[u16]) -> EditResult {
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
}

// Rechrom projections of the live structural command tree.
pub fn ParentBefore<C: PositionTree<Node = u64>>(ctx: &C, node: u64) -> Position<u64> {
    Position::BeforeNode(node).ToOffsetInAnchor(ctx)
}
pub fn ParentAfter<C: PositionTree<Node = u64>>(ctx: &C, node: u64) -> Position<u64> {
    Position::AfterNode(node).ToOffsetInAnchor(ctx)
}
pub fn Ancestor(
    ctx: &StructuralCommand,
    position: &Position<u64>,
    predicate: impl Fn(u64) -> bool,
) -> Option<u64> {
    let mut node = position.ComputeContainerNode(ctx);
    while let Some(current) = node {
        if predicate(current) {
            return Some(current);
        }
        node = ctx.Parent(&current);
    }
    None
}
pub fn LineBreakAt(ctx: &StructuralCommand, p: &Position<u64>) -> bool {
    let p = ctx.MostForwardCaretPosition(p);
    p.AnchorNode().is_some_and(|node| ctx.NodeFacts(*node).br)
}

pub fn Contains<C: PositionTree<Node = u64>>(c: &C, parent: u64, node: u64) -> bool {
    node == parent || crate::core::editing::text_offset_mapping::IsDescendantOf(c, &node, &parent)
}
