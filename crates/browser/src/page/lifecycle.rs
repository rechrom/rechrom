//! The Page's rendering lifecycle entry points, one place for the calls the
//! engines ask for. `LocalFrameView` is the frame view each bound Document's
//! `DocumentLifecycle` reaches for Document::UpdateStyleAndLayout* (Blink
//! LocalFrameView): the root document runs the Page's own Style and Layout,
//! a child document runs its frame's focus layout inside its parent's layout.

use super::{local_frame::LocalFrame, local_frame::LocalFrameRuntime, PageState};
use std::rc::{Rc, Weak};

pub(super) enum LocalFrameView {
    Root(Weak<PageState>),
    Child(Weak<LocalFrame>, Weak<LocalFrameRuntime>),
}

impl LocalFrameView {
    /// LocalFrame::SetView for the Document `lifecycle` belongs to.
    pub(super) fn Install(
        view: Self,
        lifecycle: &dom::document_lifecycle::DocumentLifecycle,
    ) {
        lifecycle.SetUpdateHost(Rc::new(view));
    }

    fn Run(&self, root: impl FnOnce(&PageState)) {
        match self {
            Self::Root(page) => {
                if let Some(page) = page.upgrade() {
                    root(&page);
                }
            }
            // A child Document's style, layout tree and layout run as one
            // update inside its parent's layout (EnsureFocusLayout).
            Self::Child(frame, runtime) => {
                if let (Some(frame), Some(runtime)) = (frame.upgrade(), runtime.upgrade()) {
                    frame.EnsureFocusLayout(&runtime);
                }
            }
        }
    }
}

#[allow(non_snake_case)]
impl dom::document_lifecycle::DocumentUpdateHost for LocalFrameView {
    fn UpdateStyleAndLayoutTree(&self) {
        self.Run(|page| page.ResolveStyles());
    }
    fn UpdateStyleAndLayout(&self) {
        self.Run(|page| page.EnsureLayoutOutput());
    }
    fn UpdateStyleAndLayoutForNode(&self, node_id: u64) {
        self.Run(|page| {
            page.EnsureLayoutOutputForNode(node_id);
        });
    }
}
