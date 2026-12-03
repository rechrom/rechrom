#![allow(non_snake_case, non_camel_case_types)]

use foundation::{kIndefiniteSize, LayoutUnit, RuntimeEnabledFeatures};

use super::layout_box::LayoutBox;
use super::layout_object::OverflowRecalcType;

mod layout_commit_layout_box_post_layout_commit;

/// Element::LastRememberedInlineSize / LastRememberedBlockSize
/// (element_rare_data_vector.h) on the real element's ElementRareData under
/// the Document lease.
fn LastRememberedSize(element: dom_node::LiveNode<'_>, inline: bool) -> Option<LayoutUnit> {
    let data = element.GetElementRareData()?;
    if inline {
        data.LastRememberedInlineSize()
    } else {
        data.LastRememberedBlockSize()
    }
}

// cpp: layoutng/internal/layout_box.h:75-80
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShouldClampToContentBox {
    kDoNotClampToContentBox,
    kClampToContentBox,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShouldIncludeScrollbarGutter {
    kExcludeScrollbarGutter,
    kIncludeScrollbarGutter,
}

impl LayoutBox {
    // cpp: layoutng/internal/layout_box_layout.cc:130-166
    pub fn OverrideIntrinsicContentInlineSize(&self) -> LayoutUnit {
        self.CheckIsNotDestroyed();
        if !self.ShouldApplyInlineSizeContainment() {
            return kIndefiniteSize;
        }
        let style = self.StyleRef();
        let intrinsic_length = style.EffectiveContainIntrinsicInlineSize();
        if intrinsic_length.HasAuto() {
            // `auto* element = DynamicTo<Element>(GetNode());` and its
            // DisplayLockContext::IsLocked, on the real element.
            let element = self.GetDOMNode().filter(|node| node.IsElementNode());
            let is_locked = element
                .and_then(|element| element.DisplayLockContentState())
                .is_some_and(|state| state.is_locked);
            let is_vt_scope = style.HasSizeContainmentForViewTransitionScope()
                && RuntimeEnabledFeatures::ScopedViewTransitionSizeContainmentEnabled();
            if let Some(element) = element.filter(|_| is_locked || is_vt_scope) {
                if let Some(inline_size) = LastRememberedSize(element, true) {
                    return LayoutUnit::FromFloatRound(
                        inline_size.ToFloat() * style.EffectiveZoom(),
                    );
                }
            }
        }
        if let Some(length) = intrinsic_length.GetLength() {
            debug_assert!(length.IsFixed());
            return LayoutUnit::from_f32(length.Pixels());
        }
        kIndefiniteSize
    }

    // cpp: layoutng/internal/layout_box_layout.cc:168-204
    pub fn OverrideIntrinsicContentBlockSize(&self) -> LayoutUnit {
        self.CheckIsNotDestroyed();
        if !self.ShouldApplyBlockSizeContainment() {
            return kIndefiniteSize;
        }
        let style = self.StyleRef();
        let intrinsic_length = style.EffectiveContainIntrinsicBlockSize();
        if intrinsic_length.HasAuto() {
            // `auto* element = DynamicTo<Element>(GetNode());` and its
            // DisplayLockContext::IsLocked, on the real element.
            let element = self.GetDOMNode().filter(|node| node.IsElementNode());
            let is_locked = element
                .and_then(|element| element.DisplayLockContentState())
                .is_some_and(|state| state.is_locked);
            let is_vt_scope = style.HasSizeContainmentForViewTransitionScope()
                && RuntimeEnabledFeatures::ScopedViewTransitionSizeContainmentEnabled();
            if let Some(element) = element.filter(|_| is_locked || is_vt_scope) {
                if let Some(block_size) = LastRememberedSize(element, false) {
                    return LayoutUnit::FromFloatRound(
                        block_size.ToFloat() * style.EffectiveZoom(),
                    );
                }
            }
        }
        if let Some(length) = intrinsic_length.GetLength() {
            debug_assert!(length.IsFixed());
            return LayoutUnit::from_f32(length.Pixels());
        }
        kIndefiniteSize
    }
}
