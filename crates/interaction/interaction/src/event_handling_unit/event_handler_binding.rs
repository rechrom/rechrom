//! Typed construction of a synchronous EventHandler binding. The frame's
//! upward doors (Page::GetChromeClient, LocalFrame::GetFrameScheduler, the
//! frame tree's FrameHost) are bound once when the frame attaches
//! (`AttachEventHandler`); the retained managers and their ordering stay
//! inside Interaction. No borrowed dispatch scope is retained by the source.
use std::{cell::RefCell, rc::Rc};

pub(crate) mod frame_handler;
pub(crate) mod manager_dispatch;
mod wheel;
pub(crate) use wheel::DispatchWheel;

use crate::event_handling_unit::event_handler_frame::PageEventHandlerFrameDomain;
use crate::event_handling_unit::event_handler_operations::EventHandlerManagersFinish;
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
    /// Registration pins the original frame, including during listener reentry.
    pub(crate) fn Input(&self) -> &crate::event_handling_unit::FrameEventHandling {
        self.interaction.units.AttachedInput()
    }

    /// The frame's place in its Page's frame tree: its FrameHost and the
    /// Page's attached frames.
    pub(crate) fn Domain(&self) -> Result<PageEventHandlerFrameDomain, InteractionError> {
        let host = self.interaction.units.frame_host.borrow().clone().ok_or_else(|| {
            InteractionError::SourceInput("EventHandler FrameHost is not bound".into())
        })?;
        Ok(PageEventHandlerFrameDomain::new(
            host,
            self.Input().Page(),
        ))
    }
    /// The frame's EventHandler identity.
    pub(crate) fn Identity(&self) -> Rc<()> {
        self.Input()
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
        if let Some(tracker) = self.Input().LayoutShiftTracker() {
            if tracker.NotifyInput(event) {
                // LayoutShiftTracker::NotifyInput reports the score deltas
                // buffered while the pointer was down
                // (layout_shift_tracker.cc:752-758); the frame owns them.
                (self.interaction.units.emit)(crate::interaction_contract::InteractionOutput::Effect(
                    crate::interaction_contract::InteractionEffect::ReportBufferedLayoutShift,
                ));
            }
        }
        let performance = self.interaction.units.event_dispatch.EventTimingEngine();
        if let Some(performance) = performance {
            performance.SetCurrentInteractionEventQueuedTimestamp(event.Event().QueuedTimeStamp());
        }
    }
}

use crate::native_interaction::WidgetEvent;
use crate::input_event::InputEvent;
use crate::native_interaction::InteractionError;
use crate::{
    event_dispatch_unit::event::EventListenerDispatcher,
    interaction_contract::InteractionResult,
    event_dispatch_unit::dispatcher::{DispatchEventResult, EventDispatcher},
};
use crate::event_handling_unit::event_handler_frame::{
    PageEventHandlerFrame, PageEventHandlerHitTest,
    RequiredEventHandlerPort,
};
use interaction_event_handling::{FocusedPluginKeyboardState, IKeyboardInputClient, InputFrame};
use crate::core::input::event_handler::{
    EventHandler, EventHandlerFrame,
    EventHandlerTimerTask, EventHandlerTurn,
};
use interaction_event_dispatch::bindings::script_invocation::ScriptInvocation;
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
        run: &dyn Fn(InputFrame<'_, '_>) -> WebInputEventResult,
    ) -> Option<WebInputEventResult> {
        let frame = self.FocusedCoreFrame()?;
        Some(run(InputFrame {
            handler: frame.frame.GetEventHandler(),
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
            selection.ShowKeyboardContextMenu(self.turn, frame.frame.GetEventHandler());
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
    operations: Rc<crate::event_handling_unit::event_handler_operations::PageEventHandlerOperations>,
    /// The frame's dispatcher bound to this input.
    dispatcher: EventDispatcher<'scope, 'scope>,
    registry: Weak<BindingRegistry<'scope>>,
    scroll: Rc<crate::engine::components::FrameScrollInput>,
    _state: crate::frame::EmitStateMutationAtExit,
    _handling: Option<crate::event_handling_unit::source_input_managers::HandlingInputEventScope>,
}

impl<'scope> crate::event_dispatcher::IInputDispatchTurn<'scope> for BoundFrame<'scope> {
    fn EventHandlerForTurn(&self) -> Option<crate::event_dispatcher::BoundEventHandler<'scope>> {
        Some((self.frame.Handler(), self.registry.upgrade()?))
    }

    fn ScrollInput(&self) -> Rc<crate::engine::components::FrameScrollInput> {
        self.scroll.clone()
    }
}

/// IME enters the input scope without a widget packet. Timers, hover,
/// drag callbacks and autoscroll borrow frame services outside that scope.
enum TurnInput<'scope> {
    None,
    Editor,
    Widget(&'scope InputEvent, &'scope dyn WebInputEventPayload),
}

/// The only scoped frame cache. Entries retain existing state handles and the
/// current listener scope, never fragment snapshots or another interaction tree.
/// It also serves the input's facade services the frame interfaces of
/// EventHandler's members read (the dispatcher's frame leaves): each frame's
/// dispatcher bound to the input, the input's modifiers and key, and the
/// frame's Page activity, cursor visibility and LocalFrame domain.
pub(crate) struct BindingRegistry<'scope> {
    script_invocation: Option<&'scope dyn ScriptInvocation>,
    root: Rc<PageEventHandlerSource>,
    listeners: Option<EventListenerDispatcher<'scope>>,
    input: TurnInput<'scope>,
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
        let input = source.Input();
        let owners = &input.source_input;
        let handling = (!matches!(self.input, TurnInput::None))
            .then(|| owners.pointer_frame.EnterHandlingInputEvent());
        let controls = stage.units.scrolling.Controls().ok_or_else(|| {
            InteractionError::SourceInput("EventHandler scroll controls are not bound".into())
        })?;
        // The frame's LocalFrameView (hit testing, lifecycle facts,
        // coordinates) is read through its FrameHost.
        let frame_host = stage.units.frame_host.borrow().clone().ok_or_else(|| {
            InteractionError::SourceInput("EventHandler resident geometry is not bound".into())
        })?;
        let scroll = stage.units.scrolling.Input().ok_or_else(|| {
            InteractionError::SourceInput("EventHandler scroll input is not bound".into())
        })?;
        // The frame's EventHandler identity and timers were constructed once
        // with its EventHandlingUnit entry; this binding only lends them.
        let timers = input.Timers().ok_or_else(|| {
            InteractionError::SourceInput("EventHandler timers are not bound".into())
        })?;
        if input.mouse_frame_geometry.borrow().is_none() {
            return Err(InteractionError::SourceInput(
                "EventHandler mouse frame geometry is not bound".into(),
            ));
        }
        let engine = input.Handler().ok_or_else(|| {
            InteractionError::SourceInput("LocalFrame input handler is not bound".into())
        })?;
        let frame_handler::FrameHandlerBinding { frame, operations } = engine.Bind(frame_handler::FrameHandlerInput {
            source: &source,
            scroll: &scroll,
            timers,
            targets: dispatcher.KeyboardTargets(),
            hit: PageEventHandlerHitTest {
                geometry: stage.units.EventHandlerGeometry(frame_host),
                controls: controls.clone(),
            },
        })?;
        // Keep the original handler and scroll input paired even when a
        // listener reenters and binds this frame to a different viewport.
        let bound = Rc::new(BoundFrame {
            frame,
            operations,
            dispatcher,
            registry: self.self_.clone(),
            scroll,
            _state: stage.ExitGuard(),
            _handling: handling,
        });
        let binding = Rc::downgrade(&bound);
        bound.dispatcher.SetEventHandlerTurn(binding);
        self.bindings.borrow_mut().insert(key, bound.clone());
        Ok(bound)
    }
}

/// The entry owns the scope. Managers can retain the registry during
/// listener reentry, but only the entry can finish or clear the turn.
struct BindingScope<'scope> {
    registry: Rc<BindingRegistry<'scope>>,
}

impl<'scope> BindingScope<'scope> {
    fn new(
        source: Rc<PageEventHandlerSource>,
        listeners: Option<EventListenerDispatcher<'scope>>,
        script_invocation: Option<&'scope dyn ScriptInvocation>,
        input: TurnInput<'scope>,
    ) -> Self {
        let registry = Rc::new_cyclic(|weak| BindingRegistry {
            script_invocation,
            root: source,
            listeners,
            input,
            result: Rc::new(Cell::new(Default::default())),
            bindings: Default::default(),
            error: Default::default(),
            self_: weak.clone(),
        });
        Self { registry }
    }

    fn BindSource(&self) -> Result<Rc<BoundFrame<'scope>>, InteractionError> {
        self.registry.Bind(&self.registry.root.Identity())
    }

    fn DispatchWidget(
        &self,
        binding: &BoundFrame<'scope>,
        engine: &interaction_event_handling::EventHandlingEngine,
        input: &InputEvent,
        event: WidgetEvent<'_>,
    ) -> Result<WebInputEventResult, InteractionError> {
        let source = &self.registry.root;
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
            turn: &self.registry,
            handler: binding.frame.GetEventHandler(),
            domain,
            widget_source,
            widget: WidgetInputView::new(host),
        }
        .DispatchPacket(engine, input, event)
    }

    /// Both drag entries start on the widget's local root, even when the
    /// host delivered the callback through a child frame.
    fn BindLocalRoot(&self) -> Result<Rc<()>, InteractionError> {
        let root = self.registry.root.Domain()?.LocalFrameRootIdentity();
        self.registry.Bind(&root)?;
        Ok(root)
    }

    fn Finish(&self) -> Result<(), InteractionError> {
        let mut first = self.registry.error.borrow_mut().take();
        for binding in self.registry.bindings.borrow().values() {
            if let Err(error) = EventHandlerManagersFinish(&binding.operations) {
                first.get_or_insert(error);
            }
        }
        first.map_or(Ok(()), Err)
    }

    /// Drain every contacted frame even when packet dispatch failed.
    /// A manager error takes precedence over the dispatch result.
    fn FinishInput(
        &self,
        input_result: Result<Option<WebInputEventResult>, InteractionError>,
    ) -> Result<InteractionResult, InteractionError> {
        self.Finish()?;
        let result = self.registry.result.get();
        Ok(InteractionResult {
            target_node_id: result.target_node_id,
            default_prevented: result.default_prevented,
            propagation_stopped: result.propagation_stopped,
            input_result: input_result?,
        })
    }
}

impl Drop for BindingScope<'_> {
    fn drop(&mut self) {
        // Break the cache/manager edge on every exit, including unwind.
        self.registry.bindings.borrow_mut().clear();
    }
}

impl<'scope> BindingRegistry<'scope> {
    pub(crate) fn InputDispatcher(&self, identity: &Rc<()>) -> EventDispatcher<'scope, 'scope> {
        self.Bound(identity).dispatcher.clone()
    }
    pub(crate) fn Modifiers(&self) -> i32 {
        match self.input {
            TurnInput::Widget(_, event) => event.Event().GetModifiers(),
            TurnInput::None | TurnInput::Editor => 0,
        }
    }
    // WidgetBaseInputHandler::ProcessTouchAction checks the widget input
    // currently being dispatched, including in a reentrant listener turn
    // (widget_base_input_handler.cc:115-125,245,662-670).
    fn IsTouchStartOrMove(&self) -> bool {
        use interaction_input::public::common::input::{
            web_pointer_event::WebPointerEvent, web_touch_event::WebTouchEvent,
        };
        let TurnInput::Widget(_, event) = self.input else {
            return false;
        };
        let raw = event.AsAny();
        if let Some(pointer) = raw.downcast_ref::<WebPointerEvent>() {
            return pointer.touch_start_or_first_touch_move;
        }
        raw.downcast_ref::<WebTouchEvent>()
            .is_some_and(|touch| touch.touch_start_or_first_touch_move)
    }
    pub(crate) fn CurrentKey(&self) -> Option<(&crate::input_event::KeyEvent, &WebKeyboardEvent)> {
        let TurnInput::Widget(InputEvent::Key(host), event) = self.input else {
            return None;
        };
        let key = event.AsAny().downcast_ref::<WebKeyboardEvent>()?;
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
        Some(self.Source(identity)?.Input().Page().IsCursorVisible())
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
        source.interaction.units.scrolling.Input().is_some()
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
    event: WidgetEvent<'scope>,
    script_invocation: Option<&'scope dyn ScriptInvocation>,
) -> Result<InteractionResult, InteractionError> {
    let scope = BindingScope::new(
        source,
        listeners,
        script_invocation,
        TurnInput::Widget(input, event.Payload()),
    );
    let binding = scope.BindSource()?;
    let result = scope.DispatchWidget(&binding, engine, input, event);
    scope.FinishInput(result.map(Some))
}

/// IME commits run in the focused frame's listener turn. They have no
/// WebInputEvent and never construct or dispatch a widget packet.
pub(crate) fn WithEditorInputBinding<'scope>(
    source: Rc<PageEventHandlerSource>,
    listeners: Option<EventListenerDispatcher<'scope>>,
    script_invocation: Option<&'scope dyn ScriptInvocation>,
    dispatch: &dyn Fn(&EventDispatcher<'scope, 'scope>) -> DispatchEventResult,
) -> Result<InteractionResult, InteractionError> {
    let scope = BindingScope::new(source, listeners, script_invocation, TurnInput::Editor);
    let binding = scope.BindSource()?;
    let outcome = dispatch(&binding.dispatcher);
    // The controller can refuse a replacement before sending a DOM event.
    // Keep any target and cancellation already recorded by listeners.
    let mut result = scope.registry.result.get();
    result.target_node_id = result.target_node_id.or(outcome.target_node_id);
    result.default_prevented |= outcome.default_prevented;
    scope.registry.result.set(result);
    scope.FinishInput(Ok(None))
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
    engine: &interaction_event_handling::EventHandlingEngine,
    listeners: Option<EventListenerDispatcher<'scope>>,
    script_invocation: Option<&'scope dyn ScriptInvocation>,
) -> Result<(), InteractionError> {
    let scope = BindingScope::new(source, listeners, script_invocation, TurnInput::None);
    let binding = scope.BindSource()?;
    engine
        .RecomputeHover(InputFrame {
            handler: binding.frame.GetEventHandler(),
            turn: scope.registry.as_ref(),
        })
        .map_err(|error| InteractionError::SourceInput(error.into()))?;
    scope.Finish()
}

pub(crate) fn RunPageEventHandlerTimer<'scope>(
    source: Rc<PageEventHandlerSource>,
    listeners: Option<EventListenerDispatcher<'scope>>,
    task: &EventHandlerTimerTask,
    engine: &interaction_event_handling::EventHandlingEngine,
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
        .Input().source_input
        .EventHandlerState()
        .IsCurrentTimerTask(task)
    {
        return Ok(());
    }
    let scope = BindingScope::new(source, listeners, None, TurnInput::None);
    let binding = scope.registry.Bind(&task.frame_identity)?;
    engine.RunTimerTask(
        InputFrame {
            handler: binding.frame.GetEventHandler(),
            turn: scope.registry.as_ref(),
        },
        task,
    );
    scope.Finish()
}

/// WebFrameWidgetImpl's drag target entries (web_frame_widget_impl.cc:
/// 650-750,1499-1525) through one turn over the local root.
pub(crate) fn RunPageDragTarget<'scope>(
    source: Rc<PageEventHandlerSource>,
    listeners: Option<EventListenerDispatcher<'scope>>,
    script_invocation: Option<&'scope dyn ScriptInvocation>,
    event: &interaction_input::public::common::input::web_mouse_event::WebMouseEvent,
    action: &interaction_default::core::page::drag_controller::DragTargetAction,
    engine: &dyn interaction_event_handling::IDragTargetEngine,
) -> Result<interaction_default::core::page::drag_controller::DragTargetOperation, InteractionError> {
    let scope = BindingScope::new(source, listeners, script_invocation, TurnInput::None);
    let local_root = scope.BindLocalRoot()?;
    let result = engine.HandleDrag(interaction_event_handling::DragTargetTurn {
        turn: scope.registry.as_ref(),
        local_root: &local_root,
        action,
        event,
    });
    scope.Finish()?;
    result.map_err(|leaf| InteractionError::SourceInput(format!("DragController {leaf}")))
}

/// WebFrameWidgetImpl::DragSourceEndedAt (web_frame_widget_impl.cc:752-791)
/// through one turn over the local root.
pub(crate) fn RunPageDragSourceEndedAt<'scope>(
    source: Rc<PageEventHandlerSource>,
    listeners: Option<EventListenerDispatcher<'scope>>,
    script_invocation: Option<&'scope dyn ScriptInvocation>,
    event: &interaction_input::public::common::input::web_mouse_event::WebMouseEvent,
    operation: interaction_event_dispatch::core::clipboard::data_transfer::DragOperation,
    engine: &dyn interaction_event_handling::IDragSourceEngine,
) -> Result<(), InteractionError> {
    let scope = BindingScope::new(source, listeners, script_invocation, TurnInput::None);
    let local_root = scope.BindLocalRoot()?;
    engine.EndDrag(interaction_event_handling::DragSourceEnd {
        turn: scope.registry.as_ref(),
        local_root: &local_root,
        event,
        operation,
    });
    scope.Finish()
}

/// Page::Animate's AutoscrollController::Animate (page_animator.cc
/// ServiceScriptedAnimations, autoscroll_controller.cc Animate) in this
/// frame, the frame of the autoscrolling LayoutObject, through one turn:
/// the selection autoscroll's UpdateSelectionForMouseDrag and the drag
/// autoscroll run the frame EventHandler's members.
pub(crate) fn RunPageAutoscrollAnimation<'scope>(
    source: Rc<PageEventHandlerSource>,
    listeners: Option<EventListenerDispatcher<'scope>>,
    script_invocation: Option<&'scope dyn ScriptInvocation>,
    now: interaction_input::base::time::time::TimeTicks,
) -> Result<(), InteractionError> {
    let scope = BindingScope::new(source, listeners, script_invocation, TurnInput::None);
    let binding = scope.BindSource()?;
    binding
        .frame
        .GetEventHandler()
        .MouseEventManager()
        .AnimateAutoscroll(scope.registry.as_ref(), now);
    scope.Finish()
}
