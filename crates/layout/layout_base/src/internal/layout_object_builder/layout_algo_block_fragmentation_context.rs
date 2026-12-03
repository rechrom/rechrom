//! Chromium ancestor lookup for block fragmentation context.
//!
//! Included by `layout_object_builder` at the reciprocal assembly boundary.
//! Construction may walk the complete containing chain for every new object;
//! keeping that walk here makes multicol setup cost visible as block-algorithm
//! work without adding a trace event per constructed node.

use super::*;

#[inline(never)]
pub(super) fn fragmentation_context(mut ancestor: *mut LayoutObject) -> FragmentationType {
    while !ancestor.is_null() {
        // The real node's ComputedStyle (Node::GetComputedStyle), the owner
        // the LayoutObject shares.
        let style = unsafe { &*ancestor }
            .GetDOMNode()
            .and_then(|node| node.GetComputedStyle());
        if style.is_some_and(|style| style.ColumnCount() > 1) {
            return FragmentationType::kFragmentColumn;
        }
        ancestor = unsafe { &*ancestor }.Parent();
    }
    FragmentationType::kFragmentPage
}
