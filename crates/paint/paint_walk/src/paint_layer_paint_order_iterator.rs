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
//! FirstChild()/NextSibling() links. PaintLayerPainter(*child) paints each
//! listed PaintLayer over its own FragmentData list (FragmentDataIterator).

use layout::queries::paint_layer::{PaintLayer, PaintLayers};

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

