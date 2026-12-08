//! Page task-runner assembly for weak Document popup tasks.
//! Source: element.cc:12910-12977 (kMiscPlatformAPI delayed cancellable tasks),
//! html_dialog_element.cc:272-291 (live bounding-client-rect query).
//! Interaction owns the task bodies; Page selects one due ordinary task and
//! lends the current dispatcher only while that task runs.
use super::*;
use dom_values::popup_types::PopupTaskId;
use interaction::{
    embedder::popup::{
        FramePopupTaskRunner, InstallPopupLifecycleServices, PointerDomError, PopupLifecycleServices,
    },
    mutation::PopupTask,
};
use std::time::{Duration, Instant};

#[derive(Clone)]
pub(super) enum PageInteractionTask {
    /// A cancellable task `frame`'s Interaction posted on its FrameScheduler
    /// (its body stays in the frame's Interaction): it runs back as
    /// `InteractionMutation::RunTask(handle)` in the frame's Window.
    Interaction {
        frame: u64,
        handle: interaction::embedder::frame::FrameTaskHandle,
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
            task @ (PageInteractionTask::Interaction { .. }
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
        let id = self.Reserve();
        self.PostReserved(id, document, delay_seconds, task);
        id
    }
    /// A task id for a task whose body names its own handle
    /// ([`PagePopupTasks::PostReserved`]).
    pub(super) fn Reserve(&self) -> PopupTaskId {
        let id = self
            .next_id
            .get()
            .checked_add(1)
            .expect("popup task id exhausted");
        self.next_id.set(id);
        PopupTaskId(id)
    }
    /// Posts `task` under the reserved `id`.
    pub(super) fn PostReserved(
        &self,
        id: PopupTaskId,
        document: dom::Node,
        delay_seconds: f64,
        task: PageInteractionTask,
    ) {
        assert!(delay_seconds.is_finite() && delay_seconds >= 0.0);
        let id = id.0;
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

/// Element's popover / dialog task runner: Interaction's
/// `FramePopupTaskRunner` over the frame's FrameScheduler is what each
/// Document installs. This forward only keeps `FrameClient` a whole
/// `FrameServices` group until that group drops PopupLifecycleServices.
impl PopupLifecycleServices for FrameClient {
    fn PostTask(&self, delay_seconds: f64, task: PopupTask) -> PopupTaskId {
        let frame = self.Frame().map_or(0, |frame| frame.state.Identity());
        let handle = FrameClient::PostTask(
            self,
            frame,
            interaction::embedder::frame::FrameTaskType::UserInteraction,
            interaction::embedder::frame::FrameTask::Popup(task),
            Duration::from_secs_f64(delay_seconds.max(0.0)),
        )
        .expect("live popup task runner");
        PopupTaskId(handle.0)
    }
    fn CancelTask(&self, task: PopupTaskId) {
        let frame = self.Frame().map_or(0, |frame| frame.state.Identity());
        FrameClient::CancelTask(self, frame, interaction::embedder::frame::FrameTaskHandle(task.0))
    }
}
impl PageState {
    pub(super) fn ApplyPopupMutationWithoutScript(
        &self,
        mutation: &dom::dom_mutation::DOMMutation,
    ) -> Result<bool, dom::dom_mutation::DOMMutationError> {
        if self.MainDocument().bindings.borrow().upgrade().is_some() {
            return Ok(false);
        }
        let engine = self.RootInteraction();
        match engine {
            Some(engine) => engine
                .ApplyPopupMutation(&self.MainDocument().document.Handle(), mutation)
                .map_err(PopupMutationError),
            None => Ok(false),
        }
    }
    pub(super) fn DrainPopupLifecycleWithoutScript(&self) {
        if self.MainDocument().bindings.borrow().upgrade().is_some() {
            return;
        }
        let engine = self.RootInteraction();
        if let Some(engine) = engine {
            engine
                .DrainPopupLifecycle(&self.MainDocument().document.Handle())
                .unwrap_or_else(|error| std::panic::panic_any(error));
        }
    }
    pub(super) fn InstallPopupTaskServices(self: &Rc<Self>) {
        let identity = self.MainDocument().document.borrow().GetDocument().RootHandle();
        self.popup_tasks.RetainDocument(identity);
        if self
            .MainDocument().document
            .borrow()
            .GetDocument()
            .PopupLifecycleState()
            .pointer_dom_services
            .is_some()
        {
            return;
        }
        let main = self.FrameTree().main_frame.clone();
        let frame = super::frame_view_host::FrameViewHost::Binding(&main)
            .expect("main frame's popup services bind in its frame tree");
        // Element's popover / dialog task runner (kMiscPlatformAPI) is the
        // frame's FrameScheduler.
        let scheduler: Rc<dyn interaction::embedder::frame::FrameScheduler> = FrameClient::For(&main);
        InstallPopupLifecycleServices(
            &self.MainDocument().document.Handle(),
            Rc::new(FramePopupTaskRunner::new(frame.frame, scheduler)),
            frame.frame,
            frame.host,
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
            // A frame's FrameScheduler task runs in that frame while the
            // Document that posted it is the frame's active one.
            if let PageInteractionTask::Interaction { frame, handle } = task.task {
                let current = self
                    .state
                    .FrameTree()
                    .FrameOrMain(frame)
                    .and_then(|local| local.CurrentDocument())
                    .is_some_and(|doc| {
                        let owner = doc.document.borrow();
                        owner.GetDocument().RootHandle() == task.document
                            && owner.GetDocument().IsActive()
                    });
                if current {
                    let result = self.state.WithFrameTurn(frame, |engine, document, script| {
                        engine.Apply(
                            frame,
                            interaction::mutation::InteractionMutation::RunTask(handle),
                            interaction::mutation::TurnScope::Document(document).WithScript(script),
                        )
                    });
                    match result {
                        // A detached frame's tasks run nothing.
                        None | Some(Ok(_)) | Some(Err(interaction::output::InteractionError::DetachedFrame)) => {}
                        Some(Err(error)) => return Err(io::Error::other(error)),
                    }
                }
                return Ok(true);
            }
            let active = {
                let current_main = self.state.MainDocument();
                let owner = current_main.document.borrow();
                owner.GetDocument().RootHandle() == task.document && owner.GetDocument().IsActive()
            };
            if !active {
                continue;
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
            // The main frame's task runs in its Window's realm.
            let root = self.state.FrameTree().root;
            let ran = self
                .state
                .WithFrameTurn(root, |engine, document, script| {
                    task.task.AdvanceInteraction(&mut |mutation| {
                        engine.Apply(
                            root,
                            mutation,
                            interaction::mutation::TurnScope::Document(document).WithScript(script),
                        )
                    })
                })
                .ok_or_else(|| io::Error::other("the main frame has no Document"))?;
            match ran {
                Ok(result) => result?,
                Err(
                    PageInteractionTask::FormRestore(task)
                    | PageInteractionTask::FormNavigation(task)
                    | PageInteractionTask::AnchorNavigation(task),
                ) => {
                    if let Some(task) = task.borrow_mut().take() {
                        match self.state.FrameTree().main_frame.DomWindow() {
                            Some(window) => window.RunInteractionClosureTask(task)?,
                            None => task(),
                        }
                    }
                }
                Err(_) => unreachable!("frame and child tasks routed above"),
            }
            return Ok(true);
        }
    }
}
