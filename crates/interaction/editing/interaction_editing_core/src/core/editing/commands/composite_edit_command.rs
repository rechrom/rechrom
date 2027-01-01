// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: composite_edit_command.cc:119-141,211-220,247-269,2365-2428.
use crate::core::editing::commands::structural_editing_context::StructuralCommand;
#[allow(unused_imports)]
use crate::core::editing::position::{PositionDOM as _, PositionTree as _};
use super::{
    apply_style_command::StyleApplication,
    paragraph_editing_context::EditResult, simple_edit_commands::SimpleEditCommand,
    undo_step::UndoStep,
};
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};

/// Source virtual command classification, retained on the same composite.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompositeCommandKind {
    Other,
    Typing,
    DragAndDrop,
}
/// Source composite ownership, including the raw-DOM and visible selection
/// lanes. Only the top-level command owns an UndoStep; child selections remain
/// command-local and propagate in the original source order.
pub struct CompositeEditCommand<S: Clone> {
    // composite_edit_command.cc:119-121,2480-2483: the input event consumes
    // the original DataTransfer after synchronous editing and listener reentry.
    data_transfer: Option<Rc<interaction_event_dispatch::core::clipboard::data_transfer::DataTransfer>>,
    parent: RefCell<Weak<Self>>,
    kind: Cell<CompositeCommandKind>,
    undo_step: RefCell<Option<Rc<UndoStep<S>>>>,
    starting: RefCell<S>,
    ending: RefCell<S>,
    starting_dom: RefCell<S>,
    ending_dom: RefCell<S>,
    // composite_edit_command.cc:247-269,2373-2398. Only a composite child
    // can propagate a selection to its parent. Preserve the first-command
    // test even when an elementary edit precedes the first such child.
    children: RefCell<Vec<Rc<Self>>>,
    first_is_simple: Cell<bool>,
    selection_is_directional: Cell<bool>,
}
impl<S: Clone> CompositeEditCommand<S> {
    pub fn new(visible: S, raw_dom: S) -> Rc<Self> {
        Self::new_with_data_transfer(visible, raw_dom, None)
    }
    pub fn new_with_data_transfer(
        visible: S,
        raw_dom: S,
        data_transfer: Option<
            Rc<interaction_event_dispatch::core::clipboard::data_transfer::DataTransfer>,
        >,
    ) -> Rc<Self> {
        Rc::new(Self {
            data_transfer,
            parent: RefCell::new(Weak::new()),
            kind: Cell::new(CompositeCommandKind::Other),
            undo_step: RefCell::new(None),
            starting: RefCell::new(visible.clone()),
            ending: RefCell::new(visible),
            starting_dom: RefCell::new(raw_dom.clone()),
            ending_dom: RefCell::new(raw_dom),
            children: RefCell::new(Vec::new()),
            first_is_simple: Cell::new(false),
            selection_is_directional: Cell::new(false),
        })
    }
    pub fn DataTransfer(
        &self,
    ) -> Option<&Rc<interaction_event_dispatch::core::clipboard::data_transfer::DataTransfer>> {
        self.data_transfer.as_ref()
    }
    pub fn SetCommandKind(&self, kind: CompositeCommandKind) {
        self.kind.set(kind);
    }
    pub fn IsTypingCommand(&self) -> bool {
        self.kind.get() == CompositeCommandKind::Typing
    }
    pub fn IsDragAndDropCommand(&self) -> bool {
        self.kind.get() == CompositeCommandKind::DragAndDrop
    }
    pub fn GetUndoStep(&self) -> Option<Rc<UndoStep<S>>> {
        self.undo_step.borrow().clone()
    }
    fn Parent(&self) -> Option<Rc<Self>> {
        self.parent.borrow().upgrade()
    }
    fn IsFirstCommand(&self, command: &Rc<Self>) -> bool {
        !self.first_is_simple.get()
            && self.children.borrow().first().is_some_and(|first| Rc::ptr_eq(first, command))
    }
    pub fn SetParent(&self, parent: Option<&Rc<Self>>) {
        *self.parent.borrow_mut() = parent.map(Rc::downgrade).unwrap_or_default();
        if let Some(parent) = parent {
            *self.starting.borrow_mut() = parent.EndingSelection();
            *self.ending.borrow_mut() = parent.EndingSelection();
            *self.starting_dom.borrow_mut() = parent.EndingDomSelection();
            *self.ending_dom.borrow_mut() = parent.EndingDomSelection();
        }
    }
    pub fn EnsureUndoStep(self: &Rc<Self>) -> Rc<UndoStep<S>> {
        let mut top = self.clone();
        while let Some(parent) = top.Parent() {
            top = parent;
        }
        let mut slot = top.undo_step.borrow_mut();
        slot.get_or_insert_with(|| {
            let step = Rc::new(UndoStep::new(
                top.StartingSelection(),
                top.EndingSelection(),
                top.StartingDomSelection(),
                top.EndingDomSelection(),
            ));
            step.SetSelectionIsDirectional(top.selection_is_directional.get());
            step
        })
        .clone()
    }
    pub fn StartingSelection(&self) -> S {
        self.starting.borrow().clone()
    }
    pub fn EndingSelection(&self) -> S {
        self.ending.borrow().clone()
    }
    pub fn StartingDomSelection(&self) -> S {
        self.starting_dom.borrow().clone()
    }
    pub fn EndingDomSelection(&self) -> S {
        self.ending_dom.borrow().clone()
    }
    pub fn SetStartingSelection(self: &Rc<Self>, selection: S) {
        let mut current = self.clone();
        loop {
            if let Some(step) = current.undo_step.borrow().as_ref() {
                step.SetStartingSelection(selection.clone());
            }
            *current.starting.borrow_mut() = selection.clone();
            let Some(parent) = current.Parent() else {
                break;
            };
            if parent.IsFirstCommand(&current) {
                break;
            }
            current = parent;
        }
    }
    pub fn SetEndingSelection(self: &Rc<Self>, selection: S) {
        let mut current = Some(self.clone());
        while let Some(command) = current {
            if let Some(step) = command.undo_step.borrow().as_ref() {
                step.SetEndingSelection(selection.clone());
            }
            *command.ending.borrow_mut() = selection.clone();
            current = command.Parent();
        }
    }
    pub fn SetStartingDomSelection(self: &Rc<Self>, selection: S) {
        let mut current = self.clone();
        loop {
            if let Some(step) = current.undo_step.borrow().as_ref() {
                step.SetStartingDomSelection(selection.clone());
            }
            *current.starting_dom.borrow_mut() = selection.clone();
            let Some(parent) = current.Parent() else {
                break;
            };
            if parent.IsFirstCommand(&current) {
                break;
            }
            current = parent;
        }
    }
    pub fn SetEndingDomSelection(self: &Rc<Self>, selection: S) {
        let mut current = Some(self.clone());
        while let Some(command) = current {
            if let Some(step) = command.undo_step.borrow().as_ref() {
                step.SetEndingDomSelection(selection.clone());
            }
            *command.ending_dom.borrow_mut() = selection.clone();
            current = command.Parent();
        }
    }
    pub fn SelectionIsDirectional(&self) -> bool {
        self.selection_is_directional.get()
    }
    pub fn SetSelectionIsDirectional(&self, directional: bool) {
        self.selection_is_directional.set(directional);
        if let Some(step) = self.undo_step.borrow().as_ref() {
            step.SetSelectionIsDirectional(directional);
        }
    }
    pub fn ApplyCommandToComposite(
        self: &Rc<Self>,
        command: Rc<dyn SimpleEditCommand>,
    ) -> EditResult {
        command.DoApply()?;
        self.EnsureUndoStep().Append(command);
        if self.children.borrow().is_empty() {
            self.first_is_simple.set(true);
        }
        Ok(())
    }
    pub fn ApplyCompositeToComposite(
        self: &Rc<Self>,
        command: Rc<Self>,
        apply: impl FnOnce() -> EditResult,
    ) -> EditResult {
        command.SetParent(Some(self));
        command.SetSelectionIsDirectional(self.selection_is_directional.get());
        if let Err(error) = apply() {
            command.SetParent(None);
            return Err(error);
        }
        self.children.borrow_mut().push(command);
        Ok(())
    }
    pub fn AppendCommandToUndoStep(self: &Rc<Self>, command: Rc<Self>) {
        self.EnsureUndoStep().AppendStep(&command.EnsureUndoStep());
        command.undo_step.borrow_mut().take();
        command.SetParent(Some(self));
        self.children.borrow_mut().push(command);
    }
}

use super::structural_editing_context::Contains;
use crate::core::editing::{
    position::{Position, PositionAnchorType},
    text_offset_mapping,
};

use super::paragraph_editing_context::EditingAborted;

// Source composite_edit_command.cc:486-495,666-708,868-943,1102-1118,
// 1238-1271,2220-2325. All positions use the live DOM owner.
fn Ancestor(
    c: &StructuralCommand,
    p: &Position<u64>,
    predicate: impl Fn(u64) -> bool,
) -> Option<u64> {
    let mut node = p.AnchorNode().copied();
    while let Some(n) = node {
        if predicate(n) {
            return Some(n);
        }
        node = c.Parent(&n);
    }
    None
}
pub fn RemovePreservingChildren(c: &StructuralCommand, node: u64) -> EditResult {
    let children: Vec<_> = (0..c.ChildCount(&node))
        .filter_map(|i| c.ChildAt(&node, i))
        .collect();
    for child in children {
        c.Remove(child)?;
        c.InsertBefore(child, node)?;
    }
    c.Remove(node)
}
fn PushAnchorElementDown(c: &StructuralCommand, anchor: u64) -> EditResult {
    if !style::editing_style::ENABLED {
        return Ok(());
    }
    let mut first = anchor;
    while let Some(node) = c.ChildAt(&first, 0) {
        first = node;
    }
    let mut last = anchor;
    while let Some(node) = c
        .ChildCount(&last)
        .checked_sub(1)
        .and_then(|i| c.ChildAt(&last, i))
    {
        last = node;
    }
    let start = if c.EditingUseDomPositionApi() {
        Position::FirstPositionInOrBeforeNode(c, &first)
    } else {
        c.VisibleDeepEquivalent(&Position::FirstPositionInNode(anchor))
    };
    let end = if c.EditingUseDomPositionApi() {
        Position::LastPositionInOrAfterNode(c, &last)
    } else {
        c.VisibleDeepEquivalent(&Position::LastPositionInNode(c, &anchor))
    };
    c.SetEndingReplacementSelection(&start, &end);
    c.ApplyStyle(StyleApplication::Wrap(anchor), &start, &end)?;
    if c.IsConnected(&anchor) {
        RemovePreservingChildren(c, anchor)?;
    }
    Ok(())
}
pub fn PositionAvoidingSpecialElementBoundary(
    c: &StructuralCommand,
    original: &Position<u64>,
) -> EditResult<Position<u64>> {
    if original.IsNull() {
        return Ok(original.clone());
    }
    c.UpdateStyleAndLayout();
    let canonical = c.VisibleDeepEquivalent(original);
    let Some(mut anchor) = Ancestor(c, original, |n| c.Tag(n, "a") && c.HasLinkHref(n)) else {
        return Ok(original.clone());
    };
    let mut result = original.clone();
    if !c.NodeFacts(anchor).block {
        let first = c.VisibleDeepEquivalent(&Position::FirstPositionInNode(anchor));
        let last = c.VisibleDeepEquivalent(&Position::LastPositionInNode(c, &anchor));
        if canonical == last {
            if original
                .AnchorNode()
                .and_then(|n| c.EnclosingBlock(&Position::FirstPositionInNode(*n)))
                .is_some_and(|block| text_offset_mapping::IsDescendantOf(c, &block, &anchor))
            {
                PushAnchorElementDown(c, anchor)?;
                let Some(new) = Ancestor(c, original, |n| c.Tag(n, "a") && c.HasLinkHref(n)) else {
                    return Ok(original.clone());
                };
                anchor = new;
            }
            c.UpdateStyleAndLayout();
            let downstream = c.MostForwardCaretPosition(if c.EditingUseDomPositionApi() {
                    original
                } else {
                    &canonical
                });
            let line_break = if c.EditingUseDomPositionApi() {
                c.RawLineBreakExists(original)
            } else {
                c.LineBreakExistsAtVisiblePosition(&canonical)
            };
            let line_container = if c.EditingUseDomPositionApi() {
                original
            } else {
                &downstream
            };
            if line_break
                && line_container
                    .AnchorNode()
                    .is_some_and(|n| Contains(c, anchor, *n))
            {
                return Ok(original.clone());
            }
            result = Position::AfterNode(anchor).ToOffsetInAnchor(c);
        }
        if canonical == first {
            if original
                .AnchorNode()
                .and_then(|n| c.EnclosingBlock(&Position::FirstPositionInNode(*n)))
                .is_some_and(|block| text_offset_mapping::IsDescendantOf(c, &block, &anchor))
            {
                PushAnchorElementDown(c, anchor)?;
                let Some(new) = Ancestor(c, original, |n| c.Tag(n, "a") && c.HasLinkHref(n)) else {
                    return Ok(original.clone());
                };
                anchor = new;
            }
            result = Position::BeforeNode(anchor).ToOffsetInAnchor(c);
        }
    }
    if result.IsNull()
        || result
            .AnchorNode()
            .and_then(|n| c.RootEditable(*n))
            .is_none()
    {
        result = original.clone();
    }
    Ok(result)
}
pub fn PositionOutsideTabSpan(
    c: &StructuralCommand,
    p: &Position<u64>,
) -> EditResult<Position<u64>> {
    let Some(node) = p
        .AnchorNode()
        .copied()
        .filter(|n| c.IsTabSpanElementTextNode(*n))
    else {
        return Ok(p.clone());
    };
    match p.AnchorType() {
        PositionAnchorType::BeforeAnchor => {
            return Ok(Position::BeforeNode(node).ToOffsetInAnchor(c))
        }
        PositionAnchorType::AfterAnchor => return Ok(Position::AfterNode(node).ToOffsetInAnchor(c)),
        PositionAnchorType::AfterChildren => return Err(EditingAborted),
        PositionAnchorType::OffsetInAnchor => {}
    }
    let span = c.Parent(&node).ok_or(EditingAborted)?;
    c.UpdateStyleAndLayout();
    let facts = c.NodeFacts(node);
    let offset = p.ComputeOffsetInContainerNode(c);
    if offset <= facts.caret_min {
        return Ok(Position::BeforeNode(span).ToOffsetInAnchor(c));
    }
    if offset >= facts.caret_max {
        return Ok(Position::AfterNode(
            if c.TabSpanCheckSibling() && c.NextSibling(&node).is_some() {
                node
            } else {
                span
            },
        )
        .ToOffsetInAnchor(c));
    }
    c.SplitText(node, offset)?;
    if c.Parent(&span)
        .is_some_and(|p| c.IsElement(p) && c.Editable(p))
    {
        let facts = c.NodeFacts(span);
        let parent = if !facts.has_layout || !facts.inline {
            c.WrapReplacementContentsInDummySpan(span)?
        } else {
            span
        };
        c.SplitElement(parent, node)?;
    }
    Ok(Position::BeforeNode(span).ToOffsetInAnchor(c))
}
pub fn RemovePlaceholderAt(c: &StructuralCommand, p: &Position<u64>) -> EditResult {
    if let Some(node) = p.AnchorNode() {
        if c.NodeFacts(*node).br {
            c.Remove(*node)
        } else {
            c.DeleteText(*node, p.ComputeOffsetInContainerNode(c), 1)
        }
    } else {
        Ok(())
    }
}

// Source composite_edit_command.cc:346-425,510-528,1032-1053,2328-2362.
use super::structural_editing_context::ParentBefore;

pub fn AppendPlaceholder(ctx: &StructuralCommand, parent: u64) -> EditResult {
    let br = ctx.CreateElement("br")?;
    ctx.Append(br, parent)
}
pub fn InsertAfter(
    ctx: &StructuralCommand,
    node: u64,
    reference: u64,
) -> EditResult {
    if let Some(next) = ctx.NextSibling(&reference) {
        ctx.InsertBefore(node, next)
    } else {
        ctx.Append(node, ctx.Parent(&reference).ok_or(EditingAborted)?)
    }
}
pub fn MoveRemainingSiblings(
    ctx: &StructuralCommand,
    mut node: Option<u64>,
    past: Option<u64>,
    parent: u64,
) -> EditResult {
    // composite_edit_command.cc:510-528 collects siblings before synchronous
    // mutation reentry; only those original identities are moved.
    let mut nodes = Vec::new();
    while let Some(current) = node.filter(|current| Some(*current) != past) {
        nodes.push(current);
        node = ctx.NextSibling(&current);
    }
    for node in nodes {
        ctx.Remove(node)?;
        ctx.Append(node, parent)?;
    }
    Ok(())
}
pub fn SplitTreeToNode(
    ctx: &StructuralCommand,
    mut node: u64,
    end: u64,
) -> EditResult<u64> {
    // composite_edit_command.cc:2328-2362. Original nodes remain the right
    // half; do not split ancestors into visually empty left halves.
    if !Contains(ctx, end, node) {
        return Ok(end);
    }
    while let Some(parent) = ctx.Parent(&node).filter(|parent| *parent != end) {
        ctx.UpdateStyleAndLayout();
        if ctx.PreviousSibling(&node).is_some()
            && ctx.MostBackwardCaretPosition(&Position::FirstPositionInNode(parent)) != ctx.MostBackwardCaretPosition(&ParentBefore(ctx, node))
        {
            ctx.SplitElement(parent, node)?;
        }
        node = parent;
    }
    Ok(node)
}
pub fn InsertNodeAt(
    ctx: &StructuralCommand,
    node: u64,
    position: &Position<u64>,
) -> EditResult {
    let container = position.ComputeContainerNode(ctx).ok_or(EditingAborted)?;
    let offset = position.ComputeOffsetInContainerNode(ctx);
    if ctx.IsText(&container) {
        let length = ctx.CharacterDataLength(&container).ok_or(EditingAborted)?;
        if offset == length {
            InsertAfter(ctx, node, container)
        } else {
            if offset != 0 {
                ctx.SplitText(container, offset)?;
            }
            ctx.InsertBefore(node, container)
        }
    } else if let Some(child) = ctx.ChildAt(&container, offset) {
        ctx.InsertBefore(node, child)
    } else {
        ctx.Append(node, container)
    }
}
