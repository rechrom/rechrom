//! Page task-runner assembly for weak Document popup tasks.
//! Source: element.cc:12910-12977 (kMiscPlatformAPI delayed cancellable tasks),
//! html_dialog_element.cc:272-291 (live bounding-client-rect query).
//! Interaction owns the task bodies; Page selects one due ordinary task and
//! lends the current dispatcher only while that task runs.
use super::*;
use dom_values::popup_types::PopupTaskId;
use interaction::embedder::event_handler::LocalFrameViewScrollableAreas;
use interaction::{
    embedder::popup::{InstallPopupLifecycleServices, PointerDomError, PopupLifecycleServices},
    mutation::PopupTask,
};
use interaction::{
    embedder::event_handler::{EventHandlerTaskRunner, EventHandlerTimerKind},
    mutation::EventHandlerTimerTask,
};
use std::time::{Duration, Instant};

#[derive(Clone)]
pub(super) enum PageInteractionTask {
    // layout_shift_tracker.h:187: TimerFired is empty. Taking this ordinary
    // task expires the one-shot retained by LayoutShiftInputTracker.
    LayoutShiftInputTimer,
    EventHandler {
        frame: u64,
        document_generation: u64,
        task: EventHandlerTimerTask,
    },
    FormRestore(Rc<RefCell<Option<Box<dyn FnOnce()>>>>),
    FormNavigation(Rc<RefCell<Option<Box<dyn FnOnce()>>>>),
    AnchorNavigation(Rc<RefCell<Option<Box<dyn FnOnce()>>>>),
    SelectionAutoscroll(interaction::events::TimeTicks),

    DirectoryFilesChosen {
        target: u64,
        files: Result<Vec<Arc<fileapi::File>>, fileapi::NativeFileError>,
    },
    SystemDragTarget {
        event: Arc<interaction::input_events::web::WebMouseEvent>,
        action: interaction::mutation::DragTargetAction,
        result: Rc<
            Cell<Option<interaction::mutation::DragTargetOperation>>,
        >,
    },
    SystemDragEnd {
        event: Arc<interaction::input_events::web::WebMouseEvent>,
        operation: interaction::mutation::DragOperation,
    },
    Popup(PopupTask),
    Scrollbar(interaction::mutation::ScrollbarTimerTask),
    ChildScrollbar {
        frame: u64,
        generation: u64,
        task: interaction::mutation::ScrollbarTimerTask,
    },
}

impl PageInteractionTask {
    /// Runs this task through `advance` when it is an interaction task (the
    /// engine owns its body). Page tasks (layout-shift timer, closure tasks,
    /// child scrollbar routing) come back unchanged.
    pub(super) fn AdvanceInteraction(
        self,
        advance: &mut dyn FnMut(
            interaction::mutation::InteractionMutation<'_>,
        ) -> Result<
            interaction::output::InteractionResult,
            interaction::output::InteractionError,
        >,
    ) -> Result<io::Result<()>, Self> {
        use interaction::mutation::InteractionMutation as M;
        let result = match self {
            PageInteractionTask::EventHandler { task, .. } => advance(M::EventHandlerTimer(&task)),
            PageInteractionTask::SelectionAutoscroll(now) => advance(M::SelectionAutoscroll(now)),
            PageInteractionTask::DirectoryFilesChosen { target, files } => {
                advance(M::DirectoryFilesChosen {
                    node: target,
                    files,
                })
            }
            PageInteractionTask::SystemDragTarget {
                event,
                action,
                result,
            } => advance(M::DragTarget {
                event: &event,
                action: &action,
                result: &result,
            }),
            PageInteractionTask::SystemDragEnd { event, operation } => {
                advance(M::DragSourceEnded {
                    event: &event,
                    operation,
                })
            }
            PageInteractionTask::Popup(task) => advance(M::PopupTask(task)),
            PageInteractionTask::Scrollbar(task) => advance(M::ScrollbarTimer(task)),
            task @ (PageInteractionTask::LayoutShiftInputTimer
            | PageInteractionTask::FormRestore(_)
            | PageInteractionTask::FormNavigation(_)
            | PageInteractionTask::AnchorNavigation(_)
            | PageInteractionTask::ChildScrollbar { .. }) => return Err(task),
        };
        Ok(result.map(|_| ()).map_err(io::Error::other))
    }
}

pub(super) fn PopupMutationError(error: PointerDomError) -> dom::dom_mutation::DOMMutationError {
    // Preserve the native diagnostic while the established DOM mutation ABI
    // carries its static DOMException message to the script binding.
    eprintln!("rechrom-popup-error\t{error}");
    dom::error::DOMException {
        kind: dom::error::DOMExceptionKind::InvalidStateError,
        message: "popup lifecycle mutation failed",
    }
}

struct ScheduledPopupTask {
    document: dom::Node,
    deadline: Option<Instant>,
    task: PageInteractionTask,
}

#[derive(Default)]
pub(super) struct PagePopupTasks {
    next_id: Cell<u64>,
    tasks: RefCell<HashMap<u64, ScheduledPopupTask>>,
    ready_order: RefCell<BTreeMap<(Instant, u64), ()>>,
}
impl PagePopupTasks {
    pub(super) fn IsScheduled(&self, task: PopupTaskId) -> bool {
        self.tasks.borrow().contains_key(&task.0)
    }
    pub(super) fn Post(
        &self,
        document: dom::Node,
        delay_seconds: f64,
        task: PageInteractionTask,
    ) -> PopupTaskId {
        assert!(delay_seconds.is_finite() && delay_seconds >= 0.0);
        let id = self
            .next_id
            .get()
            .checked_add(1)
            .expect("popup task id exhausted");
        self.next_id.set(id);
        // A CSS delay can exceed the host Instant range. Such a source task
        // remains cancellable but cannot become due in this clock domain.
        let deadline = Duration::try_from_secs_f64(delay_seconds)
            .ok()
            .and_then(|delay| Instant::now().checked_add(delay));
        self.tasks.borrow_mut().insert(
            id,
            ScheduledPopupTask {
                document,
                deadline,
                task,
            },
        );
        if let Some(deadline) = deadline {
            self.ready_order.borrow_mut().insert((deadline, id), ());
        }
        PopupTaskId(id)
    }
    pub(super) fn Cancel(&self, id: PopupTaskId) {
        if let Some(task) = self.tasks.borrow_mut().remove(&id.0) {
            if let Some(deadline) = task.deadline {
                self.ready_order.borrow_mut().remove(&(deadline, id.0));
            }
        }
    }
    pub(super) fn NextDeadline(&self) -> Option<Instant> {
        self.ready_order
            .borrow()
            .first_key_value()
            .map(|((deadline, _), _)| *deadline)
    }
    fn TakeDue(&self, now: Instant) -> Option<ScheduledPopupTask> {
        let key = self
            .ready_order
            .borrow()
            .first_key_value()
            .map(|(key, _)| *key)?;
        if key.0 > now {
            return None;
        }
        self.ready_order.borrow_mut().remove(&key);
        self.tasks.borrow_mut().remove(&key.1)
    }
    fn RetainDocument(&self, document: dom::Node) {
        let expired: Vec<_> = self
            .tasks
            .borrow()
            .iter()
            .filter_map(|(id, task)| (task.document != document).then_some(PopupTaskId(*id)))
            .collect();
        for id in expired {
            self.Cancel(id);
        }
    }
}

/// One retained task-runner connection per LocalFrame Document. The source
/// EventHandlerState owns generations; Browser owns only cancellable tokens.
pub(super) struct NativeEventHandlerTimerServices {
    domain: Weak<super::local_frame::FrameTree>,
    frame: u64,
    document: dom::Node,
    active: [Cell<Option<PopupTaskId>>; 3],
}
impl NativeEventHandlerTimerServices {
    pub(super) fn new(domain: &Rc<super::local_frame::FrameTree>, frame: u64) -> Rc<Self> {
        Rc::new(Self {
            domain: Rc::downgrade(domain),
            frame,
            document: domain
                .Document(frame)
                .expect("timer Document")
                .borrow()
                .GetDocument()
                .RootHandle(),
            active: Default::default(),
        })
    }
    fn Index(kind: EventHandlerTimerKind) -> usize {
        match kind {
            EventHandlerTimerKind::Hover => 0,
            EventHandlerTimerKind::CursorUpdate => 1,
            EventHandlerTimerKind::ActiveInterval => 2,
        }
    }
}
impl EventHandlerTaskRunner for NativeEventHandlerTimerServices {
    fn Stop(&self, kind: EventHandlerTimerKind) {
        if let Some(task) = self.active[Self::Index(kind)].take() {
            if let Some(page) = self
                .domain
                .upgrade()
                .and_then(|domain| domain.main_frame.Page())
            {
                page.popup_tasks.Cancel(task);
            }
        }
    }
    fn IsActive(&self, kind: EventHandlerTimerKind) -> bool {
        self.active[Self::Index(kind)].get().is_some_and(|task| {
            self.domain
                .upgrade()
                .and_then(|domain| domain.main_frame.Page())
                .is_some_and(|page| page.popup_tasks.IsScheduled(task))
        })
    }
    fn StartOneShot(&self, task: EventHandlerTimerTask, delay: Duration) {
        self.Stop(task.kind);
        let domain = self
            .domain
            .upgrade()
            .expect("live EventHandler task runner");
        let document = domain
            .Document(self.frame)
            .expect("attached timer Document");
        assert_eq!(
            document.borrow().GetDocument().RootHandle(),
            self.document,
            "timer owner belongs to current Document"
        );
        let page = domain
            .main_frame
            .Page()
            .expect("live EventHandler Page task runner");
        let generation = domain
            .Frame(self.frame)
            .map_or(0, |frame| frame.generation.get());
        let index = Self::Index(task.kind);
        // The Page's popup task queue is keyed by the main frame's Document.
        let root_document = domain
            .Document(domain.root)
            .expect("live main Document")
            .borrow()
            .GetDocument()
            .RootHandle();
        let token = page.popup_tasks.Post(
            root_document,
            delay.as_secs_f64(),
            PageInteractionTask::EventHandler {
                frame: self.frame,
                document_generation: generation,
                task,
            },
        );
        self.active[index].set(Some(token));
    }
}
impl Drop for NativeEventHandlerTimerServices {
    fn drop(&mut self) {
        for kind in [
            EventHandlerTimerKind::Hover,
            EventHandlerTimerKind::CursorUpdate,
            EventHandlerTimerKind::ActiveInterval,
        ] {
            self.Stop(kind);
        }
    }
}

/// The main frame Document's popup lifecycle services (Element's popover and
/// dialog task runner and geometry queries).
struct PagePopupLifecycleServices {
    frame: Weak<super::local_frame::LocalFrame>,
    document: dom::Node,
}
impl PagePopupLifecycleServices {
    /// The frame and its current Document, while that is still the active
    /// Document the services were installed for.
    fn Owners(
        &self,
    ) -> Result<(Rc<super::local_frame::LocalFrame>, Rc<FrameDocument>), PointerDomError> {
        let detached = || PointerDomError::Lifecycle("popup Document is detached".into());
        let frame = self.frame.upgrade().ok_or_else(detached)?;
        let tree = frame.Tree().ok_or_else(detached)?;
        let main = tree.FrameDocument(tree.root).ok_or_else(detached)?;
        let current = {
            let owner = main.document.borrow();
            owner.GetDocument().RootHandle() == self.document && owner.GetDocument().IsActive()
        };
        if !current {
            return Err(detached());
        }
        Ok((frame, main))
    }
    /// Document::UpdateStyleAndLayoutForNode over the main frame's Document.
    fn EnsureLayoutForNode(
        &self,
        node: u64,
    ) -> Result<Rc<FrameDocument>, PointerDomError> {
        let (frame, main) = self.Owners()?;
        frame
            .Page()
            .ok_or_else(|| PointerDomError::Lifecycle("popup Document is detached".into()))?
            .EnsureLayoutOutputForNode(node);
        Ok(main)
    }
}
impl PopupLifecycleServices for PagePopupLifecycleServices {
    fn PostTask(&self, delay_seconds: f64, task: PopupTask) -> PopupTaskId {
        let (frame, _) = self.Owners().expect("live popup task runner");
        frame
            .Page()
            .expect("live popup task runner")
            .popup_tasks
            .Post(
                self.document,
                delay_seconds,
                PageInteractionTask::Popup(task),
            )
    }
    fn CancelTask(&self, task: PopupTaskId) {
        if let Some(page) = self.frame.upgrade().and_then(|frame| frame.Page()) {
            page.popup_tasks.Cancel(task);
        }
    }
    fn DialogRectContains(&self, node: u64, x: f64, y: f64) -> Result<bool, PointerDomError> {
        let main = self.EnsureLayoutForNode(node)?;
        let _document_lease = super::LeaseLayoutDocument(&main.document);
        let layout = main.layout.borrow();
        let output = layout
            .Query().Output()
            .ok_or(PointerDomError::MissingDialogGeometry(node))?;
        let Some(node) = output.Node(node) else {
            // Element::GetBoundingClientRect returns an empty DOMRect when
            // the element has no associated layout object.
            return Ok(false);
        };
        let zoom = main.constraints.borrow().layout_zoom_factor as f32;
        let standardized_zoom = main
            .document
            .borrow()
            .GetDocument()
            .StandardizedBrowserZoomEnabled();
        let rect = node.HTMLBoundingClientRectForDocument(zoom, standardized_zoom);
        Ok(x >= rect.x() as f64
            && x < rect.right() as f64
            && y >= rect.y() as f64
            && y < rect.bottom() as f64)
    }
    fn AbsoluteQuads(
        &self,
        node: u64,
    ) -> Result<Option<Vec<gfx::QuadF>>, PointerDomError> {
        let main = self.EnsureLayoutForNode(node)?;
        let _document_lease = super::LeaseLayoutDocument(&main.document);
        let layout = main.layout.borrow();
        let output = layout
            .Query().Output()
            .ok_or(PointerDomError::MissingDialogGeometry(node))?;
        Ok(output.Node(node).map(|node| node.AbsoluteQuads()))
    }
}

/// The main frame's view scrollable areas, held by Page code that has not yet
/// moved to the main frame's `FrameClient`; every call is the client's.
pub(super) struct PageFrameViewScrollableAreas(Rc<FrameClient>);
impl PageFrameViewScrollableAreas {
    pub(super) fn new(state: &Rc<PageState>) -> Self {
        Self(FrameClient::For(&state.FrameTree().main_frame))
    }
}
struct PageGestureScrollableArea {
    area: layout::queries::NativeRegisteredScrollableArea,
    animators: Option<
        Rc<interaction::embedder::scroll::UserScrollAnimatorRegistry>,
    >,
}
impl interaction::embedder::event_handler::GestureScrollableArea
    for PageGestureScrollableArea
{
    fn ScrollsOverflow(&self) -> bool {
        self.area.ScrollsOverflow()
    }
    fn CancelScrollAnimation(&self) {
        // ScrollableArea::CancelScrollAnimation cancels the existing user
        // animator only; programmatic animation has its separate source API.
        if let Some(animators) = &self.animators {
            animators.Cancel(self.area.Identity());
        }
    }
}
/// The frame view's scrollable areas for GestureManager's gesture-start
/// animation cancellation (gesture_manager.cc:216-224): the LocalFrameView's
/// registered areas with the frame's user ScrollAnimators.
impl LocalFrameViewScrollableAreas for FrameClient {
    fn ScrollableAreas(
        &self,
    ) -> Vec<Rc<dyn interaction::embedder::event_handler::GestureScrollableArea>> {
        let (Some(frame), Some(document)) = (self.Frame(), self.Document()) else {
            return Vec::new();
        };
        let Some(page) = frame.Page() else {
            return Vec::new();
        };
        let animators = page.interaction_engine.Scrolling().UserScrollAnimators(frame.state.Identity());
        let areas = document.layout.borrow().Pointer().RegisteredScrollableAreas();
        areas
            .into_iter()
            .map(|area| {
                Rc::new(PageGestureScrollableArea {
                    area,
                    animators: animators.clone(),
                })
                    as Rc<dyn interaction::embedder::event_handler::GestureScrollableArea>
            })
            .collect()
    }
}
impl LocalFrameViewScrollableAreas for PageFrameViewScrollableAreas {
    fn ScrollableAreas(
        &self,
    ) -> Vec<Rc<dyn interaction::embedder::event_handler::GestureScrollableArea>> {
        LocalFrameViewScrollableAreas::ScrollableAreas(&*self.0)
    }
}


impl PageState {
    pub(super) fn ApplyPopupMutationWithoutScript(
        &self,
        mutation: &dom::dom_mutation::DOMMutation,
    ) -> Result<bool, dom::dom_mutation::DOMMutationError> {
        if self.main.bindings.borrow().upgrade().is_some() {
            return Ok(false);
        }
        let engine = self.RootInteraction();
        match engine {
            Some(engine) => engine
                .ApplyPopupMutation(&self.main.document.Handle(), mutation)
                .map_err(PopupMutationError),
            None => Ok(false),
        }
    }
    pub(super) fn DrainPopupLifecycleWithoutScript(&self) {
        if self.main.bindings.borrow().upgrade().is_some() {
            return;
        }
        let engine = self.RootInteraction();
        if let Some(engine) = engine {
            engine
                .DrainPopupLifecycle(&self.main.document.Handle())
                .unwrap_or_else(|error| std::panic::panic_any(error));
        }
    }
    pub(super) fn DrainPopupLifecycleWithRuntime(&self, runtime: &mut dyn JavaScriptHostRuntime) {
        let interaction = self.main.popup_interaction.borrow().upgrade();
        if let Some(interaction) = interaction {
            interaction
                .DrainPopupLifecycle(runtime)
                .unwrap_or_else(|error| std::panic::panic_any(error));
        }
    }
    pub(super) fn InstallPopupTaskServices(self: &Rc<Self>) {
        let identity = self.main.document.borrow().GetDocument().RootHandle();
        self.popup_tasks.RetainDocument(identity);
        if self
            .main.document
            .borrow()
            .GetDocument()
            .PopupLifecycleState()
            .pointer_dom_services
            .is_some()
        {
            return;
        }
        InstallPopupLifecycleServices(
            &self.main.document.Handle(),
            Rc::new(PagePopupLifecycleServices {
                frame: Rc::downgrade(&self.FrameTree().main_frame),
                document: identity,
            }),
        );
    }
}

impl Page {
    /// Native platform close signal, delivered through the registered
    /// LocalFrame host connection rather than synthesizing an Escape key.
    pub fn SignalCloseWatchers(&self) -> bool {
        let domain = self
            .state
            .FrameTree();
        domain.SignalCloseWatchers(domain.root)
    }
    pub(super) fn RunDuePopupTask(&mut self, now: Instant) -> io::Result<bool> {
        loop {
            let Some(task) = self.state.popup_tasks.TakeDue(now) else {
                return Ok(false);
            };
            let active = {
                let owner = self.state.main.document.borrow();
                owner.GetDocument().RootHandle() == task.document && owner.GetDocument().IsActive()
            };
            if !active {
                continue;
            }
            if matches!(&task.task, PageInteractionTask::LayoutShiftInputTimer) {
                return Ok(true);
            }
            if let PageInteractionTask::EventHandler {
                frame,
                document_generation,
                task: timer,
            } = &task.task
            {
                let domain = self.state.FrameTree();
                if *frame != domain.root {
                    if domain
                        .Frame(*frame)
                        .is_some_and(|owner| owner.generation.get() == *document_generation)
                    {
                        match domain.AdvanceInteraction(
                            *frame,
                            interaction::mutation::InteractionMutation::EventHandlerTimer(timer),
                        ) {
                            // The frame's Window went away before the timer ran.
                            Ok(_)
                            | Err(
                                interaction::output::InteractionError::DetachedFrame,
                            ) => {}
                            Err(error) => return Err(io::Error::other(error)),
                        }
                    }
                    return Ok(true);
                }
            }
            if let PageInteractionTask::ChildScrollbar {
                frame,
                generation,
                task,
            } = &task.task
            {
                let domain = self.state.FrameTree();
                if let Some(frame_owner) = domain.Frame(*frame) {
                    if frame_owner.generation.get() == *generation {
                        if let (Some(engine), Some(document)) =
                            (domain.FocusInteraction(*frame), domain.Document(*frame))
                        {
                            engine
                                .Apply(
                                    interaction::mutation::InteractionMutation::ScrollbarTimer(
                                        *task,
                                    ),
                                    interaction::mutation::TurnScope::Document(&document.Handle()),
                                )
                                .map_err(|error| io::Error::other(error.to_string()))?;
                        }
                    }
                }
                return Ok(true);
            }
            if let Some(scripts) = &mut self.scripts {
                scripts.RunInteractionTask(task.task)?;
            } else {
                let root = self.state.FrameTree().root;
                let document = self.state.main.document.Handle();
                let engine = &self.state.interaction_engine;
                let ran = task.task.AdvanceInteraction(&mut |mutation| {
                    engine.Advance(
                        &root,
                        mutation,
                        interaction::mutation::TurnScope {
                            document: &document,
                            fragments: None,
                        },
                        &mut interaction::mutation::NoScriptDispatchHost,
                    )
                });
                match ran {
                    Ok(result) => result?,
                    Err(
                        PageInteractionTask::FormRestore(task)
                        | PageInteractionTask::FormNavigation(task)
                        | PageInteractionTask::AnchorNavigation(task),
                    ) => {
                        if let Some(task) = task.borrow_mut().take() {
                            task();
                        }
                    }
                    Err(_) => unreachable!("layout-shift and child tasks routed above"),
                }
            }
            return Ok(true);
        }
    }
}
