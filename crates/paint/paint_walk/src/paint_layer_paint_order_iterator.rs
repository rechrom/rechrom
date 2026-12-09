#![allow(non_snake_case, non_upper_case_globals)]

//! PaintLayerPaintOrderIterator over Layout's PaintLayer and its
//! PaintLayerStackingNode, as PaintLayerPainter::PaintChildren reads them.
//!
//! Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
//! Source: third_party/blink/renderer/core/paint/paint_layer_paint_order_iterator.h:29-89
//! Source: third_party/blink/renderer/core/paint/paint_layer_paint_order_iterator.cc:39-80
//!
//! The z-order lists are the translated stacking node's, rebuilt by Layout's
//! PaintLayer::UpdateDescendantDependentFlags before PrePaint
//! (paint_layer.cc:864-882); normal-flow children are the PaintLayer's own
//! FirstChild()/NextSibling() links. Each listed PaintLayer is mapped to its
//! fragment occurrence(s) below the painting layer through
//! `LayerOccurrences`.

use layout::values::Position;
use foundation::TrustedIdentityHashMap;
use layout::result::FragmentPaintData;
use layout::queries::paint_layer::{PaintLayer, PaintLayers};
use paint_painter_base::paint_object::{PaintObject, PaintWalkContext, ResolvedFragment};

// Source: paint_layer_paint_order_iterator.h:29-37 (PaintLayerIteration).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PaintLayerIteration(u32);

impl PaintLayerIteration {
    pub(crate) const kNegativeZOrderChildren: Self = Self(1);
    pub(crate) const kNormalFlowChildren: Self = Self(1 << 1);
    pub(crate) const kPositiveZOrderChildren: Self = Self(1 << 2);
    pub(crate) const kNormalFlowAndPositiveZOrderChildren: Self = Self((1 << 1) | (1 << 2));
    pub(crate) const kAllChildren: Self = Self(1 | (1 << 1) | (1 << 2));
}

// Source: paint_layer_paint_order_iterator.h:48-89. No Clone/Copy, matching
// the deleted source copy operations. The debug-only
// PaintLayerListMutationDetector (paint_layer.h:877-894) is folded in: it
// saves the root's mutation-allowed state for the iterator's lifetime.
//
// Rechrom's PaintLayer derives FirstChild() from the LayoutObject subtree
// instead of a stored link, so the normal-flow cursor is seeded when the
// normal-flow pass starts (None) rather than at construction; the visited
// sequence is the source's.
pub(crate) struct PaintLayerPaintOrderIterator<'a> {
    root_: &'a PaintLayer,
    remaining_children_: u32,
    index_: usize,
    current_normal_flow_child_: Option<*mut PaintLayer>,
    #[cfg(debug_assertions)]
    previous_mutation_allowed_state_: bool,
}

impl<'a> PaintLayerPaintOrderIterator<'a> {
    // Source: paint_layer_paint_order_iterator.h:55-69.
    pub(crate) fn new(root: &'a PaintLayer, which_children: PaintLayerIteration) -> Self {
        Self {
            root_: root,
            remaining_children_: which_children.0,
            index_: 0,
            current_normal_flow_child_: None,
            #[cfg(debug_assertions)]
            previous_mutation_allowed_state_: root.SetLayerListMutationAllowed(false),
        }
    }

    // Source: paint_layer_paint_order_iterator.h:73-79.
    pub(crate) fn LayersPaintingOverlayOverflowControlsAfter(
        &self,
        layer: &PaintLayer,
    ) -> Option<&'a PaintLayers> {
        self.root_
            .StackingNode()?
            .LayersPaintingOverlayOverflowControlsAfter(layer as *const PaintLayer)
    }

    // Source: paint_layer_paint_order_iterator.cc:39-80.
    pub(crate) fn Next(&mut self) -> Option<&'a PaintLayer> {
        if self.remaining_children_ & PaintLayerIteration::kNegativeZOrderChildren.0 != 0 {
            if let Some(node) = self.root_.StackingNode() {
                let list = node.NegZOrderList();
                if self.index_ < list.len() {
                    let layer = list[self.index_].Get();
                    self.index_ += 1;
                    // The stacking node's Members name live PaintLayers of
                    // this tree; the lifecycle keeps them through Paint.
                    return Some(unsafe { &*layer });
                }
            }
            self.index_ = 0;
            self.remaining_children_ &= !PaintLayerIteration::kNegativeZOrderChildren.0;
        }

        if self.remaining_children_ & PaintLayerIteration::kNormalFlowChildren.0 != 0 {
            let root = self.root_;
            let mut current = *self
                .current_normal_flow_child_
                .get_or_insert_with(|| root.FirstChild());
            // PaintLayer links name live layers of this LayoutObject tree.
            while let Some(child) = unsafe { current.as_ref() } {
                current = child.NextSibling();
                self.current_normal_flow_child_ = Some(current);
                if child.GetLayoutObject().IsStacked() {
                    continue;
                }
                return Some(child);
            }
            // We reset the iterator in case we reuse it.
            self.current_normal_flow_child_ = None;
            self.remaining_children_ &= !PaintLayerIteration::kNormalFlowChildren.0;
        }

        if self.remaining_children_ & PaintLayerIteration::kPositiveZOrderChildren.0 != 0 {
            if let Some(node) = self.root_.StackingNode() {
                let list = node.PosZOrderList();
                if self.index_ < list.len() {
                    let layer = list[self.index_].Get();
                    self.index_ += 1;
                    return Some(unsafe { &*layer });
                }
            }
            self.index_ = 0;
            self.remaining_children_ &= !PaintLayerIteration::kPositiveZOrderChildren.0;
        }

        None
    }
}

#[cfg(debug_assertions)]
impl Drop for PaintLayerPaintOrderIterator<'_> {
    fn drop(&mut self) {
        self.root_
            .SetLayerListMutationAllowed(self.previous_mutation_allowed_state_);
    }
}


const kNoOccurrence: u32 = u32::MAX;

// ---------------------------------------------------------------------------
// The paint walk's layer occurrences, read from the fragment cursor.
// ---------------------------------------------------------------------------

struct CursorOccurrence<'a> {
    cursor: ResolvedFragment<'a>,
    next: u32,
}

/// One recorded fragment occurrence of an out-of-flow child's logical
/// parent: its node id and cursor.
struct LogicalParentOccurrence<'a> {
    node_id: u64,
    cursor: ResolvedFragment<'a>,
}

/// Whether `object` stops the layer collection as a stacking context
/// (PaintLayerStackingNode::CollectLayers does not enter one,
/// paint_layer_stacking_node.cc:328-401): the classification
/// ClassifyFragmentPaintLayer gives a painting layer, a frame's LayoutView,
/// and a masked object (CSS masks isolate a stacking context).
pub(crate) fn IsStackingContextObject(object: PaintObject<'_, '_>) -> bool {
    let Some(fragment) = object.Fragment() else {
        return false;
    };
    object.is_paint_layer()
        && (fragment.paint.IsLayoutView()
            || fragment.paint.PaintLayerIsStackingContext()
            || object.applies_mask())
}

/// An out-of-flow positioned object's logical parent node id
/// (LayoutObject::Parent() up to the first object with a Node).
fn OutOfFlowLogicalParentId(fragment: &FragmentPaintData) -> Option<u64> {
    if !fragment.paint.HasSource() {
        return None;
    }
    let position = fragment.paint.Position();
    if position != Position::kAbsolute && position != Position::kFixed {
        return None;
    }
    fragment.paint.LogicalParentNodeId()
}

/// The out-of-flow PaintLayers in `layer`'s PaintLayer subtree, not entering
/// stacking contexts: the layers whose logical paint parent may be below
/// `layer` while their physical fragment is not.
fn CollectOutOfFlowLayers<'a>(layer: &'a PaintLayer, out: &mut Vec<&'a PaintLayer>) {
    let mut child = layer.FirstChild();
    // PaintLayer links name live layers of this LayoutObject tree.
    while let Some(current) = unsafe { child.as_ref() } {
        let object = current.GetLayoutObject();
        if object.IsOutOfFlowPositioned() {
            out.push(current);
        }
        if !object.IsStackingContext() {
            CollectOutOfFlowLayers(current, out);
        }
        child = current.NextSibling();
    }
}

/// PaintLayer -> fragment occurrences below one painting layer occurrence.
///
/// PaintLayerPainter(*child) paints each FragmentData of the child's
/// LayoutObject (paint_layer_painter.cc:752-786, FragmentDataIterator) in
/// its own LocalBorderBoxProperties; no property scope between the painting
/// layer and the child is re-entered, so an occurrence is only its cursor.
///
/// Built once per painted layer by one walk of the fragment subtree its
/// iterator can name (direct child layers; for a layer owning a
/// PaintLayerStackingNode, every layer up to nested stacking contexts, the
/// domain of PaintLayerStackingNode::CollectLayers), plus the out-of-flow
/// layers of a stacking context's logical subtree whose fragments lie
/// outside its fragment subtree (their containing block is above it). A
/// fragmented PaintLayer keeps all its occurrences in fragment order.
///
/// Not yet Chromium's FragmentDataIterator over the child's FragmentData
/// (`PaintFragmentCursor::FragmentsForLayoutObject`) even for an
/// unfragmented painting layer: S7.0's shadow check (S7ShadowCheck) found
/// three classes of set mismatch, and only the first is equivalent. (1) A
/// non-self-painting child layer has no occurrence here (its fragment is not
/// `is_paint_layer`), so PaintLayerWithoutOccurrence paints its children.
/// (2) An atomic inline child layer (a positioned inline-block or replaced
/// element) is reached here as its FragmentItem cursor, but
/// FragmentsForLayoutObject names its PhysicalBoxFragment, a different
/// owner with a different FragmentPaintData sidecar than the one PrePaint
/// walked. (3) An out-of-flow layer whose logical parent is not uniquely
/// resolvable below the painting layer (for example an inline) gets no
/// occurrence here and is not painted, while Chromium paints it. (2) needs
/// FragmentsForLayoutObject to yield the inline-item owner and (3) changes
/// pixels toward Chromium, so the switch is left to S7.E.
pub(crate) struct LayerOccurrences<'a> {
    /// Every fragment is resolved once, when the collection walk reaches it;
    /// the painters of the listed layers reuse that resolution.
    occurrences: Vec<CursorOccurrence<'a>>,
    layers: TrustedIdentityHashMap<*const PaintLayer, (u32, u32)>,
}

impl<'a> LayerOccurrences<'a> {
    /// `through_layers`: also descend through non-stacking-context layers
    /// (only a layer owning a stacking node lists such descendants), and
    /// resolve the out-of-flow layers of its logical subtree.
    pub(crate) fn Collect(
        root: ResolvedFragment<'a>,
        root_layer: &'a PaintLayer,
        through_layers: bool,
    ) -> Self {
        let mut trace = browser_tracing::span("paint_walk", "PaintWalk.CollectLayerOccurrences");
        // Out-of-flow layers are stacked: only a stacking context's z-order
        // lists name them, so a layer without a stacking node never asks.
        let mut out_of_flow = Vec::new();
        if through_layers {
            CollectOutOfFlowLayers(root_layer, &mut out_of_flow);
        }
        let wanted: Vec<u64> = out_of_flow
            .iter()
            .filter_map(|&layer| {
                root.cursor
                    .ForLayoutObject(layer.GetLayoutObject())
                    .and_then(|cursor| OutOfFlowLogicalParentId(cursor.PaintData()))
            })
            .collect();
        let mut occurrences = Self {
            occurrences: Vec::new(),
            layers: TrustedIdentityHashMap::default(),
        };
        let mut logical_parents = Vec::new();
        occurrences.Visit(root, through_layers, &wanted, &mut logical_parents);
        if !wanted.is_empty() {
            occurrences.CollectOutOfFlowOutside(root, &out_of_flow, &logical_parents);
        }
        trace.set("occurrences", occurrences.occurrences.len() as f64);
        occurrences
    }

    fn Visit(
        &mut self,
        parent: ResolvedFragment<'a>,
        through_layers: bool,
        wanted: &[u64],
        logical_parents: &mut Vec<LogicalParentOccurrence<'a>>,
    ) {
        for child in parent.cursor.Children() {
            let child = ResolvedFragment::new(child);
            let fragment = child.fragment;
            if !wanted.is_empty()
                && fragment.paint.HasSource()
                && fragment.ViewEstablishesPaintState()
                && wanted.contains(&fragment.ViewNodeId())
            {
                logical_parents.push(LogicalParentOccurrence {
                    node_id: fragment.ViewNodeId(),
                    cursor: child,
                });
            }
            let object = child.Object(PaintWalkContext::default());
            if object.is_paint_layer() {
                if let Some(layer) = child.cursor.OwnPaintLayer() {
                    self.Push(layer, child);
                }
                if !through_layers || IsStackingContextObject(object) {
                    continue;
                }
            }
            self.Visit(child, through_layers, wanted, logical_parents);
        }
    }

    fn Push(&mut self, layer: &PaintLayer, cursor: ResolvedFragment<'a>) {
        let index = self.occurrences.len() as u32;
        self.occurrences.push(CursorOccurrence {
            cursor,
            next: kNoOccurrence,
        });
        match self.layers.entry(layer as *const PaintLayer) {
            std::collections::hash_map::Entry::Occupied(mut entry) => {
                let tail = entry.get().1;
                self.occurrences[tail as usize].next = index;
                entry.get_mut().1 = index;
            }
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert((index, index));
            }
        }
    }

    /// Whether the logical parent `node_id` has exactly one recorded
    /// occurrence other than `child` itself (ResolveLogicalParentOccurrence's
    /// unique occurrence establishing paint state).
    fn HasUniqueLogicalParent(
        logical_parents: &[LogicalParentOccurrence<'a>],
        node_id: u64,
        child: ResolvedFragment<'_>,
    ) -> bool {
        let mut matches = logical_parents
            .iter()
            .filter(|candidate| candidate.node_id == node_id && !candidate.cursor.IsSameFragment(child));
        matches.next().is_some() && matches.next().is_none()
    }

    /// Source: pre_paint_tree_walk.rs DetachLogicallyReparentedOutOfFlowNodes
    /// / ResolveLogicalParentOccurrence: the out-of-flow layers of the
    /// logical subtree whose fragments lie outside the painting layer's
    /// fragment subtree, listed when their logical parent is the painting
    /// layer or resolves to one occurrence below it.
    fn CollectOutOfFlowOutside(
        &mut self,
        root: ResolvedFragment<'a>,
        out_of_flow: &[&'a PaintLayer],
        logical_parents: &[LogicalParentOccurrence<'a>],
    ) {
        let root_fragment = root.fragment;
        let root_is_logical_parent = |node_id: u64| {
            root_fragment.ViewNodeId() == node_id
                && root_fragment.paint.HasSource()
                && root_fragment.ViewEstablishesPaintState()
        };
        for &layer in out_of_flow {
            if self.layers.contains_key(&(layer as *const PaintLayer)) {
                continue;
            }
            for cursor in root.cursor.FragmentsForLayoutObject(layer.GetLayoutObject()) {
                let cursor = ResolvedFragment::new(cursor);
                if !cursor.Object(PaintWalkContext::default()).is_paint_layer() {
                    continue;
                }
                let Some(node_id) = OutOfFlowLogicalParentId(cursor.fragment) else {
                    continue;
                };
                if !root_is_logical_parent(node_id)
                    && !Self::HasUniqueLogicalParent(logical_parents, node_id, cursor)
                {
                    continue;
                }
                self.Push(layer, cursor);
            }
        }
    }

    /// S7.0 evidence (S7 design 2.7, section 4 counter 5): whether
    /// `Occurrences(layer)` equals `root.FragmentsForLayoutObject(layer's
    /// object)` (Chromium's FragmentDataIterator) in set and order. The
    /// caller runs it only for an unfragmented painting layer and only while
    /// RECHROM_TRACE_S7_EVIDENCE is set; it reads and records nothing else.
    pub(crate) fn S7ShadowCheck<'b>(
        &self,
        root: layout::result::PaintFragmentCursor<'b>,
        layer: &'b PaintLayer,
    ) {
        let occurrences: Vec<*const FragmentPaintData> = self
            .Occurrences(layer)
            .map(|occurrence| occurrence.fragment as *const FragmentPaintData)
            .collect();
        let fragments: Vec<*const FragmentPaintData> = root
            .FragmentsForLayoutObject(layer.GetLayoutObject())
            .map(|cursor| {
                cursor
                    .PaintDataOption()
                    .map_or(std::ptr::null(), |data| data as *const FragmentPaintData)
            })
            .collect();
        if occurrences == fragments {
            paint_artifact::s7_evidence::NoteOccurrenceShadowCheck(false, false);
            return;
        }
        let mut occurrence_set = occurrences;
        let mut fragment_set = fragments;
        occurrence_set.sort_unstable();
        fragment_set.sort_unstable();
        let set_mismatch = occurrence_set != fragment_set;
        paint_artifact::s7_evidence::NoteOccurrenceShadowCheck(set_mismatch, !set_mismatch);
    }

    /// The occurrences of `layer`, in fragment order.
    pub(crate) fn Occurrences<'s>(
        &'s self,
        layer: &PaintLayer,
    ) -> impl Iterator<Item = ResolvedFragment<'a>> + 's {
        let mut index = self
            .layers
            .get(&(layer as *const PaintLayer))
            .map_or(kNoOccurrence, |&(head, _)| head);
        std::iter::from_fn(move || {
            if index == kNoOccurrence {
                return None;
            }
            let occurrence = &self.occurrences[index as usize];
            index = occurrence.next;
            Some(occurrence.cursor)
        })
    }
}
