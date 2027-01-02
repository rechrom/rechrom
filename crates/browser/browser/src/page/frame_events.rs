//! The element event tasks a frame's Document posts to its Window, for the
//! main frame and every child frame over the frame's `DocumentEngines`:
//! ImageLoader's load/error event, HTMLLinkElement's stylesheet load/error
//! event and the Document's or text control's selectionchange event. Each is
//! posted on the Window's task runner when Blink posts it and dispatched with
//! the frame's listeners in scope when the task runs.
use super::*;
use webapi::realm_global::WindowTaskQueue;

/// The Window a frame's Document posts its element event tasks to
/// (ExecutionContext::GetTaskRunner) and the frame's interaction owner whose
/// listeners run them.
struct FrameEventWindow {
    /// Held on its own so posting never borrows the Window bindings: a
    /// resource or DOM mutation can arrive from inside a host callback.
    task_runner: WindowTaskQueue,
    window: Weak<LocalDOMWindow>,
}

/// The Document's pending element event tasks. Blink keeps one TaskHandle
/// per ImageLoader (pending_load_event_ / pending_error_event_) and per
/// HTMLLinkElement; posting a new task for the same element cancels the
/// previous one, and Document teardown cancels them all.
#[derive(Default)]
pub(crate) struct FrameEventTasks {
    window: RefCell<Option<FrameEventWindow>>,
    image: RefCell<HashMap<u64, Rc<Cell<bool>>>>,
    style_sheet: RefCell<HashMap<u64, Rc<Cell<bool>>>>,
    // SelectionEditor can post from a synchronous DOM mutation observer.
    // Keep the per-target scheduled bits here so posting never reborrows DOM.
    selectionchange: RefCell<foundation::TrustedIdentityHashSet<u64>>,
}

impl FrameEventTasks {
    /// TaskHandle replacement: cancel the element's queued task and register
    /// a new live one.
    fn Register(queue: &RefCell<HashMap<u64, Rc<Cell<bool>>>>, id: u64) -> Rc<Cell<bool>> {
        let active = Rc::new(Cell::new(true));
        if let Some(previous) = queue.borrow_mut().insert(id, active.clone()) {
            previous.set(false);
        }
        active
    }
    fn Cancel(queue: &RefCell<HashMap<u64, Rc<Cell<bool>>>>, id: u64) {
        if let Some(active) = queue.borrow_mut().remove(&id) {
            active.set(false);
        }
    }
    fn CancelAll(queue: &RefCell<HashMap<u64, Rc<Cell<bool>>>>) {
        for (_, active) in queue.borrow_mut().drain() {
            active.set(false);
        }
    }
    /// The task ran. A listener may have queued another task for the same
    /// element; only this task's own registration is removed.
    fn Finish(queue: &RefCell<HashMap<u64, Rc<Cell<bool>>>>, id: u64, active: &Rc<Cell<bool>>) {
        let mut pending = queue.borrow_mut();
        if pending
            .get(&id)
            .is_some_and(|registered| Rc::ptr_eq(registered, active))
        {
            pending.remove(&id);
        }
    }
}

/// One posted event task's turn: its Document, the frame's interaction owner
/// and the runtime the Window lends the task.
struct EventTaskTurn<'a> {
    doc: DocumentEngines,
    window: Weak<LocalDOMWindow>,
    runtime: &'a mut dyn JavaScriptRuntime,
    realm: &'a JavaScriptRealm,
}
impl EventTaskTurn<'_> {
    /// Node::DispatchEvent on the Document's node `id`, with the frame's
    /// listeners in scope. The Window completes the task with its normal
    /// microtask checkpoint and exception reporting.
    fn DispatchEvent(
        &mut self,
        id: u64,
        event: impl FnOnce(&::interaction::Interaction<'_>) -> ::interaction::events::EventRef,
    ) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let document = self.doc.document.Handle();
        let interaction = window.interaction.clone();
        let mut event = Some(event);
        // The listeners run in this Window's ScriptState; an exception is
        // reported by the Window's invocation scope.
        let _ = self.runtime.WithHostRuntime(self.realm, &mut |host| {
            interaction.WithScriptRuntime(host, |engine| {
                if let Some(event) = event.take() {
                    engine.DispatchNativeDOMEvent(event(engine), id, &document);
                }
            });
        });
    }
}

// Source image_loader.cc DispatchPendingLoadEvent / DispatchPendingErrorEvent
// and html_link_element.cc DispatchPendingEvent: DispatchEvent(*Event::Create(
// kLoad or kError)), a plain Event that neither bubbles nor cancels.
fn ResourceElementEvent(
    engine: &::interaction::Interaction<'_>,
    loaded: bool,
) -> ::interaction::events::EventRef {
    use ::interaction::events::{Event, EventRef};
    let clock = engine.Query().EventClock();
    EventRef::new(Event::CreateWithType(
        if loaded { "load" } else { "error" },
        clock.as_ref(),
    ))
}

// Document::ScheduleSelectionchangeEvent uses Event::Create.
// TextControlElement::ScheduleSelectionchangeEvent uses Event::CreateBubble
// (text_control_element.cc:1357-1368). Neither is cancelable or composed.
fn SelectionchangeEvent(
    engine: &::interaction::Interaction<'_>,
    on_document: bool,
) -> ::interaction::events::EventRef {
    use ::interaction::events::{Event, EventRef};
    let clock = engine.Query().EventClock();
    EventRef::new(if on_document {
        Event::CreateWithType("selectionchange", clock.as_ref())
    } else {
        Event::CreateBubble("selectionchange", clock.as_ref())
    })
}

impl DocumentEngines {
    /// LocalDOMWindow::InstallNewDocument: the Window whose task runner this
    /// Document's element event tasks post to, and the interaction owner
    /// whose listeners run them. A later Window for the same Document
    /// replaces it.
    pub(crate) fn BindEventWindow(&self, window: &Rc<LocalDOMWindow>) {
        let task_runner = window.web_api.WindowBindings().borrow().TaskRunner();
        *self.events.window.borrow_mut() = Some(FrameEventWindow {
            task_runner,
            window: Rc::downgrade(window),
        });
    }
    fn HasEventWindow(&self) -> bool {
        self.events.window.borrow().is_some()
    }
    /// Post `task` on the Window's task runner. The task holds the Document
    /// weakly: a retired Document's tasks do nothing.
    fn PostEventTask(&self, task: impl FnOnce(&mut EventTaskTurn<'_>) + 'static) {
        let window = self.events.window.borrow();
        let Some(window) = window.as_ref() else {
            return;
        };
        let doc = self.downgrade();
        let window_ref = window.window.clone();
        window.task_runner.EnqueueTaskWithRuntime(
            Box::new(move |runtime, realm| {
                let Some(doc) = doc.upgrade() else {
                    return;
                };
                task(&mut EventTaskTurn {
                    doc,
                    window: window_ref,
                    runtime,
                    realm,
                });
            }),
            None,
        );
    }

    /// ImageLoader::ImageNotifyFinished posts a cancellable DOM-manipulation
    /// task (blink/renderer/core/loader/image_loader.cc); the loader's event
    /// ticket names the event (load or error) and holds its load-event delay
    /// until dispatch.
    pub(crate) fn QueueImageEvent(&self, id: u64) {
        if !self.HasEventWindow() {
            return;
        }
        let ticket = {
            let owner = self.document.borrow();
            let doc = owner.GetDocument();
            doc.FindNodeById(id)
                .and_then(|node| doc.ExistingHTMLImageLoader(node))
                .and_then(|loader| loader.TakeEventTicket())
        };
        let Some(ticket) = ticket else {
            return;
        };
        let loaded = ticket.event == dom::persistent_document::ImageLoaderEvent::Load;
        let active = FrameEventTasks::Register(&self.events.image, id);
        self.PostEventTask(move |turn| {
            if !active.replace(false) {
                return;
            }
            let delay = {
                let owner = turn.doc.document.borrow();
                let doc = owner.GetDocument();
                if doc
                    .FindNodeById(id)
                    .is_some_and(|node| doc.NodeHandle(node) == ticket.loader.Element())
                {
                    ticket.loader.BeginEventDispatch(&ticket)
                } else {
                    None
                }
            };
            if let Some(_delay) = delay {
                let skip = {
                    let owner = turn.doc.document.borrow();
                    let doc = owner.GetDocument();
                    doc.FindNodeById(id)
                        .is_some_and(|node| doc.HTMLImageLoaderShouldSkipEventDispatch(node))
                };
                if !skip {
                    turn.DispatchEvent(id, |engine| ResourceElementEvent(engine, loaded));
                }
            }
            FrameEventTasks::Finish(&turn.doc.events.image, id, &active);
        });
    }
    /// ImageLoader's pending event TaskHandles cancelled (a new image
    /// request for the element).
    pub(crate) fn CancelImageEvent(&self, id: u64) {
        FrameEventTasks::Cancel(&self.events.image, id);
    }
    /// Every pending image event task cancelled (Document teardown).
    pub(crate) fn CancelImageEvents(&self) {
        FrameEventTasks::CancelAll(&self.events.image);
    }
    /// An image event task is queued and has not run: its ImageLoader still
    /// delays the Document's load event.
    pub(crate) fn HasPendingImageEvents(&self) -> bool {
        !self.events.image.borrow().is_empty()
    }

    // PendingLinkPreload::GetLoadingTaskRunner and HTMLLinkElement::LinkLoaded
    // / LinkLoadingErrored (html_link_element.cc:405-430). The observer owns
    // cancellation, independently of any LinkStyle task for the same node.
    pub(crate) fn QueueLinkPreloadEvent(&self, event: document_resources::LinkPreloadEvent) {
        self.PostEventTask(move |turn| {
            let Some(id) = event.Target() else { return };
            let connected = {
                let owner = turn.doc.document.borrow();
                let tree = owner.GetDocument();
                tree.IsActive() && tree.FindNodeById(id).is_some_and(|i| tree.IsConnectedToDocument(i))
            };
            if connected {
                turn.DispatchEvent(id, |engine| ResourceElementEvent(engine, event.loaded));
            }
        });
    }

    // LinkStyle::NotifyLoadedSheetAndAllCriticalSubresources schedules, rather
    // than synchronously dispatches, HTMLLinkElement's load/error event. Preserve
    // the request signature so an event from an obsolete href cannot complete a
    // newer Rspack/Webpack stylesheet request on the same element.
    pub(crate) fn QueueStyleSheetEvent(&self, id: u64, signature: String, loaded: bool) {
        if !self.HasEventWindow() {
            return;
        }
        let request = {
            let owner = self.document.borrow();
            let tree = owner.GetDocument();
            if !tree.FindNodeById(id).is_some_and(|i| tree.Node(i).IsHTMLElement("link")) {
                return;
            }
            // Removing and reconnecting the same element may leave every
            // attribute unchanged. The new load still has a different owner.
            tree.StyleState().link_style_requests.get(&id).cloned()
        };
        let active = FrameEventTasks::Register(&self.events.style_sheet, id);
        self.PostEventTask(move |turn| {
            if !active.replace(false) {
                return;
            }
            let current_request = {
                let owner = turn.doc.document.borrow();
                let tree = owner.GetDocument();
                tree.FindNodeById(id).is_some_and(|i| {
                    let node = tree.Node(i);
                    let attr = |name| {
                        node.FindAttribute(name)
                            .map_or("", |attribute| attribute.value.as_str())
                    };
                    let same_request = match (request.as_ref(), tree.StyleState().link_style_requests.get(&id)) {
                        (Some(queued), Some(current)) => Rc::ptr_eq(queued, current),
                        (None, None) => true, // Failed loads clear the signature before posting.
                        _ => false,
                    };
                    same_request && tree.IsConnectedToDocument(i)
                        && node.IsHTMLElement("link")
                        && format!(
                            "{}\u{0}{}\u{0}{}\u{0}{}\u{0}{}\u{0}{}",
                            attr("href"),
                            attr("rel"),
                            attr("type"),
                            node.FindAttribute("disabled").is_some(),
                            attr("title"),
                            attr("media")
                        ) == signature
                })
            };
            if current_request {
                turn.DispatchEvent(id, |engine| ResourceElementEvent(engine, loaded));
            }
            FrameEventTasks::Finish(&turn.doc.events.style_sheet, id, &active);
        });
    }
    /// Every pending stylesheet event task cancelled (Document teardown).
    pub(crate) fn CancelStyleSheetEvents(&self) {
        FrameEventTasks::CancelAll(&self.events.style_sheet);
    }

    /// Coalesce on the Document's Window task runner until dispatch starts.
    /// A listener can schedule the next event for this very same target.
    pub(crate) fn QueueSelectionchangeEvent(&self, target: u64) {
        if !self.HasEventWindow() || !self.events.selectionchange.borrow_mut().insert(target) {
            return;
        }
        self.PostEventTask(move |turn| {
            turn.doc.events.selectionchange.borrow_mut().remove(&target);
            let on_document = {
                let owner = turn.doc.document.borrow();
                let document = owner.GetDocument();
                if !document.IsActive() || document.FindNodeById(target).is_none() {
                    return;
                }
                target == document.Node(document.Root()).Id()
            };
            turn.DispatchEvent(target, |engine| SelectionchangeEvent(engine, on_document));
        });
    }
}

impl super::local_frame::LocalFrame {
    /// Some local frame's Document, the main frame's included, has a
    /// scroll event queued for the next rendering opportunity's scroll steps.
    pub(super) fn HasPendingScrollEvents(self: &Rc<Self>) -> bool {
        self.FramesInTreeOrder().iter().any(|frame| {
            frame
                .CurrentDocument()
                .is_some_and(|runtime| runtime.document.HasPendingScrollEvents())
        })
    }
    /// The child half of "run the scroll steps" in update the rendering:
    /// PageAnimator::ServiceScriptedAnimations (core/page/page_animator.cc)
    /// collects every local frame's Document in frame-tree order and runs
    /// ScriptedAnimationController::DispatchEvents for each, the main
    /// frame's first (the main Window's LocalDOMWindow::DispatchScrollEvents). Each child
    /// Document's events run in that child's Window and realm; a Document
    /// without a current Window has no listeners, and its queue empties.
    pub(super) fn DispatchChildFramesPendingScrollEvents(&self) {
        for frame in self.Descendants() {
            let Some(runtime) = frame.CurrentDocument() else {
                continue;
            };
            if !runtime.document.HasPendingScrollEvents() {
                continue;
            }
            // A Document without a current Window has no listeners; its
            // queue empties.
            let Some(window) = runtime.Window() else {
                runtime.document.TakePendingScrollEvents();
                runtime
                    .document
                    .borrow()
                    .GetDocument()
                    .TakePendingAnimationFrameEvents();
                continue;
            };
            window.DispatchScrollEvents();
        }
    }
}
