//! The frame dispatcher's EventDispatcher edges for ordinary synchronous Page
//! event dispatch.
//!
//! The live DOM snapshot and canonical Event are the only path/event owners.
//! WebAPI retains its listener map; the callback receives the phase already
//! selected by EventDispatcher, NodeEventContext, or WindowEventContext.
//!
//! The frame's dispatcher (with the input's `DispatchTurn`) is itself the
//! `EventDispatcherContext` of every dispatch (the Document's dispatch facts,
//! local listener invocation, the scoped event queue, simulated-click events
//! and the dispatch observer) except the Node default actions, which are the
//! DefaultActionsUnit's `DefaultActions` held on the dispatch's own stack
//! with its pre-dispatch activation state (event_dispatcher.cc:212-238); the
//! dispatcher is their `DefaultActionsHost`. The propagation result is the
//! turn's in-flight entry for that dispatch.

use super::{DispatchEventResult, DispatchTurn, EventDispatcher as PageEventDispatcher};
use crate::{
    event_dispatch_unit::{dom_event::HostTargetId, event::EventProjection},
    event::{EventListenerInvocation, EventPhase},
    ownership::ReadNode,
    InteractionEffect, InteractionOutput,
};
use interaction_event_dispatch::core::{
    dom::{
        events::{
            event::{EventRef, EventTargetKind, EventTargetRef},
            event_dispatch_result::DispatchEventResult as NativeResult,
            event_dispatcher::{
                BaseEventDispatchHook, EventDispatchHandlingStateRef, EventDispatchHook,
                EventDispatcher, EventDispatcherContext, ScopedEventQueue, SimulatedClickHost,
            },
            event_path::LocalEventDispatch,
            event_target::{EventTarget, ExternalEventListenerInvoker},
        },
        node::Node,
    },
    events::mouse_event::{MouseEvent, MouseNestedDispatch},
};
use interaction_default::default_actions_unit::{
    DefaultActionsHost, PopupLifecycle,
};
use interaction_input::base::time::time::TimeTicks;
use std::rc::Rc;
use crate::engine::components::{IDefaultActionEngine, NodeActionContext};

/// One `EventDispatcher::Dispatch` running in a turn: whether its
/// propagation stopped. Its Node default actions (with the pre-dispatch
/// activation state) are the DefaultActionsUnit's `DefaultActions` the
/// dispatch holds on its own stack.
pub(crate) struct InFlightDispatch<'frame> {
    propagation_stopped: bool,
    _frame: std::marker::PhantomData<&'frame ()>,
}

/// Pops the dispatch's in-flight entry (and any a failed nested dispatch
/// left above it) when the dispatch ends, also on unwind.
struct InFlightScope<'turn, 'listener, 'frame> {
    turn: &'turn DispatchTurn<'listener, 'frame>,
    depth: usize,
}
impl<'turn, 'listener, 'frame> InFlightScope<'turn, 'listener, 'frame> {
    fn Enter(turn: &'turn DispatchTurn<'listener, 'frame>) -> Self {
        let mut stack = turn.in_flight.borrow_mut();
        let depth = stack.len();
        stack.push(InFlightDispatch {
            propagation_stopped: false,
            _frame: std::marker::PhantomData,
        });
        Self { turn, depth }
    }
    fn PropagationStopped(&self) -> bool {
        self.turn
            .in_flight
            .borrow()
            .get(self.depth)
            .is_some_and(|entry| entry.propagation_stopped)
    }
}
impl Drop for InFlightScope<'_, '_, '_> {
    fn drop(&mut self) {
        // Drop the entries after the borrow ends.
        let popped: Vec<_> = {
            let mut stack = self.turn.in_flight.borrow_mut();
            let depth = self.depth.min(stack.len());
            stack.drain(depth..).collect()
        };
        drop(popped);
    }
}

impl<'listener, 'frame> PageEventDispatcher<'listener, 'frame> {
    /// The innermost dispatch of this turn: the one whose EventDispatcher is
    /// calling back now (nested dispatches have popped before it resumes).
    fn InFlight<R>(&self, f: impl FnOnce(&mut InFlightDispatch<'frame>) -> R) -> R {
        let mut stack = self.turn.in_flight.borrow_mut();
        f(stack
            .last_mut()
            .expect("a Node default action runs inside its EventDispatcher::Dispatch"))
    }
    /// The u64 host id of a Node/Window target for the default-action and
    /// interaction state still keyed by id (seam until round B2).
    fn NodeId(&self, target: &EventTargetRef) -> u64 {
        HostTargetId(target).expect("retained Page target")
    }
    /// The frame's listener invocation for the step EventDispatcher set up on
    /// `event`. Clone the callback before entering it; no listener slot, DOM,
    /// Event, or state borrow survives synchronous JavaScript/nested dispatch.
    fn InvokeListeners(&self, event: &EventRef) {
        let Some(listener) = self.turn.listeners.borrow().clone() else {
            return;
        };
        let (target_node_id, current_target_node_id, phase, capture_listeners) =
            ListenerStep(self, event);
        // The WebAPI listener invocation keys wrappers by host id.
        let focused_node_id = self.units.state.borrow().focused_element.map(dom::Element::Id);
        let invocation = EventListenerInvocation {
            target_node_id,
            current_target_node_id,
            phase,
            capture_listeners,
            focused_node_id,
            event,
        };
        let result = listener(&invocation, &self.document, &self.emit);
        EventProjection::FromCanonical(event.clone()).ApplyListenerResult(result);
    }
}

/// Node::DispatchEvent of an already created Blink Event at `target` (0 is the
/// Window): EventDispatcher::DispatchEvent over this frame's dispatcher,
/// reporting the result read from that Event.
fn DispatchNative<'listener, 'frame>(
    dispatcher: &PageEventDispatcher<'listener, 'frame>,
    event: EventRef,
    target: &EventTargetRef,
    direct: bool,
) -> Result<
    (crate::InteractionResult, DispatchEventResult),
    crate::native_interaction::InteractionError,
> {
    let projection = EventProjection::FromCanonical(event);
    let result = crate::native_interaction::DispatchWithPorts(
        &projection,
        target,
        |projection, node| {
            // The DefaultActionsUnit's Node default actions for this
            // dispatch, on its stack as Blink keeps them.
            let frame = FrameDispatch {
                frame: dispatcher,
                defaults: dispatcher.units.components.default_actions.as_deref().map(|engine| {
                    (engine, NodeActionContext::new(dispatcher))
                }),
            };
            let in_flight = InFlightScope::Enter(&dispatcher.turn);
            // EventDispatcher::DispatchSimulatedClick dispatches its events with
            // EventDispatcher(...).Dispatch() (event_dispatcher.cc:136-152),
            // never through the Event's own DispatchEvent override: no
            // MouseEvent path adjustment and no detail-2 dblclick.
            let hook: Box<dyn EventDispatchHook + '_> = if direct {
                Box::new(BaseEventDispatchHook)
            } else {
                projection.DispatchHook(dispatcher)
            };
            let context = EventDispatcherContext {
                paths: &dispatcher.paths,
                local_events: &frame,
                event_dispatch: hook.as_ref(),
            };
            let native = projection.EventRef();
            if node.Kind() == EventTargetKind::Window {
                dispatcher.DispatchWindowEvent(node, &native);
                return native.borrow().BaseEvent().PropagationStopped();
            }
            EventDispatcher::DispatchEvent(node.clone(), native, &context);
            in_flight.PropagationStopped()
        },
    )?;
    let default_handled = projection.EventRef().borrow().BaseEvent().DefaultHandled();
    let page_result = DispatchEventResult {
        target_node_id: result.target_node_id,
        default_prevented: result.default_prevented,
        propagation_stopped: result.propagation_stopped,
        default_handled,
    };
    let accumulator = dispatcher.turn.input_dispatch_result.borrow().clone();
    if let Some(accumulator) = accumulator {
        let previous = accumulator.get();
        accumulator.set(DispatchEventResult {
            target_node_id: result.target_node_id.or(previous.target_node_id),
            default_prevented: previous.default_prevented || result.default_prevented,
            propagation_stopped: previous.propagation_stopped || result.propagation_stopped,
            default_handled: previous.default_handled || default_handled,
        });
    }
    Ok((result, page_result))
}

// Source event_dispatcher.cc:88-93 assigns the original retained target;
// ScopedEventQueue decides whether this owner is dispatched now or at flush.
pub(crate) fn DispatchScoped(
    dispatcher: &PageEventDispatcher<'_, '_>,
    event: EventRef,
    target: u64,
) {
    let Some(node) = dispatcher.targets.ResolveTarget(target) else {
        return;
    };
    EventDispatcher::DispatchScopedEventWithQueue(&node, event, &dispatcher.paths, dispatcher);
}

impl ScopedEventQueue for PageEventDispatcher<'_, '_> {
    fn EnqueueEvent(&self, event: EventRef) {
        self.scoped_queue
            .EnqueueEvent(event, &|event| DispatchQueued(self, event));
    }
}

pub(crate) fn DispatchQueued(dispatcher: &PageEventDispatcher<'_, '_>, event: EventRef) {
    let target = event
        .borrow()
        .BaseEvent()
        .RawTarget()
        .expect("queued event retains its Page target");
    DispatchCanonical(dispatcher, event, &target);
}

/// FormDataEvent retains the mutable native data owner through listener reentry.
pub(crate) fn DispatchFormData(
    dispatcher: &PageEventDispatcher<'_, '_>,
    target: u64,
    data: Rc<interaction_event_dispatch::core::fileapi::form_data_object::FormDataObject>,
) {
    let mut event = interaction_event_dispatch::core::events::form_data_event::FormDataEvent::new(
        data,
        dispatcher.units.event_dispatch.clock.as_ref(),
    );
    use interaction_event_dispatch::core::dom::events::event::EventInterface;
    // EventTarget::DispatchEvent's internal (non-bindings) trust assignment.
    event.BaseEventMut().SetTrusted(true);
    let Some(target) = dispatcher.targets.ResolveTarget(target) else {
        return;
    };
    DispatchCanonical(dispatcher, EventRef::new(event), &target);
}

pub(crate) fn DispatchCanonical(
    dispatcher: &PageEventDispatcher<'_, '_>,
    event: EventRef,
    target: &EventTargetRef,
) -> NativeResult {
    DispatchCanonicalWithResult(dispatcher, event, target).0
}

/// CloseWatcher is a direct EventTarget. The existing WebAPI listener owner
/// performs source listener selection against this same canonical EventRef.
pub(crate) fn DispatchCloseWatcher(
    dispatcher: &PageEventDispatcher<'_, '_>,
    event: EventRef,
    target: &Rc<interaction_default::core::html::closewatcher::close_watcher::NativeCloseWatcher>,
) -> NativeResult {
    assert!(
        dispatcher.turn.listeners.borrow().is_some() || !target.target.HasEventListeners(),
        "CloseWatcher script listeners require the current scoped runtime"
    );
    struct Listeners<'a, 'listener, 'frame> {
        dispatcher: &'a PageEventDispatcher<'listener, 'frame>,
        id: u64,
    }
    impl ExternalEventListenerInvoker for Listeners<'_, '_, '_> {
        fn FireEventListeners(&self, event: &EventRef) -> NativeResult {
            let listener = self.dispatcher.turn.listeners.borrow().clone();
            if let Some(listener) = listener {
                let projection =
                    EventProjection::FromCanonical(event.clone());
                let (_, _, phase, capture_listeners) = ListenerStep(self.dispatcher, event);
                let invocation = EventListenerInvocation {
                    target_node_id: self.id,
                    current_target_node_id: self.id,
                    phase,
                    capture_listeners,
                    focused_node_id: self
                        .dispatcher
                        .units
                        .state
                        .borrow()
                        .focused_element
                        .map(dom::Element::Id),
                    event,
                };
                let result = listener(
                    &invocation,
                    &self.dispatcher.document,
                    &self.dispatcher.emit,
                );
                projection.ApplyListenerResult(result);
            }
            EventTarget::GetDispatchEventResult(event.borrow().BaseEvent())
        }
    }
    target.target.DispatchEventWithExternalListeners(
        &event,
        &Listeners {
            dispatcher,
            id: target.host_id,
        },
    )
}

pub(crate) fn DispatchCanonicalWithResult(
    dispatcher: &PageEventDispatcher<'_, '_>,
    event: EventRef,
    target: &EventTargetRef,
) -> (NativeResult, DispatchEventResult) {
    let Ok((_, result)) = DispatchNative(dispatcher, event.clone(), target, false) else {
        return (NativeResult::kNotCanceled, DispatchEventResult::default());
    };
    (EventTarget::GetDispatchEventResult(event.borrow().BaseEvent()), result)
}

/// One event of EventDispatcher::DispatchSimulatedClick, dispatched directly.
fn DispatchSimulatedEvent(
    dispatcher: &PageEventDispatcher<'_, '_>,
    event: EventRef,
    target: &EventTargetRef,
) -> NativeResult {
    if DispatchNative(dispatcher, event.clone(), target, true).is_err() {
        return NativeResult::kNotCanceled;
    }
    EventTarget::GetDispatchEventResult(event.borrow().BaseEvent())
}

/// A control's activation (HTMLElement::DispatchSimulatedClick) with its
/// triggering event: EventDispatcher::DispatchSimulatedClick over the frame's
/// dispatcher.
pub(crate) fn DispatchSimulated(
    dispatcher: &PageEventDispatcher<'_, '_>,
    target: u64,
    underlying: &EventRef,
) -> Result<(), interaction_event_dispatch::core::events::simulated_event_util::RequiredSimulatedEventInput>
{
    use interaction_event_dispatch::core::dom::events::simulated_click_options::SimulatedClickCreationScope;
    let Some(node) = dispatcher.targets.ResolveTarget(target) else {
        return Ok(());
    };
    let target_node = node.clone();
    EventDispatcher::DispatchSimulatedClickWithDispatch(
        node,
        Some(underlying),
        SimulatedClickCreationScope::kFromUserAgent,
        dispatcher,
        &mut |event| DispatchSimulatedEvent(dispatcher, event, &target_node),
    )
}

/// AccessKeyAction enters EventDispatcher's source simulated-click path with
/// no underlying event. Keep this separate from control activation, whose
/// triggering Event identity is required above.
// Source: event_dispatcher.cc:95-157; element.cc:3258-3265.
pub(crate) fn DispatchSimulatedWithoutUnderlying(
    dispatcher: &PageEventDispatcher<'_, '_>,
    target: u64,
    creation_scope: interaction_event_dispatch::core::dom::events::simulated_click_options::SimulatedClickCreationScope,
) -> Result<(), interaction_event_dispatch::core::events::simulated_event_util::RequiredSimulatedEventInput>
{
    let Some(node) = dispatcher.targets.ResolveTarget(target) else {
        return Ok(());
    };
    let target_node = node.clone();
    EventDispatcher::DispatchSimulatedClickWithDispatch(
        node,
        None,
        creation_scope,
        dispatcher,
        &mut |event| DispatchSimulatedEvent(dispatcher, event, &target_node),
    )
}

/// Node::DispatchDOMActivateEvent (`interaction_event_dispatch` Node) at
/// `target` through the frame's scoped event queue.
pub(crate) fn DispatchDOMActivate(
    dispatcher: &PageEventDispatcher<'_, '_>,
    target: u64,
    underlying: &EventRef,
) -> NativeResult {
    let Some(node) = dispatcher.targets.ResolveTarget(target) else {
        return NativeResult::kNotCanceled;
    };
    Node::DispatchDOMActivateEvent(
        &node,
        underlying,
        Some(dispatcher.targets.WindowView()),
        dispatcher.units.event_dispatch.clock.as_ref(),
        &dispatcher.paths,
        dispatcher,
    )
}

/// The step EventDispatcher (NodeEventContext / WindowEventContext) set up on
/// the Event for this listener invocation: target, currentTarget and phase,
/// and whether only capture listeners run.
fn ListenerStep(
    _dispatcher: &PageEventDispatcher<'_, '_>,
    event: &EventRef,
) -> (u64, u64, EventPhase, bool) {
    use interaction_event_dispatch::core::dom::events::event::PhaseType;
    let owner = event.borrow();
    let base = owner.BaseEvent();
    let id = |target: Option<EventTargetRef>| {
        target
            .as_ref()
            .and_then(HostTargetId)
            .unwrap_or(0)
    };
    let phase = match base.eventPhase() {
        PhaseType::kNone => EventPhase::kNone,
        PhaseType::kCapturingPhase => EventPhase::kCapturing,
        PhaseType::kAtTarget => EventPhase::kAtTarget,
        PhaseType::kBubblingPhase => EventPhase::kBubbling,
    };
    let capture = base.eventPhase() == PhaseType::kCapturingPhase
        || base.FireOnlyCaptureListenersAtTarget();
    (id(base.target()), id(base.currentTarget()), phase, capture)
}

// The frame-side methods of EventDispatcher's LocalEventDispatch facet; the
// per-dispatch FrameDispatch below adds the Node default actions.
impl<'listener, 'frame> PageEventDispatcher<'listener, 'frame> {
    fn DispatchWindowEvent(&self, window: &EventTargetRef, event: &EventRef) -> NativeResult {
        EventTarget::DispatchEventAtTarget(event, window.clone(), window.clone(), true, self)
    }
    fn DispatchWindowEventWithTarget(
        &self,
        window: &EventTargetRef,
        event: &EventRef,
        target: &EventTargetRef,
    ) -> NativeResult {
        // LocalDOMWindow::DispatchEvent(event, legacy_target), cc:2371.
        event.borrow_mut().BaseEventMut().SetTrusted(true);
        EventTarget::DispatchEventAtTarget(event, target.clone(), window.clone(), true, self)
    }
    fn HandleNodeLocalEvents(&self, _: &EventTargetRef, event: &EventRef) {
        self.InvokeListeners(event);
    }
    fn FireWindowEventListeners(&self, _: &EventTargetRef, event: &EventRef) {
        self.InvokeListeners(event);
    }
    fn DidFinishEvent(&self, _: &EventRef) {}
    // The Document facts EventDispatcher reads (event_dispatcher.cc:76,161,
    // 195-198,300-301,433-434,474).
    fn BeginUIEventTiming(&self, event: &EventRef) -> Box<dyn std::any::Any> {
        use interaction_default::core::timing::event_timing::UIEventTiming;
        // A retired Document may retain its dispatcher after its initial
        // Window was reused. Resolve frame availability on that Document,
        // before consulting the retained Window's now-current environment.
        let performance = self
            .document
            .borrow()
            .GetDocument()
            .IsActive()
            .then(|| self.EventTiming())
            .flatten();
        Box::new(match performance {
            Some(performance) => UIEventTiming::new(performance, event.clone()),
            None => UIEventTiming::ForAbsentFrame(),
        })
    }
    fn IsMainSequence(&self) -> bool {
        true
    }
    // The old Page endpoint does not provide listener-interest summaries. Do
    // not skip capture: WebAPI performs its own registration selection.
    fn HasCaptureListener(&self, _: &EventTargetRef) -> bool {
        true
    }
    fn SkipEventCaptureEnabled(&self) -> bool {
        false
    }
    fn WideViewportQuirkEnabled(&self, _: &EventTargetRef) -> Option<bool> {
        None
    }
    fn ClearPopoverPickerPointerdown(&self, _: &EventTargetRef) {}
}

/// EventDispatcher's one frame-side facet for one dispatch: this frame's
/// dispatcher (Document facts, Window and local listener delivery) and the
/// DefaultActionsUnit's Node default actions, kept on that dispatch's stack
/// as Blink keeps them (event_dispatcher.cc:212-238).
struct FrameDispatch<'dispatch, 'listener, 'frame> {
    frame: &'dispatch PageEventDispatcher<'listener, 'frame>,
    defaults: Option<(&'dispatch dyn IDefaultActionEngine, NodeActionContext<'dispatch, 'listener, 'frame>)>,
}
impl LocalEventDispatch for FrameDispatch<'_, '_, '_> {
    fn BeginUIEventTiming(&self, event: &EventRef) -> Box<dyn std::any::Any> {
        self.frame.BeginUIEventTiming(event)
    }
    fn IsMainSequence(&self) -> bool {
        self.frame.IsMainSequence()
    }
    fn HasCaptureListener(&self, node: &EventTargetRef) -> bool {
        self.frame.HasCaptureListener(node)
    }
    fn SkipEventCaptureEnabled(&self) -> bool {
        self.frame.SkipEventCaptureEnabled()
    }
    fn WideViewportQuirkEnabled(&self, node: &EventTargetRef) -> Option<bool> {
        self.frame.WideViewportQuirkEnabled(node)
    }
    fn ClearPopoverPickerPointerdown(&self, node: &EventTargetRef) {
        self.frame.ClearPopoverPickerPointerdown(node)
    }
    fn IsHTMLSelectElement(&self, node: &EventTargetRef) -> bool {
        self.defaults.as_ref().is_some_and(|(actions, ctx)| actions.IsHTMLSelectElement(ctx, node))
    }
    fn HasActivationBehavior(&self, node: &EventTargetRef) -> bool {
        self.defaults.as_ref().is_some_and(|(actions, ctx)| actions.HasActivationBehavior(ctx, node))
    }
    fn LegacyPreActivationBehavior(
        &self,
        node: &EventTargetRef,
        event: &EventRef,
    ) -> Option<EventDispatchHandlingStateRef> {
        let (actions, ctx) = self.defaults.as_ref()?;
        actions.LegacyPreActivationBehavior(ctx, node, event)
    }
    fn RunActivationBehavior(
        &self,
        node: &EventTargetRef,
        event: &EventRef,
        state: Option<&EventDispatchHandlingStateRef>,
    ) {
        if let Some((actions, ctx)) = &self.defaults {
            actions.RunActivationBehavior(ctx, node, event, state);
        }
    }
    fn DefaultEventHandler(
        &self,
        node: &EventTargetRef,
        event: &EventRef,
        invocation: Option<&dyn interaction_event_dispatch::bindings::script_invocation::ScriptInvocation>,
    ) {
        if let Some((actions, ctx)) = &self.defaults {
            actions.DefaultEventHandler(ctx, node, event, invocation);
        }
    }
    fn DispatchWindowEvent(&self, window: &EventTargetRef, event: &EventRef) -> NativeResult {
        self.frame.DispatchWindowEvent(window, event)
    }
    fn DispatchWindowEventWithTarget(
        &self,
        window: &EventTargetRef,
        event: &EventRef,
        target: &EventTargetRef,
    ) -> NativeResult {
        self.frame.DispatchWindowEventWithTarget(window, event, target)
    }
    fn HandleNodeLocalEvents(&self, node: &EventTargetRef, event: &EventRef) {
        self.frame.HandleNodeLocalEvents(node, event)
    }
    fn FireWindowEventListeners(&self, window: &EventTargetRef, event: &EventRef) {
        self.frame.FireWindowEventListeners(window, event)
    }
    fn DidFinishEvent(&self, event: &EventRef) {
        self.frame.DidFinishEvent(event)
    }
    fn DidFinishPropagation(&self, event: &EventRef) {
        self.frame.DidFinishPropagation(event)
    }
    fn DidDispatch(&self, event: &EventRef) {
        self.frame.DidDispatch(event)
    }
}
impl ExternalEventListenerInvoker for PageEventDispatcher<'_, '_> {
    fn FireEventListeners(&self, event: &EventRef) -> NativeResult {
        self.InvokeListeners(event);
        EventTarget::GetDispatchEventResult(event.borrow().BaseEvent())
    }
}

impl<'listener, 'frame> PageEventDispatcher<'listener, 'frame> {
    /// The DefaultActionsUnit's popup lifecycle (popover, dialog,
    /// CloseWatcher, details toggle, interestfor, LocalFrame history
    /// activation) for this turn: the unit's borrow of this dispatcher, the
    /// frame's `FrameDefaultActions` and the FocusUnit's Document owners.
    pub(crate) fn PopupLifecycle(&self) -> PopupLifecycle<'frame> {
        PopupLifecycle::new(
            self.Context(),
            &self.units.default_actions,
            self.focus_services.clone(),
            self.units.focus.Navigation(),
        )
    }
}

/// The frame's dispatcher is the DefaultActionsUnit's host for the turn: the
/// default actions reach the EventDispatchUnit, the FocusUnit and EditingUnit
/// owners, the turn's resident geometry and the EventHandling default tails
/// through it, and read the DOM themselves.
impl<'listener, 'frame> DefaultActionsHost for PageEventDispatcher<'listener, 'frame> {
    // The default actions name targets by node id (seam until round B2).
    fn DispatchEvent(&self, target: u64, event: EventRef) -> NativeResult {
        match self.targets.ResolveTarget(target) {
            Some(target) => DispatchCanonical(self, event, &target),
            None => NativeResult::kNotCanceled,
        }
    }
    fn DispatchScopedEvent(&self, target: u64, event: EventRef) {
        DispatchScoped(self, event, target);
    }
    fn PostSearchTask(&self, target: u64) {
        use crate::frame_host::{FrameTask, FrameTaskType};
        let Some(frame) = self.units.frame_host.borrow().as_ref().map(|host| host.frame) else {
            return;
        };
        let Some(clients) = self.units.frame_clients.borrow().clone() else {
            return;
        };
        let _ = clients.scheduler.PostTask(
            frame,
            FrameTaskType::UserInteraction,
            FrameTask::Search {
                document: std::rc::Rc::downgrade(&self.document),
                target,
            },
            std::time::Duration::ZERO,
        );
    }
    fn DispatchSimulatedClick(&self, target: u64, underlying: &EventRef) {
        // Control defaults carry their triggering timestamp and do not
        // require accessibility geometry.
        let _ = DispatchSimulated(self, target, underlying);
    }
    fn DispatchSimulatedClickWithoutEvent(&self, target: u64) {
        let _ = DispatchSimulatedWithoutUnderlying(
            self,
            target,
            interaction_event_dispatch::core::dom::events::simulated_click_options::SimulatedClickCreationScope::kFromUserAgent,
        );
    }
    fn DispatchDOMActivate(&self, target: u64, underlying: &EventRef) -> NativeResult {
        DispatchDOMActivate(self, target, underlying)
    }
    fn DispatchFormData(
        &self,
        target: u64,
        data: Rc<interaction_event_dispatch::core::fileapi::form_data_object::FormDataObject>,
    ) {
        DispatchFormData(self, target, data);
    }
    fn BeginEventQueueScope(
        &self,
    ) -> interaction_event_dispatch::core::dom::events::scoped_event_queue::EventQueueScope<'_> {
        self.FormStateEventQueueScope()
    }
    fn CloseDialog(&self, dialog: u64, result: Rc<[u16]>) {
        self.PopupLifecycle().CloseDialogForForm(dialog, &result);
    }
    fn HandlePopoverInvokerCommand(
        &self,
        popover: u64,
        invoker: u64,
        action: interaction_default::core::html::popover_lifecycle::PopoverTriggerAction,
    ) {
        // The invoker's default action has no exception state: a lifecycle
        // failure is an invariant breach of the popup owner.
        self.PopupLifecycle()
            .HandlePopoverInvokerCommand(popover, invoker, action)
            .unwrap_or_else(|error| std::panic::panic_any(error));
    }
    fn DispatchReadyStateChanged(&self) {
        let target = {
            let document = self.document.borrow().GetDocument().RootHandle();
            self.targets.Target(document)
        };
        // Source document.cc SetReadyState:
        // DispatchEvent(*Event::Create(event_type_names::kReadystatechange)).
        let mut event = interaction_event_dispatch::core::dom::events::event::Event::CreateWithType(
            "readystatechange",
            self.units.event_dispatch.clock.as_ref(),
        );
        event.SetTrusted(true);
        DispatchCanonical(self, EventRef::new(event), &target);
    }
    fn DispatchCloseWatcherEvent(
        &self,
        watcher: &Rc<interaction_default::core::html::closewatcher::close_watcher::NativeCloseWatcher>,
        event: EventRef,
    ) -> NativeResult {
        DispatchCloseWatcher(self, event, watcher)
    }
    fn ClearFocusedElement(&self) {
        use interaction_focus::core::page::focus_controller::FocusDispatchScope;
        let Some(focus) = &self.focus_services else { return };
        focus.ClearFocusedElementWithScope(&FocusDispatchScope {
                focus_events: Some(self),
                ..Default::default()
            });
    }
    fn LastKnownMousePositionInViewport(&self) -> Option<gfx::PointF> {
        let mouse = &self.units.event_handling.source_input.mouse;
        if mouse.IsMousePositionUnknown() {
            return None;
        }
        // This Page is the local frame root and has an inactive VisualViewport,
        // so EventHandler::ViewportToFrame retains the same widget coordinates.
        let point = mouse.LastKnownMousePositionInViewport();
        Some(gfx::PointF::new(point.x(), point.y()))
    }
    fn NotifyHistoryUserActivation(&self, now: TimeTicks) {
        self.InteractionOutput()(InteractionOutput::Effect(
            InteractionEffect::NotifyHistoryUserActivation(now),
        ));
    }
    fn ConsumeHistoryUserActivation(&self) {
        self.InteractionOutput()(InteractionOutput::Effect(
            InteractionEffect::ConsumeHistoryUserActivation,
        ));
    }
    // LocalFrame::HasTransientUserActivation (local_frame.cc): the frame's
    // UserActivationState (user_activation_state.cc:48-58) at the event
    // clock's now.
    fn HasTransientUserActivation(&self) -> bool {
        self.units
            .event_handling
            .source_input
            .pointer_frame
            .activation
            .borrow()
            .IsActive(self.units.event_dispatch.clock.Now())
    }
    // LocalFrame::ConsumeTransientUserActivation (local_frame.cc) →
    // UserActivationState::ConsumeIfActive (user_activation_state.cc:60-65).
    // Gap: Blink consumes the activation of every frame of the frame tree
    // (Frame::ConsumeTransientUserActivationInFrameTree); only this frame's
    // state is consumed here.
    fn ConsumeTransientUserActivation(&self) -> bool {
        let now = self.units.event_dispatch.clock.Now();
        self.units
            .event_handling
            .source_input
            .pointer_frame
            .activation
            .borrow_mut()
            .ConsumeIfActive(now)
    }
    fn FileChooserOpened(
        &self,
        input: u64,
        multiple: bool,
    ) -> interaction_output::core::page::file_chooser::FileChooserProbe {
        let document = self.document.borrow().GetDocument().RootHandle().Identity();
        let frame = self.units.event_handling.mouse_frame_geometry.borrow().clone();
        frame
            .map(|frame| frame.FileChooserOpened(document, input, multiple))
            .unwrap_or_default()
    }
    fn OpenFileChooser(
        &self,
        request: interaction_output::core::page::file_chooser::FileChooserRequest,
    ) -> bool {
        let frame = self.units.event_handling.mouse_frame_geometry.borrow().clone();
        frame.is_some_and(|frame| frame.OpenFileChooser(request))
    }
    fn OpenColorChooser(
        &self,
        request: interaction_output::core::page::color_chooser::ColorChooserRequest,
    ) -> bool {
        let frame = self.units.event_handling.mouse_frame_geometry.borrow().clone();
        frame.is_some_and(|frame| frame.OpenColorChooser(request))
    }
    fn Focus(&self, node: u64, focus_visible: bool) {
        if let Some(focus) = self.DefaultActionsFocus() {
            focus.Focus(node, focus_visible);
        }
    }
    fn FocusWithParams(
        &self,
        node: u64,
        params: &interaction_focus::core::dom::focus_params::FocusParams,
    ) -> bool {
        self.DefaultActionsFocus().is_some_and(|focus| focus.FocusWithParams(node, params))
    }
    fn ValidationAnchorIsFocusable(&self, node: u64) -> bool {
        self.DefaultActionsFocus().is_some_and(|focus| focus.ValidationAnchorIsFocusable(node))
    }
    fn AdvanceFocus(
        &self,
        focus_type: interaction_default::public::mojom::input::focus_type::FocusType,
    ) -> bool {
        self.InputFocus().is_some_and(|focus| {
            focus.AdvanceFocus(focus_type, self.targets.InputDeviceCapabilities(false))
        })
    }
    fn DocumentSelectionIsRange(&self) -> bool {
        self.units.Editor().DocumentSelectionIsRange(&self.document)
    }
    fn DidResetControlValue(&self, node: u64) {
        self.units.Editor().DidResetControlValue(&self.document, node);
    }
    fn HasEditingGeometry(&self) -> bool {
        self.turn.editing_geometry.is_some()
    }
    fn AssertEditingGeometryPrepared(&self) -> bool {
        let Some(geometry) = self.turn.editing_geometry else {
            return false;
        };
        geometry.AssertPrepared();
        true
    }
    fn EditingGeometryRevision(&self) -> Option<u64> {
        self.turn.editing_geometry_revision
    }
    fn HasLayoutObject(&self, node: u64) -> bool {
        self.turn
            .editing_geometry
            .is_some_and(|geometry| geometry.HasLayoutObject(node))
    }
    fn CanStartSelection(&self, node: u64) -> bool {
        if let Some(geometry) = self.turn.editing_geometry {
            return geometry.CanStartSelection(node);
        }
        // HTMLLabelElement::DefaultEventHandler reads Node::CanStartSelection
        // after GetDocument().UpdateStyleAndLayout(kInput)
        // (html_label_element.cc:222-240) inside the click an input turn
        // dispatches, which lends no prepared editing geometry: read the
        // frame's live selection geometry, as the EventHandler's mouse
        // selection does (FrameSelectionPositions).
        let Some(target) = self.targets.ResolveTarget(node) else {
            return false;
        };
        let (Some(selection), Some(focus)) = (&self.frame_selection, &self.focus_services) else {
            return false;
        };
        let settings = selection.SelectionView()
            .and_then(|view| view.TextSettings());
        let positions =
            interaction_editing::core::editing::frame_selection_positions::FrameSelectionPositions::new(
                self,
                focus.clone(),
                self.units.event_handling.source_input.SelectionController().clone(),
                settings,
            );
        positions.CanStartSelection(&target)
    }
    fn TextControlValueWithHardLineBreaks(&self, inner_editor: u64) -> Option<Option<Rc<[u16]>>> {
        self.turn
            .editing_geometry
            .map(|geometry| geometry.Output().TextControlValueWithHardLineBreaks(inner_editor))
    }
    // Source: node.cc:3424-3436. A middle-button mousedown outside a link
    // starts the frame EventHandler's autoscroll at the node's nearest
    // autoscrollable LayoutBox.
    fn MiddleClickAutoscroll(&self, node: u64) {
        let Some((handler, turn)) = self.EventHandlerForTurn() else {
            return;
        };
        let link = {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            document
                .FindNodeById(node)
                .is_some_and(|index| document.EnclosingLinkEventParentOrSelf(index).is_some())
        };
        if link {
            return;
        }
        let fail = |error: String| -> ! {
            std::panic::panic_any(
                crate::native_interaction::InteractionError::SourceInput(error),
            )
        };
        let Some(pointer) = self.units.PointerGeometry() else {
            fail("middle-click requires the frame's resident geometry".into())
        };
        pointer
            .PrepareLifecycleExceptPaint()
            .unwrap_or_else(|error| fail(format!("middle-click lifecycle: {error:?}")));
        let Some(frame_geometry) = self.units.event_handling.mouse_frame_geometry.borrow().clone()
        else {
            fail("middle-click requires native FrameView geometry".into())
        };
        let Some(layout) = frame_geometry
            .AutoscrollLayoutForNode(node)
            .and_then(|layout| layout.FindAutoscrollable(true))
        else {
            return;
        };
        handler.StartMiddleClickAutoscroll(&*turn, layout);
    }
    fn TextEventDefaultHandler(&self, event: &EventRef) {
        // Source: node.cc:3432-3437: frame->GetEventHandler().
        // DefaultTextInputEventHandler(text_event) -> Editor::HandleTextEvent
        // (event_handler.cc:2532-2535) for every TextEvent. Drop and
        // IncrementalInsertion stay with their initiators (editor.cc:145-154).
        use crate::editing_unit::input_method_controller::event_handler_text_input::PageEventHandlerTextInput;
        let text_input = PageEventHandlerTextInput::new(self);
        text_input.DefaultTextInputEventHandler(event);
        if let Err(error) = text_input.Finish() {
            std::panic::panic_any(crate::native_interaction::InteractionError::SourceInput(
                format!("Editor::HandleTextEvent: {error}"),
            ));
        }
    }
    fn KeyboardEventDefaultHandler(
        &self,
        event: &interaction_event_dispatch::core::events::keyboard_event::KeyboardEventRef,
        _node: u64,
    ) {
        // Source: node.cc:3406-3413: frame->GetEventHandler().
        // DefaultKeyboardEventHandler(keyboard_event).
        if let Some((handler, turn)) = self.EventHandlerForTurn() {
            handler.DefaultKeyboardEventHandler(&*turn, event);
        }
    }
    fn LayoutBoxLocalPointAndStitchedSize(
        &self,
        node: u64,
        absolute: gfx::PointF,
    ) -> Option<(gfx::Point, foundation::PhysicalSize)> {
        // SpinButtonElement reads its LayoutBox without a lifecycle update
        // (spin_button_element.cc:74,229-241): the resident layout the
        // dispatching input was hit-tested against.
        self.units
            .PointerGeometry()?
            .LayoutBoxLocalPointAndStitchedSize(node, absolute)
            .ok()
            .flatten()
    }
    fn SetMousePointerCapture(&self, node: u64) {
        // Source: event_handler.cc SetPointerCapture ->
        // PointerEventManager::SetPointerCapture (pointer_event_manager.cc:
        // 1436-1443), which declines a pointer not in active-buttons state.
        let Some(target) = self.targets.ResolveTarget(node) else {
            return;
        };
        self.units.event_handling.source_input.pointer.SetPointerCapture(
            interaction_event_dispatch::core::events::pointer_event_factory::PointerEventFactory::kMouseId,
            target,
        );
    }
    fn ReleaseMousePointerCapture(&self, node: u64) {
        // Source: event_handler.cc ReleasePointerCapture ->
        // PointerEventManager::ReleasePointerCapture (pointer_event_manager.cc:
        // 1445-1459): only a capture `node` holds is released.
        let Some(target) = self.targets.ResolveTarget(node) else {
            return;
        };
        self.units.event_handling.source_input.pointer.ReleasePointerCapture(
            interaction_event_dispatch::core::events::pointer_event_factory::PointerEventFactory::kMouseId,
            &target,
        );
    }
    fn UpdateBlockingWheelEventHandler(&self, node: u64, register: bool) {
        // Source: text_field_input_type.cc:938-955 over LocalFrame::
        // GetEventHandlerRegistry (the local root's registry the frame was
        // attached with). A frame not attached yet has no registry
        // (`if (!frame) return;`).
        use interaction_event_handling::core::frame::event_handler_registry::EventHandlerClass;
        let Some(source) = self.units.event_handling.Source() else {
            return;
        };
        let Some(target) = self.targets.ResolveTarget(node) else {
            return;
        };
        let registry = &source.event_handler_registry;
        if register {
            let document = self.document.borrow().GetDocument().RootHandle();
            registry.DidAddEventHandlerForNode(
                &target,
                document,
                node,
                EventHandlerClass::kWheelEventBlocking,
            );
        } else {
            registry.DidRemoveEventHandlerForNode(&target, EventHandlerClass::kWheelEventBlocking);
        }
    }
    fn SetTextControlSelectionRange(&self, node: u64, start: usize, end: usize) {
        // TextControlElement::SetSelectionRange, as Interaction's
        // SetTextControlSelectionRange door runs it: the control's cached
        // selection, then the FrameSelection of a focused control. Unlike
        // setSelectionRangeForBinding, SetSelectionRange itself schedules no
        // `select` event (text_field_input_type.cc:843-846).
        let focused = self.units.state.borrow().focused_element.map(dom::Element::Id) == Some(node);
        if self
            .units.Editor()
            .SetControlSelectionRange(&self.document, node, start, end, false, focused)
            .is_none()
            || !focused
        {
            return;
        }
        let selection = self.units.Editor().SelectionFor(&self.document, node);
        let endpoints = crate::ownership::ReadNode(&self.document, node, |document, _, control| {
            document
                .TextControlInnerEditorPosition(control, selection.anchor)
                .zip(document.TextControlInnerEditorPosition(control, selection.focus))
        })
        .flatten();
        let Some((anchor, focus)) = endpoints else {
            return;
        };
        let Some(selection) = &self.frame_selection else { return };
        selection.SetSelection(
            Some(layout::values::DOMSelection {
                anchor: layout::values::EditingPosition::new(anchor.node_id, anchor.offset),
                focus: layout::values::EditingPosition::new(focus.node_id, focus.offset),
                affinity: layout::values::EditingTextAffinity::Downstream,
            }),
            interaction_editing::core::editing::set_selection_options::SetSelectionOptions {
                should_close_typing: true,
                do_not_set_focus: true,
                ..Default::default()
            },
        );
    }
}

// The dispatch-cleanup observations of the LocalEventDispatch facet, which
// FrameDispatch forwards here.
impl PageEventDispatcher<'_, '_> {
    fn DidFinishPropagation(&self, event: &EventRef) {
        let stopped = event.borrow().BaseEvent().PropagationStopped();
        self.InFlight(|entry| entry.propagation_stopped = stopped);
    }
    fn DidDispatch(&self, event: &EventRef) {
        let target = {
            let event = event.borrow();
            let base = event.BaseEvent();
            if base.r#type() != "click"
                || !base.isTrusted()
                || base.defaultPrevented()
                || event.AsMouseEvent().is_none_or(|mouse| mouse.button() != 0)
            {
                return;
            }
            base.RawTarget().map(|target| self.NodeId(&target))
        };
        if let Some(target_node_id) = target {
            (self.InteractionOutput())(InteractionOutput::Effect(
                InteractionEffect::MouseClickActivation { target_node_id },
            ));
        }
    }
}
impl MouseNestedDispatch for PageEventDispatcher<'_, '_> {
    fn DispatchEvent(&self, node: EventTargetRef, event: MouseEvent) -> NativeResult {
        DispatchCanonical(self, EventRef::new(event), &node)
    }
    fn Now(&self) -> TimeTicks {
        self.units.event_dispatch.clock.Now()
    }
}


/// Source simulated_event_util.cc:41-76. Geometry is borrowed from the
/// existing FrameView/LayoutBox provider at each event's construction point.
fn AccessibilityCoordinates(
    dispatcher: &PageEventDispatcher<'_, '_>,
    node: &EventTargetRef,
    scope: interaction_event_dispatch::core::dom::events::simulated_click_options::SimulatedClickCreationScope,
) -> Result<
    Option<interaction_event_dispatch::core::events::simulated_event_util::AccessibilityCoordinates>,
    interaction_event_dispatch::core::events::simulated_event_util::RequiredSimulatedEventInput,
> {
    use interaction_event_dispatch::core::{
        dom::events::simulated_click_options::SimulatedClickCreationScope,
        events::simulated_event_util::{AccessibilityCoordinates, RequiredSimulatedEventInput},
    };
    if scope != SimulatedClickCreationScope::kFromAccessibility {
        return Ok(None);
    }
    let Some(id) = node.ToNode().map(|node| node.Id()) else {
        return Ok(Some(AccessibilityCoordinates::NoLayoutBox));
    };
    let is_element = ReadNode(&dispatcher.document, id, |_, node, _| {
        node.Type() == dom::persistent_document::DOMNodeType::kElement
    })
    .unwrap_or(false);
    if !is_element {
        return Ok(Some(AccessibilityCoordinates::NoLayoutBox));
    }
    // Clone the provider before querying: no facade RefCell borrow crosses
    // the owner query or a subsequent synchronous event dispatch.
    let frame = dispatcher
        .units.event_handling.mouse_frame_geometry
        .borrow()
        .clone()
        .ok_or(RequiredSimulatedEventInput::AccessibilityCoordinates)?;
    interaction_event_dispatch::core::events::simulated_event_util::PrepareAccessibilityCoordinates(
        frame.SimulatedClickRootFrameCenter(id),
        |point| {
            let converted = frame.ConvertFromRootFrame(
                interaction_input::public::common::input::web_pointer_properties::PointF::new(
                    point.left.ToFloat(),
                    point.top.ToFloat(),
                ),
            )?;
            Some(foundation::PhysicalOffset::new(
                foundation::LayoutUnit::from_f64(f64::from(converted.x())),
                foundation::LayoutUnit::from_f64(f64::from(converted.y())),
            ))
        },
        |rect| {
            let root_rect = frame.NonLocatedRectToRootFrame(rect)?;
            Some(
                frame
                    .NonLocatedContextMenuCoordinates()?
                    .RootFrameRectToScreenDIPs(root_rect),
            )
        },
    )
    .map(Some)
}

// Source: event_dispatcher.cc:120-154 (EventDispatcher::DispatchSimulatedClick's
// events through SimulatedEventUtil::CreateEvent): with an underlying mouse
// event its coordinates are reused, else the frame's view supplies them and
// the event is stamped now.
impl SimulatedClickHost for PageEventDispatcher<'_, '_> {
    fn CreateEvent(
        &self,
        event_type: &'static str,
        node: &EventTargetRef,
        underlying_event: Option<&EventRef>,
        creation_scope: interaction_event_dispatch::core::dom::events::simulated_click_options::SimulatedClickCreationScope,
    ) -> Result<
        EventRef,
        interaction_event_dispatch::core::events::simulated_event_util::RequiredSimulatedEventInput,
    > {
        use interaction_event_dispatch::core::events::simulated_event_util::{
            SimulatedEventEnvironment, SimulatedEventUtil,
        };
        let coordinates = underlying_event
            .and_then(|event| {
                event
                    .borrow()
                    .AsMouseEvent()
                    .map(|mouse| mouse.CoordinateContext())
            })
            .unwrap_or_else(|| self.MouseCoordinateContext());
        SimulatedEventUtil::CreateEvent(
            event_type,
            node,
            underlying_event,
            creation_scope,
            &SimulatedEventEnvironment {
                view: Some(self.targets.WindowView()),
                non_touch_capabilities: Some(self.targets.InputDeviceCapabilities(false)),
                coordinates,
                now: underlying_event
                    .is_none()
                    .then(|| self.units.event_dispatch.clock.Now()),
                accessibility_coordinates: AccessibilityCoordinates(
                    self,
                    node,
                    creation_scope,
                )?,
            },
        )
    }
    fn IsDisabledFormControl(&self, node: &EventTargetRef) -> bool {
        crate::input_type::IsDisabledFormControl(&self.document, self.NodeId(node))
    }
    fn IsElement(&self, node: &EventTargetRef) -> bool {
        ReadNode(&self.document, self.NodeId(node), |_, node, _| {
            node.Type() == dom::persistent_document::DOMNodeType::kElement
        })
        .unwrap_or(false)
    }
    fn SetActive(&self, node: &EventTargetRef, active: bool) {
        // Element::SetActive (element.cc:13146-13193): the element's own
        // UserActionElementSet flag. EventDispatcher::DispatchSimulatedClick
        // (event_dispatcher.cc) toggles only this flag; Document::
        // active_element_ stays the pointer's frozen active chain.
        let Some(target) = node.ToNode() else {
            return;
        };
        let mut document = self.document.borrow_mut();
        let document = document.GetDocumentMut();
        if let Some(index) = target.Index(document) {
            if document.Node(index).Type() == dom::persistent_document::DOMNodeType::kElement {
                document.SetElementActive(index, active);
            }
        }
    }
}
