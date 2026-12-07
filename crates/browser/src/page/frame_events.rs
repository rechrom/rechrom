//! The element event tasks a frame's Document posts to its Window, for the
//! main frame and every child frame over the frame's `FrameDocument`:
//! ImageLoader's load/error event, HTMLLinkElement's stylesheet load/error
//! event and the Document's or text control's selectionchange event. Each is
//! posted on the Window's task runner when Blink posts it and dispatched with
//! the frame's listeners in scope when the task runs.
use super::*;
use crate::interaction_services::PageInteraction;
use webapi::realm_global::WindowTaskQueue;

/// The Window a frame's Document posts its element event tasks to
/// (ExecutionContext::GetTaskRunner) and the frame's interaction owner whose
/// listeners run them.
struct FrameEventWindow {
    /// Held on its own so posting never borrows the Window bindings: a
    /// resource or DOM mutation can arrive from inside a host callback.
    task_runner: WindowTaskQueue,
    interaction: Weak<PageInteraction>,
    client: Rc<RefCell<dyn PageClient>>,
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
    doc: Rc<FrameDocument>,
    interaction: Weak<PageInteraction>,
    client: Rc<RefCell<dyn PageClient>>,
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
        let Some(interaction) = self.interaction.upgrade() else {
            return;
        };
        let engine = interaction.Engine().clone();
        let event = event(&engine);
        let realm = self.realm;
        let client = &self.client;
        let runtime = RefCell::new(&mut *self.runtime);
        let listeners = Rc::new(
            |invocation: &EventListenerInvocation<'_>,
             source_document: &::interaction::mutation::InteractionDocument,
             _: &::interaction::output::InteractionDOMMutationEmitter| {
                interaction.DispatchListeners(
                    source_document,
                    invocation,
                    &mut **runtime.borrow_mut(),
                    realm,
                    &mut |error| client.borrow_mut().DidReportScriptError(error),
                )
            },
        );
        engine.WithScopedListeners(listeners).DispatchNativeDOMEvent(
            event,
            id,
            &self.doc.document.Handle(),
        );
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

// The flags the compatibility Event gave selectionchange (bubbling,
// cancelable, composed) are kept until the Blink creator (FrameSelection /
// TextControlElement selectionchange scheduling) is translated.
fn SelectionchangeEvent(engine: &::interaction::Interaction<'_>) -> ::interaction::events::EventRef {
    use ::interaction::events::{Event, EventInit, EventRef};
    let clock = engine.Query().EventClock();
    EventRef::new(Event::CreateWithInitializer(
        "selectionchange",
        &EventInit {
            bubbles: true,
            cancelable: true,
            composed: true,
        },
        clock.as_ref(),
    ))
}

impl FrameDocument {
    /// LocalDOMWindow::InstallNewDocument: the Window whose task runner this
    /// Document's element event tasks post to, and the interaction owner
    /// whose listeners run them. A later Window for the same Document
    /// replaces it.
    pub(crate) fn BindEventWindow(
        &self,
        web_api: &WebApiEngine,
        interaction: &Rc<PageInteraction>,
        client: Rc<RefCell<dyn PageClient>>,
    ) {
        let task_runner = web_api.WindowBindings().borrow().TaskRunner();
        *self.events.window.borrow_mut() = Some(FrameEventWindow {
            task_runner,
            interaction: Rc::downgrade(interaction),
            client,
        });
    }
    fn HasEventWindow(&self) -> bool {
        self.events.window.borrow().is_some()
    }
    /// Post `task` on the Window's task runner. The task holds the Document
    /// weakly: a retired Document's tasks do nothing.
    fn PostEventTask(self: &Rc<Self>, task: impl FnOnce(&mut EventTaskTurn<'_>) + 'static) {
        let window = self.events.window.borrow();
        let Some(window) = window.as_ref() else {
            return;
        };
        let doc = Rc::downgrade(self);
        let interaction = window.interaction.clone();
        let client = window.client.clone();
        window.task_runner.EnqueueTaskWithRuntime(
            Box::new(move |runtime, realm| {
                let Some(doc) = doc.upgrade() else {
                    return;
                };
                task(&mut EventTaskTurn {
                    doc,
                    interaction,
                    client,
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
    pub(crate) fn QueueImageEvent(self: &Rc<Self>, id: u64) {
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

    // LinkStyle::NotifyLoadedSheetAndAllCriticalSubresources schedules, rather
    // than synchronously dispatches, HTMLLinkElement's load/error event. Preserve
    // the request signature so an event from an obsolete href cannot complete a
    // newer Rspack/Webpack stylesheet request on the same element.
    pub(crate) fn QueueStyleSheetEvent(self: &Rc<Self>, id: u64, signature: String, loaded: bool) {
        if !self.HasEventWindow() {
            return;
        }
        let is_link = {
            let owner = self.document.borrow();
            let tree = owner.GetDocument();
            tree.FindNodeById(id)
                .is_some_and(|i| tree.Node(i).IsHTMLElement("link"))
        };
        if !is_link {
            return;
        }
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
                    node.IsHTMLElement("link")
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

    // Document::ScheduleSelectionchangeEvent / TextControlElement::
    // ScheduleSelectionchangeEvent post `selectionchange` on the
    // user-interaction task source. Keep the DOM's scheduled-target bit until
    // the queued task begins so synchronous selection mutations coalesce
    // exactly once.
    pub(crate) fn QueueSelectionchangeEvent(self: &Rc<Self>, target: u64) {
        if !self.HasEventWindow() {
            return;
        }
        if !self
            .document
            .borrow_mut()
            .GetDocumentMut()
            .MarkSelectionchangeEventScheduled(target)
        {
            return;
        }
        self.PostEventTask(move |turn| {
            let connected = {
                let mut owner = turn.doc.document.borrow_mut();
                let document = owner.GetDocumentMut();
                document.ClearScheduledSelectionchangeEvent(target);
                document.IsActive() && document.FindNodeById(target).is_some()
            };
            if connected {
                turn.DispatchEvent(target, SelectionchangeEvent);
            }
        });
    }
}

// Source scroll_event_dispatch: the Document's scroll event is
// Event::CreateBubble(kScroll), an element's Event::Create(kScroll).
fn ScrollEvent(
    engine: &::interaction::Interaction<'_>,
    is_document: bool,
) -> ::interaction::events::EventRef {
    use ::interaction::events::{Event, EventRef};
    let clock = engine.Query().EventClock();
    EventRef::new(if is_document {
        Event::CreateBubble("scroll", clock.as_ref())
    } else {
        Event::CreateWithType("scroll", clock.as_ref())
    })
}

impl FrameDocument {
    /// ScriptedAnimationController::DispatchEvents for this Document's
    /// queued scroll events (Document::EnqueueScrollEventForNode,
    /// core/dom/document.cc; scripted_animation_controller.cc): each
    /// target still in the Document receives its scroll event, with the
    /// frame's listeners (`interaction`) running in the frame's realm.
    fn DispatchScrollEvents(
        &self,
        targets: &[u64],
        interaction: &PageInteraction,
        runtime: &mut dyn JavaScriptRuntime,
        realm: &JavaScriptRealm,
        client: &Rc<RefCell<dyn PageClient>>,
    ) {
        let engine = interaction.Engine().clone();
        let runtime = RefCell::new(runtime);
        for &target in targets {
            let (exists, is_document) = {
                let owner = self.document.borrow();
                let tree = owner.GetDocument();
                (
                    tree.FindNodeById(target).is_some(),
                    tree.Node(tree.Root()).Id() == target,
                )
            };
            if !exists {
                continue;
            }
            let event = ScrollEvent(&engine, is_document);
            let listeners = Rc::new(
                |invocation: &EventListenerInvocation<'_>,
                 source_document: &::interaction::mutation::InteractionDocument,
                 _: &::interaction::output::InteractionDOMMutationEmitter| {
                    interaction.DispatchListeners(
                        source_document,
                        invocation,
                        &mut **runtime.borrow_mut(),
                        realm,
                        &mut |error| client.borrow_mut().DidReportScriptError(error),
                    )
                },
            );
            engine.WithScopedListeners(listeners).DispatchNativeDOMEvent(
                event,
                target,
                &self.document.Handle(),
            );
        }
    }
}

impl super::local_frame::LocalFrameDomain {
    /// The child frames in frame-tree order (FrameTree::TraverseNext from
    /// the main frame, which is not included).
    fn ChildFramesInTreeOrder(&self) -> Vec<Rc<super::local_frame::LocalFrame>> {
        let mut order = Vec::new();
        let mut stack: Vec<_> = self.Children(self.root).into_iter().rev().collect();
        while let Some(frame) = stack.pop() {
            stack.extend(self.Children(frame.state.Identity()).into_iter().rev());
            order.push(frame);
        }
        order
    }
    /// Some child frame's Document has a scroll event queued.
    fn ChildFramesHavePendingScrollEvents(&self) -> bool {
        self.frames.borrow().values().any(|frame| {
            frame
                .runtime
                .borrow()
                .as_ref()
                .is_some_and(|runtime| runtime.doc.document.HasPendingScrollEvents())
        })
    }
    /// The child half of "run the scroll steps" in update the rendering:
    /// PageAnimator::ServiceScriptedAnimations (core/page/page_animator.cc)
    /// collects every local frame's Document in frame-tree order and runs
    /// ScriptedAnimationController::DispatchEvents for each, the main
    /// frame's first (PageScripts::DispatchPendingScrollEvents). Each child
    /// Document's events run in that child's Window and realm; a Document
    /// without a current Window has no listeners, and its queue empties.
    pub(super) fn DispatchChildFramesPendingScrollEvents(&self) {
        let Some(page) = self.page.upgrade() else {
            return;
        };
        for frame in self.ChildFramesInTreeOrder() {
            let Some(runtime) = frame.runtime.borrow().clone() else {
                continue;
            };
            if !runtime.doc.document.HasPendingScrollEvents() {
                continue;
            }
            let targets = runtime.doc.document.TakePendingScrollEvents();
            let window = frame
                .navigation
                .borrow()
                .window
                .clone()
                .filter(|window| Rc::ptr_eq(&window.document, &runtime.doc.document));
            let Some(window) = window else {
                continue;
            };
            let mut trace =
                browser_tracing::span("lifecycle", "Page.DispatchChildFramePendingScrollEvents");
            trace.set("targets", targets.len() as f64);
            let client = page.client.clone();
            window.executor.WithRuntimeAndRealm(&mut |script, realm| {
                runtime.doc.DispatchScrollEvents(
                    &targets,
                    &window.interaction,
                    &mut *script,
                    realm,
                    &client,
                );
                script.PerformMicrotaskCheckpoint();
            });
        }
    }
}

impl PageState {
    /// Any local frame's Document has a scroll event queued for the next
    /// rendering opportunity's scroll steps.
    pub(super) fn HasPendingScrollEvents(&self) -> bool {
        self.main.document.HasPendingScrollEvents()
            || self
                .local_frames
                .get()
                .is_some_and(|domain| domain.ChildFramesHavePendingScrollEvents())
    }
}
