//! LocalDOMWindow::performance and FrameWidget presentation-promise assembly.
//! Source WindowPerformance owns entries/responsiveness; the widget owns only
//! its original weak callbacks, including callbacks from retired Documents.
use super::*;
use interaction::{
    embedder::timing::{
        WidgetPresentationTiming, PresentationTimeRequest, PresentationTimingDetails,
    },
    performance::{EventTimingEnvironment, WindowPerformance},
    events::TimeTicks,
};

pub(super) struct PageEventTimingWidget {
    timing: RefCell<WidgetPresentationTiming>,
    requests: RefCell<Vec<u64>>,
}
impl Default for PageEventTimingWidget {
    fn default() -> Self {
        Self {
            timing: RefCell::new(WidgetPresentationTiming::new()),
            requests: Default::default(),
        }
    }
}
impl PageEventTimingWidget {
    /// WebFrameWidgetImpl::NotifyPresentationTime(callback) for the frame
    /// owners other than WindowPerformance (PaintTiming and the paint
    /// timing detectors): the callback rides the same swap promise as the
    /// Event Timing requests (`TakeEventTimingPresentationRequests`).
    pub(super) fn RegisterPresentationCallback(
        &self,
        callback: interaction::embedder::timing::PresentationTimeCallback,
    ) {
        let id = self.timing.borrow_mut().RegisterCallback(callback);
        self.requests.borrow_mut().push(id);
    }
}
struct WindowEventTimingEnvironment {
    artificial_pointer_event_fallback: bool,
    /// The frame tree of the Window's frame (LocalDOMWindow::GetFrame).
    domain: Weak<super::local_frame::FrameTree>,
    document: Weak<DocumentEngine>,
    identity: dom::Node,
    frame: u64,
    clock: Arc<PageCompositorExecutor>,
    widget: Weak<PageEventTimingWidget>,
}
impl WindowEventTimingEnvironment {
    fn Document(&self) -> Option<Rc<DocumentEngine>> {
        self.document
            .upgrade()
            .filter(|document| document.borrow().GetDocument().RootHandle() == self.identity)
    }
    fn ResourceWallTime(&self, time: std::time::Instant) -> Option<i64> {
        let document = self.Document()?;
        let owner = document.borrow();
        let timing = owner.GetDocument().DocumentLoaderLoadTiming()?;
        timing.ReferenceMonotonicTime()?;
        Some(timing.MonotonicTimeToPseudoWallMicroseconds(Some(time)))
    }
}
impl EventTimingEnvironment for WindowEventTimingEnvironment {
    fn UseArtificialPointerEventFallback(&self) -> bool {
        self.artificial_pointer_event_fallback
    }
    fn MonotonicTimeToPseudoWallMicroseconds(&self, time: TimeTicks) -> Option<i64> {
        if time.is_null() {
            return Some(0);
        }
        // Convert through the same injected Page clock, never a new epoch.
        let delta = time.ToInternalValue().checked_sub(60 * 60 * 1_000_000)?;
        let instant = if delta >= 0 {
            self.clock
                .origin
                .checked_add(std::time::Duration::from_micros(delta as u64))?
        } else {
            self.clock
                .origin
                .checked_sub(std::time::Duration::from_micros(delta.unsigned_abs()))?
        };
        self.ResourceWallTime(instant)
    }
    fn ResourceTimeToPseudoWallMicroseconds(&self, time: std::time::Instant) -> Option<i64> {
        self.ResourceWallTime(time)
    }
    fn HasFrame(&self) -> bool {
        let (Some(domain), Some(document)) = (self.domain.upgrade(), self.Document()) else {
            return false;
        };
        domain
            .Document(self.frame)
            .is_some_and(|current| Rc::ptr_eq(&current, &document))
            && document.borrow().GetDocument().IsActive()
    }
    fn IsContextDestroyed(&self) -> bool {
        self.Document()
            .is_none_or(|document| document.borrow().GetDocument().IsContextDestroyed())
    }
    fn IsContextPaused(&self) -> bool {
        self.Document()
            .is_some_and(|document| document.borrow().GetDocument().IsContextPaused())
    }
    fn NotifyPresentationTime(
        &self,
        performance: &Rc<WindowPerformance>,
        request: PresentationTimeRequest,
    ) {
        if let Some(widget) = self.widget.upgrade() {
            let id = widget.timing.borrow_mut().Register(performance, request);
            widget.requests.borrow_mut().push(id);
        }
    }
}
impl super::local_frame::LocalFrame {
    /// WindowPerformance's environment for this frame's Document
    /// `document`: the frame's event clock and the local root widget's
    /// presentation timing (LocalDOMWindow::performance of the frame's
    /// Window, the main frame's as an iframe's).
    pub(super) fn BindWindowEventTiming(
        &self,
        document: &Rc<DocumentEngine>,
        timing: &webapi::realm_global::WindowPerformanceTiming,
    ) {
        let (Some(page), Some(tree)) = (self.Page(), self.Tree()) else {
            return;
        };
        let environment = Rc::new(WindowEventTimingEnvironment {
            artificial_pointer_event_fallback: page.settings.input.artificial_pointer_event_fallback,
            domain: Rc::downgrade(&tree),
            document: Rc::downgrade(document),
            frame: self.state.Identity(),
            identity: document.borrow().GetDocument().RootHandle(),
            clock: page.compositor_executor.clone(),
            widget: Rc::downgrade(&page.event_timing_widget),
        });
        if let Some(performance) = timing.ExistingEventTimingSource() {
            performance.RebindEnvironmentForInitialWindowReuse(environment);
        } else {
            // WindowPerformance's constructor reads GetPage()->IsPageVisible()
            // for its first visibility-state entry (window_performance.cc:
            // 315-316).
            timing.SetInitialPageVisible(page.performance_visible.get());
            use interaction::input_events::HostInputClock;
            let origin = page
                .compositor_executor
                .TimeForInstant(timing.MonotonicOrigin());
            timing.BindEventTimingEnvironment(
                page.InteractionEventClock(),
                environment,
                origin,
                document
                    .borrow()
                    .GetDocument()
                    .ExecutionContextIsolation()
                    .CrossOriginIsolatedCapability(),
            );
        }
    }
}
impl super::local_frame::FrameTree {
    /// Every local frame's WindowPerformance, the main frame's first.
    pub(super) fn ForEachWindowPerformance(&self, mut callback: impl FnMut(&Rc<WindowPerformance>)) {
        for frame in self.FramesInTreeOrder() {
            if let Some(performance) = frame
                .window_performance_timing
                .borrow()
                .ExistingEventTimingSource()
            {
                callback(&performance);
            }
        }
    }
}
impl Page {
    pub(crate) fn EventTimingDidCommit(&self, time: std::time::Instant) {
        let time = self.state.CompositorClock().InputTime(time);
        // WindowPerformance::SetCommitFinishTimeStampForPendingEvents of
        // every local frame's Window (the main frame's creates its source).
        self.state
            .MainWindowPerformanceTiming()
            .EventTimingSource()
            .SetCommitFinishTimeStampForPendingEvents(time);
        let main = Rc::as_ptr(&self.state.FrameTree().main_frame);
        for frame in self.state.FrameTree().FramesInTreeOrder() {
            if Rc::as_ptr(&frame) == main {
                continue;
            }
            if let Some(performance) = frame
                .window_performance_timing
                .borrow()
                .ExistingEventTimingSource()
            {
                performance.SetCommitFinishTimeStampForPendingEvents(time);
            }
        }
    }
    /// Move only promise identities across the document/impl sequence boundary.
    pub fn TakeEventTimingPresentationRequests(&self) -> Vec<u64> {
        std::mem::take(&mut *self.state.event_timing_widget.requests.borrow_mut())
    }
    pub fn EventTimingDidSwap(
        &self,
        requests: Vec<u64>,
        frame_token: u32,
        swap_time: std::time::Instant,
    ) {
        let time = self.state.CompositorClock().InputTime(swap_time);
        let mut widget = self.state.event_timing_widget.timing.borrow_mut();
        for request in requests {
            widget.DidSwap(request, frame_token, time);
        }
    }
    pub fn EventTimingDidNotSwap(&self, requests: Vec<u64>, time: std::time::Instant) {
        let time = self.state.CompositorClock().InputTime(time);
        let callbacks = {
            let mut widget = self.state.event_timing_widget.timing.borrow_mut();
            requests
                .into_iter()
                .filter_map(|request| widget.TakeDidNotSwapCallback(request, time))
                .collect::<Vec<_>>()
        };
        for callback in callbacks {
            callback.Run();
        }
    }
    pub fn EventTimingDidPresent(&self, feedback: PageFramePresentationFeedback) {
        // A frame whose presentation has no timestamp (an offscreen target,
        // a backend without presentation times, a frame discarded before
        // presentation) still resolves its swap promises: cc runs the
        // presentation callbacks with the failure feedback
        // (gfx::PresentationFeedback::Failure), and the callbacks fall back
        // to the frame's swap time (PaintTiming::ReportPresentationTime's
        // swap-fail time; WidgetPresentationTiming::TakePresentedCallbacks
        // uses the swap time for a null timestamp).
        let timestamp = match feedback.outcome {
            PagePresentationOutcome::Presented { timestamp, .. } => {
                self.state.CompositorClock().InputTime(timestamp)
            }
            PagePresentationOutcome::Unavailable(_) => TimeTicks::new(),
        };
        let details = PresentationTimingDetails {
            timestamp,
            actual_frame_source_id: feedback.frame_id.source_id,
            manual_begin_frame: false,
            actual_source_is_manual: false,
            ignore_unexpected_frame_source: false,
        };
        let callbacks = self
            .state
            .event_timing_widget
            .timing
            .borrow_mut()
            .TakePresentedCallbacks(feedback.frame_token, details);
        for callback in callbacks {
            callback.Run();
        }
    }
}
