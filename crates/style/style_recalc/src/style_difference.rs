// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// cpp: third_party/blink/renderer/core/dom/element.cc Element::RecalcOwnStyle
// (ComputedStyle::ComputeDifference of the old and new style) and
// Element::SetComputedStyle field invalidation.
//
// Comparison of old and newly resolved canonical styles. ComputedStyle stays
// the value owner; this returns Chromium's difference category without
// projecting or copying style state.

use layout_style::style::computed_style::{ComputedStyle, ComputedStyleDifference};
use layout_style::style::computed_style_base::ComputedStyleBase;

/// cpp: ComputedStyle::ComputeDifference.
#[inline]
pub fn ComputeDifference(
    old_style: &ComputedStyle,
    new_style: &ComputedStyle,
) -> ComputedStyleDifference {
    ComputedStyle::ComputeDifference(old_style, new_style)
}

/// cpp: ComputedStyleBase::FieldInvalidationDiff.
#[inline]
pub fn FieldInvalidationDiff(old_style: &ComputedStyle, new_style: &ComputedStyle) -> u64 {
    ComputedStyleBase::FieldInvalidationDiff(old_style, new_style)
}
