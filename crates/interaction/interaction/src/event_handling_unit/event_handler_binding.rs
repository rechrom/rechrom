//! Typed construction of a synchronous EventHandler binding. The frame's
//! upward doors (Page::GetChromeClient, LocalFrame::GetFrameScheduler, the
//! frame tree's FrameHost) are bound once when the frame attaches
//! (`AttachEventHandler`); the retained managers and their ordering stay
//! inside Interaction. No borrowed dispatch scope is retained by the source.
use std::{cell::RefCell, rc::Rc};

pub(crate) mod manager_dispatch;
mod wheel;
pub(crate) use wheel::DispatchWheel;

use crate::event_handling_unit::event_handler_frame::PageEventHandlerFrameDomain;
use crate::native_interaction::WidgetInputView;
use interaction_hit_testing::frame::{ChromeClient, FrameScheduler};
use interaction_input::base::time::time::TimeTicks;
use interaction_input::public::common::input::web_input_event::WebInputEventPayload;

/// An opaque retained source handle: the frame's Interaction and Document
/// owners and the frame's upward doors. A binding lends the current listener
/// scope rather than retaining a runtime or a Layout loan here.
pub(crate) struct PageEventHandlerSource {
    pub(crate) interaction: crate::frame::Interaction<'static>,
    pub(crate) document: crate::InteractionDocument,
    /// The LocalFrame's identity in its Page's frame tree.
    pub(crate) frame: crate::InteractionFrameId,
    /// Page::GetChromeClient().
    pub(crate) chrome: Rc<dyn ChromeClient>,
    /// LocalFrame::GetFrameScheduler(): its task runners and clocks.
    pub(crate) scheduler: Rc<dyn FrameScheduler>,
    /// LocalFrame::GetEventHandlerRegistry (local_frame.h
    /// event_handler_registry_), as the frame's owner attached it.
    pub(crate) event_handler_registry: Rc<crate::events::EventHandlerRegistryTargets>,
}

impl PageEventHandlerSource {
    /// The frame's place in its Page's frame tree: its FrameHost and the
    /// Page's attached frames.
    pub(crate) fn Domain(&self) -> Result<PageEventHandlerFrameDomain, InteractionError> {
        let host = self.interaction.units.frame_host.borrow().clone().ok_or_else(|| {
            InteractionError::SourceInput("EventHandler FrameHost is not bound".into())
        })?;
        Ok(PageEventHandlerFrameDomain::new(
            host,
            self.interaction.units.event_handling.Page(),
        ))
    }
    /// The frame's EventHandler identity.
    pub(crate) fn Identity(&self) -> Rc<()> {
        self.interaction
            .units
            .event_handling
            .source_input
            .pointer_frame
            .identity
            .clone()
    }
    /// WebInputEvent::TimeStamp of a host input in the widget's input clock
    /// (WidgetInputHandlerManager stamps each event as it arrives; a gesture
    /// already carries its event time).
    pub(crate) fn InputTimestamp(&self, input: &InputEvent) -> Result<TimeTicks, InteractionError> {
        let instant = match input {
            InputEvent::Mouse(event) => event.timestamp,
            InputEvent::Touch(event) => event.timestamp,
            InputEvent::Key(event) => event.timestamp,
            InputEvent::Wheel(event) => event.timestamp,
            InputEvent::Gesture(event) => return Ok(event.TimeStamp()),
            _ => None,
        }
        .unwrap_or_else(std::time::Instant::now);
        Ok(self.scheduler.InputTime(instant))
    }
    /// WebFrameWidgetImpl::HandleInputEvent's input notifications of the
    /// local root (web_frame_widget_impl.cc): LocalFrameView::
    /// GetLayoutShiftTracker().NotifyInput, then the Window's
    /// ResponsivenessMetrics queued timestamp (window_performance.cc
    /// SetCurrentInteractionEventQueuedTimestamp).
    pub(crate) fn NotifyInput(&self, event: &dyn WebInputEventPayload) {
        if let Some(tracker) = self.interaction.units.event_handling.LayoutShiftTracker() {
            if tracker.NotifyInput(event) {
                // LayoutShiftTracker::NotifyInput reports the score deltas
                // buffered while the pointer was down
                // (layout_shift_tracker.cc:752-758); the frame owns them.
                (self.interaction.units.emit)(crate::interaction_contract::InteractionOutput::Effect(
                    crate::interaction_contract::InteractionEffect::ReportBufferedLayoutShift,
                ));
            }
        }
        let performance = self.interaction.units.event_dispatch.event_timing.borrow().clone();
        if let Some(performance) = performance {
            performance
                .ResponsivenessMetrics()
                .borrow_mut()
                .SetCurrentInteractionEventQueuedTimestamp(event.Event().QueuedTimeStamp());
        }
    }
}

use crate::frame_aligned_input_queue::BorrowedInputPacket;
use crate::input_event::InputEvent;
use crate::native_interaction::InteractionError;
use crate::{
    event_dispatch_unit::event::EventListenerDispatcher,
    interaction_contract::InteractionResult,
    event_dispatch_unit::dispatcher::{DispatchEventResult, EventDispatcher},
};
use crate::event_handling_unit::event_handler_frame::{
    PageEventHandlerFrame, PageEventHandlerFrameOwners, PageEventHandlerHitTest,
    RequiredEventHandlerPort,
};
use interaction_event_handling::{FocusedPluginKeyboardState, IKeyboardInputClient, IKeyboardInputFrame};
use crate::core::input::event_handler::{
    EventHandler, EventHandlerFrame, EventHandlerMembers,
    EventHandlerTimerTask, EventHandlerTurn,
};
use interaction_event_dispatch::public::platform::web_input_event_result::WebInputEventResult;
use interaction_input::public::common::input::web_keyboard_event::WebKeyboardEvent;
use std::{cell::Cell, collections::HashMap, rc::Weak};

/// WebFrameWidgetImpl operates on the local root for a single widget
/// call. A child frame reached by that call only binds its EventHandler.
pub(crate) struct BoundWidget<'call, 'scope> {
    pub(crate) turn: &'call BindingRegistry<'scope>,
    pub(crate) handler: &'call EventHandler,
    pub(crate) domain: PageEventHandlerFrameDomain,
    pub(crate) widget_source: &'call PageEventHandlerSource,
    pub(crate) widget: WidgetInputView,
}

impl<'scope> BoundWidget<'_, 'scope> {
    fn FocusedCoreFrame(&self) -> Option<Rc<BoundFrame<'scope>>> {
        let identity = self.domain.FocusedCoreFrameIdentity()?;
        // A child still loading has no LayoutView and takes no key.
        if !self.turn.HasInputView(&identity) {
            return None;
        }
        self.turn.Resolve(self.turn.Bind(&identity))
    }
}

struct KeyboardFrame<'call, 'scope> {
    handler: &'call EventHandler,
    turn: &'call BindingRegistry<'scope>,
}

impl IKeyboardInputFrame for KeyboardFrame<'_, '_> {
    fn KeyEvent(&self, event: &WebKeyboardEvent) -> WebInputEventResult {
        self.handler.KeyEvent(self.turn, event)
    }
    fn HandleAccessKey(&self, event: &WebKeyboardEvent) -> bool {
        self.handler.HandleAccessKey(self.turn, event)
    }
}

impl IKeyboardInputClient for BoundWidget<'_, '_> {
    /// WebFrameWidgetImpl::HandleKeyEvent / HandleCharEvent
    /// (web_frame_widget_impl.cc:1075-1086,1431-1435) hand a key to the
    /// PagePopup the WebView holds (View()->GetPagePopup()) instead of the
    /// page. Rechrom presents that popup as its own Page in the browser,
    /// which routes keys to it while it is shown; a key that still reaches
    /// this widget while the Page holds an open popup (ChromeClient::
    /// HasOpenedPopup) belongs to the popup, not to the page's Document.
    fn HandlePopupKeyEvent(&self, _event: &WebKeyboardEvent) -> Option<WebInputEventResult> {
        self.turn
            .root
            .chrome
            .HasOpenedPopup()
            .then_some(WebInputEventResult::kHandledSuppressed)
    }
    fn WithFocusedFrame(
        &self,
        run: &dyn Fn(&dyn IKeyboardInputFrame) -> WebInputEventResult,
    ) -> Option<WebInputEventResult> {
        let frame = self.FocusedCoreFrame()?;
        Some(run(&KeyboardFrame {
            handler: &frame.handler,
            turn: self.turn,
        }))
    }
    fn HasLocalRoot(&self) -> bool {
        self.widget.HasLocalRoot()
    }
    fn FocusedPluginKeyboardState(&self) -> Option<FocusedPluginKeyboardState> {
        self.turn.Resolve(
            self.domain
                .FocusedPluginKeyboardState(self.turn.root.chrome.as_ref()),
        )
    }
    fn SendKeyboardContextMenu(&self) {
        // KeyEvent can move focus. Resolve the current target again.
        let Some(frame) = self.FocusedCoreFrame() else {
            return;
        };
        let dispatcher = self.turn.Dispatcher(&frame.frame.Identity());
        if let Some(selection) = dispatcher.PointerSelection() {
            selection.ShowKeyboardContextMenu(self.turn, &frame.handler);
        }
    }
}

impl From<RequiredEventHandlerPort> for InteractionError {
    fn from(port: RequiredEventHandlerPort) -> Self {
        Self::SourceInput(format!("EventHandler required port: {port:?}"))
    }
}

pub struct BoundFrame<'scope> {
    /// The frame's LocalFrame (constructed once per frame Document).
    frame: Rc<PageEventHandlerFrame>,
    handler: Rc<EventHandler>,
    operations: Rc<crate::event_handling_unit::event_handler_operations::PageEventHandlerOperations>,
    /// The frame's dispatcher bound to this input.
    dispatcher: EventDispatcher<'scope, 'scope>,
    _state: crate::frame::EmitStateMutationAtExit,
    _handling: Option<crate::event_handling_unit::source_input_managers::HandlingInputEventScope>,
}

/// The only scoped frame cache. Entries retain existing state handles and the
/// current listener scope, never fragment snapshots or another interaction tree.
/// It also serves the input's facade services the frame interfaces of
/// EventHandler's members read (the dispatcher's frame leaves): each frame's
/// dispatcher bound to the input, the input's modifiers and key, and the
/// frame's Page activity, cursor visibility and LocalFrame domain.
pub(crate) struct BindingRegistry<'scope> {
    script_invocation:
        Option<&'scope dyn interaction_event_dispatch::bindings::script_invocation::ScriptInvocation>,
    root: Rc<PageEventHandlerSource>,
    listeners: Option<EventListenerDispatcher<'scope>>,
    input: Option<&'scope InputEvent>,
    packet: Option<BorrowedInputPacket<'scope>>,
    result: Rc<Cell<DispatchEventResult>>,
    bindings: RefCell<HashMap<usize, Rc<BoundFrame<'scope>>>>,
    error: RefCell<Option<InteractionError>>,
    self_: Weak<Self>,
}
// The turn lends each bound frame's LocalFrame and dispatcher. A frame is
// bound before any of its EventHandler's entry points can run (the input's
// own frame first, other frames through TryFrame).
impl<'scope> EventHandlerTurn<'scope> for BindingRegistry<'scope> {
    fn Frame(&self, frame: &Rc<()>) -> Rc<dyn EventHandlerFrame<'scope> + 'scope> {
        self.Bound(frame).frame.clone()
    }
    fn TryFrame(&self, frame: &Rc<()>) -> Option<Rc<dyn EventHandlerFrame<'scope> + 'scope>> {
        // A frame with no LocalFrameView content yet is no input target, and
        // that is no failure of the input (event_handling_util.cc:158-177
        // SubframeForTargetNode; event_handler.cc:383-386 PerformHitTest).
        if !self.HasInputView(frame) {
            return None;
        }
        Some(self.Resolve(self.Bind(frame))?.frame.clone())
    }
    fn Dispatcher(
        &self,
        frame: &Rc<()>,
    ) -> Rc<dyn crate::core::input::event_handler::LocalFrameEventDispatch<'scope> + 'scope> {
        let bound = self.Bound(frame);
        Rc::new(manager_dispatch::BoundFrameDispatch {
            dispatcher: bound.dispatcher.clone(),
            registry: self.self_.upgrade().expect("live input registry"),
            operations: bound.operations.clone(),
        })
    }
}
impl<'scope> BindingRegistry<'scope> {
    /// Frame lookups can fail inside a manager or a widget callback.
    /// Finish reports the first error after draining all bound frames.
    fn Resolve<T>(&self, result: Result<T, InteractionError>) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(error) => {
                self.error.borrow_mut().get_or_insert(error);
                None
            }
        }
    }
    fn Bound(&self, identity: &Rc<()>) -> Rc<BoundFrame<'scope>> {
        self.Bind(identity)
            .unwrap_or_else(|error| std::panic::panic_any(error))
    }
    fn Bind(&self, identity: &Rc<()>) -> Result<Rc<BoundFrame<'scope>>, InteractionError> {
        let key = Rc::as_ptr(identity) as usize;
        if let Some(binding) = self.bindings.borrow().get(&key).cloned() {
            return Ok(binding);
        }
        let source = self.Source(identity).ok_or(InteractionError::DetachedFrame)?;
        let stage = source
            .interaction
            .WithOptionalScopedListeners(self.listeners.clone());
        // The frame's one dispatcher (EventDispatchUnit), lent this input's
        // turn: its listener scope, script invocation and result slot.
        let dispatcher = stage.DispatcherForInput(
            &source.document,
            self.script_invocation,
            self.result.clone(),
        );
        let owners = &stage.units.event_handling.source_input;
        let handling = self
            .input
            .is_some()
            .then(|| owners.pointer_frame.EnterHandlingInputEvent());
        let pointer_binding = stage.units.event_handling.pointer_binding.borrow().clone().ok_or_else(|| {
            InteractionError::SourceInput("EventHandler scroll controls are not bound".into())
        })?;
        // The frame's LocalFrameView (hit testing, lifecycle facts,
        // coordinates) is read through its FrameHost.
        let frame_host = stage.units.frame_host.borrow().clone().ok_or_else(|| {
            InteractionError::SourceInput("EventHandler resident geometry is not bound".into())
        })?;
        let scroll = stage.units.scrolling.native_scroll.borrow().clone().ok_or_else(|| {
            InteractionError::SourceInput("EventHandler ScrollManager is not bound".into())
        })?;
        let routing = stage.units.scrolling.native_wheel.borrow().clone().ok_or_else(|| {
            InteractionError::SourceInput("EventHandler MouseWheelEventManager is not bound".into())
        })?;
        // The frame's EventHandler identity and timers were constructed once
        // with its EventHandlingUnit entry; this binding only lends them.
        let timers = stage.units.event_handling.Timers().ok_or_else(|| {
            InteractionError::SourceInput("EventHandler timers are not bound".into())
        })?;
        if stage.units.event_handling.mouse_frame_geometry.borrow().is_none() {
            return Err(InteractionError::SourceInput(
                "EventHandler mouse frame geometry is not bound".into(),
            ));
        }
        // EventHandler's managers, constructed once with the frame's
        // EventHandlingUnit entry; each call takes this turn.
        let managers = stage.units.event_handling.Managers(identity);
        // Source: event_handler.cc:269-302, in member order.
        // The frame's own EventHandler, constructed once over these owners;
        // its managers are the frame's own. It reaches the frame's
        // EventHandlerRegistry through its LocalFrame below.
        let handler = stage.units.event_handling.EventHandler(EventHandlerMembers {
            frame_identity: identity.clone(),
            timers,
            scroll_manager: scroll.ScrollManager(),
            scroll_routing: routing,
            managers,
        });
        // The frame's LocalFrame, constructed once over these owners. Blink's
        // AutoscrollController (middle click included) belongs to Page, for
        // events entering a child Frame too.
        let frame = stage.units.event_handling.LocalFrame(PageEventHandlerFrameOwners {
            chrome: source.chrome.clone(),
            document: source.document.clone(),
            targets: dispatcher.KeyboardTargets(),
            hit: PageEventHandlerHitTest {
                geometry: stage.units.EventHandlerGeometry(frame_host),
                controls: pointer_binding.controls.clone(),
            },
            handler: handler.clone(),
            event_handler_registry: source.event_handler_registry.clone(),
            mouse: owners.mouse.clone(),
            page: stage.units.event_handling.Page(),
            output: stage.units.output.borrow().clone(),
        })?;
        // Node::DefaultEventHandler reaches this frame's EventHandler with
        // this input's turn (node.cc:3406-3437).
        let event_handler_turn: Weak<dyn EventHandlerTurn<'scope> + 'scope> = self.self_.clone();
        dispatcher.SetEventHandlerTurn(event_handler_turn);
        let bound = Rc::new(BoundFrame {
            frame,
            handler,
            operations: stage.units.event_handling.Operations(identity),
            dispatcher,
            _state: stage.ExitGuard(),
            _handling: handling,
        });
        self.bindings.borrow_mut().insert(key, bound.clone());
        Ok(bound)
    }
    fn Finish(&self) -> Result<(), InteractionError> {
        let mut first = self.error.borrow_mut().take();
        for binding in self.bindings.borrow().values() {
            if let Err(error) = crate::event_handling_unit::event_handler_operations::EventHandlerManagersFinish(&binding.operations) {
                if first.is_none() {
                    first = Some(error);
                }
            }
        }
        first.map_or(Ok(()), Err)
    }
}

// Managers resolve source frames synchronously through the registry. Clear its
// scoped cache on all exits (including unwind) to break the cache/manager edge;
// no listener runtime scope may be kept alive by an Rc cycle.
struct RegistryCleanup<'scope>(Rc<BindingRegistry<'scope>>);
impl Drop for RegistryCleanup<'_> {
    fn drop(&mut self) {
        self.0.bindings.borrow_mut().clear();
    }
}
impl<'scope> BindingRegistry<'scope> {
    pub(crate) fn InputDispatcher(&self, identity: &Rc<()>) -> EventDispatcher<'scope, 'scope> {
        self.Bound(identity).dispatcher.clone()
    }
    pub(crate) fn Modifiers(&self) -> i32 {
        self.packet
            .map_or(0, |packet| packet.Event().Event().GetModifiers())
    }
    pub(crate) fn CurrentKey(&self) -> Option<(&crate::input_event::KeyEvent, &WebKeyboardEvent)> {
        let InputEvent::Key(host) = self.input? else {
            return None;
        };
        let key = self.packet?.Event().AsAny().downcast_ref::<WebKeyboardEvent>()?;
        Some((host, key))
    }
    /// FocusController::IsActive's Page focus (page.cc), read from the
    /// frame's view.
    pub(crate) fn PageActive(&self, identity: &Rc<()>) -> bool {
        self.FrameSource(identity)
            .Domain()
            .is_ok_and(|domain| domain.PageActive())
    }
    pub(crate) fn CursorVisible(&self, identity: &Rc<()>) -> Option<bool> {
        Some(self.Source(identity)?.interaction.units.event_handling.Page().IsCursorVisible())
    }
}
impl BindingRegistry<'_> {
    /// Whether `identity`'s frame can take input in this turn: it is
    /// attached to the Page with a Document whose LayoutView exists, so its
    /// EventHandler's ScrollManager and MouseWheelEventManager were
    /// assembled (`InteractionEngine::EnsureScrollOwners`, run before each
    /// input turn).
    ///
    /// Blink skips such a frame the same way: SubframeForTargetNode returns
    /// null without a child LocalFrameView (event_handling_util.cc:158-177),
    /// EventHandler::PerformHitTest hits nothing while the frame has no
    /// ContentLayoutObject, has not had its first layout or has its
    /// lifecycle updates inactive (event_handler.cc:383-386), and
    /// MouseWheelEventManager::HandleWheelEvent returns kNotHandled without
    /// a LayoutView. A child frame that is still loading (its Document
    /// attached but never laid out) is that frame. Rechrom assembles the
    /// frame's ScrollManager over its LayoutView's ScrollableArea, so until
    /// that exists the frame is not entered at all; its owner element stays
    /// the parent's target (gap: Blink enters the child's EventHandler,
    /// which then hits nothing).
    pub(crate) fn HasInputView(&self, identity: &Rc<()>) -> bool {
        if self
            .bindings
            .borrow()
            .contains_key(&(Rc::as_ptr(identity) as usize))
        {
            return true;
        }
        let Some(source) = self.Source(identity) else {
            return false;
        };
        let scrolling = &source.interaction.units.scrolling;
        scrolling.native_scroll.borrow().is_some() && scrolling.native_wheel.borrow().is_some()
    }
    /// The frame's retained source handle, the root's or another frame's of
    /// the same Page.
    fn Source(&self, identity: &Rc<()>) -> Option<Rc<PageEventHandlerSource>> {
        if Rc::ptr_eq(identity, &self.root.Identity()) {
            Some(self.root.clone())
        } else {
            self.root.Domain().ok()?.SourceOf(identity)
        }
    }
    /// The source of a frame this input already bound.
    fn FrameSource(&self, identity: &Rc<()>) -> Rc<PageEventHandlerSource> {
        self.Source(identity)
            .unwrap_or_else(|| std::panic::panic_any(InteractionError::DetachedFrame))
    }
}

pub(crate) fn DispatchPageInput<'scope>(
    engine: &interaction_event_handling::EventHandlingEngine,
    source: Rc<PageEventHandlerSource>,
    listeners: Option<EventListenerDispatcher<'scope>>,
    input: &'scope InputEvent,
    packet: BorrowedInputPacket<'scope>,
    script_invocation: Option<
        &'scope dyn interaction_event_dispatch::bindings::script_invocation::ScriptInvocation,
    >,
) -> Result<InteractionResult, InteractionError> {
    WithInputBinding(source, listeners, input, Some(packet), script_invocation, &|turn, binding| {
        let source = &turn.root;
        let domain = source.Domain()?;
        let root = domain.LocalFrameRootIdentity();
        let local_root;
        let widget_source = if Rc::ptr_eq(&source.Identity(), &root) {
            source.as_ref()
        } else {
            local_root = domain.SourceOf(&root).ok_or(InteractionError::DetachedFrame)?;
            local_root.as_ref()
        };
        let host = source.interaction.FrameHost().ok_or(InteractionError::DetachedFrame)?;
        BoundWidget {
            turn,
            handler: &binding.handler,
            domain,
            widget_source,
            widget: WidgetInputView::new(host),
        }
        .DispatchPacket(engine, input, packet)
        .map(Some)
    })
}

/// IME commits run in the focused frame's listener turn. They have no
/// WebInputEvent and never construct or dispatch a widget packet.
pub(crate) fn WithEditorInputBinding<'scope>(
    source: Rc<PageEventHandlerSource>,
    listeners: Option<EventListenerDispatcher<'scope>>,
    input: &'scope InputEvent,
    script_invocation: Option<
        &'scope dyn interaction_event_dispatch::bindings::script_invocation::ScriptInvocation,
    >,
    dispatch: &dyn Fn(&EventDispatcher<'scope, 'scope>) -> DispatchEventResult,
) -> Result<InteractionResult, InteractionError> {
    WithInputBinding(source, listeners, input, None, script_invocation, &|turn, binding| {
        let outcome = dispatch(&binding.dispatcher);
        // The controller can refuse a replacement before sending a DOM event.
        // Keep any target and cancellation already recorded by listeners.
        let mut result = turn.result.get();
        result.target_node_id = result.target_node_id.or(outcome.target_node_id);
        result.default_prevented |= outcome.default_prevented;
        turn.result.set(result);
        Ok(None)
    })
}

/// The registry supplies the same result slot and drains every touched frame
/// exactly once, including frames entered by a listener.
fn WithInputBinding<'scope>(
    source: Rc<PageEventHandlerSource>,
    listeners: Option<EventListenerDispatcher<'scope>>,
    input: &'scope InputEvent,
    packet: Option<BorrowedInputPacket<'scope>>,
    script_invocation: Option<
        &'scope dyn interaction_event_dispatch::bindings::script_invocation::ScriptInvocation,
    >,
    dispatch: &dyn Fn(&BindingRegistry<'scope>, &BoundFrame<'scope>) -> Result<Option<WebInputEventResult>, InteractionError>,
) -> Result<InteractionResult, InteractionError> {
    let identity = source.Identity();
    let registry = Rc::new_cyclic(|self_| BindingRegistry {
        script_invocation,
        root: source,
        listeners,
        input: Some(input),
        packet,
        result: Rc::new(Cell::new(Default::default())),
        bindings: Default::default(),
        error: Default::default(),
        self_: self_.clone(),
    });
    let _cleanup = RegistryCleanup(registry.clone());
    let binding = registry.Bind(&identity)?;
    let input_result = dispatch(&registry, &binding);
    registry.Finish()?;
    let result = registry.result.get();
    Ok(InteractionResult {
        target_node_id: result.target_node_id,
        default_prevented: result.default_prevented,
        propagation_stopped: result.propagation_stopped,
        input_result: input_result?,
    })
}

/// Re-enter EventHandler's retained MouseEventManager for Blink's synthetic
/// hover update (EventHandler::RecomputeMouseHoverStateIfNeeded). The source
/// manager owns the hover-dirty bit (MarkHoverStateDirty, set by the input
/// managers, ScrollableArea::OnScrollFinished or the embedder's
/// `InteractionEngine::MayUpdateHoverWhenContentUnderMouseChanged`), the
/// current positions and button state. The hover child builds the event.
/// Hit testing borrows
/// the target frame's geometry only for the duration of the query.
pub(crate) fn RecomputePageMouseHoverState<'scope>(
    source: Rc<PageEventHandlerSource>,
    hover: &dyn interaction_event_handling::IHoverEngine,
    listeners: Option<EventListenerDispatcher<'scope>>,
    script_invocation: Option<
        &'scope dyn interaction_event_dispatch::bindings::script_invocation::ScriptInvocation,
    >,
) -> Result<(), InteractionError> {
    let identity = source.Identity();
    let registry = Rc::new_cyclic(|self_| BindingRegistry {
        script_invocation,
        root: source,
        listeners,
        input: None,
        packet: None,
        result: Rc::new(Cell::new(Default::default())),
        bindings: Default::default(),
        error: Default::default(),
        self_: self_.clone(),
    });
    let _cleanup = RegistryCleanup(registry.clone());
    let binding = registry.Bind(&identity)?;
    binding.handler.RecomputeMouseHoverStateIfNeeded(&*registry, hover);
    registry.Finish()
}

pub(crate) fn RunPageEventHandlerTimer<'scope>(
    source: Rc<PageEventHandlerSource>,
    listeners: Option<EventListenerDispatcher<'scope>>,
    task: &EventHandlerTimerTask,
    hover: &dyn interaction_event_handling::IHoverEngine,
) -> Result<(), InteractionError> {
    let source = if Rc::ptr_eq(&task.frame_identity, &source.Identity()) {
        source
    } else {
        let Some(current) = source
            .Domain()
            .ok()
            .and_then(|domain| domain.SourceOf(&task.frame_identity))
        else {
            return Ok(());
        };
        current
    };
    if !source
        .interaction
        .units.event_handling.source_input
        .EventHandlerState()
        .IsCurrentTimerTask(task)
    {
        return Ok(());
    }
    let registry = Rc::new_cyclic(|self_| BindingRegistry {
        script_invocation: None,
        root: source,
        listeners,
        input: None,
        packet: None,
        result: Rc::new(Cell::new(Default::default())),
        bindings: Default::default(),
        error: Default::default(),
        self_: self_.clone(),
    });
    let _cleanup = RegistryCleanup(registry.clone());
    let binding = registry.Bind(&task.frame_identity)?;
    binding.handler.RunTimerTask(&*registry, task, hover);
    registry.Finish()
}

/// One turn for a widget entry that is not an input packet (a drag target
/// action or the drag source's completion): the frame registry the entry's
/// EventHandler and DragController calls bind their frames through.
fn RunWidgetTurn<'scope, T>(
    source: Rc<PageEventHandlerSource>,
    listeners: Option<EventListenerDispatcher<'scope>>,
    script_invocation: Option<
        &'scope dyn interaction_event_dispatch::bindings::script_invocation::ScriptInvocation,
    >,
    run: impl FnOnce(&dyn EventHandlerTurn<'scope>, &Rc<()>) -> T,
) -> Result<T, InteractionError> {
    let local_root = source.Domain()?.LocalFrameRootIdentity();
    let registry = Rc::new_cyclic(|self_| BindingRegistry {
        script_invocation,
        root: source,
        listeners,
        input: None,
        packet: None,
        result: Rc::new(Cell::new(Default::default())),
        bindings: Default::default(),
        error: Default::default(),
        self_: self_.clone(),
    });
    let _cleanup = RegistryCleanup(registry.clone());
    registry.Bind(&local_root)?;
    let value = run(&*registry, &local_root);
    registry.Finish()?;
    Ok(value)
}

/// WebFrameWidgetImpl's drag target entries (web_frame_widget_impl.cc:
/// 650-750,1499-1525) through one turn over the local root.
pub(crate) fn RunPageDragTarget<'scope>(
    source: Rc<PageEventHandlerSource>,
    listeners: Option<EventListenerDispatcher<'scope>>,
    script_invocation: Option<
        &'scope dyn interaction_event_dispatch::bindings::script_invocation::ScriptInvocation,
    >,
    event: &interaction_input::public::common::input::web_mouse_event::WebMouseEvent,
    action: &interaction_default::core::page::drag_controller::DragTargetAction,
    engine: &dyn interaction_event_handling::IDragTargetEngine,
) -> Result<interaction_default::core::page::drag_controller::DragTargetOperation, InteractionError> {
    RunWidgetTurn(source, listeners, script_invocation, |turn, local_root| {
        interaction_event_handling::core::frame::web_frame_widget_impl::DragTarget(
            turn, local_root, action, event, engine,
        )
    })?
    .map_err(|leaf| InteractionError::SourceInput(format!("DragController {leaf}")))
}

/// WebFrameWidgetImpl::DragSourceEndedAt (web_frame_widget_impl.cc:752-791)
/// through one turn over the local root.
pub(crate) fn RunPageDragSourceEndedAt<'scope>(
    source: Rc<PageEventHandlerSource>,
    listeners: Option<EventListenerDispatcher<'scope>>,
    script_invocation: Option<
        &'scope dyn interaction_event_dispatch::bindings::script_invocation::ScriptInvocation,
    >,
    event: &interaction_input::public::common::input::web_mouse_event::WebMouseEvent,
    operation: interaction_event_dispatch::core::clipboard::data_transfer::DragOperation,
) -> Result<(), InteractionError> {
    RunWidgetTurn(source, listeners, script_invocation, |turn, local_root| {
        interaction_event_handling::core::frame::web_frame_widget_impl::DragSourceEndedAt(
            turn, local_root, event, operation,
        );
    })
}

/// Page::Animate's AutoscrollController::Animate (page_animator.cc
/// ServiceScriptedAnimations, autoscroll_controller.cc Animate) in this
/// frame, the frame of the autoscrolling LayoutObject, through one turn:
/// the selection autoscroll's UpdateSelectionForMouseDrag and the drag
/// autoscroll run the frame EventHandler's members.
pub(crate) fn RunPageAutoscrollAnimation<'scope>(
    source: Rc<PageEventHandlerSource>,
    listeners: Option<EventListenerDispatcher<'scope>>,
    script_invocation: Option<
        &'scope dyn interaction_event_dispatch::bindings::script_invocation::ScriptInvocation,
    >,
    now: interaction_input::base::time::time::TimeTicks,
) -> Result<(), InteractionError> {
    let identity = source.Identity();
    let registry = Rc::new_cyclic(|self_| BindingRegistry {
        script_invocation,
        root: source,
        listeners,
        input: None,
        packet: None,
        result: Rc::new(Cell::new(Default::default())),
        bindings: Default::default(),
        error: Default::default(),
        self_: self_.clone(),
    });
    let _cleanup = RegistryCleanup(registry.clone());
    let binding = registry.Bind(&identity)?;
    binding
        .handler
        .MouseEventManager()
        .AnimateAutoscroll(&*registry, now);
    registry.Finish()
}
