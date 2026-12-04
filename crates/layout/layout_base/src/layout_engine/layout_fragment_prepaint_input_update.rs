//! Chromium retained-fragment and PrePaint input mutation.
//!
//! Paint-style replacement, mutable fragment traversal, and flat PrePaint
//! input collection are fragment lifecycle work with separate sampling frames.

#![allow(non_snake_case)]

use super::*;

/// Rebind the retained fragments of `node_id` to its new ComputedStyle
/// after a paint-only restyle (LayoutObject::SetStyle,
/// core/layout/layout_object.cc:2970-3120): the fragment records only the
/// style's identity; PrePaint and the painters read the new owner in place.
#[inline(never)]
pub(super) fn UpdateFragmentPaintStyle(
    fragment: &mut FragmentPaintData,
    node_id: u64,
    style: &layout_style::style::computed_style::ComputedStyle,
    found: &mut bool,
) {
    if fragment.ViewNodeId() == node_id {
        fragment.paint.BindSourceStyle(style);
        *found = true;
    }
}

#[inline(never)]
pub(super) fn VisitMutablePaintInputs(
    fragments: &LayoutResultHandle,
    objects: &LayoutObjectFactorySet,
    visitor: &mut impl FnMut(&mut FragmentPaintData),
) {
    // Physical fragments retain their source LayoutObject owners. Rust's
    // explicit virtual dispatch needs the same factory table while walking
    // those owners that Chromium's C++ vtables provide unconditionally.
    let _object_factory_scope = LayoutObjectFactoryScope::new(objects);
    unsafe fn visit(
        cursor: PaintFragmentCursor<'_>,
        visitor: &mut impl FnMut(&mut FragmentPaintData),
    ) {
        let children = cursor.Children();
        visitor(unsafe { cursor.PaintDataMut() });
        for child in children {
            unsafe { visit(child, visitor) };
        }
    }
    unsafe { visit(PaintFragmentCursor::FromHandle(fragments), visitor) };
}

