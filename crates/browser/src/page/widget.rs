//! The local root's WebFrameWidget (WebFrameWidgetImpl / WidgetBase): its
//! BeginFrame source and the begin-main-frame request the Page's owners
//! make through it (WidgetBase::RequestAnimationAfterDelay,
//! LayerTreeView::SetNeedsBeginFrame). The compositor half moves here with
//! the LayerTreeView.
use super::*;
use foundation::begin_frame::BeginFrameSource;

#[derive(Default)]
pub(super) struct PageBeginFrame {
    pub(super) source: Option<Arc<dyn BeginFrameSource>>,
    pub(super) dispatched: Vec<DispatchedFrameInput>,
    pub(super) requested: bool,
    pub(super) executing: bool,
    pub(super) last_frame: Option<(u64, u64)>,
}
impl Page {
    pub(crate) fn SetBeginFrameSource(&mut self, source: Option<Arc<dyn BeginFrameSource>>) {
        *self.state.begin_frame_source.borrow_mut() = source.clone();
        self.state.has_begin_frame_source.set(source.is_some());
        if let Some(scripts) = self.MainWindow() {
            scripts.SetBeginFrameSource(source.clone());
        }
        self.begin_frame.source = source;
        self.begin_frame.requested = false;
        self.begin_frame.last_frame = None;
        self.RequestBeginFrameIfNeeded();
    }
    pub(super) fn RequestBeginFrameIfNeeded(&mut self) {
        if self.begin_frame.executing {
            return;
        }
        // Render-blocking styles/parser readiness is advanced by ordinary
        // loading tasks. Re-requesting an unrenderable dirty page each tick
        // cannot advance that work and must not compete with its task queue.
        // Once readiness changes, the next task reaches UpdateFrameIfNeeded.
        // Before the first PaintArtifact exists, cc has no active tree to
        // animate. Page readiness owns that first BeginMainFrame; admitting
        // cc's internal demand earlier can leave this owner-side request bit
        // attached to a no-update bootstrap transaction.
        // An external compositor owns its physical BeginFrame demand on the
        // impl sequence.  Routing that demand back through Page's source would
        // turn a compositor-only animation into ProxyMain::SetNeedsCommit:
        // Scheduler would wait for an empty BeginMainFrame before drawing the
        // active tree.  The embedding already keeps the physical source armed
        // while its resident compositor reports NeedsBeginFrames().  Only the
        // in-Page compositor needs this document-side forwarding path.
        let compositor_demand = !self.external_compositor
            && self.frame.is_some()
            && self.state.SynchronousPresenterNeedsBeginFrames();
        let demand = compositor_demand
            || (self.IsRenderingReady()
                && (self.MainThreadEventQueue().NeedsBeginFrame()
                    || self.state.dirty.get()
                    || self.hover_state_dirty
                    || (self.MainWindow().is_some()
                        && self.state.HasPendingScrollEvents())))
            || self.state.animation_begin_frame_requested.get()
            || self.state.MainDocument().Resources().expect("main Document resources").HasAnimatedImages()
            || self
                .MainWindow()
                .is_some_and(|scripts| scripts.HasPendingAnimationFrames());
        if demand {
            if let Some(source) = &self.begin_frame.source {
                // The source owns request coalescing. A SetNeedsCommit request
                // can be absorbed by an already-pending compositor transaction
                // without delivering a BeginMainFrame to this Page; in that
                // case the local bit remains set, but later dirty work must be
                // allowed to restate its demand. Real sources are idempotent
                // while a physical pulse is pending.
                self.begin_frame.requested = true;
                source.request_begin_frame();
            }
        }
    }
    /// Whether this call is outside the rendering opportunity of a Page with
    /// a BeginFrameSource, so `DeferLifecycleForBeginFrame` will defer it.
    pub(super) fn LifecycleDeferredForBeginFrame(&self) -> bool {
        self.begin_frame.source.is_some() && !self.begin_frame.executing
    }
    pub(super) fn DeferLifecycleForBeginFrame(&mut self) -> bool {
        if self.LifecycleDeferredForBeginFrame() {
            self.RequestBeginFrameIfNeeded();
            true
        } else {
            false
        }
    }
}
