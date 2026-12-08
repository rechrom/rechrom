//! The Page's ordered interaction task queue: the delayed queue behind each
//! frame's FrameScheduler (`frame_scheduler.rs`) and the Page's own host
//! tasks. A frame's task carries only its handle; its body stays in the
//! frame's Interaction and runs back as `InteractionMutation::RunTask` in
//! the frame's Window while the Document that posted it is the frame's
//! active one.
//! Source: element.cc:12910-12977 (kMiscPlatformAPI delayed cancellable
//! tasks), platform/scheduler/public/post_cancellable_task.h.
use super::*;
use dom_values::popup_types::PopupTaskId;
use interaction::embedder::popup::PointerDomError;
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
    FormNavigation(Rc<RefCell<Option<Box<dyn FnOnce()>>>>),
    AnchorNavigation(Rc<RefCell<Option<Box<dyn FnOnce()>>>>),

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
}

impl PageInteractionTask {
    /// Runs this task through `advance` when it is an interaction task (the
    /// engine owns its body). Page tasks (closure tasks) come back
    /// unchanged.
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
            task @ (PageInteractionTask::Interaction { .. }
            | PageInteractionTask::FormNavigation(_)
            | PageInteractionTask::AnchorNavigation(_)) => return Err(task),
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
    /// A new main Document committed: every task another Document posted
    /// runs nothing.
    pub(super) fn RetainDocument(&self, document: dom::Node) {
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

impl super::local_frame::LocalFrame {
    /// HTMLElement's popover / dialog attribute steps for a mutation of the
    /// frame's Document that runs outside script (a Document without Window
    /// bindings): the frame's Interaction applies the popup mutation. With
    /// bindings, the Window's script turn runs them.
    pub(super) fn ApplyPopupMutationWithoutScript(
        &self,
        mutation: &dom::dom_mutation::DOMMutation,
    ) -> Result<bool, dom::dom_mutation::DOMMutationError> {
        let Some(doc) = self.CurrentDocument() else {
            return Ok(false);
        };
        if doc.bindings.borrow().upgrade().is_some() {
            return Ok(false);
        }
        match doc.Interaction() {
            Some(engine) => engine
                .ApplyPopupMutation(&doc.document.Handle(), mutation)
                .map_err(PopupMutationError),
            None => Ok(false),
        }
    }
    /// The popup lifecycle facts the frame's Document recorded, run outside
    /// script for a Document without Window bindings.
    pub(super) fn DrainPopupLifecycleWithoutScript(&self) {
        let Some(doc) = self.CurrentDocument() else {
            return;
        };
        if doc.bindings.borrow().upgrade().is_some() {
            return;
        }
        if let Some(engine) = doc.Interaction() {
            engine
                .DrainPopupLifecycle(&doc.document.Handle())
                .unwrap_or_else(|error| std::panic::panic_any(error));
        }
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
            let Some(task) = self.state.chrome_client.popup_tasks.TakeDue(now) else {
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
            // The task runs in the frame whose active Document posted it, in
            // that frame's Window's realm.
            let posted_by = self.state.FrameTree().FramesInTreeOrder().into_iter().find(|local| {
                local.CurrentDocument().is_some_and(|doc| {
                    let owner = doc.document.borrow();
                    owner.GetDocument().RootHandle() == task.document
                        && owner.GetDocument().IsActive()
                })
            });
            let Some(local) = posted_by else {
                continue;
            };
            let token = local.state.Identity();
            let ran = self
                .state
                .WithFrameTurn(token, |engine, document, script| {
                    task.task.AdvanceInteraction(&mut |mutation| {
                        engine.Apply(
                            token,
                            mutation,
                            interaction::mutation::TurnScope::Document(document).WithScript(script),
                        )
                    })
                })
                .ok_or_else(|| io::Error::other("the frame has no Document"))?;
            match ran {
                Ok(result) => result?,
                Err(
                    PageInteractionTask::FormNavigation(task)
                    | PageInteractionTask::AnchorNavigation(task),
                ) => {
                    if let Some(task) = task.borrow_mut().take() {
                        match local.DomWindow() {
                            Some(window) => window.RunInteractionClosureTask(task)?,
                            None => task(),
                        }
                    }
                }
                Err(_) => unreachable!("frame tasks routed above"),
            }
            return Ok(true);
        }
    }
}
