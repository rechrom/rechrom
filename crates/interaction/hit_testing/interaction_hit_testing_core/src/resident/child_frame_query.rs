//! Prepared same-local-root leases for LayoutEmbeddedContent's child query.
//!
//! Chromium layout_embedded_content.cc:236-277 reads the live LocalFrameView
//! and enters its LayoutView::HitTestNoLifecycleUpdate (layout_view.cc:160-231).
//! Frame construction/lifecycle and LayoutView's cache remain with those owners;
//! this adapter never prepares lifecycle, calls Page, or copies a frame tree.
use crate::resident::traversal::HitTestEngines;
use crate::core::layout::{
    hit_test_location::HitTestLocation, hit_test_result::HitTestResultRequest,
    layout_embedded_content_hit_test::{
        ChildFrameHitTestResult, LocalChildFrameFacts, LocalChildFrameHitTest,
    },
    native_hit_test::NativeHitTestRequiredPort,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalChildFrameIdentity {
    pub frame: u64,
    pub local_root: u64,
    pub document_generation: u64,
}


impl<T: LocalChildFrameHitTest + ?Sized> LocalChildFrameHitTest for &T {
    fn Facts(&self) -> Result<LocalChildFrameFacts, NativeHitTestRequiredPort> {
        (**self).Facts()
    }
    fn HitTestNoLifecycleUpdate<'r>(
        &self,
        location: &HitTestLocation,
        request: &HitTestResultRequest<'r, ()>,
    ) -> Result<ChildFrameHitTestResult<'r>, NativeHitTestRequiredPort> {
        (**self).HitTestNoLifecycleUpdate(location, request)
    }
}

/// Lookup through the embedding's existing same-local-root Frame owner. This
/// port borrows prepared leases; it does not retain an alternate frame index.
// Kept: embedder service; the Page (browser) prepares child frames (plus the
// Unavailable impl for frames without children).
pub trait PreparedLocalChildFrameQueries {
    fn ForFrame<'q>(
        &'q self,
        frame_identity: u64,
        traversal: &'q HitTestEngines,
    ) -> Result<Box<dyn LocalChildFrameHitTest + 'q>, NativeHitTestRequiredPort>;
}

/// Explicit assembly for a host that has not constructed local child Frames.
/// If DOM ever contains a real local Frame, this rejects its missing query
/// owner. Only DOM's actual absent/remote Frame classification is NoLocalFrame.
pub struct UnavailableLocalChildFrameQueries;
impl PreparedLocalChildFrameQueries for UnavailableLocalChildFrameQueries {
    fn ForFrame<'q>(
        &'q self,
        frame_identity: u64,
        _traversal: &'q HitTestEngines,
    ) -> Result<Box<dyn LocalChildFrameHitTest + 'q>, NativeHitTestRequiredPort> {
        Err(NativeHitTestRequiredPort::LocalChildFrame { frame_identity })
    }
}
