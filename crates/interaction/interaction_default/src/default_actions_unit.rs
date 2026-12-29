//! DefaultActionsUnit (`crates/interaction/README.md`, "Units", row C6b).
//!
//! The Node default actions EventDispatcher runs (Blink
//! `Node::HasActivationBehavior`, `Node::LegacyPreActivationBehavior`,
//! `Node::ActivationBehavior`, `Node::DefaultEventHandler` and their
//! HTMLElement / HTMLInputElement / InputType overrides) read and write the
//! frame's live DOM owner directly. The frame's dispatcher lends, per turn,
//! only what DOM does not own: the EventDispatchUnit's dispatch edges, the
//! FocusUnit and EditingUnit owners, the turn's resident Layout geometry and
//! the Node default tails that still run in EventHandling (C8b). That loan is
//! one `DefaultActionsHost` borrow, not a bag of per-dispatch closures.

pub mod default_event;
pub mod default_event_handler;
pub mod form_validation;
pub mod input_types;
pub mod popup_lifecycle;
pub mod select_control;
pub mod temporal_input_locale;

pub use default_event::DefaultEvent;
pub use default_event_handler::{DefaultActivationState, DefaultEventHandler};
pub use input_types::DefaultActionState;
pub use popup_lifecycle::PopupLifecycle;

use crate::core::html::forms::input_type::EventQueueScope;
use dom::{
    dom_mutation::DOMMutation,
    persistent_document::{DOMNamespace, DOMNode},
    Document, UserInteractionState, DOM,
};
use interaction_event_dispatch::{
    bindings::script_invocation::ScriptInvocation,
    core::{
        dom::events::{
            event::{Event as NativeEvent, EventClock, EventRef, EventTargetRef},
            event_dispatch_result::DispatchEventResult,
            event_dispatcher::{
                EventDispatchHandlingState, EventDispatchHandlingStateRef,
            },
            node_event_targets::DomEventTargets,
        },
        events::keyboard_event::KeyboardEventRef,
        fileapi::form_data_object::FormDataObject,
    },
};
use interaction_focus::core::dom::focus_params::FocusParams;
use std::{
    cell::RefCell,
    rc::Rc,
};

/// The frame's live DOM owner, shared with the Page and the other units.
pub type InteractionDocument = Rc<RefCell<DOM>>;
/// The frame's synchronous DOMMutation emitter.
pub type InteractionDOMMutationEmitter = Rc<dyn Fn(&DOMMutation)>;

/// Borrow the live node only for this read; the returned value cannot borrow it.
pub fn ReadNode<R>(
    document: &InteractionDocument,
    id: u64,
    read: impl FnOnce(&Document, &DOMNode, usize) -> R,
) -> Option<R> {
    let owner = document.borrow();
    let document = owner.GetDocument();
    let index = document.FindNodeById(id)?;
    Some(read(document, document.Node(index), index))
}

pub fn IsElement(node: &DOMNode, name: &str) -> bool {
    node.IsElement(name, DOMNamespace::kHTML)
}

pub fn Attribute(document: &InteractionDocument, id: u64, name: &str) -> String {
    ReadNode(document, id, |_, node, _| {
        node.FindAttribute(name)
            .map_or_else(String::new, |attribute| attribute.value.clone())
    })
    .unwrap_or_default()
}

pub fn HasAttribute(document: &InteractionDocument, id: u64, name: &str) -> bool {
    ReadNode(document, id, |_, node, _| node.FindAttribute(name).is_some()).unwrap_or(false)
}

/// The frame's part of the DefaultActionsUnit: the control, form, select,
/// label, anchor and validation state (`DefaultActionState`) the default
/// actions of every dispatch in this frame share, and LocalFrame's history
/// user activation
/// (local_frame.h `history_user_activation_state_`), which the popup
/// lifecycle's CloseWatcher stack reads (`popup_lifecycle`).
pub struct FrameDefaultActions {
    pub default_action_state: Rc<DefaultActionState>,
    pub history_activation: Rc<
        RefCell<
            interaction_input::public::common::frame::history_user_activation_state::HistoryUserActivationState,
        >,
    >,
}
impl FrameDefaultActions {
    pub fn new() -> Self {
        Self {
            default_action_state: Rc::new(DefaultActionState::default()),
            history_activation: Rc::new(RefCell::new(Default::default())),
        }
    }
}
impl Default for FrameDefaultActions {
    fn default() -> Self {
        Self::new()
    }
}

/// What the frame's dispatcher lends the default actions for the current
/// turn. Every method is one edge Blink's default actions call directly on
/// an owner this crate does not hold; none of them reads DOM state.
// Kept: Blink LocalFrame / EventDispatcher the Node default event handlers reach, impl in interaction (event_dispatch_unit dispatcher ports).
pub trait DefaultActionsHost {
    // EventDispatchUnit: the frame's EventDispatcher.
    /// Node::DispatchEvent of an already created Blink Event.
    fn DispatchEvent(&self, target: u64, event: EventRef) -> DispatchEventResult;
    /// EventDispatcher::DispatchScopedEvent of an already created Blink Event.
    fn DispatchScopedEvent(&self, target: u64, event: EventRef);
    /// HTMLInputElement::OnSearch on the document's user interaction queue.
    fn PostSearchTask(&self, target: u64);
    /// HTMLElement::DispatchSimulatedClick(underlying) from a control default.
    fn DispatchSimulatedClick(&self, target: u64, underlying: &EventRef);
    /// Element::DispatchSimulatedClick(nullptr): a simulated click the user
    /// agent creates with no underlying event.
    fn DispatchSimulatedClickWithoutEvent(&self, target: u64);
    /// Node::DispatchDOMActivateEvent through the frame's scoped event queue.
    fn DispatchDOMActivate(&self, target: u64, underlying: &EventRef) -> DispatchEventResult;
    /// FormDataEvent dispatch retaining the mutable FormData owner.
    fn DispatchFormData(&self, target: u64, data: Rc<FormDataObject>);
    /// EventQueueScope over the frame's ScopedEventQueue.
    fn BeginEventQueueScope(&self) -> EventQueueScope<'_>;
    /// HTMLDialogElement::close(result) for a dialog-method form submission.
    fn CloseDialog(&self, dialog: u64, result: Rc<[u16]>);
    /// popover->HandleCommandInternal(*this, action) for a popovertarget
    /// invoker's DOMActivate (html_form_control_element.cc:437-490).
    fn HandlePopoverInvokerCommand(
        &self,
        popover: u64,
        invoker: u64,
        action: crate::core::html::popover_lifecycle::PopoverTriggerAction,
    );
    /// Document::SetReadyState's readystatechange dispatch on the frame's
    /// Document (document.cc), which FrameLoader::CancelParsing runs while
    /// preparing a form navigation.
    fn DispatchReadyStateChanged(&self);
    /// EventTarget::DispatchEvent on a script CloseWatcher (a direct
    /// EventTarget, not a Node) with the turn's script listeners.
    fn DispatchCloseWatcherEvent(
        &self,
        watcher: &Rc<crate::core::html::closewatcher::close_watcher::NativeCloseWatcher>,
        event: EventRef,
    ) -> DispatchEventResult;

    // FocusUnit: the Document's focus owner.
    /// Element::Focus with a keyboard (`focus_visible`) or programmatic type.
    fn Focus(&self, node: u64, focus_visible: bool);
    fn FocusWithParams(&self, node: u64, params: &FocusParams) -> bool;
    /// FocusController::AdvanceFocus(type) on the Page
    /// (MultipleFieldsTemporalInputTypeView::HandleFocusInEvent's backward
    /// focus).
    fn AdvanceFocus(&self, focus_type: crate::public::mojom::input::focus_type::FocusType) -> bool;
    /// ListedElement's validation anchor (or its host) IsFocusable().
    fn ValidationAnchorIsFocusable(&self, node: u64) -> bool;
    /// Document::ClearFocusedElement with this turn's focus events (the
    /// dialog focusing steps without a focus delegate).
    fn ClearFocusedElement(&self);

    // EventHandling (C8b).
    /// MouseEventManager's last known mouse position in the viewport, None
    /// while it is unknown (the menu safe triangle reads it).
    fn LastKnownMousePositionInViewport(&self) -> Option<gfx::PointF>;

    // LocalFrame user activation, carried to the browser side.
    /// LocalFrame::SetHadUserInteraction's notification of the frame host.
    fn NotifyHistoryUserActivation(&self, now: interaction_input::base::time::time::TimeTicks);
    /// LocalFrame::ConsumeHistoryUserActivation (every frame of the page).
    fn ConsumeHistoryUserActivation(&self);
    /// LocalFrame::HasTransientUserActivation(frame).
    fn HasTransientUserActivation(&self) -> bool;
    /// LocalFrame::ConsumeTransientUserActivation(frame): true when an
    /// active transient activation was consumed.
    fn ConsumeTransientUserActivation(&self) -> bool;

    // FileInputType's Page edges (file_input_type.cc:194-235).
    /// probe::FileChooserOpened(frame, &input, multiple, &suppressed,
    /// &canceled): the DevTools agent's interception of the dialog.
    fn FileChooserOpened(
        &self,
        input: u64,
        multiple: bool,
    ) -> interaction_output::core::page::file_chooser::FileChooserProbe;
    /// chrome_client->OpenFileChooser(document.GetFrame(),
    /// NewFileChooser(params)); false without a ChromeClient that queued it.
    fn OpenFileChooser(
        &self,
        request: interaction_output::core::page::file_chooser::FileChooserRequest,
    ) -> bool;
    // ColorInputType's Page edge (color_input_type.cc:280-290).
    /// chrome_client->OpenColorChooser(document.GetFrame(), this,
    /// ValueAsColor()); false when no ColorChooser opened.
    fn OpenColorChooser(
        &self,
        request: interaction_output::core::page::color_chooser::ColorChooserRequest,
    ) -> bool;

    // EditingUnit.
    /// FrameSelection::ComputeVisibleSelectionInDOMTree().IsRange().
    fn DocumentSelectionIsRange(&self) -> bool;
    /// TextControlElement's selection update after a value reset.
    fn DidResetControlValue(&self, node: u64);

    // The turn's resident Layout geometry (PreparedEditingGeometry).
    /// The turn carries prepared Layout geometry.
    fn HasEditingGeometry(&self) -> bool;
    /// PreparedEditingGeometry::AssertPrepared (the resident layout result is
    /// present); false when the turn carries no geometry.
    fn AssertEditingGeometryPrepared(&self) -> bool;
    /// The measurement-geometry revision that geometry was prepared for.
    fn EditingGeometryRevision(&self) -> Option<u64>;
    /// Node::GetLayoutObject() is not null.
    fn HasLayoutObject(&self, node: u64) -> bool;
    /// Node::CanStartSelection() over the node's LayoutObject.
    fn CanStartSelection(&self, node: u64) -> bool;
    /// TextControlElement::ValueWithHardLineBreaks over the inner editor's
    /// LayoutBlockFlow; None without prepared geometry.
    fn TextControlValueWithHardLineBreaks(&self, inner_editor: u64) -> Option<Option<Rc<[u16]>>>;

    // Node::DefaultEventHandler tails that still run in EventHandling (C8b).
    /// MouseEventManager::HandleMiddleClickAutoscroll's start at `node`.
    fn MiddleClickAutoscroll(&self, node: u64);
    /// EventHandler::DefaultTextInputEventHandler for a TextEvent.
    fn TextEventDefaultHandler(&self, event: &EventRef);
    /// EventHandler::DefaultKeyboardEventHandler for a KeyboardEvent at `node`.
    fn KeyboardEventDefaultHandler(&self, event: &KeyboardEventRef, node: u64);

    // SpinButtonElement / TextFieldInputType's edges (spin_button_element.cc,
    // text_field_input_type.cc).
    /// Element::GetLayoutBox() of `node` over the frame's resident layout,
    /// with the box reads SpinButtonElement::
    /// CalculateUpDownStateByMouseLocation makes (spin_button_element.cc:
    /// 229-241): `gfx::ToRoundedPoint(box->AbsoluteToLocalPoint(absolute))`
    /// and `box->StitchedSize()`. None without a LayoutBox.
    fn LayoutBoxLocalPointAndStitchedSize(
        &self,
        node: u64,
        absolute: gfx::PointF,
    ) -> Option<(gfx::Point, foundation::PhysicalSize)>;
    /// LocalFrame::GetEventHandler().SetPointerCapture(
    /// PointerEventFactory::kMouseId, element) (spin_button_element.cc:
    /// 108-110).
    fn SetMousePointerCapture(&self, node: u64);
    /// LocalFrame::GetEventHandler().ReleasePointerCapture(
    /// PointerEventFactory::kMouseId, element) (spin_button_element.cc:
    /// 181-183).
    fn ReleaseMousePointerCapture(&self, node: u64);
    /// frame->GetEventHandlerRegistry().DidAddEventHandler(element,
    /// kWheelEventBlocking) when `register`, else DidRemoveEventHandler
    /// (text_field_input_type.cc:938-955).
    fn UpdateBlockingWheelEventHandler(&self, node: u64, register: bool);
    /// TextControlElement::SetSelectionRange(start, end) on the text
    /// control `node` (text_field_input_type.cc:846).
    fn SetTextControlSelectionRange(&self, node: u64, start: usize, end: usize);
}

/// The per-turn borrow the default actions run on: the frame's live DOM
/// owner and unit state, the turn's script invocation and form continuation,
/// and the dispatcher (`host`) for the edges DOM does not own.
#[derive(Clone)]
pub struct InputTypeContext<'a> {
    /// The frame's LocalFrame as HTMLAnchorElement reaches it (its own
    /// state and LocalFrame::Client()).
    pub anchor_navigation: Option<Rc<dyn crate::core::html::html_anchor_element::AnchorFrame>>,
    /// The frame's FrameHost (LocalFrame::View / GetDocument): its
    /// lifecycle door and borrowed FrameView, once bound.
    pub frame_host: Option<interaction_editing::core::editing::frame_selection_view::FrameHostRef>,
    pub event_targets: Rc<DomEventTargets>,
    pub script_invocation: Option<&'a dyn ScriptInvocation>,
    pub document: InteractionDocument,
    pub default_action_state: Rc<DefaultActionState>,
    pub selection_controller_state:
        Rc<interaction_editing::core::editing::selection_controller::SelectionControllerState>,
    pub emit_mutation: InteractionDOMMutationEmitter,
    pub interaction_state: Rc<RefCell<UserInteractionState>>,
    pub submit_form: Option<
        Rc<
            dyn Fn(
                    Result<
                        Option<input_types::PrepareFormEntryListResult>,
                        input_types::FormDataAdmission,
                    >,
                ) + 'a,
        >,
    >,
    /// The frame's EventDispatchUnit clock: an Event takes its timestamp from
    /// it, as Blink's Event constructor reads base::TimeTicks::Now().
    pub clock: Rc<dyn EventClock>,
    /// The frame's OutputUnit handle: ChromeClient, LocalFrameClient and
    /// AXObjectCache outputs of the default actions leave through it.
    pub output: Option<interaction_output::OutputEmitter>,
    /// The frame's dispatcher for this turn.
    pub host: Rc<dyn DefaultActionsHost + 'a>,
}
impl InputTypeContext<'_> {
    /// Document::ExistingAXObjectCache() is present (a turn borrow of the host).
    pub fn HasExistingAXObjectCache(&self) -> bool {
        self.default_action_state.HasExistingAXObjectCache()
    }
    /// The Element handle of node `id` of this frame's Document
    /// (DynamicTo<Element>, casting.h), None when it is gone or not an
    /// element. Seam for default actions that still name their node by id.
    pub fn Element(&self, id: u64) -> Option<dom::Element> {
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        document
            .FindNodeById(id)
            .and_then(|index| document.ElementHandle(index))
    }
    /// The DOM owner identity of this frame's Document, which the outputs name.
    pub fn DocumentIdentity(&self) -> u128 {
        self.document.borrow().GetDocument().RootHandle().Identity()
    }
    /// Emits one output through the frame's OutputUnit handle, now.
    pub fn EmitOutput(&self, effect: interaction_output::ChromeEffect) {
        if let Some(output) = &self.output {
            output.Emit(effect);
        }
    }
    /// Node::DispatchEvent for an event the user agent creates:
    /// EventTarget::DispatchEvent marks it trusted before dispatch.
    pub fn DispatchEvent(&self, target: u64, event: EventRef) -> DispatchEventResult {
        event.borrow_mut().BaseEventMut().SetTrusted(true);
        self.host.DispatchEvent(target, event)
    }
    /// Node::DispatchScopedEvent (node.cc): marks the event trusted and hands
    /// it to EventDispatcher::DispatchScopedEvent, which dispatches it now or
    /// when the open ScopedEventQueue scope flushes.
    pub fn DispatchScopedEvent(&self, target: u64, event: EventRef) {
        event.borrow_mut().BaseEventMut().SetTrusted(true);
        self.host.DispatchScopedEvent(target, event)
    }
    /// Node::DispatchInputEvent (node.cc): the legacy input event for forms
    /// set value and checked is a composed, bubbling, plain Event.
    pub fn DispatchInputEvent(&self, target: u64) {
        let mut event = NativeEvent::CreateBubble("input", self.clock.as_ref());
        event.SetComposed(true);
        self.DispatchScopedEvent(target, EventRef::new(event));
    }
    /// HTMLFormControlElement::DispatchChangeEvent
    /// (html_form_control_element.cc): Event::CreateBubble(kChange).
    pub fn DispatchChangeEvent(&self, target: u64) {
        let event = NativeEvent::CreateBubble("change", self.clock.as_ref());
        self.DispatchScopedEvent(target, EventRef::new(event));
    }
    /// TextControlElement::DispatchFormControlChangeEvent
    /// (text_control_element.cc:386-394): `change` when the value differs
    /// from the value before the first user edit, which is cleared either way.
    pub fn DispatchFormControlChangeEvent(&self, target: u64) {
        let changed = {
            let mut owner = self.document.borrow_mut();
            let document = owner.GetDocumentMut();
            document
                .FindNodeById(target)
                .is_some_and(|index| document.TakeFormControlChangeSinceFirstUserEdit(index))
        };
        if changed {
            self.DispatchChangeEvent(target);
        }
    }
    /// Element::Focus(FocusParams(FocusTrigger::kScript)).
    pub fn FocusWithScriptTrigger(&self, node: u64) {
        use interaction_focus::core::dom::focus_params::FocusTrigger;
        self.host
            .FocusWithParams(node, &FocusParams::WithTrigger(FocusTrigger::kScript));
    }
}

/// The Node default actions of one `EventDispatcher::Dispatch`: what Blink
/// keeps on that dispatch's stack (event_dispatcher.cc:212-238) is the
/// pre-dispatch activation state held here between
/// LegacyPreActivationBehavior and ActivationBehavior.
pub struct DefaultActions<'a> {
    handler: DefaultEventHandler<'a>,
    activation: RefCell<Option<DefaultActivationState<'a>>>,
}

impl<'a> DefaultActions<'a> {
    pub fn new(context: InputTypeContext<'a>) -> Self {
        Self {
            handler: DefaultEventHandler::new(context),
            activation: RefCell::new(None),
        }
    }
    fn Context(&self) -> &InputTypeContext<'a> {
        self.handler.Context()
    }
    fn NodeId(&self, target: &EventTargetRef) -> u64 {
        interaction_event_dispatch::core::dom::events::node_event_targets::HostTargetId(target)
            .expect("retained Page target")
    }
}

struct ActivationToken;
impl EventDispatchHandlingState for ActivationToken {}

// Node's default-action virtuals for this dispatch, which the facade's
// FrameDispatch forwards through EventDispatcher's frame-side facet.
impl DefaultActions<'_> {
    pub fn IsHTMLSelectElement(&self, node: &EventTargetRef) -> bool {
        ReadNode(&self.Context().document, self.NodeId(node), |_, node, _| {
            IsElement(node, "select")
        })
        .unwrap_or(false)
    }
    pub fn HasActivationBehavior(&self, node: &EventTargetRef) -> bool {
        self.handler.HasActivationBehavior(self.NodeId(node))
    }
    pub fn LegacyPreActivationBehavior(
        &self,
        node: &EventTargetRef,
        native: &EventRef,
    ) -> Option<EventDispatchHandlingStateRef> {
        let event = DefaultEvent::new(native);
        let state = self
            .handler
            .LegacyPreActivationBehavior(self.NodeId(node), &event);
        let token = state
            .as_ref()
            .map(|_| Rc::new(ActivationToken) as EventDispatchHandlingStateRef);
        // The state stays with this dispatch across listener reentry; the
        // token only marks that one exists.
        *self.activation.borrow_mut() = state;
        token
    }
    pub fn RunActivationBehavior(
        &self,
        node: &EventTargetRef,
        native: &EventRef,
        _: Option<&EventDispatchHandlingStateRef>,
    ) {
        let event = DefaultEvent::new(native);
        // Take the state out before default actions can reenter the dispatcher.
        let state = self.activation.borrow_mut().take();
        self.handler
            .RunActivationBehavior(self.NodeId(node), &event, state.as_ref());
    }
    /// HTMLInputElement::DispatchFocusInEvent's view hook for `node`, run
    /// before DOMFocusIn is dispatched at it (html_input_element.cc:402-415).
    /// Nothing for another element.
    pub fn DispatchInputFocusIn(
        &self,
        node: u64,
        old_focused_element: Option<u64>,
        focus_type: crate::public::mojom::input::focus_type::FocusType,
    ) {
        let is_input = ReadNode(&self.Context().document, node, |_, element, _| {
            IsElement(element, "input")
        })
        .unwrap_or(false);
        if !is_input {
            return;
        }
        crate::core::html::forms::html_input_element::HTMLInputElement::new(
            self.Context().clone(),
            node,
        )
        .HandleFocusInEvent(old_focused_element, focus_type);
    }

    // Source node.cc:3398-3437 (Node::DefaultEventHandler) after the element
    // class overrides in DefaultEventHandler::Handle.
    pub fn DefaultEventHandler(
        &self,
        node: &EventTargetRef,
        native: &EventRef,
        _: Option<&dyn ScriptInvocation>,
    ) {
        let event = DefaultEvent::new(native);
        let node_id = self.NodeId(node);
        self.handler.Handle(node_id, &event);
        if event.DefaultHandled() || event.DefaultPrevented() {
            return;
        }
        let raw_target = native
            .borrow()
            .BaseEvent()
            .RawTarget()
            .map(|target| self.NodeId(&target));
        if raw_target != Some(node_id) {
            return;
        }
        if crate::core::dom::node::IsMiddleClickAutoscrollMouseDown(
            foundation::RuntimeEnabledFeatures::MiddleClickAutoscrollEnabled(),
            native.borrow().BaseEvent().r#type(),
            native.borrow().AsMouseEvent().is_some(),
            native.borrow().AsMouseEvent().map(|event| event.button()),
        ) {
            self.Context().host.MiddleClickAutoscroll(node_id);
            return;
        }
        // Node.cc:3432-3437 forwards the original TextEvent only at its raw
        // target.
        if native.borrow().AsTextEvent().is_some() {
            self.Context().host.TextEventDefaultHandler(native);
            return;
        }
        let Some(keyboard) =
            native.Typed::<interaction_event_dispatch::core::events::keyboard_event::KeyboardEvent>()
        else {
            return;
        };
        // html_input_element.cc:1699-1700: `if (!call_base_class_early &&
        // !evt.DefaultHandled()) TextControlElement::DefaultEventHandler(evt)`.
        // A text field's keydown / keypress already ran this Node tail from
        // HTMLInputElement::DefaultEventHandler, before its input type's keys.
        let is_input = ReadNode(&self.Context().document, node_id, |_, node, _| {
            IsElement(node, "input")
        })
        .unwrap_or(false);
        if is_input && !input_types::IsDisabledFormControl(&self.Context().document, node_id) {
            let element = crate::core::html::forms::html_input_element::HTMLInputElement::new(
                self.Context().clone(),
                node_id,
            );
            if crate::core::html::forms::html_input_element::HTMLInputElement::CallsBaseClassEarly(
                true,
                &event,
                element.IsTextField(),
            ) {
                return;
            }
        }
        self.Context()
            .host
            .KeyboardEventDefaultHandler(&keyboard, node_id);
    }
}
