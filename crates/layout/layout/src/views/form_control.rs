//! Form controls send frame inputs, including ListBoxSelectType::ScrollToOptionTask.

use layout_base::engine::scroll::scroll_source::NativeScrollResult;
pub use layout_base::layout_engine::FormControlMutation;

use crate::LayoutEngine;

/// Borrowed form-control routes over the resident LayoutObject tree.
impl LayoutEngine {
    #[inline]
    pub(crate) fn ScrollSelectOptionIntoView(&mut self, container: u64, option: u64) -> NativeScrollResult {
        self.engine.ScrollSelectOptionIntoView(container, option)
    }
}
