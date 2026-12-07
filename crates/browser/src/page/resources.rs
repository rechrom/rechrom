//! Document resource events (image, stylesheet) and resource connection.
use super::*;

/// Image and stylesheet event queues.
impl PageState {
    pub(super) fn QueueImageEvent(&self, id: u64, loaded: bool) {
        let ticket = {
            let owner = self.main.document.borrow();
            let d = owner.GetDocument();
            let Some(index) = d.FindNodeById(id) else {
                return;
            };
            let Some(loader) = d.ExistingHTMLImageLoader(index) else {
                return;
            };
            let Some(ticket) = loader.TakeEventTicket() else {
                return;
            };
            ticket
        };
        self.CancelImageEvent(id);
        let active = Rc::new(Cell::new(true));
        self.pending_image_events
            .borrow_mut()
            .insert(id, active.clone());
        self.image_events.borrow_mut().push(PendingImageEvent {
            id,
            ticket,
            loaded,
            active,
        });
    }
    pub(super) fn CancelImageEvent(&self, id: u64) {
        if let Some(active) = self.pending_image_events.borrow_mut().remove(&id) {
            active.set(false);
        }
    }
    pub(super) fn CancelImageEvents(&self) {
        for (_, active) in self.pending_image_events.borrow_mut().drain() {
            active.set(false);
        }
        self.image_events.borrow_mut().clear();
    }
    pub(super) fn QueueStyleSheetEvent(&self, id: u64, signature: String, loaded: bool) {
        let is_link = {
            let owner = self.main.document.borrow();
            let tree = owner.GetDocument();
            tree.FindNodeById(id)
                .is_some_and(|i| tree.Node(i).IsHTMLElement("link"))
        };
        if !is_link {
            return;
        }
        self.CancelStyleSheetEvent(id);
        let active = Rc::new(Cell::new(true));
        self.pending_style_sheet_events
            .borrow_mut()
            .insert(id, active.clone());
        self.style_sheet_events
            .borrow_mut()
            .push(PendingStyleSheetEvent {
                id,
                signature,
                loaded,
                active,
            });
    }
    pub(super) fn CancelStyleSheetEvent(&self, id: u64) {
        if let Some(active) = self.pending_style_sheet_events.borrow_mut().remove(&id) {
            active.set(false);
        }
    }
    pub(super) fn CancelStyleSheetEvents(&self) {
        for (_, active) in self.pending_style_sheet_events.borrow_mut().drain() {
            active.set(false);
        }
        self.style_sheet_events.borrow_mut().clear();
    }
}

// LinkStyle::NotifyLoadedSheetAndAllCriticalSubresources schedules, rather
// than synchronously dispatches, HTMLLinkElement's load/error event. Preserve
// the request signature so an event from an obsolete href cannot complete a
// newer Rspack/Webpack stylesheet request on the same element.
pub(super) fn EnqueueStyleSheetEventTasks(
    state: &Rc<PageState>,
    window: &Rc<RefCell<WindowJavaScriptBindings>>,
    bindings: &Rc<RefCell<DOMJavaScriptBindings>>,
    engine: &::interaction::Interaction<'static>,
) {
    let events = std::mem::take(&mut *state.style_sheet_events.borrow_mut());
    for event in events {
        if !event.active.get() {
            continue;
        }
        let weak_state = Rc::downgrade(state);
        let weak_bindings = Rc::downgrade(bindings);
        let engine = engine.clone();
        window.borrow_mut().EnqueueTaskWithRuntime(
            Box::new(move |runtime, realm| {
                if !event.active.replace(false) {
                    return;
                }
                let (Some(state), Some(bindings)) = (weak_state.upgrade(), weak_bindings.upgrade())
                else {
                    return;
                };
                let current_request = {
                    let owner = state.main.document.borrow();
                    let tree = owner.GetDocument();
                    tree.FindNodeById(event.id).is_some_and(|i| {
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
                            ) == event.signature
                    })
                };
                if current_request {
                    JavaScriptResourceClient {
                        state: state.clone(),
                        bindings,
                        runtime,
                        realm,
                        engine,
                    }
                    .DispatchStyleSheetEventTask(event.id, event.loaded);
                }
                let mut pending = state.pending_style_sheet_events.borrow_mut();
                if pending
                    .get(&event.id)
                    .is_some_and(|active| Rc::ptr_eq(active, &event.active))
                {
                    pending.remove(&event.id);
                }
            }),
            None,
        );
    }
}

// ImageLoader::ImageNotifyFinished posts a cancellable DOM-manipulation task
// (blink/renderer/core/loader/image_loader.cc). Keep registration outside any
// borrowed Window host object: mutations can be emitted from a host callback.
pub(super) fn EnqueueImageEventTasks(
    state: &Rc<PageState>,
    window: &Rc<RefCell<WindowJavaScriptBindings>>,
    bindings: &Rc<RefCell<DOMJavaScriptBindings>>,
    engine: &::interaction::Interaction<'static>,
) {
    let events = std::mem::take(&mut *state.image_events.borrow_mut());
    for event in events {
        if !event.active.get() {
            continue;
        }
        let weak_state = Rc::downgrade(state);
        let weak_bindings = Rc::downgrade(bindings);
        let engine = engine.clone();
        window.borrow_mut().EnqueueTaskWithRuntime(
            Box::new(move |runtime, realm| {
                if !event.active.replace(false) {
                    return;
                }
                let (Some(state), Some(bindings)) = (weak_state.upgrade(), weak_bindings.upgrade())
                else {
                    return;
                };
                let delay = {
                    let owner = state.main.document.borrow();
                    let document = owner.GetDocument();
                    if document.FindNodeById(event.id).is_some_and(|node| {
                        document.NodeHandle(node) == event.ticket.loader.Element()
                    }) {
                        event.ticket.loader.BeginEventDispatch(&event.ticket)
                    } else {
                        None
                    }
                };
                if let Some(_delay) = delay {
                    let skip = {
                        let owner = state.main.document.borrow();
                        let document = owner.GetDocument();
                        document.FindNodeById(event.id).is_some_and(|index| {
                            document.HTMLImageLoaderShouldSkipEventDispatch(index)
                        })
                    };
                    if !skip {
                        JavaScriptResourceClient {
                            state: state.clone(),
                            bindings,
                            runtime,
                            realm,
                            engine,
                        }
                        .DispatchImageEventTask(event.id, event.loaded);
                    }
                }
                // A listener may have queued another request for the same element.
                let mut pending = state.pending_image_events.borrow_mut();
                if pending
                    .get(&event.id)
                    .is_some_and(|active| Rc::ptr_eq(active, &event.active))
                {
                    pending.remove(&event.id);
                }
            }),
            None,
        );
    }
}

// FrameSelection schedules `selectionchange` on the user-interaction task
// source. Keep the DOM's scheduled-target bit until the queued task begins so
// synchronous selection mutations coalesce exactly once.
pub(super) fn EnqueueSelectionchangeEventTasks(
    state: &Rc<PageState>,
    window: &Rc<RefCell<WindowJavaScriptBindings>>,
    bindings: &Rc<RefCell<DOMJavaScriptBindings>>,
    engine: &::interaction::Interaction<'static>,
) {
    let targets = std::mem::take(&mut *state.selectionchange_event_targets.borrow_mut());
    for target in targets {
        let weak_state = Rc::downgrade(state);
        let weak_bindings = Rc::downgrade(bindings);
        let engine = engine.clone();
        window.borrow_mut().EnqueueTaskWithRuntime(
            Box::new(move |runtime, realm| {
                let (Some(state), Some(bindings)) = (weak_state.upgrade(), weak_bindings.upgrade())
                else {
                    return;
                };
                let connected = {
                    let mut owner = state.main.document.borrow_mut();
                    let document = owner.GetDocumentMut();
                    document.ClearScheduledSelectionchangeEvent(target);
                    document.FindNodeById(target).is_some()
                };
                if connected {
                    JavaScriptResourceClient {
                        state,
                        bindings,
                        runtime,
                        realm,
                        engine,
                    }
                    .DispatchSelectionchangeEventTask(target);
                }
            }),
            None,
        );
    }
}

impl JavaScriptResourceClient<'_> {
    fn DispatchSelectionchangeEventTask(&mut self, id: u64) {
        // The flags the compatibility Event gave selectionchange (bubbling,
        // cancelable, composed) are kept until the Blink creator
        // (FrameSelection / TextControlElement selectionchange scheduling)
        // is translated.
        let event = {
            use ::interaction::events::{Event, EventInit, EventRef};
            let clock = self.engine.Query().EventClock();
            EventRef::new(Event::CreateWithInitializer(
                "selectionchange",
                &EventInit {
                    bubbles: true,
                    cancelable: true,
                    composed: true,
                },
                clock.as_ref(),
            ))
        };
        let runtime = RefCell::new(&mut *self.runtime);
        let listeners = Rc::new(
            |invocation: &EventListenerInvocation<'_>,
             _: &::interaction::mutation::InteractionDocument,
             _: &::interaction::output::InteractionDOMMutationEmitter| {
                DispatchListeners(
                    &self.state,
                    &self.bindings,
                    invocation,
                    &mut **runtime.borrow_mut(),
                    self.realm,
                )
            },
        );
        self.engine.WithScopedListeners(listeners).DispatchNativeDOMEvent(
            event,
            id,
            &self.state.main.document.Handle(),
        );
    }

    fn DispatchImageEventTask(&mut self, id: u64, loaded: bool) {
        let event = ResourceElementEvent(&self.engine, loaded);
        let runtime = RefCell::new(&mut *self.runtime);
        let listeners = Rc::new(
            |invocation: &EventListenerInvocation<'_>,
             _: &::interaction::mutation::InteractionDocument,
             _: &::interaction::output::InteractionDOMMutationEmitter| {
                DispatchListeners(
                    &self.state,
                    &self.bindings,
                    invocation,
                    &mut **runtime.borrow_mut(),
                    self.realm,
                )
            },
        );
        self.engine.WithScopedListeners(listeners).DispatchNativeDOMEvent(
            event,
            id,
            &self.state.main.document.Handle(),
        );
        drop(runtime);
        // WindowJavaScriptBindings completes this DOM task with the normal
        // full microtask checkpoint and exception reporting, exactly once.
    }
    fn DispatchStyleSheetEventTask(&mut self, id: u64, loaded: bool) {
        let event = ResourceElementEvent(&self.engine, loaded);
        let runtime = RefCell::new(&mut *self.runtime);
        let listeners = Rc::new(
            |invocation: &EventListenerInvocation<'_>,
             _: &::interaction::mutation::InteractionDocument,
             _: &::interaction::output::InteractionDOMMutationEmitter| {
                DispatchListeners(
                    &self.state,
                    &self.bindings,
                    invocation,
                    &mut **runtime.borrow_mut(),
                    self.realm,
                )
            },
        );
        self.engine.WithScopedListeners(listeners).DispatchNativeDOMEvent(
            event,
            id,
            &self.state.main.document.Handle(),
        );
    }
}
