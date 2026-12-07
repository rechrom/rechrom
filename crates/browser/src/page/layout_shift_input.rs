//! LocalFrameView's retained LayoutShiftTracker input owner and its document
//! kInternalDefault timer. Chromium layout_shift_tracker.cc:708-788,900-909.
use super::{
    local_frame::{FrameTree, LocalFrame},
    native_event_handler_host, popup_tasks,
};
use dom_values::popup_types::PopupTaskId;
use interaction::{
    embedder::timing::{LayoutShiftInputTimer, LayoutShiftInputTracker},
    input_events::web::WebInputEventPayload,
};
use std::{
    cell::Cell,
    rc::{Rc, Weak},
    time::Duration,
};

pub(super) struct PageLayoutShiftInputTracker {
    domain: Weak<FrameTree>,
    frame: u64,
    document: dom::Node,
    tracker: LayoutShiftInputTracker,
}

impl PageLayoutShiftInputTracker {
    pub(super) fn new(domain: &Rc<FrameTree>, frame: u64) -> Rc<Self> {
        let main_frame = &domain.main_frame;
        let page = main_frame.Page().expect("LayoutShiftTracker Page");
        let document = domain
            .Document(frame)
            .expect("LayoutShiftTracker Document")
            .borrow()
            .GetDocument()
            .RootHandle();
        let timer = Rc::new(PageLayoutShiftInputTimer {
            frame: Rc::downgrade(main_frame),
            root_document: main_frame
                .CurrentDocument()
                .expect("LayoutShiftTracker root Document")
                .document
                .borrow()
                .GetDocument()
                .RootHandle(),
            active: Cell::new(None),
        });
        Rc::new(Self {
            domain: Rc::downgrade(domain),
            frame,
            document,
            // TimestampBasedCLSTracking is experimental in Chromium. Preserve
            // its default document-task timer branch for normal Page input.
            tracker: LayoutShiftInputTracker::new(page.InteractionEventClock(), timer, false),
        })
    }
}

impl native_event_handler_host::LayoutShiftInputTracker for PageLayoutShiftInputTracker {
    fn NotifyInput(&self, event: &dyn WebInputEventPayload) {
        assert!(
            self.CurrentDocumentMatches(),
            "LayoutShiftTracker belongs to current Document"
        );
        self.tracker.NotifyInput(event);
    }

    fn CurrentDocumentMatches(&self) -> bool {
        self.domain
            .upgrade()
            .and_then(|domain| domain.Document(self.frame))
            .is_some_and(|document| document.borrow().GetDocument().RootHandle() == self.document)
    }
}

struct PageLayoutShiftInputTimer {
    /// The local root whose Page task runner the timer posts to
    /// (LocalFrame::GetTaskRunner, kInternalDefault).
    frame: Weak<LocalFrame>,
    root_document: dom::Node,
    active: Cell<Option<PopupTaskId>>,
}

impl LayoutShiftInputTimer for PageLayoutShiftInputTimer {
    fn StartOneShot(&self, delay: Duration) {
        self.Stop();
        let page = self
            .frame
            .upgrade()
            .and_then(|frame| frame.Page())
            .expect("attached LayoutShiftTracker task runner");
        let id = page.popup_tasks.Post(
            self.root_document.clone(),
            delay.as_secs_f64(),
            popup_tasks::PageInteractionTask::LayoutShiftInputTimer,
        );
        self.active.set(Some(id));
    }
    fn IsActive(&self) -> bool {
        self.active.get().is_some_and(|id| {
            self.frame
                .upgrade()
                .and_then(|frame| frame.Page())
                .is_some_and(|page| page.popup_tasks.IsScheduled(id))
        })
    }
    fn Stop(&self) {
        if let Some(id) = self.active.take() {
            if let Some(page) = self.frame.upgrade().and_then(|frame| frame.Page()) {
                page.popup_tasks.Cancel(id);
            }
        }
    }
}
impl Drop for PageLayoutShiftInputTimer {
    fn drop(&mut self) {
        self.Stop();
    }
}
