//! Paint invalidation context propagation during PrePaint.
//!
//! Source: Chromium revision 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! `third_party/blink/renderer/core/paint/paint_invalidator.{h,cc}`.

use crate::{
    BoxPaintInvalidator, IBoxInvalidationEngine, ICellInvalidationEngine,
    IObjectInvalidationEngine, ObjectPaintInvalidator, PaintInvalidationInput,
    PaintInvalidatorContext, TableCellPaintInvalidator,
};
use foundation::{IsFullPaintInvalidationReason, PaintInvalidationReason};
use layout::object::LayoutObject;
use layout::result::{FragmentKind, FragmentPaintData, PrePaintSourceObject};
use std::collections::HashSet;

// Kept: Blink PaintInvalidator, selected independently of property construction.
pub trait IPaintInvalidator {
    fn ResetForDocument(&mut self);
    fn BeginPass(&mut self, root: &FragmentPaintData);
    /// Also queried on a scratch context when probing a clean visit.
    fn UpdateContext(
        &self,
        fragment: &FragmentPaintData,
        context: &mut PaintInvalidatorContext,
    ) -> bool;
    fn GeometryMatchesPrevious(&self, fragment: &FragmentPaintData) -> bool;
    /// Return true to propagate a cell geometry change up the table.
    fn InvalidatePaint(
        &mut self,
        fragment: &mut FragmentPaintData,
        input: PaintInvalidationInput<'_>,
    ) -> bool;
    fn InvalidateAncestorAndPropagate(&mut self, container: &mut FragmentPaintData) -> bool;
    fn FinishPass(&mut self);
    fn PendingDelayedPaintInvalidations(&self) -> &HashSet<u64>;
}

impl IPaintInvalidator for PaintInvalidator {
    fn ResetForDocument(&mut self) {
        self.ClearPendingInvalidations();
        self.object.ResetForDocument();
        self.boxes.ResetForDocument();
        self.cells.ResetForDocument();
    }

    fn BeginPass(&mut self, root: &FragmentPaintData) {
        self.ClearPendingInvalidations();
        self.boxes.BeginPass(root);
    }

    fn UpdateContext(
        &self,
        fragment: &FragmentPaintData,
        context: &mut PaintInvalidatorContext,
    ) -> bool {
        PaintInvalidatorContext::UpdateContext(fragment, context)
    }

    fn GeometryMatchesPrevious(&self, fragment: &FragmentPaintData) -> bool {
        self.boxes.GeometryMatchesPrevious(fragment)
    }

    fn InvalidatePaint(
        &mut self,
        fragment: &mut FragmentPaintData,
        input: PaintInvalidationInput<'_>,
    ) -> bool {
        // table_cell_paint_invalidator.cc:36-69. Capture the change before
        // saving the geometry that the next walk will compare against.
        let cell_changed = fragment
            .GetLayoutObject()
            .is_some_and(LayoutObject::IsTableCell)
            && self
                .cells
                .GeometryChanged(fragment, input.old_paint_offset, input.new_paint_offset);
        let is_box = fragment.ViewKind() == FragmentKind::kBox;
        let background = is_box.then(|| self.boxes.Background(fragment, &input));
        let mut reason = self.object.ComputeReason(fragment, &input);
        // object_paint_invalidator.cc:49-53 reads the previous visibility.
        fragment.paint.UpdateSourcePreviousVisibilityVisible();
        if let Some(background) = background {
            reason = self
                .boxes
                .InvalidateBox(fragment, &input, reason, background);
        }
        self.object.Invalidate(fragment, reason);
        // box_paint_invalidator.cc:416-427. Save only after all consumers
        // have finished reading the previous geometry.
        if is_box {
            fragment.paint.SaveSourcePreviousBoxGeometries();
        }
        self.TrackPendingDelayedPaintInvalidation(fragment);
        cell_changed
    }

    fn InvalidateAncestorAndPropagate(&mut self, container: &mut FragmentPaintData) -> bool {
        let update = self.cells.AncestorUpdate(container);
        if update.invalidate {
            container.paint.SetPaintingLayerNeedsRepaint();
            self.object
                .InvalidateClient(container, PaintInvalidationReason::kLayout);
        }
        update.propagate
    }

    fn FinishPass(&mut self) {
        self.boxes.FinishPass();
        self.ProcessPendingDelayedPaintInvalidations();
    }

    fn PendingDelayedPaintInvalidations(&self) -> &HashSet<u64> {
        &self.pending_delayed_paint_invalidations
    }
}

/// Source: paint_invalidator.h:82-110.
pub struct PaintInvalidator {
    object: Box<dyn IObjectInvalidationEngine>,
    boxes: Box<dyn IBoxInvalidationEngine>,
    cells: Box<dyn ICellInvalidationEngine>,
    /// Client identities of `pending_delayed_paint_invalidations_`; they
    /// de-duplicate the fragments of one object.
    pending_delayed_paint_invalidations: HashSet<u64>,
    /// The source LayoutObjects of those clients, re-armed after the walk.
    pending_delayed_sources: Vec<PrePaintSourceObject>,
}

impl Default for PaintInvalidator {
    fn default() -> Self {
        Self::new(
            Box::new(ObjectPaintInvalidator),
            Box::new(BoxPaintInvalidator::default()),
            Box::new(TableCellPaintInvalidator),
        )
    }
}

impl PaintInvalidator {
    pub fn new(
        object: Box<dyn IObjectInvalidationEngine>,
        boxes: Box<dyn IBoxInvalidationEngine>,
        cells: Box<dyn ICellInvalidationEngine>,
    ) -> Self {
        Self {
            object,
            boxes,
            cells,
            pending_delayed_paint_invalidations: HashSet::new(),
            pending_delayed_sources: Vec::new(),
        }
    }
    fn ClearPendingInvalidations(&mut self) {
        self.pending_delayed_paint_invalidations.clear();
        self.pending_delayed_sources.clear();
    }
    /// Source: `paint_invalidator.cc:270-276`. Chromium checks the client
    /// after object invalidation, so use the resident client reason rather
    /// than the locally computed reason.
    pub(crate) fn TrackPendingDelayedPaintInvalidation(&mut self, fragment: &FragmentPaintData) {
        let invalidation = fragment.pre_paint_invalidation;
        // The live client query is needed only for a delayed invalidation.
        if !invalidation.should_delay_full_paint_invalidation {
            return;
        }
        let reason = fragment
            .paint
            .DisplayItemClientState()
            .invalidation_reason
            .unwrap_or(PaintInvalidationReason::kNone);
        if invalidation.should_delay_full_paint_invalidation
            && (!IsFullPaintInvalidationReason(reason)
                || reason == PaintInvalidationReason::kJustCreated)
            && fragment.paint.DisplayItemClientId() != 0
        {
            if self
                .pending_delayed_paint_invalidations
                .insert(fragment.paint.DisplayItemClientId())
            {
                if let Some(source) = fragment.paint.PrePaintSourceObject() {
                    self.pending_delayed_sources.push(source);
                }
            }
        }
    }

    /// Client identities scheduled by this pass for a delayed invalidation.
    pub fn PendingDelayedPaintInvalidations(&self) -> &HashSet<u64> {
        &self.pending_delayed_paint_invalidations
    }

    /// Source: `paint_invalidator.cc:291-294`, called by
    /// PrePaintTreeWalk::WalkTree right after the walk
    /// (`pre_paint_tree_walk.cc:106-107`): the walk has cleared each visited
    /// object's flags, so re-arm the delayed targets for the next pass.
    pub(crate) fn ProcessPendingDelayedPaintInvalidations(&mut self) {
        for source in self.pending_delayed_sources.drain(..) {
            source.SetShouldDelayFullPaintInvalidation();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use paint_input_types::layout_input::Offset;

    #[test]
    fn subtree_full_invalidation_propagates_to_children() {
        let mut root = FragmentPaintData::default();
        root.pre_paint_invalidation
            .should_check_for_paint_invalidation = true;
        root.pre_paint_invalidation
            .subtree_should_do_full_paint_invalidation = true;
        let mut context = PaintInvalidatorContext::default();
        assert!(PaintInvalidatorContext::UpdateContext(&root, &mut context));
        assert!(context.HasSubtreeFullInvalidation());

        let child = FragmentPaintData::default();
        let mut child_context = context;
        assert!(PaintInvalidatorContext::UpdateContext(
            &child,
            &mut child_context
        ));
    }

    #[test]
    fn svg_hidden_container_suppresses_its_subtree() {
        let mut root = FragmentPaintData::default();
        root.paint.svg_hidden_container = true;
        root.pre_paint_invalidation
            .should_check_for_paint_invalidation = true;
        let mut context = PaintInvalidatorContext::default();
        assert!(!PaintInvalidatorContext::UpdateContext(&root, &mut context));

        let mut child = FragmentPaintData::default();
        child
            .pre_paint_invalidation
            .should_check_for_paint_invalidation = true;
        assert!(!PaintInvalidatorContext::UpdateContext(
            &child,
            &mut context
        ));
    }

    #[test]
    fn delayed_full_invalidation_is_retained_only_until_a_real_full_reason() {
        let mut fragment = FragmentPaintData::default();
        fragment.paint.display_item_client_id = 41;
        fragment
            .pre_paint_invalidation
            .should_delay_full_paint_invalidation = true;
        fragment.paint.display_item_client_invalidation_reason =
            Some(PaintInvalidationReason::kIncremental);

        let mut invalidator = PaintInvalidator::default();
        invalidator.TrackPendingDelayedPaintInvalidation(&fragment);
        assert_eq!(
            invalidator.PendingDelayedPaintInvalidations(),
            &HashSet::from([41])
        );

        invalidator.ClearPendingInvalidations();
        fragment.paint.display_item_client_invalidation_reason =
            Some(PaintInvalidationReason::kStyle);
        invalidator.TrackPendingDelayedPaintInvalidation(&fragment);
        assert!(invalidator.PendingDelayedPaintInvalidations().is_empty());

        fragment.paint.display_item_client_invalidation_reason =
            Some(PaintInvalidationReason::kJustCreated);
        invalidator.TrackPendingDelayedPaintInvalidation(&fragment);
        assert_eq!(
            invalidator.PendingDelayedPaintInvalidations(),
            &HashSet::from([41])
        );
    }

    #[test]
    fn composited_subpixel_movement_uses_current_offset_as_baseline() {
        let old = Offset { x: 0.25, y: 0.5 };
        let current = Offset { x: 0.5, y: 0.75 };
        assert_eq!(
            PaintInvalidatorContext::UpdateFromTreeBuilderContext(
                Offset { x: 0.25, y: 0.25 },
                Some(old),
                current,
            ),
            Some(current)
        );
        assert_eq!(
            PaintInvalidatorContext::UpdateFromTreeBuilderContext(
                Offset { x: 0.0, y: 0.25 },
                Some(old),
                current,
            ),
            Some(old)
        );
    }
}
