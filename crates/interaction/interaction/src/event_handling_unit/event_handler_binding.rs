//! Typed construction of a synchronous EventHandler binding. The frame's
//! upward doors (Page::GetChromeClient, LocalFrame::GetFrameScheduler, the
//! frame tree's FrameHost) are bound once when the frame attaches
//! (`AttachEventHandler`); the retained managers and their ordering stay
//! inside Interaction. No borrowed dispatch scope is retained by the source.
use std::{cell::RefCell, rc::Rc};

mod manager_dispatch;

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
use crate::input_event::{ConvertedWebInputEvent, InputEvent, WheelEvent};
use crate::native_interaction::{
    Interaction as NativeInteraction, InteractionAssembly, InteractionError,
    InteractionInputResult,
};
use crate::{
    event_dispatch_unit::event::EventListenerDispatcher,
    frame::InteractionFragmentSource,
    interaction_contract::InteractionResult,
    event_dispatch_unit::dispatcher::{DispatchEventResult, EventDispatcher},
};
use crate::event_handling_unit::event_handler_frame::{
    PageEventHandlerFrame, PageEventHandlerFrameOwners, PageEventHandlerSubframe,
    RequiredEventHandlerPort,
};
use crate::event_dispatch_unit::dispatcher::{EventTargetRef, SubframeWheelRequest};
use crate::core::frame::web_frame_widget_impl::{
    FocusedPluginKeyboardState, WidgetKeyboardContext, WidgetKeyboardState,
};
use crate::core::input::event_handler::{
    EventHandler, EventHandlerFrame, EventHandlerMembers,
    EventHandlerTimerTask, EventHandlerTurn,
};
use interaction_event_dispatch::public::platform::web_input_event_result::WebInputEventResult;
use interaction_input::public::common::input::web_mouse_wheel_event::WebMouseWheelEvent;
use interaction_input::public::common::input::{
    web_input_event::Type, web_keyboard_event::WebKeyboardEvent,
};
use std::{cell::Cell, collections::HashMap, rc::Weak};

/// WebFrameWidgetImpl::HandleKeyboardEvent's widget half for one input
/// (web_frame_widget_impl.cc), over the local root's keyboard state.
pub(crate) struct WidgetKeyboardBinding<'scope> {
    registry: Weak<BindingRegistry<'scope>>,
    preferences: crate::embedder::InputPreferences,
    domain: PageEventHandlerFrameDomain,
    /// Page::GetChromeClient() (the focused plugin's keyboard support).
    chrome: Rc<dyn ChromeClient>,
    widget: Rc<WidgetInputView>,
    state: Rc<WidgetKeyboardState>,
}
impl WidgetKeyboardBinding<'_> {
    pub(crate) fn HandleKeyboardEvent(
        &self,
        event: &WebKeyboardEvent,
    ) -> Result<WebInputEventResult, InteractionError> {
        if event.GetType() == Type::kChar {
            self.state.HandleCharEvent(self, event)
        } else {
            self.state.HandleKeyEvent(self, &self.preferences, event)
        }
    }
}
impl<'scope> WidgetKeyboardContext for WidgetKeyboardBinding<'scope> {
    type Frame = Rc<BoundFrame<'scope>>;
    type Error = InteractionError;
    /// WebFrameWidgetImpl::HandleKeyEvent / HandleCharEvent
    /// (web_frame_widget_impl.cc:1075-1086,1431-1435) hand a key to the
    /// PagePopup the WebView holds (View()->GetPagePopup()) instead of the
    /// page. Rechrom presents that popup as its own Page in the browser,
    /// which routes keys to it while it is shown; a key that still reaches
    /// this widget while the Page holds an open popup (ChromeClient::
    /// HasOpenedPopup) belongs to the popup, not to the page's Document.
    fn HandlePopupKeyEvent(
        &self,
        _event: &WebKeyboardEvent,
    ) -> Result<Option<WebInputEventResult>, Self::Error> {
        if self.chrome.HasOpenedPopup() {
            return Ok(Some(WebInputEventResult::kHandledSuppressed));
        }
        Ok(None)
    }
    fn PagePopupCopyPasteEnabled(&self) -> bool {
        self.preferences.page_popup_copy_paste
    }
    fn FocusedCoreFrame(&self) -> Result<Option<Self::Frame>, Self::Error> {
        let Some(identity) = self.domain.FocusedCoreFrameIdentity() else {
            return Ok(None);
        };
        let registry = self.registry.upgrade().ok_or(InteractionError::DetachedFrame)?;
        // A focused child frame still loading (no LayoutView yet) takes no
        // key: HandleKeyEvent returns kNotHandled without a frame
        // (web_frame_widget_impl.cc), as for a frame with no View.
        if !registry.HasInputView(&identity) {
            return Ok(None);
        }
        registry.Bind(&identity).map(Some)
    }
    fn HasLocalRoot(&self) -> bool {
        self.widget.HasLocalRoot()
    }
    fn KeyEvent(&self, frame: &Self::Frame, event: &WebKeyboardEvent) -> WebInputEventResult {
        let turn = self.registry.upgrade().expect("live input turn");
        frame.handler.KeyEvent(&*turn, event)
    }
    fn HandleAccessKey(&self, frame: &Self::Frame, event: &WebKeyboardEvent) -> bool {
        let turn = self.registry.upgrade().expect("live input turn");
        frame.handler.HandleAccessKey(&*turn, event)
    }
    fn FocusedPluginKeyboardState(&self) -> Result<FocusedPluginKeyboardState, Self::Error> {
        self.domain.FocusedPluginKeyboardState(self.chrome.as_ref())
    }
    fn SendKeyboardContextMenu(&self) -> Result<(), Self::Error> {
        let Some(frame) = self.FocusedCoreFrame()? else {
            return Ok(());
        };
        // frame->GetEventHandler().ShowNonLocatedContextMenu(nullptr,
        // kKeyboard) (event_handler.cc:2226-2382); its leaf failures fail
        // the input at its end.
        let turn = self.registry.upgrade().ok_or(InteractionError::DetachedFrame)?;
        frame.handler.ShowNonLocatedContextMenu(
            &*turn,
            None,
            interaction_input::ui::base::mojom::menu_source_type::MenuSourceType::kKeyboard,
        );
        Ok(())
    }
}

impl From<RequiredEventHandlerPort> for InteractionError {
    fn from(port: RequiredEventHandlerPort) -> Self {
        Self::SourceInput(format!("EventHandler required port: {port:?}"))
    }
}

/// EventHandler's MouseWheelEventManager entry for one input.
pub(crate) struct WheelInput<'scope> {
    dispatcher: EventDispatcher<'scope, 'scope>,
    routing: Rc<interaction_scrolling::core::input::event_handler::EventHandlerScrollRouting>,
    /// The input's turn, which binds a child LocalFrame's EventHandler.
    registry: std::rc::Weak<BindingRegistry<'scope>>,
    /// The frame's place in its Page's frame tree
    /// (EventHandlingUtil::SubframeForTargetNode).
    domain: PageEventHandlerFrameDomain,
}
impl WheelInput<'_> {
    pub(crate) fn HandleWheelEvent(
        &self,
        event: &WebMouseWheelEvent,
        _: &WheelEvent,
    ) -> Result<WebInputEventResult, InteractionError> {
        self.Handle(event)
    }

    /// EventHandler::HandleWheelEvent (event_handler.cc:1671-1674) of this
    /// frame: its MouseWheelEventManager, which routes a target owning a
    /// local child frame to that frame's EventHandler.
    fn Handle(&self, event: &WebMouseWheelEvent) -> Result<WebInputEventResult, InteractionError> {
        let (_, input) = self
            .dispatcher
            .DispatchNativeWheelEventWithResult(
                self.routing.GetMouseWheelEventManager(),
                event,
                &|target, request| self.Subframe(target, request),
            )
            .map_err(|error| InteractionError::SourceInput(format!("{error:?}")))?;
        Ok(input)
    }

    /// event_handling_util::SubframeForTargetNode(target)
    /// (event_handling_util.cc:47-63), then the request on the child
    /// LocalFrame's EventHandler (mouse_wheel_event_manager.cc:81-85,
    /// 167-171). A child's failure fails the input at its end.
    fn Subframe(
        &self,
        target: &EventTargetRef,
        request: SubframeWheelRequest<'_>,
    ) -> Option<WebInputEventResult> {
        let node = {
            let owner = self.dispatcher.document.borrow();
            let document = owner.GetDocument();
            document.NodeHandle(target.ToNode()?.Index(document)?)
        };
        let PageEventHandlerSubframe::Local(identity) = self.domain.SubframeForNode(&node) else {
            return None;
        };
        let registry = self.registry.upgrade()?;
        // The child's MouseWheelEventManager::HandleWheelEvent returns
        // kNotHandled while its Document has no LayoutView
        // (mouse_wheel_event_manager.cc), and it latched no wheel target.
        if !registry.HasInputView(&identity) {
            return Some(WebInputEventResult::kNotHandled);
        }
        let child = match registry.Bind(&identity) {
            Ok(child) => child,
            Err(error) => {
                registry.error.borrow_mut().get_or_insert(error);
                return Some(WebInputEventResult::kNotHandled);
            }
        };
        match request {
            SubframeWheelRequest::HandleWheelEvent(event) => {
                Some(child.wheel.Handle(event).unwrap_or_else(|error| {
                    registry.error.borrow_mut().get_or_insert(error);
                    WebInputEventResult::kNotHandled
                }))
            }
            SubframeWheelRequest::ClearWheelTarget => {
                child.wheel.routing.GetMouseWheelEventManager().Clear();
                Some(WebInputEventResult::kNotHandled)
            }
        }
    }
}

/// Drains the frame's EventHandler members' failures of this input.
pub(crate) struct Completion {
    operations: Rc<crate::event_handling_unit::event_handler_operations::PageEventHandlerOperations>,
}
impl Completion {
    pub(crate) fn Finish(&self) -> Result<(), InteractionError> {
        crate::event_handling_unit::event_handler_operations::EventHandlerManagersFinish(
            &self.operations,
        )
    }
}

pub struct BoundFrame<'scope> {
    /// The frame's LocalFrame (constructed once per frame Document).
    frame: Rc<PageEventHandlerFrame>,
    handler: Rc<EventHandler>,
    input: NativeInteraction<'scope>,
    /// The frame's EventHandler::HandleWheelEvent entry for this input.
    wheel: Rc<WheelInput<'scope>>,
    completion: Rc<Completion>,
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
    fragments: Option<InteractionFragmentSource<'scope>>,
    result: Rc<Cell<DispatchEventResult>>,
    /// The input's converted keyboard event, when the input is a key.
    key: Option<WebKeyboardEvent>,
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
        match self.Bind(frame) {
            Ok(binding) => Some(binding.frame.clone()),
            Err(error) => {
                let mut slot = self.error.borrow_mut();
                if slot.is_none() {
                    *slot = Some(error);
                }
                None
            }
        }
    }
    fn Dispatcher(
        &self,
        frame: &Rc<()>,
    ) -> Rc<dyn crate::core::input::event_handler::LocalFrameEventDispatch<'scope> + 'scope> {
        let bound = self.Bound(frame);
        Rc::new(manager_dispatch::BoundFrameDispatch {
            dispatcher: bound.dispatcher.clone(),
            registry: self.self_.upgrade().expect("live input registry"),
            operations: bound.completion.operations.clone(),
        })
    }
}
impl<'scope> BindingRegistry<'scope> {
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
        let domain = source.Domain()?;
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
        let local_root_identity = domain.LocalFrameRootIdentity();
        let local_root_source = if Rc::ptr_eq(identity, &local_root_identity) {
            source.clone()
        } else {
            domain
                .SourceOf(&local_root_identity)
                .ok_or(InteractionError::DetachedFrame)?
        };
        // Source: event_handler.cc:269-302, in member order.
        // The frame's own EventHandler, constructed once over these owners;
        // its managers are the frame's own. It reaches the frame's
        // EventHandlerRegistry through its LocalFrame below.
        let handler = stage.units.event_handling.EventHandler(EventHandlerMembers {
            frame_identity: identity.clone(),
            timers,
            scroll_manager: scroll.ScrollManager(),
            scroll_routing: routing.clone(),
            managers,
        });
        // The frame's LocalFrame, constructed once over these owners. Blink's
        // AutoscrollController (middle click included) belongs to Page, for
        // events entering a child Frame too.
        let frame = stage.units.event_handling.LocalFrame(PageEventHandlerFrameOwners {
            chrome: source.chrome.clone(),
            document: source.document.clone(),
            targets: dispatcher.KeyboardTargets(),
            host: frame_host.clone(),
            controls: pointer_binding.controls.clone(),
            handler: handler.clone(),
            event_handler_registry: source.event_handler_registry.clone(),
            autoscroll: stage.units.event_handling.AutoscrollController(),
            mouse: owners.mouse.clone(),
            page: stage.units.event_handling.Page(),
            output: stage.units.output.borrow().clone(),
        })?;
        // Node::DefaultEventHandler reaches this frame's EventHandler with
        // this input's turn (node.cc:3406-3437).
        let event_handler_turn: Weak<dyn EventHandlerTurn<'scope> + 'scope> = self.self_.clone();
        dispatcher.SetEventHandlerTurn(event_handler_turn);
        // Each frame's wheel manager hit tests its own LayoutView
        // (mouse_wheel_event_manager.cc:139-143).
        let wheel = Rc::new(WheelInput {
            dispatcher: dispatcher.clone(),
            routing,
            registry: self.self_.clone(),
            domain: domain.clone(),
        });
        let completion = Rc::new(Completion {
            operations: stage.units.event_handling.Operations(identity),
        });
        let widget = Rc::new(WidgetInputView::new(frame_host));
        let input = NativeInteraction::new(InteractionAssembly {
            handler: handler.clone(),
            turn: self.self_.clone(),
            widget_source: local_root_source.clone(),
            domain: domain.clone(),
            widget: widget.clone(),
            dispatcher: dispatcher.clone(),
            completion: completion.clone(),
            keyboard: Rc::new(WidgetKeyboardBinding {
                preferences: source.interaction.units.event_handling.Page().preferences,
                registry: self.self_.clone(),
                domain: domain.clone(),
                chrome: source.chrome.clone(),
                widget,
                state: local_root_source
                    .interaction
                    .units
                    .event_handling
                    .widget_keyboard
                    .clone(),
            }),
            wheel: wheel.clone(),
        });
        let bound = Rc::new(BoundFrame {
            frame,
            handler,
            input,
            wheel,
            completion,
            dispatcher: dispatcher.clone(),
            _state: stage.ExitGuard(),
            _handling: handling,
        });
        self.bindings.borrow_mut().insert(key, bound.clone());
        Ok(bound)
    }
    fn Finish(&self) -> Result<(), InteractionError> {
        let mut first = self.error.borrow_mut().take();
        for binding in self.bindings.borrow().values() {
            if let Err(error) = binding.completion.Finish() {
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
        match (self.input, self.key.as_ref()) {
            (Some(InputEvent::Key(host)), Some(web)) => Some((host, web)),
            _ => None,
        }
    }
    /// FocusController::IsActive's Page focus (page.cc), read from the
    /// frame's view.
    pub(crate) fn PageActive(&self, identity: &Rc<()>) -> bool {
        self.FrameSource(identity)
            .Domain()
            .is_ok_and(|domain| domain.PageActive())
    }
    /// The widget's cursor visibility: software widgets expose no OS cursor
    /// hiding mode; the autoscroll controller's override is the canonical
    /// cursor gate.
    pub(crate) fn CursorVisible(&self, _identity: &Rc<()>) -> Option<bool> {
        Some(true)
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
    source: Rc<PageEventHandlerSource>,
    listeners: Option<EventListenerDispatcher<'scope>>,
    input: &'scope InputEvent,
    fragments: InteractionFragmentSource<'scope>,
    packet: Option<BorrowedInputPacket<'scope>>,
    script_invocation: Option<
        &'scope dyn interaction_event_dispatch::bindings::script_invocation::ScriptInvocation,
    >,
) -> Result<InteractionResult, InteractionError> {
    let key = match (input, packet) {
        (InputEvent::Key(_), Some(packet)) => {
            match crate::native_interaction::ConvertedPacket(input, packet)? {
                ConvertedWebInputEvent::Keyboard(web) => Some(web),
                _ => None,
            }
        }
        _ => None,
    };
    let identity = source.Identity();
    let registry = Rc::new_cyclic(|self_| BindingRegistry {
        script_invocation,
        root: source,
        listeners,
        input: Some(input),
        packet,
        fragments: Some(fragments),
        result: Rc::new(Cell::new(Default::default())),
        key,
        bindings: Default::default(),
        error: Default::default(),
        self_: self_.clone(),
    });
    let _cleanup = RegistryCleanup(registry.clone());
    let binding = registry.Bind(&identity)?;
    let input_result = match packet {
        Some(packet) => binding.input.DispatchPacket(input, packet),
        None => binding.input.Dispatch(input),
    };
    registry.Finish()?;
    let input_result = match input_result? {
        InteractionInputResult::WebInput(result) => Some(result),
        _ => None,
    };
    let result = registry.result.get();
    Ok(InteractionResult {
        target_node_id: result.target_node_id,
        default_prevented: result.default_prevented,
        propagation_stopped: result.propagation_stopped,
        input_result,
    })
}

/// Re-enter EventHandler's retained MouseEventManager for Blink's synthetic
/// hover update (EventHandler::RecomputeMouseHoverStateIfNeeded). The source
/// manager owns the hover-dirty bit (MarkHoverStateDirty, set by the input
/// managers, ScrollableArea::OnScrollFinished or the embedder's
/// `InteractionEngine::MayUpdateHoverWhenContentUnderMouseChanged`), the
/// current pressed-button state and the WebMouseEvent; the embedding only
/// supplies the current resident fragment lease used by hit testing.
pub(crate) fn RecomputePageMouseHoverState<'scope>(
    source: Rc<PageEventHandlerSource>,
    listeners: Option<EventListenerDispatcher<'scope>>,
    fragments: InteractionFragmentSource<'scope>,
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
        fragments: Some(fragments),
        result: Rc::new(Cell::new(Default::default())),
        key: None,
        bindings: Default::default(),
        error: Default::default(),
        self_: self_.clone(),
    });
    let _cleanup = RegistryCleanup(registry.clone());
    let binding = registry.Bind(&identity)?;
    binding.handler.RecomputeMouseHoverStateIfNeeded(&*registry);
    registry.Finish()
}

pub(crate) fn RunPageEventHandlerTimer<'scope>(
    source: Rc<PageEventHandlerSource>,
    listeners: Option<EventListenerDispatcher<'scope>>,
    task: &EventHandlerTimerTask,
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
        fragments: None,
        result: Rc::new(Cell::new(Default::default())),
        key: None,
        bindings: Default::default(),
        error: Default::default(),
        self_: self_.clone(),
    });
    let _cleanup = RegistryCleanup(registry.clone());
    let binding = registry.Bind(&task.frame_identity)?;
    binding.handler.RunTimerTask(&*registry, task);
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
        fragments: None,
        result: Rc::new(Cell::new(Default::default())),
        key: None,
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
) -> Result<interaction_default::core::page::drag_controller::DragTargetOperation, InteractionError>
{
    RunWidgetTurn(source, listeners, script_invocation, |turn, local_root| {
        crate::core::frame::web_frame_widget_impl::DragTarget(turn, local_root, action, event)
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
        crate::core::frame::web_frame_widget_impl::DragSourceEndedAt(
            turn, local_root, event, operation,
        )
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
        fragments: None,
        result: Rc::new(Cell::new(Default::default())),
        key: None,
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
