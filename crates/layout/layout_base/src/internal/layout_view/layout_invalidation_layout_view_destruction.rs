//! LayoutView-owned anonymous page teardown belongs to tree invalidation.

use super::*;

// cpp: layoutng/internal/layout_view_layout.cc:194-202
#[inline(never)]
pub(super) fn LayoutViewWillBeDestroyed(view: &mut LayoutView) {
    view.CheckIsNotDestroyed();
    view.DestroyAnonymousPageLayoutObjects();
    view.base_.WillBeDestroyed();
    // Child teardown still needs package virtuals. Once it finishes, a
    // detached view awaiting GC must not keep the document's engines alive.
    view.registry = None;
}

impl LayoutView {
    // Blink core/frame/local_frame_view.cc:3586-3588,3661-3667 and
    // core/layout/pagination_state.cc:36-41. The view owns these anonymous
    // blocks until the page sequence is replaced or the view is detached.
    pub(crate) fn DestroyAnonymousPageLayoutObjects(&mut self) {
        for object in self.anonymous_page_objects_.iter() {
            let object = object.Get();
            if !unsafe { &*object }.BeingDestroyed() {
                unsafe { &mut *object }.Destroy();
            }
        }
        self.anonymous_page_objects_.clear();
    }
}
