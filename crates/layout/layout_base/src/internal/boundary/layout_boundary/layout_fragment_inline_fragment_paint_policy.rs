//! Paint-backed inline-fragment admission policy.
//!
//! The policy determines fragment materialization from the ComputedStyle
//! and therefore belongs to the fragment area, even when called during
//! object construction or invalidation preparation.

#![allow(non_snake_case)]

use super::*;

// cpp: core/layout/layout_inline.cc:183-230
#[inline(never)]
pub(crate) fn ComputedStyleRequiresPaintBackedInlineFragment(style: &StyleComputedStyle) -> bool {
    style.HasBoxDecorationBackground()
        || style.MayHavePadding()
        || style.MayHaveMargin()
        || style.HasOutline()
        || style.HasMask()
}

