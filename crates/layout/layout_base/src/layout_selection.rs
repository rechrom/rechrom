//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! Source: core/editing/layout_selection.{h,cc}. This is the derived paint
//! range owner. Canonical raw endpoints stay in editing_state::SelectionState.
#![allow(non_snake_case)]
use crate::{
    editing_state::{DocumentSelection, DocumentSelectionPosition},
    internal::{
        layout_object::{LayoutObject, LayoutObjectFromNode},
        layout_object_builder::LayoutObjectTree,
        layout_text::LayoutText,
        selection_state::SelectionState,
    },
    EditingPosition,
};
use layout_style::style::computed_style_constants::PseudoId;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SelectionPaintRange {
    pub start_node: Option<u64>,
    pub start_offset: Option<u32>,
    pub end_node: Option<u64>,
    pub end_offset: Option<u32>,
}
impl SelectionPaintRange {
    pub fn IsNull(&self) -> bool {
        self.start_node.is_none()
    }
}
/// A live flat-tree range iterator, borrowed only for this commit. Its nodes
/// are never retained as a second selection/document model.
pub struct LayoutSelectionRange<I> {
    pub nodes: I,
    pub start: EditingPosition,
    pub end: EditingPosition,
}

/// Type-erased form of the live flat-tree range iterator, so the boundary-3
/// [`SelectionMutation::CommitLayoutSelection`] value needs no type parameter.
/// It still borrows the original traversal owner for the synchronous commit
/// and clones the traversal cursor exactly where `Commit` does.
pub struct LayoutSelectionNodes<'a> {
    nodes: Box<dyn SelectionNodeIterator<'a> + 'a>,
}
// Kept: Rust dyn-Clone erasure so the boundary-3 selection value can clone the
// live traversal cursor at its current position; not a Blink class.
trait SelectionNodeIterator<'a>: Iterator<Item = u64> {
    fn clone_nodes(&self) -> Box<dyn SelectionNodeIterator<'a> + 'a>;
}
impl<'a, I: Iterator<Item = u64> + Clone + 'a> SelectionNodeIterator<'a> for I {
    fn clone_nodes(&self) -> Box<dyn SelectionNodeIterator<'a> + 'a> {
        Box::new(self.clone())
    }
}
impl<'a> LayoutSelectionNodes<'a> {
    pub fn new<I: Iterator<Item = u64> + Clone + 'a>(nodes: I) -> Self {
        Self {
            nodes: Box::new(nodes),
        }
    }
}
impl Iterator for LayoutSelectionNodes<'_> {
    type Item = u64;
    #[inline]
    fn next(&mut self) -> Option<u64> {
        self.nodes.next()
    }
}
impl Clone for LayoutSelectionNodes<'_> {
    fn clone(&self) -> Self {
        Self {
            nodes: self.nodes.clone_nodes(),
        }
    }
}

/// Wave E: selection. Selection, caret and editing commands carried by
/// `LayoutMutation::Selection`. Each variant runs exactly the engine method of
/// the same name; `ApplyMutation` returns that method's bool result, or
/// `false` for a method without one.
pub enum SelectionMutation<'a> {
    /// Commit the canonical FrameSelection's borrowed flat-tree projection.
    CommitLayoutSelection {
        range: Option<LayoutSelectionRange<LayoutSelectionNodes<'a>>>,
        hidden: bool,
    },
    MarkSelectionEndpointPaintingLayerNeedsRepaint {
        node_id: u64,
    },
    /// CaretDisplayItemClient::UpdateStyleAndLayout previous/current anchors.
    InvalidateBlockCaretText {
        anchors: &'a [u64],
    },
    InvalidateTextOverflowLayoutForNode {
        node_id: u64,
    },
    InvalidateDocumentMarkerPaint {
        id: u64,
    },
    MomentarilyRevealLastTypedCharacterIfSecure {
        node_id: u64,
        offset: usize,
        settings: Option<crate::password_echo::PasswordEchoLayoutSettings>,
        scheduler: &'a dyn crate::password_echo::PasswordEchoTimerScheduler,
    },
}

#[derive(Default)]
pub struct LayoutSelection {
    has_pending_selection: bool,
    paint_range: SelectionPaintRange,
    // Compatibility projection into the existing text Paint ABI. It is
    // published at the same commit as paint_range, never an editable selection.
    document_projection: Option<DocumentSelection>,
}
#[derive(Default)]
pub struct SelectionStyleAndPaintInvalidation {
    pub(crate) paint_objects: Vec<*mut LayoutObject>,
    /// Element::SetNeedsStyleRecalc(kLocalStyleChange), followed by
    /// PseudoStateChanged(kPseudoSelection), for exactly these selected nodes.
    pub selection_pseudo_elements: Vec<u64>,
}
pub(crate) struct SelectionCommit {
    pub committed: bool,
    pub paint_objects: Vec<*mut LayoutObject>,
}
fn ObjectForNode(tree: &LayoutObjectTree, id: u64) -> *mut LayoutObject {
    let Some(object) = tree.GetLayoutObjectForNode(id) else {
        return std::ptr::null_mut();
    };
    // Node::GetLayoutObject (node.h) of the object's node.
    let Some(node) = object.GetNode() else {
        return std::ptr::null_mut();
    };
    LayoutObjectFromNode(node)
}
fn NodeId(object: &LayoutObject) -> Option<u64> {
    object.DOMNodeHandle().map(dom_node::Node::Id)
}
// layout_selection.cc:345-375. The native attachment tree already omits
// display:contents nodes, which this source visitor never visits themselves.
// SelectionState::kContain retains the traversal path to selected leaves.
fn VisitSelectedInclusiveDescendantsOf(
    object: *mut LayoutObject,
    visitor: &mut impl FnMut(*mut LayoutObject),
) {
    let Some(owner) = (unsafe { object.as_ref() }) else {
        return;
    };
    if owner.GetSelectionState() == SelectionState::kNone {
        return;
    }
    let mut child = owner.SlowFirstChild();
    visitor(object);
    while let Some(owner) = unsafe { child.as_ref() } {
        let next = owner.NextSibling();
        VisitSelectedInclusiveDescendantsOf(child, visitor);
        child = next;
    }
}
fn FirstLetterPartFor(object: &LayoutObject) -> *mut LayoutObject {
    if !object.IsText() {
        return std::ptr::null_mut();
    }
    let text = unsafe { &*(object as *const LayoutObject).cast::<LayoutText>() };
    #[cfg(feature = "translation_in_progress")]
    if text.IsTextFragment() {
        return unsafe {
            &*(text as *const LayoutText).cast::<crate::layout_text_fragment::LayoutTextFragment>()
        }
        .GetFirstLetterPart()
        .cast();
    }
    text.GetFirstLetterPart().cast()
}
fn VisitLayoutObjectsOf(object: *mut LayoutObject, visitor: &mut impl FnMut(*mut LayoutObject)) {
    let owner = unsafe { &*object };
    if owner.GetSelectionState() == SelectionState::kContain {
        return;
    }
    let first = FirstLetterPartFor(owner);
    if !first.is_null() {
        visitor(first);
    }
    visitor(object);
}
fn SetShouldInvalidateIfNeeded(object: *mut LayoutObject, changed: &mut Vec<*mut LayoutObject>) {
    changed.push(object);
    let owner = unsafe { &mut *object };
    if owner.ShouldInvalidateSelection() {
        return;
    }
    owner.SetShouldInvalidateSelection();
    if !owner.IsSVG() {
        return;
    }
    let mut parent = owner.Parent();
    while let Some(owner) = unsafe { parent.as_mut() } {
        if owner.IsSVGRoot() {
            return;
        }
        if owner.IsSVGText() {
            if !owner.ShouldInvalidateSelection() {
                owner.SetShouldInvalidateSelection();
                changed.push(parent);
            }
            return;
        }
        parent = owner.Parent();
    }
}
fn InvalidateNode(tree: &LayoutObjectTree, node: u64, changed: &mut Vec<*mut LayoutObject>) {
    let object = ObjectForNode(tree, node);
    if object.is_null() {
        return;
    }
    let first = FirstLetterPartFor(unsafe { &*object });
    if !first.is_null() {
        SetShouldInvalidateIfNeeded(first, changed);
    }
    SetShouldInvalidateIfNeeded(object, changed);
}
fn SetSelectionStateIfNeeded(object: *mut LayoutObject, state: SelectionState) {
    let owner = unsafe { &mut *object };
    if owner.GetSelectionState() == state {
        return;
    }
    owner.SetSelectionState(state);
    let mut parent = owner.Parent();
    while let Some(owner) = unsafe { parent.as_mut() } {
        if owner.GetSelectionState() == SelectionState::kContain {
            return;
        }
        owner.SetSelectionState(SelectionState::kContain);
        parent = owner.Parent();
    }
}
fn TextOffset(object: &LayoutObject, boundary: &EditingPosition, start: bool) -> Option<u32> {
    let node = object.GetNode()?;
    if !node.IsTextNode() {
        return None;
    }
    Some(if boundary.node_id == Some(node.Id()) {
        boundary.offset.min(u32::MAX as usize) as u32
    } else if start {
        0
    } else {
        // Text::length (character_data.h): UTF-16 code units.
        node.DataUTF16().len() as u32
    })
}
fn PaintOffset(object: &LayoutObject, offset: Option<u32>, start: bool) -> Option<u32> {
    if !object.IsText() {
        return None;
    }
    if !object.IsInLayoutNGInlineFormattingContext() {
        return offset;
    }
    #[cfg(feature = "translation_in_progress")]
    {
        let text = unsafe { &*(object as *const LayoutObject).cast::<LayoutText>() };
        let node = object.GetNode()?;
        let position = if node.IsTextNode() {
            EditingPosition::new(node.Id(), offset? as usize)
        } else {
            EditingPosition::WithAnchor(
                node.Id(),
                0,
                if start {
                    crate::EditingPositionAnchorType::BeforeAnchor
                } else {
                    crate::EditingPositionAnchorType::AfterAnchor
                },
            )
        };
        let mapping = unsafe { text.GetOffsetMapping().as_ref() }?;
        return mapping.GetTextContentOffsetForNode(node, &position);
    }
    #[cfg(not(feature = "translation_in_progress"))]
    {
        let _ = start;
        offset
    }
}
/// Source LayoutSelectionStatus (inline text-content offsets, not DOM offsets).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InlineSelectionStatus {
    pub start: u32,
    pub end: u32,
    pub select_soft_line_break: bool,
}
impl LayoutSelection {
    pub fn SetHasPendingSelection(&mut self) {
        self.has_pending_selection = true;
    }
    pub fn HasPendingSelection(&self) -> bool {
        self.has_pending_selection
    }
    /// LayoutSelection::ComputeSelectionStatus(LayoutText), source cc:542-655.
    /// This range is local to the exact LayoutText, including first-letter parts.
    pub fn TextSelectionRange(&self, text: &LayoutText) -> std::ops::Range<u32> {
        use crate::internal::layout_pass_scope::LayoutObjectFactoryScope;
        let fragment = if text.IsTextFragment() {
            let factories = LayoutObjectFactoryScope::Objects();
            let read = unsafe { factories.as_ref() }
                .and_then(|f| f.text_fragment_selection_facts)
                .expect("source inline text-fragment selection facts installed");
            Some(read(text))
        } else {
            None
        };
        let state = fragment.map_or_else(|| text.GetSelectionState(), |f| f.state);
        if state == SelectionState::kNone {
            return 0..0;
        }
        let node_length = fragment.and_then(|f| f.node_length).or_else(|| {
            let node = text.GetNode()?;
            node.IsTextNode().then(|| node.DataUTF16().len() as u32)
        });
        let Some(length) = node_length else {
            return if text.IsBR() && state == SelectionState::kEnd {
                0..0
            } else {
                0..text.TransformedTextLength()
            };
        };
        let range = self.PaintRange();
        // FixSelectionPaintRangeNullOpt is stable in the fixed source manifest.
        let selected = match state {
            SelectionState::kInside => 0..length,
            SelectionState::kStart => {
                let Some(start) = range.start_offset else {
                    return 0..0;
                };
                start..length
            }
            SelectionState::kEnd => {
                let Some(end) = range.end_offset else {
                    return 0..0;
                };
                0..end
            }
            SelectionState::kStartAndEnd => {
                let (Some(start), Some(end)) = (range.start_offset, range.end_offset) else {
                    return 0..0;
                };
                start..end
            }
            _ => unreachable!("source selected text has endpoint/interior selection state"),
        };
        if let Some(fragment) = fragment {
            let clamp = |offset: u32| offset.saturating_sub(fragment.start).min(fragment.length);
            clamp(selected.start)..clamp(selected.end)
        } else {
            selected
        }
    }
    /// layout_selection.cc:699-761. The resident InlineCursor supplies only
    /// its current text span and soft-line-break flag; all selection edges and
    /// first-letter state are read from this original paint-range owner.
    pub fn ComputeInlineSelectionStatus(
        &self,
        text: &LayoutText,
        start: u32,
        end: u32,
        before_soft_line_break: bool,
    ) -> InlineSelectionStatus {
        use crate::internal::layout_pass_scope::LayoutObjectFactoryScope;
        let state = if text.IsTextFragment() {
            let factories = LayoutObjectFactoryScope::Objects();
            let facts = unsafe { factories.as_ref() }
                .and_then(|f| f.text_fragment_selection_facts)
                .expect("source first-letter selection facts");
            facts(text).state
        } else {
            text.GetSelectionState()
        };
        let clamp = |offset: u32| offset.max(start).min(end);
        match state {
            SelectionState::kStart => {
                let Some(edge) = self.paint_range.start_offset else {
                    return InlineSelectionStatus::default();
                };
                InlineSelectionStatus {
                    start: clamp(edge),
                    end,
                    select_soft_line_break: edge <= end && before_soft_line_break,
                }
            }
            SelectionState::kEnd => {
                let Some(edge) = self.paint_range.end_offset else {
                    return InlineSelectionStatus::default();
                };
                InlineSelectionStatus {
                    start,
                    end: clamp(edge),
                    select_soft_line_break: end < edge && before_soft_line_break,
                }
            }
            SelectionState::kStartAndEnd => {
                let (Some(a), Some(b)) =
                    (self.paint_range.start_offset, self.paint_range.end_offset)
                else {
                    return InlineSelectionStatus::default();
                };
                InlineSelectionStatus {
                    start: clamp(a),
                    end: clamp(b),
                    select_soft_line_break: a <= end && end < b && before_soft_line_break,
                }
            }
            SelectionState::kInside => InlineSelectionStatus {
                start,
                end,
                select_soft_line_break: before_soft_line_break,
            },
            _ => InlineSelectionStatus::default(),
        }
    }
    /// Source layout_selection.cc:983-1024. The caller performs source Commit
    /// first; this traversal follows existing selected/contain bits only.
    pub fn AbsoluteSelectionBounds(&self, tree: &LayoutObjectTree) -> gfx::Rect {
        if self.paint_range.IsNull() {
            return gfx::Rect::default();
        }
        let mut selected = foundation::PhysicalRect::default();
        VisitSelectedInclusiveDescendantsOf(tree.Root() as *const _ as *mut _, &mut |object| {
            VisitLayoutObjectsOf(object, &mut |object| {
                let object = unsafe { &*object };
                if object.IsRooted() && object.CanUpdateSelectionOnRootLineBoxes() {
                    selected.Unite(&object.AbsoluteSelectionRect());
                }
            });
        });
        foundation::ToPixelSnappedRect(selected)
    }
    pub fn PaintRange(&self) -> SelectionPaintRange {
        self.paint_range
    }
    pub fn DocumentProjection(&self) -> Option<DocumentSelection> {
        self.document_projection
    }
    // layout_selection.cc:954-977. Reset old states, calculate/set the new
    // range, compare invalidation candidates, and only then publish paint_range.
    pub(crate) fn Commit<I: Iterator<Item = u64> + Clone>(
        &mut self,
        tree: &mut LayoutObjectTree,
        range: Option<LayoutSelectionRange<I>>,
        hidden: bool,
    ) -> SelectionCommit {
        if !self.has_pending_selection {
            return SelectionCommit {
                committed: false,
                paint_objects: Vec::new(),
            };
        }
        self.has_pending_selection = false;
        let mut paint_objects = Vec::new();
        let old_range = self.paint_range;
        let mut old = HashMap::new();
        VisitSelectedInclusiveDescendantsOf(tree.RootMut(), &mut |object| {
            let owner = unsafe { &mut *object };
            let state = owner.GetSelectionState();
            owner.SetSelectionState(SelectionState::kNone);
            if state != SelectionState::kContain {
                if let Some(node) = NodeId(owner) {
                    old.insert(node, state);
                }
            }
        });
        let mut new_range = SelectionPaintRange::default();
        let mut selected = HashSet::new();
        if let Some(range) = range.filter(|_| !hidden) {
            let mut start = None;
            let mut end = None;
            for node in range.nodes.clone() {
                let object = ObjectForNode(tree, node);
                if object.is_null() || !unsafe { &*object }.CanBeSelectionLeaf() {
                    continue;
                }
                if start.is_none() {
                    start = Some(node);
                    end = Some(node);
                    continue;
                }
                if end != start {
                    let node = end.unwrap();
                    SetSelectionStateIfNeeded(ObjectForNode(tree, node), SelectionState::kInside);
                    selected.insert(node);
                }
                end = Some(node);
            }
            if let (Some(start), Some(end)) = (start, end) {
                let mut paint_start = None;
                let mut paint_end = None;
                // layout_selection.cc:834-882, preserving the separate pass
                // that skips LayoutText owners without FragmentItems.
                for node in range.nodes {
                    let object = ObjectForNode(tree, node);
                    if object.is_null() || !unsafe { &*object }.CanBeSelectionLeaf() {
                        continue;
                    }
                    if unsafe { &*object }.IsText()
                        && unsafe { &*object.cast::<LayoutText>() }.FirstInlineFragmentItemIndex()
                            == 0
                    {
                        continue;
                    }
                    if paint_start.is_none() {
                        paint_start = Some(node);
                        paint_end = Some(node);
                        continue;
                    }
                    if paint_end != paint_start {
                        unsafe { &mut *ObjectForNode(tree, paint_end.unwrap()) }
                            .SetSelectionStateForPaint(SelectionState::kInside);
                    }
                    paint_end = Some(node);
                }
                if let (Some(ps), Some(pe)) = (paint_start, paint_end) {
                    unsafe { &mut *ObjectForNode(tree, ps) }.SetSelectionStateForPaint(
                        if ps == pe {
                            SelectionState::kStartAndEnd
                        } else {
                            SelectionState::kStart
                        },
                    );
                    if ps != pe {
                        unsafe { &mut *ObjectForNode(tree, pe) }
                            .SetSelectionStateForPaint(SelectionState::kEnd);
                    }
                }
                SetSelectionStateIfNeeded(
                    ObjectForNode(tree, start),
                    if start == end {
                        SelectionState::kStartAndEnd
                    } else {
                        SelectionState::kStart
                    },
                );
                selected.insert(start);
                if start != end {
                    SetSelectionStateIfNeeded(ObjectForNode(tree, end), SelectionState::kEnd);
                    selected.insert(end);
                }
                let start_object = unsafe { &*ObjectForNode(tree, start) };
                let end_object = unsafe { &*ObjectForNode(tree, end) };
                new_range = SelectionPaintRange {
                    start_node: Some(start),
                    start_offset: PaintOffset(
                        start_object,
                        TextOffset(start_object, &range.start, true),
                        true,
                    ),
                    end_node: Some(end),
                    end_offset: PaintOffset(
                        end_object,
                        TextOffset(end_object, &range.end, false),
                        false,
                    ),
                };
            }
        }
        // layout_selection.cc:289-334. State changes and moving text edges
        // invalidate exactly their source display-item clients.
        for node in selected {
            if !old.contains_key(&node) {
                InvalidateNode(tree, node, &mut paint_objects);
            }
        }
        for (node, old_state) in old {
            let object = ObjectForNode(tree, node);
            if !object.is_null() && unsafe { &*object }.GetSelectionState() != old_state {
                InvalidateNode(tree, node, &mut paint_objects);
            }
        }
        for (node, old_node, offset, old_offset) in [
            (
                new_range.start_node,
                old_range.start_node,
                new_range.start_offset,
                old_range.start_offset,
            ),
            (
                new_range.end_node,
                old_range.end_node,
                new_range.end_offset,
                old_range.end_offset,
            ),
        ] {
            if node.is_some() && node == old_node && offset != old_offset {
                let node = node.unwrap();
                let object = ObjectForNode(tree, node);
                if !object.is_null()
                    && unsafe { &*object }
                        .GetNode()
                        .is_some_and(|node| node.IsTextNode())
                {
                    InvalidateNode(tree, node, &mut paint_objects);
                }
            }
        }
        // The text Paint ABI's projection of the committed paint range: the
        // same endpoint objects and inline text-content offsets as
        // `new_range` (layout_selection.cc ComputeSelectionStatus reads them),
        // keyed by the endpoint objects' resident tree order.
        let endpoint = |node: Option<u64>, offset: Option<u32>, start: bool| {
            let node = node?;
            let object = unsafe { ObjectForNode(tree, node).as_ref() }?;
            Some(DocumentSelectionPosition {
                tree_order: object.LogicalTreeOrder(),
                node_id: node,
                // A non-text endpoint selects from its start / to its end.
                offset: offset.unwrap_or(if start { 0 } else { u32::MAX }),
            })
        };
        self.document_projection = endpoint(new_range.start_node, new_range.start_offset, true)
            .zip(endpoint(new_range.end_node, new_range.end_offset, false))
            .map(|(anchor, focus)| DocumentSelection { anchor, focus });
        self.paint_range = new_range;
        SelectionCommit {
            committed: true,
            paint_objects,
        }
    }
    // layout_selection.cc:1026-1063. This does not Commit(): focus invalidates
    // the currently committed selected subtree and its ::selection styles.
    pub fn InvalidateStyleAndPaintForSelection(
        &self,
        tree: &mut LayoutObjectTree,
    ) -> SelectionStyleAndPaintInvalidation {
        let mut effect = SelectionStyleAndPaintInvalidation::default();
        if self.paint_range.IsNull() {
            return effect;
        }
        VisitSelectedInclusiveDescendantsOf(tree.RootMut(), &mut |object| {
            let owner = unsafe { &*object };
            if let Some(node) = owner.GetNode() {
                if node.IsElementNode()
                    && owner
                        .StyleRef()
                        .HasPseudoElementStyle(PseudoId::kPseudoIdSelection)
                {
                    effect.selection_pseudo_elements.push(node.Id());
                }
            }
            VisitLayoutObjectsOf(object, &mut |object| {
                unsafe { &mut *object }.SetShouldInvalidateSelection();
                effect.paint_objects.push(object);
            });
        });
        effect
    }
    pub fn ContextDestroyed(&mut self) {
        self.has_pending_selection = false;
        self.paint_range = Default::default();
        self.document_projection = None;
    }
}

use layout_geometry::geometry::physical_rect::PhysicalRectExt;
