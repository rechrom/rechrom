//! Paint invalidation context propagation during PrePaint.
//!
//! Source: Chromium revision 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! `third_party/blink/renderer/core/paint/paint_invalidator.{h,cc}`.

use crate::block_paint_invalidator::BlockPaintInvalidator;
use crate::box_paint_invalidator::{
    BackgroundInvalidation, BackgroundInvalidationType, BoxGeometryMatchesPrevious,
    BoxPaintInvalidator, ViewBackgroundRects,
};
use crate::object_paint_invalidator::ObjectPaintInvalidator;
use crate::table_cell_paint_invalidator::TableCellPaintInvalidator;
use layout::object::LayoutObject;
use std::collections::HashSet;
use std::ptr::NonNull;

use foundation::{IsFullPaintInvalidationReason, PaintInvalidationReason};
use layout::queries::paint_layer::PaintLayer;
use layout::result::{FragmentKind, PrePaintSourceObject};
use layout::result::{FragmentPaintData, PaintFragmentCursor};
use paint_input_types::layout_input::Offset;

/// Source: `paint_invalidator.h:20-72`.
#[derive(Clone, Copy, Debug, Default)]
pub struct PaintInvalidatorContext {
    subtree_flags: u8,
    /// `painting_layer` (paint_invalidator.h:65): the PaintLayer that paints
    /// the visited object, inherited from the parent context and replaced by
    /// UpdatePaintingLayer. The layer is owned by its LayoutBoxModelObject
    /// for the whole walk; `None` before the first self-painting layer and
    /// in hand-built fixtures.
    painting_layer: Option<NonNull<PaintLayer>>,
}

/// The context's invalidation state; `painting_layer` is derived from the
/// visited object (DCHECK_EQ(context.painting_layer, object.PaintingLayer()),
/// paint_invalidator.cc:230), so retained-context proofs ignore it.
impl PartialEq for PaintInvalidatorContext {
    fn eq(&self, other: &Self) -> bool {
        self.subtree_flags == other.subtree_flags
    }
}

impl Eq for PaintInvalidatorContext {}

impl PaintInvalidatorContext {
    const SUBTREE_INVALIDATION_CHECKING: u8 = 1 << 0;
    const SUBTREE_FULL_INVALIDATION: u8 = 1 << 1;
    const SUBTREE_FULL_INVALIDATION_FOR_STACKED_CONTENTS: u8 = 1 << 2;
    const SUBTREE_NO_INVALIDATION: u8 = 1 << 6;

    /// Source: `paint_invalidator.h:31-36`.
    pub fn NeedsSubtreeWalk(self) -> bool {
        self.subtree_flags
            & (Self::SUBTREE_INVALIDATION_CHECKING
                | Self::SUBTREE_FULL_INVALIDATION
                | Self::SUBTREE_FULL_INVALIDATION_FOR_STACKED_CONTENTS)
            != 0
    }

    pub(crate) fn HasSubtreeFullInvalidation(self) -> bool {
        self.subtree_flags & Self::SUBTREE_FULL_INVALIDATION != 0
    }

    fn HasNoInvalidation(self) -> bool {
        self.subtree_flags & Self::SUBTREE_NO_INVALIDATION != 0
    }
}

/// Previous geometry is only valid for this visit. The walk owns the
/// fragment lease and the ordering of invalidation relative to layout shift.
pub struct PaintInvalidationInput<'a> {
    pub cursor: PaintFragmentCursor<'a>,
    pub old_gap_rules: Option<&'a layout::result::GapRulePaintData>,
    pub old_paint_offset: Option<Offset>,
    pub new_paint_offset: Offset,
    pub invalidation_context: PaintInvalidatorContext,
}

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
        *self = Self::default();
    }

    fn BeginPass(&mut self, root: &FragmentPaintData) {
        self.ClearPendingInvalidations();
        let rects = ViewBackgroundRects::Read(root);
        self.view_background_rects = Some((root as *const _ as usize, rects));
        self.view_background_geometry_changed =
            BoxPaintInvalidator::ViewBackgroundGeometryChangedWithRects(rects, None);
    }

    fn UpdateContext(
        &self,
        fragment: &FragmentPaintData,
        context: &mut PaintInvalidatorContext,
    ) -> bool {
        Self::UpdateContext(fragment, context)
    }

    fn GeometryMatchesPrevious(&self, fragment: &FragmentPaintData) -> bool {
        BoxGeometryMatchesPrevious(fragment)
    }

    fn InvalidatePaint(
        &mut self,
        fragment: &mut FragmentPaintData,
        input: PaintInvalidationInput<'_>,
    ) -> bool {
        let PaintInvalidationInput {
            cursor,
            old_gap_rules,
            old_paint_offset,
            new_paint_offset,
            invalidation_context,
        } = input;
        // Compare before saving the current LayoutBox geometry.
        let cell_changed = fragment
            .GetLayoutObject()
            .is_some_and(LayoutObject::IsTableCell)
            && TableCellPaintInvalidator::CellGeometryChanged(
                fragment,
                None,
                old_paint_offset,
                new_paint_offset,
            );
        let background_invalidation = (fragment.ViewKind() == FragmentKind::kBox).then(|| {
            let fragment_data: &FragmentPaintData = fragment;
            let view_background_rects = self
                .view_background_rects
                .filter(|(owner, _)| *owner == fragment_data as *const FragmentPaintData as usize)
                .map(|(_, rects)| rects);
            let mut background = BoxPaintInvalidator::ComputeBackgroundInvalidationWithViewRects(
                fragment,
                Some(cursor),
                None,
                old_gap_rules,
                invalidation_context,
                view_background_rects,
            );
            if self.view_background_geometry_changed
                && fragment
                    .GetLayoutObject()
                    .is_some_and(LayoutObject::IsBackgroundAttachmentFixedObject)
            {
                background = BackgroundInvalidation {
                    kind: BackgroundInvalidationType::Full,
                    invalidate_both_spaces: true,
                };
            }
            background
        });
        let reason = ObjectPaintInvalidator::ComputePaintInvalidationReason(
            fragment,
            old_paint_offset,
            new_paint_offset,
            invalidation_context,
        );
        // Source: object_paint_invalidator.cc:49-53. The reason above read
        // the previous visibility; save the current one on the
        // LayoutObject for the next walk.
        fragment.paint.UpdateSourcePreviousVisibilityVisible();
        let reason = if fragment.ViewKind() == FragmentKind::kBox {
            if fragment
                .GetLayoutObject()
                .is_some_and(LayoutObject::IsTableCell)
            {
                TableCellPaintInvalidator::ComputePaintInvalidationReason(
                    fragment,
                    None,
                    old_paint_offset,
                    new_paint_offset,
                    invalidation_context,
                    reason,
                )
            } else if fragment
                .GetLayoutObject()
                .is_some_and(LayoutObject::IsLayoutBlock)
            {
                BlockPaintInvalidator::ComputePaintInvalidationReason(
                    fragment,
                    None,
                    old_paint_offset,
                    new_paint_offset,
                    invalidation_context,
                    reason,
                )
            } else {
                BoxPaintInvalidator::ComputePaintInvalidationReason(
                    fragment,
                    None,
                    old_paint_offset,
                    new_paint_offset,
                    invalidation_context,
                    reason,
                )
            }
        } else {
            reason
        };
        let reason = background_invalidation.map_or(reason, |background| {
            BoxPaintInvalidator::InvalidateBackground(fragment, background, reason)
        });
        ObjectPaintInvalidator::InvalidatePaintWithComputedReason(fragment, reason);
        // Source: box_paint_invalidator.cc:416-427. Every invalidator of
        // this object has read the previous box geometry; save the
        // current one for the next walk ("must be at the end").
        if fragment.ViewKind() == FragmentKind::kBox {
            fragment.paint.SaveSourcePreviousBoxGeometries();
        }
        self.TrackPendingDelayedPaintInvalidation(fragment);
        cell_changed
    }

    fn InvalidateAncestorAndPropagate(&mut self, container: &mut FragmentPaintData) -> bool {
        TableCellPaintInvalidator::InvalidateAncestorAndPropagate(container)
    }

    fn FinishPass(&mut self) {
        self.view_background_rects = None;
        self.ProcessPendingDelayedPaintInvalidations();
    }

    fn PendingDelayedPaintInvalidations(&self) -> &HashSet<u64> {
        &self.pending_delayed_paint_invalidations
    }
}

/// Source: `paint_invalidator.h:82-110`.
#[derive(Default)]
pub struct PaintInvalidator {
    // Read the LayoutView's current and previous background once per pass.
    view_background_rects: Option<(usize, ViewBackgroundRects)>,
    view_background_geometry_changed: bool,
    /// Client identities of `pending_delayed_paint_invalidations_`; they
    /// de-duplicate the fragments of one object.
    pending_delayed_paint_invalidations: HashSet<u64>,
    /// The source LayoutObjects of those clients, re-armed after the walk.
    pending_delayed_sources: Vec<PrePaintSourceObject>,
}

impl PaintInvalidator {
    fn ClearPendingInvalidations(&mut self) {
        self.pending_delayed_paint_invalidations.clear();
        self.pending_delayed_sources.clear();
    }

    /// Source: `paint_invalidator.cc:55-75`. When the complete movement is the
    /// propagated subpixel delta of a directly composited container, Chromium
    /// treats the current offset as the invalidation baseline. The compositor
    /// moves the layer without rerecording its display items.
    pub(crate) fn UpdateFromTreeBuilderContext(
        directly_composited_container_paint_offset_subpixel_delta: Offset,
        old_paint_offset: Option<Offset>,
        current_paint_offset: Offset,
    ) -> Option<Offset> {
        old_paint_offset.map(|old| {
            let movement = Offset {
                x: current_paint_offset.x - old.x,
                y: current_paint_offset.y - old.y,
            };
            if directly_composited_container_paint_offset_subpixel_delta == movement {
                current_paint_offset
            } else {
                old
            }
        })
    }

    /// Source: `paint_invalidator.cc:33-53`. InvalidatePaint runs it for every
    /// visited object outside a no-invalidation subtree, before the
    /// should-check gate (cc:217-225): the context's painting layer becomes
    /// this object's self-painting layer, or its PaintingLayer() for inline
    /// ruby text, and that layer records the float and descendant-outline
    /// paint phases its painter must visit. PaintLayerPainter gates those
    /// phases on these PaintLayer bits. Like Chromium they are sticky
    /// (paint_layer.h:490-507): only a new PaintLayer starts without them.
    pub(crate) fn UpdatePaintingLayer(
        fragment: &FragmentPaintData,
        cursor: PaintFragmentCursor<'_>,
        context: &mut PaintInvalidatorContext,
    ) {
        if context.HasNoInvalidation() {
            return;
        }
        // A line box is a fragment of its container, not a LayoutObject that
        // InvalidatePaint visits.
        if cursor.ViewKind() == FragmentKind::kLine {
            return;
        }
        // cc:35-42.
        if cursor.SourceHasSelfPaintingLayer() {
            context.painting_layer = cursor.OwnPaintLayer().map(NonNull::from);
        } else if cursor.SourceIsInlineRubyText() || context.painting_layer.is_none() {
            // The second condition covers a walk that starts below the
            // LayoutView, where Chromium's context would carry the ancestor's
            // layer (DCHECK_EQ at cc:230).
            context.painting_layer = cursor.PaintingLayer().map(NonNull::from);
        }
        let Some(painting_layer) = context.painting_layer else {
            return;
        };
        // The painting layer is owned by its LayoutBoxModelObject, alive for
        // the walk; its phase bits are sequence-confined interior state.
        let painting_layer = unsafe { painting_layer.as_ref() };
        // cc:44-46.
        if cursor.SourceIsFloating() {
            painting_layer.SetNeedsPaintPhaseFloat();
        }
        // cc:48-52. A LayoutImage also paints in the outline phase when the
        // focused HTMLAreaElement of its map has an outline
        // (ImagePainter::Paint -> PaintAreaElementFocusRing,
        // image_painter.cc:59-64,82-86): the area is display:none and has no
        // LayoutObject this walk visits, so its outline is the image's
        // outline-phase content. Chromium reaches it for an atomic-inline
        // image through PaintAllPhasesAtomically (object_painter.cc:118-134)
        // without the layer bit; a block-level image needs the bit as any
        // outlined descendant does (the same fact OwnPhaseNeeds records).
        if !painting_layer.NeedsPaintPhaseDescendantOutlines()
            && !cursor.IsLayerObject(painting_layer)
            && (cursor.SourceHasOutline()
                || (fragment.paint.ReplacedIsImage()
                    && fragment
                        .paint
                        .FocusedImageMapArea()
                        .is_some_and(|area| area.has_outline)))
        {
            painting_layer.SetNeedsPaintPhaseDescendantOutlines();
        }
    }

    /// Prepares the child context and reports whether this object must execute
    /// its invalidation step. Source: `paint_invalidator.cc:207-252`.
    pub fn UpdateContext(
        fragment: &FragmentPaintData,
        context: &mut PaintInvalidatorContext,
    ) -> bool {
        // paint_invalidator.cc:207-213: `object.IsSVGHiddenContainer() ||
        // object.IsLayoutTableCol()`.
        if fragment
            .GetLayoutObject()
            .is_some_and(|object| object.IsSVGHiddenContainer() || object.IsLayoutTableCol())
        {
            context.subtree_flags |= PaintInvalidatorContext::SUBTREE_NO_INVALIDATION;
        }

        if context.HasNoInvalidation() {
            return false;
        }

        let invalidation = fragment.pre_paint_invalidation;
        if !invalidation.should_check_for_paint_invalidation && !context.NeedsSubtreeWalk() {
            return false;
        }

        if invalidation.subtree_should_do_full_paint_invalidation {
            context.subtree_flags |= PaintInvalidatorContext::SUBTREE_FULL_INVALIDATION
                | PaintInvalidatorContext::SUBTREE_FULL_INVALIDATION_FOR_STACKED_CONTENTS;
        }
        if invalidation.subtree_should_check_for_paint_invalidation {
            context.subtree_flags |= PaintInvalidatorContext::SUBTREE_INVALIDATION_CHECKING;
        }
        true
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

    #[test]
    fn subtree_full_invalidation_propagates_to_children() {
        let mut root = FragmentPaintData::default();
        root.pre_paint_invalidation
            .should_check_for_paint_invalidation = true;
        root.pre_paint_invalidation
            .subtree_should_do_full_paint_invalidation = true;
        let mut context = PaintInvalidatorContext::default();
        assert!(PaintInvalidator::UpdateContext(&root, &mut context));
        assert!(context.HasSubtreeFullInvalidation());

        let child = FragmentPaintData::default();
        let mut child_context = context;
        assert!(PaintInvalidator::UpdateContext(&child, &mut child_context));
    }

    #[test]
    fn svg_hidden_container_suppresses_its_subtree() {
        let mut root = FragmentPaintData::default();
        root.paint.svg_hidden_container = true;
        root.pre_paint_invalidation
            .should_check_for_paint_invalidation = true;
        let mut context = PaintInvalidatorContext::default();
        assert!(!PaintInvalidator::UpdateContext(&root, &mut context));

        let mut child = FragmentPaintData::default();
        child
            .pre_paint_invalidation
            .should_check_for_paint_invalidation = true;
        assert!(!PaintInvalidator::UpdateContext(&child, &mut context));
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
            PaintInvalidator::UpdateFromTreeBuilderContext(
                Offset { x: 0.25, y: 0.25 },
                Some(old),
                current,
            ),
            Some(current)
        );
        assert_eq!(
            PaintInvalidator::UpdateFromTreeBuilderContext(
                Offset { x: 0.0, y: 0.25 },
                Some(old),
                current,
            ),
            Some(old)
        );
    }
}
