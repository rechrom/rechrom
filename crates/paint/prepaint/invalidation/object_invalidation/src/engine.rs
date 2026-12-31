//! Object paint invalidation during the PrePaint lifecycle.
//!
//! Source: Chromium revision 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! `third_party/blink/renderer/core/paint/object_paint_invalidator.{h,cc}`.

use foundation::PaintInvalidationReason;
use layout::result::FragmentKind;
use layout::result::FragmentPaintData;
use paint_input_types::layout_input::Offset;
use paint_input_types::paint_input::BackgroundBox;

use invalidation_data::{PaintInvalidationInput, PaintInvalidatorContext};

/// The base computes the final reason after the object and box phases.
/// A table cell can also invalidate a single ancestor client.
// Kept: ObjectPaintInvalidatorWithContext, impl in object_invalidation.
pub trait IObjectInvalidationEngine {
    fn ResetForDocument(&mut self) {}
    fn ComputeReason(
        &self,
        fragment: &FragmentPaintData,
        input: &PaintInvalidationInput<'_>,
    ) -> PaintInvalidationReason;
    fn Invalidate(&mut self, fragment: &mut FragmentPaintData, reason: PaintInvalidationReason);
    fn InvalidateClient(
        &mut self,
        fragment: &mut FragmentPaintData,
        reason: PaintInvalidationReason,
    );
}

pub struct ObjectPaintInvalidator;

impl IObjectInvalidationEngine for ObjectPaintInvalidator {
    fn ComputeReason(
        &self,
        fragment: &FragmentPaintData,
        input: &PaintInvalidationInput<'_>,
    ) -> PaintInvalidationReason {
        Self::ComputePaintInvalidationReason(
            fragment,
            input.old_paint_offset,
            input.new_paint_offset,
            input.invalidation_context,
        )
    }

    fn Invalidate(&mut self, fragment: &mut FragmentPaintData, reason: PaintInvalidationReason) {
        Self::InvalidatePaintWithComputedReason(fragment, reason);
    }

    fn InvalidateClient(
        &mut self,
        fragment: &mut FragmentPaintData,
        reason: PaintInvalidationReason,
    ) {
        Self::InvalidateDisplayItemClient(fragment, reason);
    }
}

impl ObjectPaintInvalidator {
    /// Source: `object_paint_invalidator.cc:49-93`. Every fragment-local
    /// branch is preserved in source order.
    ///
    /// Previous values and their Chromium owners:
    /// - `previous_visibility_visible`: `object_.PreviousVisibilityVisible()`
    ///   (cc:52), the LayoutObject bit copied into `pre_paint_invalidation`
    ///   when the walk reaches the object (ReadPrePaintInvalidationForVisit)
    ///   and saved back by UpdateSourcePreviousVisibilityVisible after this
    ///   call, as cc:53 does: already the native value.
    /// - `old_paint_offset`: `context_.old_paint_offset` (cc:68), the
    ///   FragmentData::PaintOffset() before PaintPropertyTreeBuilder updated
    ///   it (paint_invalidator.cc:55-75), compared with the updated
    ///   `fragment_data->PaintOffset()`. Rechrom still passes the retained
    ///   PaintTreeNode offset, in the flat paint space; the Chromium value is
    ///   PrePaintFragmentData::PaintOffset, local to its transform node, so
    ///   the two are not comparable until the builder reads the old local
    ///   offset before writing the new one.
    pub fn ComputePaintInvalidationReason(
        fragment: &FragmentPaintData,
        old_paint_offset: Option<Offset>,
        new_paint_offset: Offset,
        context: PaintInvalidatorContext,
    ) -> PaintInvalidationReason {
        let invalidation = fragment.pre_paint_invalidation;
        if invalidation.visual_rect_respects_visibility
            && !invalidation.previous_visibility_visible
            && !fragment
                .Style()
                .is_some_and(|style| style.Visibility() == style_values::EVisibility::kVisible)
        {
            return PaintInvalidationReason::kNone;
        }

        if !invalidation.should_check_for_paint_invalidation && !context.NeedsSubtreeWalk() {
            return PaintInvalidationReason::kNone;
        }

        if context.HasSubtreeFullInvalidation() {
            return PaintInvalidationReason::kSubtree;
        }

        if old_paint_offset.is_some_and(|old| old != new_paint_offset) {
            return PaintInvalidationReason::kLayout;
        }

        if let Some(reason) = invalidation.full_paint_invalidation_reason {
            return reason;
        }

        // object_paint_invalidator.cc: `object_.StyleRef().InForcedColorsMode()
        // && object_.IsLayoutBlockFlow()`.
        if fragment.GetLayoutObject().is_some_and(|object| {
            object.StyleRef().InForcedColorsMode() && object.IsLayoutBlockFlow()
        }) {
            return PaintInvalidationReason::kBackplate;
        }

        // object_paint_invalidator.cc: the object's `StyleRef()` background
        // clip (text clips repaint with their text).
        if fragment.Style().is_some_and(|style| {
            matches!(
                layout_style_paint::style_paint_values::BottomBackgroundClip(style),
                BackgroundBox::kText | BackgroundBox::kBorderAreaText
            )
        }) {
            return PaintInvalidationReason::kBackground;
        }

        if fragment.ViewKind() == FragmentKind::kBox {
            return PaintInvalidationReason::kIncremental;
        }

        PaintInvalidationReason::kNone
    }

    /// Source: `object_paint_invalidator.cc:30-46,95-121`.
    pub fn InvalidatePaintWithComputedReason(
        fragment: &mut FragmentPaintData,
        mut reason: PaintInvalidationReason,
    ) {
        if reason == PaintInvalidationReason::kNone {
            let invalidation = fragment.pre_paint_invalidation;
            if !invalidation.should_invalidate_selection || !invalidation.can_be_selection_leaf {
                return;
            }
            reason = PaintInvalidationReason::kSelection;
            if fragment.paint.SelectionClientId() != 0 {
                fragment.paint.SetPaintingLayerNeedsRepaint();
                Self::InvalidateSelectionClient(fragment, reason);
                return;
            }
        }
        fragment.paint.SetPaintingLayerNeedsRepaint();
        Self::InvalidateDisplayItemClient(fragment, reason);
        // LayoutText::InvalidateDisplayItemClients invalidates both its base
        // client and the independent selection client for ordinary reasons.
        if fragment.paint.SelectionClientId() != 0 {
            Self::InvalidateSelectionClient(fragment, reason);
        }
    }

    /// DisplayItemClient::Invalidate on the source LayoutObject; a detached
    /// payload without a live client keeps the same monotonic rule locally.
    pub fn InvalidateDisplayItemClient(
        fragment: &mut FragmentPaintData,
        reason: PaintInvalidationReason,
    ) {
        if fragment.paint.InvalidateLiveDisplayItemClient(reason) {
            return;
        }
        let current = fragment
            .paint
            .display_item_client_invalidation_reason
            .unwrap_or(PaintInvalidationReason::kNone);
        if reason > current {
            fragment.paint.display_item_client_invalidation_reason = Some(reason);
        }
    }

    pub fn InvalidateSelectionClient(
        fragment: &mut FragmentPaintData,
        reason: PaintInvalidationReason,
    ) {
        if fragment.paint.InvalidateLiveSelectionClient(reason) {
            return;
        }
        let current = fragment
            .paint
            .selection_client_invalidation_reason
            .unwrap_or(PaintInvalidationReason::kNone);
        if reason > current {
            fragment.paint.selection_client_invalidation_reason = Some(reason);
        }
    }

    pub fn InvalidatePaintLayerClient(
        fragment: &mut FragmentPaintData,
        reason: PaintInvalidationReason,
    ) {
        if fragment.paint.InvalidateLivePaintLayerClient(reason) {
            return;
        }
        let current = fragment
            .paint
            .paint_layer_client_invalidation_reason
            .unwrap_or(PaintInvalidationReason::kNone);
        if reason > current {
            fragment.paint.paint_layer_client_invalidation_reason = Some(reason);
        }
    }

    pub fn InvalidatePaint(
        fragment: &mut FragmentPaintData,
        old_paint_offset: Option<Offset>,
        new_paint_offset: Offset,
        context: PaintInvalidatorContext,
    ) -> PaintInvalidationReason {
        let reason = Self::ComputePaintInvalidationReason(
            fragment,
            old_paint_offset,
            new_paint_offset,
            context,
        );
        Self::InvalidatePaintWithComputedReason(fragment, reason);
        reason
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_full_reason_is_applied_in_prepaint_and_keeps_stronger_client_state() {
        let mut fragment = FragmentPaintData::default();
        fragment
            .pre_paint_invalidation
            .full_paint_invalidation_reason = Some(PaintInvalidationReason::kStyle);
        fragment
            .pre_paint_invalidation
            .should_check_for_paint_invalidation = true;
        ObjectPaintInvalidator::InvalidatePaint(
            &mut fragment,
            None,
            Offset::default(),
            PaintInvalidatorContext::default(),
        );
        assert_eq!(
            fragment.paint.display_item_client_invalidation_reason,
            Some(PaintInvalidationReason::kStyle)
        );

        fragment.paint.display_item_client_invalidation_reason =
            Some(PaintInvalidationReason::kJustCreated);
        ObjectPaintInvalidator::InvalidatePaint(
            &mut fragment,
            None,
            Offset::default(),
            PaintInvalidatorContext::default(),
        );
        assert_eq!(
            fragment.paint.display_item_client_invalidation_reason,
            Some(PaintInvalidationReason::kJustCreated)
        );
    }

    #[test]
    fn source_order_prefers_subtree_then_layout_then_full_reason() {
        let mut fragment = FragmentPaintData::default();
        fragment
            .pre_paint_invalidation
            .should_check_for_paint_invalidation = true;
        fragment
            .pre_paint_invalidation
            .full_paint_invalidation_reason = Some(PaintInvalidationReason::kStyle);

        let layout = ObjectPaintInvalidator::ComputePaintInvalidationReason(
            &fragment,
            Some(Offset::default()),
            Offset { x: 1.0, y: 0.0 },
            PaintInvalidatorContext::default(),
        );
        assert_eq!(layout, PaintInvalidationReason::kLayout);

        fragment
            .pre_paint_invalidation
            .subtree_should_do_full_paint_invalidation = true;
        let mut context = PaintInvalidatorContext::default();
        PaintInvalidatorContext::UpdateContext(&fragment, &mut context);
        let subtree = ObjectPaintInvalidator::ComputePaintInvalidationReason(
            &fragment,
            Some(Offset::default()),
            Offset { x: 1.0, y: 0.0 },
            context,
        );
        assert_eq!(subtree, PaintInvalidationReason::kSubtree);
    }

    #[test]
    fn forced_colors_block_flow_uses_backplate_reason() {
        let mut fragment = FragmentPaintData::default();
        fragment
            .pre_paint_invalidation
            .should_check_for_paint_invalidation = true;
        fragment.paint.in_forced_colors_mode = true;
        fragment.paint.is_layout_block_flow = true;
        assert_eq!(
            ObjectPaintInvalidator::ComputePaintInvalidationReason(
                &fragment,
                Some(Offset::default()),
                Offset::default(),
                PaintInvalidatorContext::default(),
            ),
            PaintInvalidationReason::kBackplate
        );
    }

    #[test]
    fn selection_only_invalidation_targets_the_selection_client() {
        let mut fragment = FragmentPaintData::default();
        fragment.pre_paint_invalidation.should_invalidate_selection = true;
        fragment.pre_paint_invalidation.can_be_selection_leaf = true;
        fragment.paint.selection_client_id = 42;

        ObjectPaintInvalidator::InvalidatePaintWithComputedReason(
            &mut fragment,
            PaintInvalidationReason::kNone,
        );

        assert_eq!(
            fragment.paint.selection_client_invalidation_reason,
            Some(PaintInvalidationReason::kSelection)
        );
        assert_eq!(fragment.paint.display_item_client_invalidation_reason, None);
    }

    #[test]
    fn ordinary_text_invalidation_targets_base_and_selection_clients() {
        let mut fragment = FragmentPaintData::default();
        fragment.paint.selection_client_id = 42;

        ObjectPaintInvalidator::InvalidatePaintWithComputedReason(
            &mut fragment,
            PaintInvalidationReason::kStyle,
        );

        assert_eq!(
            fragment.paint.display_item_client_invalidation_reason,
            Some(PaintInvalidationReason::kStyle)
        );
        assert_eq!(
            fragment.paint.selection_client_invalidation_reason,
            Some(PaintInvalidationReason::kStyle)
        );
    }
}
