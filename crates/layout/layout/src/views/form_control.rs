//! Form-control query view and the `LayoutMutation::FormControl` command
//! values.
//!
//! Commands (caps-lock indicator paint, inner-control modified style) cross
//! boundary 3 as `LayoutMutation::FormControl(FormControlMutation::..)`.
//! `ScrollSelectOptionIntoView` returns the scroll result Page applies, so it
//! is a borrowed view method instead.

use layout_base::engine::scroll::scroll_source::NativeScrollResult;
pub use layout_base::layout_engine::FormControlMutation;

use crate::LayoutEngine;

/// Borrowed form-control routes over the resident LayoutObject tree.
// Kept: embedders implement this query surface for their own resident state.
pub trait FormControlQueries {
    /// ListBoxSelectType::ScrollToOptionTask, select_type.cc:1720-1754.
    fn ScrollSelectOptionIntoView(&mut self, container: u64, option: u64) -> NativeScrollResult;
}

impl LayoutEngine {
    #[inline]
    pub fn FormControl(&mut self) -> &mut dyn FormControlQueries {
        self
    }
}

impl FormControlQueries for LayoutEngine {
    #[inline]
    fn ScrollSelectOptionIntoView(&mut self, container: u64, option: u64) -> NativeScrollResult {
        self.engine.ScrollSelectOptionIntoView(container, option)
    }
}
