#![allow(non_snake_case)]

use foundation::{RuntimeEnabledFeatures, To};
use layout_base::box_fragment_builder::BoxFragmentBuilder;
use layout_base::inline_break_token::InlineBreakToken;
use layout_base::internal::disable_layout_side_effects_scope::DisableLayoutSideEffectsScope;
use layout_base::internal::inline_node::InlineNode;
use layout_base::internal::layout_algorithm::LayoutAlgorithmParams;
use layout_base::internal::layout_algorithm_set::{
    IInlineContainer, InlineChildLayoutContext, ParagraphScale,
};
use layout_base::internal::layout_block_flow::LayoutBlockFlow;
use layout_base::internal::layout_pass_scope::LayoutPassScope;
use layout_base::layout_result::{EStatus, LayoutResult};
use layout_base::physical_box_fragment::PhysicalBoxFragment;
use layout_style::style::text_fit::{TextFitTarget, TextFitType};

use crate::block_layout_algorithm::{BlockLayoutAlgorithm, PreviousInflowPosition};

impl IInlineContainer for BlockLayoutAlgorithm {
    fn Builder(&mut self) -> &mut BoxFragmentBuilder {
        &mut self.container_builder_
    }

    fn LayoutLines(&mut self, context: *mut InlineChildLayoutContext) -> *const LayoutResult {
        self.LayoutWithInlineChildContext(context)
    }
}

impl BlockLayoutAlgorithm {
    // cpp: layoutng_block/block_layout_algorithm.h:182
    // cpp: layoutng_block/block_inline_layout.cc:23-105
    pub(crate) fn LayoutInlineChild(&mut self, node: &InlineNode) -> *const LayoutResult {
        // The standalone boundary enters this block algorithm without Blink's
        // earlier intrinsic-size preparation. FragmentItemsBuilder reads the
        // prepared InlineItemsData while constructing the child context.
        LayoutPassScope::WithAlgorithms(|set| self.LayoutParagraph(node, set.RequireInline()))
    }

    fn LayoutParagraph(
        &mut self,
        node: &InlineNode,
        inline: &layout_base::internal::layout_algorithm_set::InlineAlgorithm,
    ) -> *const LayoutResult {
        inline.PrepareLayoutIfNeeded(node);
        let mut paragraph_scale = ParagraphScale::default();
        if !self.is_measuring_text_fit_ && RuntimeEnabledFeatures::CssTextFitEnabled() {
            let text_fit = self.Style().GetTextFit();
            let grow_consistent = text_fit.Type() == TextFitType::kGrow
                && text_fit.Target() == TextFitTarget::kConsistent;
            let shrink_consistent = text_fit.Type() == TextFitType::kShrink
                && text_fit.Target() == TextFitTarget::kConsistent;
            if grow_consistent || shrink_consistent {
                let _no_side_effects = DisableLayoutSideEffectsScope::new();
                let space = self.GetConstraintSpace();
                let space_without_fragmentation = if space.HasBlockFragmentation() {
                    space.CloneWithoutFragmentation()
                } else {
                    space.clone()
                };
                let mut cloned_param = LayoutAlgorithmParams::new(
                    self.Node().clone(),
                    self.container_builder_.InitialFragmentGeometry(),
                    &space_without_fragmentation,
                );
                cloned_param.previous_result = self.previous_result_;
                let mut cloned_algorithm = BlockLayoutAlgorithm::new(&cloned_param);
                cloned_algorithm.base.relayout_mode_ = self.base.relayout_mode_;
                cloned_algorithm.line_clamp_data_ = self.line_clamp_data_.clone();
                cloned_algorithm.override_text_box_trim_end_child_ =
                    self.override_text_box_trim_end_child_.clone();
                cloned_algorithm.override_text_box_trim_end_break_token_ =
                    self.override_text_box_trim_end_break_token_;
                cloned_algorithm.is_relayout_for_margin_end_trim_ =
                    self.is_relayout_for_margin_end_trim_;
                cloned_algorithm.pending_margin_end_trim_child_ =
                    self.pending_margin_end_trim_child_.clone();
                cloned_algorithm.is_measuring_text_fit_ = true;
                let result = inline.LayoutParagraph(&mut cloned_algorithm, node, None);
                let result_ref = unsafe { &*result };
                if result_ref.Status() != EStatus::kSuccess {
                    if result_ref.Status() == EStatus::kBfcBlockOffsetResolved {
                        let bfc_offset = result_ref.BfcBlockOffset();
                        debug_assert!(bfc_offset.is_some());
                        self.container_builder_
                            .SetBfcBlockOffset(bfc_offset.unwrap());
                    } else if result_ref.Status() == EStatus::kTextBoxTrimEndDidNotApply {
                        self.last_non_empty_inflow_child_ =
                            cloned_algorithm.last_non_empty_inflow_child_.clone();
                        self.last_non_empty_break_token_ =
                            cloned_algorithm.last_non_empty_break_token_;
                    }
                    return self.container_builder_.Abort(result_ref.Status());
                }
                paragraph_scale = inline.MeasureParagraphScale(
                    &InlineNode::new(To::<LayoutBlockFlow>(self.Node().GetLayoutBox())),
                    result_ref.GetPhysicalFragment(),
                    self.ChildAvailableSize().inline_size,
                );
                if (paragraph_scale.scale < 1.0 && !shrink_consistent)
                    || (paragraph_scale.scale > 1.0 && !grow_consistent)
                {
                    paragraph_scale = ParagraphScale::default();
                }
            }
        }
        inline.LayoutParagraph(self, node, Some(&paragraph_scale))
    }

    // cpp: layoutng_block/block_inline_layout.cc:142-221
    pub(crate) fn TryReuseFragmentsFromCache(
        &mut self,
        inline_node: InlineNode,
        previous_inflow_position: *mut PreviousInflowPosition,
        inline_break_token_out: *mut *const InlineBreakToken,
    ) -> bool {
        debug_assert!(!self.previous_result_.is_null());
        if !self.Style().ShouldWrapLineGreedy() {
            return false;
        }
        let previous_fragment = unsafe {
            &*To::<PhysicalBoxFragment>((&*self.previous_result_).GetPhysicalFragment() as *const _)
        };
        let lines_until_clamp = self.line_clamp_data_.LinesUntilClamp(false);
        let children_before = self.container_builder_.Children().len();
        let result = LayoutPassScope::WithAlgorithms(|set| {
            set.RequireInline().ReuseLines(
                &inline_node,
                previous_fragment,
                &mut self.container_builder_,
                lines_until_clamp,
            )
        });
        let Some(result) = result else {
            debug_assert_eq!(self.container_builder_.Children().len(), children_before);
            return false;
        };

        debug_assert!(!self.abort_when_bfc_block_offset_updated_);
        let success = self.ResolveBfcBlockOffset(unsafe { &mut *previous_inflow_position });
        debug_assert!(success);
        debug_assert!(self.container_builder_.BfcBlockOffset().is_some());
        debug_assert!(result.line_count > 0);
        if let Some(lines) = lines_until_clamp {
            debug_assert!(lines > 1 && result.line_count < lines as u32);
            debug_assert!(self.line_clamp_data_.data.IsClampByLines());
            self.line_clamp_data_.data.lines_until_clamp -= result.line_count as i32;
        } else if self.line_clamp_data_.data.IsCountLines() {
            self.line_clamp_data_.data.lines_until_clamp += result.line_count as i32;
        }
        // Baseline propagation changes the builder, but never adds children.
        // End each child borrow before mutating the builder.
        for index in children_before..self.container_builder_.Children().len() {
            let child = &self.container_builder_.Children()[index];
            let (fragment, block_offset) = (child.fragment.Get(), child.offset.block_offset);
            let fragment = unsafe { &*fragment };
            debug_assert!(fragment.IsLineBox());
            self.PropagateBaselineFromLineBox(fragment, block_offset);
        }
        unsafe {
            (*previous_inflow_position).logical_block_offset += result.used_block_size;
            *inline_break_token_out = result.inline_break_token;
        }
        true
    }
}
