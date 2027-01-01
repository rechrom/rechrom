//! Blink element and document operations during a single popup turn.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! The live Document owns the stacks and state. No borrow of a DOM node
//! survives an event callback or a layout update.
#![allow(non_snake_case, non_upper_case_globals, non_camel_case_types)]
use close_watcher::NativeCloseWatcher;
pub use dom::PopupMutation;
use dom::dom_mutation::DOMMutation;
use dom_values::popup_types::{MenuTriangleId, PopupTaskId};
use interaction_event_dispatch::core::dom::events::event::EventInterface;
use interaction_event_dispatch::core::dom::events::event::EventRef;
use interaction_event_dispatch::core::dom::events::event::EventTargetRef;
use interaction_event_dispatch::core::dom::events::event_dispatch_result::DispatchEventResult;
use interaction_event_dispatch::core::dom::events::event_init::EventInit;
use interaction_event_dispatch::core::dom::events::{
    event::EventClock, node_event_targets::DomEventTargets,
};
use interaction_event_dispatch::core::events::toggle_event::ToggleEvent;
use interaction_focus::core::dom::document_focus::DocumentFocus;
use interaction_focus::core::dom::element_mouse_focus::DocumentFocusDelegates;
use interaction_focus::core::dom::focus_delegate;
use interaction_focus::core::dom::focus_params::FocusParams;
use interaction_focus::core::page::focus_navigation_owner::PageFocusNavigation;
use interaction_hit_testing::frame::{FrameView, LifecycleTarget};
use interaction_hit_testing::FrameHostBinding;
use interaction_input::public::common::frame::history_user_activation_state::HistoryUserActivationState;
use std::{cell::RefCell, rc::Rc};

#[derive(Clone, Debug)]
pub enum PointerDomError {
    MissingLifecycleService,
    MissingDialogGeometry(u64),
    Lifecycle(String),
}
impl std::fmt::Display for PointerDomError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for PointerDomError {}

/// html_element.h PopoverTriggerAction: the `popovertargetaction` of a
/// popover invoker (html_form_control_element.cc:425-434). kNone is the
/// absent-target value, represented by the invoker having no target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PopoverTriggerAction {
    Toggle,
    Show,
    Hide,
}

/// Small values that may outlive the input turn while a menu is open.
/// Both immediate and deferred delivery preserve the original cancel policy.
#[derive(Clone, Copy, Debug)]
pub enum InterestChange {
    Gain(dom_values::popup_types::DeferredInterestGain),
    Loss(dom_values::popup_types::DeferredInterestLoss),
}

/// The source posts weak invoker/target tasks; the document task owner supplies
/// cancellation and retains the document identity rather than a scoped borrow.
#[derive(Clone, Copy, Debug)]
pub enum PopupTask {
    InterestGained {
        invoker: u64,
        target: u64,
    },
    InterestLost {
        invoker: u64,
        target: u64,
    },
    Toggle {
        node: u64,
        old_open: bool,
        new_open: bool,
        source: Option<u64>,
        dialog: bool,
    },
    DialogClose {
        node: u64,
    },
    /// HTMLDetailsElement::DispatchPendingEvent (html_details_element.cc:58-70).
    DetailsToggle {
        node: u64,
        by_parser: bool,
    },
    MenuTriangleExpire {
        triangle: MenuTriangleId,
    },
}

// Kept: document-bound FrameScheduler and FrameHost, provided by interaction_default.
pub trait IPopupServices {
    fn Binding(&self) -> &FrameHostBinding;
    fn PostTask(&self, delay_seconds: f64, task: PopupTask) -> PopupTaskId;
    fn CancelTask(&self, task: PopupTaskId);
}

// Kept: Blink EventDispatcher and focus effects for this synchronous turn.
pub trait IPopupFrame {
    fn DispatchPopupEvent(&self, node: u64, event: EventRef);
    fn DispatchCloseWatcherEvent(
        &self,
        watcher: &Rc<NativeCloseWatcher>,
        event: EventRef,
    ) -> DispatchEventResult;
    fn FocusForPopup(&self, node: u64, params: &FocusParams);
    fn ClearFocusedElement(&self);
    fn LastKnownMousePositionInViewport(&self) -> Option<gfx::PointF>;
    fn ConsumeHistoryUserActivation(&self);
}

/// The dispatcher lends the current document, focus owners and frame
/// services for this call. A callback may synchronously enter a new turn.
pub struct PopupContext<'a> {
    pub document: &'a RefCell<dom::DOM>,
    pub host: &'a dyn IPopupFrame,
    pub clock: &'a dyn EventClock,
    pub event_targets: &'a DomEventTargets,
    pub emit_mutation: &'a dyn Fn(&DOMMutation),
    pub interaction_state: &'a RefCell<dom::UserInteractionState>,
    pub history_activation: &'a RefCell<HistoryUserActivationState>,
    pub focus: Option<&'a DocumentFocus>,
    pub navigation: Option<Rc<PageFocusNavigation>>,
    pub services: Option<Rc<dyn IPopupServices>>,
}

impl PopupContext<'_> {
    /// Document::GetAutofocusDelegate uses the same focus owner even when
    /// no popup policy is installed.
    pub fn DocumentAutofocusDelegate(&self) -> Option<u64> {
        let root = self.document.borrow().GetDocument().RootHandle().Id();
        let tree = self.focus?.FocusDelegates(self.navigation.as_deref());
        focus_delegate::GetAutofocusDelegate(&tree, root)
    }
    pub fn IsDocumentActive(&self) -> bool {
        self.Read(|d| d.IsActive())
    }
    pub fn Toggle(
        &self,
        node: u64,
        kind: &str,
        old_open: bool,
        new_open: bool,
        source: Option<u64>,
        cancelable: bool,
    ) -> bool {
        let source = source.and_then(|source| self.event_targets.ResolveTarget(source));
        let references = foundation::RuntimeEnabledFeatures::ShadowRootReferenceTargetEnabled();
        let mut event = ToggleEvent::WithInitializer(
            kind,
            &EventInit {
                cancelable,
                composed: source.is_some() && references,
                ..Default::default()
            },
            if old_open { "open" } else { "closed" },
            if new_open { "open" } else { "closed" },
            source,
            references,
            self.clock,
        );
        event.BaseEventMut().SetTrusted(true);
        let event = EventRef::new(event);
        self.host.DispatchPopupEvent(node, event.clone());
        let allowed = !event.borrow().BaseEvent().defaultPrevented();
        allowed
    }
    pub fn Focus(&self, node: u64, prevent_scroll: bool) {
        self.FocusWithSelection(
            node,
            interaction_focus::core::dom::element::SelectionBehaviorOnFocus::kRestore,
            prevent_scroll,
        );
    }
    pub fn FocusWithSelection(
        &self,
        node: u64,
        selection_behavior: interaction_focus::core::dom::element::SelectionBehaviorOnFocus,
        prevent_scroll: bool,
    ) {
        use interaction_focus::{
            core::dom::focus_params::FocusParams, public::mojom::input::focus_type::FocusType,
        };
        let mut params = FocusParams::default();
        params.r#type = FocusType::kScript;
        params.selection_behavior = selection_behavior;
        if prevent_scroll {
            let options = dom_values::FocusOptions {
                prevent_scroll: true,
                ..Default::default()
            };
            params.options = Rc::new(options);
        }
        // Element::Focus(params) on the Document's focus owner, with this
        // turn's dispatcher as the focus event dispatch.
        self.host.FocusForPopup(node, &params);
    }
    pub fn Read<T>(&self, read: impl FnOnce(&dom::Document) -> T) -> T {
        let owner = self.document.borrow();
        read(owner.GetDocument())
    }
    /// The Document's focus-delegate reads (the Document-backed
    /// FocusDelegateTree with the frame's FocusController).
    pub fn FocusDelegates(&self) -> Option<DocumentFocusDelegates<'_>> {
        Some(
            self.focus
                .as_ref()?
                .FocusDelegates(self.navigation.as_deref()),
        )
    }
    pub fn Apply(&self, mutation: dom::PopupMutation) {
        mutation.Emit(self.document);
    }
    /// Internal timers, watcher groups and pending event records only.
    /// Document and top-layer changes go through Apply.
    pub fn UpdateState<T>(&self, write: impl FnOnce(&mut dom::popup_state::PopupLifecycleState) -> T) -> T {
        let mut owner = self.document.borrow_mut();
        write(owner.GetDocumentMut().PopupLifecycleStateMut())
    }
    pub fn Services(&self) -> Result<&dyn IPopupServices, PointerDomError> {
        self.services
            .as_deref()
            .ok_or(PointerDomError::MissingLifecycleService)
    }
    /// Document::UpdateStyleAndLayoutForNode (html_dialog_element.cc:272-291,
    /// element.cc GetBoundingClientRect / AbsoluteQuads), then one read of
    /// this Document's frame view. The Document must still be its frame's
    /// active one.
    pub fn ReadLayoutForNode<T>(
        &self,
        node: u64,
        read: impl FnOnce(&FrameView<'_>) -> Result<T, PointerDomError>,
    ) -> Result<T, PointerDomError> {
        let detached = || PointerDomError::Lifecycle("popup Document is detached".into());
        let handle = self.Services()?.Binding();
        let document = self.Read(|d| d.IsActive().then(|| d.RootHandle()));
        let document = document.ok_or_else(detached)?;
        handle
            .host
            .UpdateLifecycle(handle.frame, LifecycleTarget::StyleAndLayoutForNode(node))
            .map_err(|_| detached())?;
        (*handle.host)
            .ReadFrameView(handle.frame, |view| {
                if view.dom.GetDocument().RootHandle() != document {
                    return Err(detached());
                }
                read(view)
            })
            .map_err(|_| detached())?
    }
    pub fn Id(&self, node: &EventTargetRef) -> Option<u64> {
        interaction_event_dispatch::core::dom::events::node_event_targets::HostTargetId(node)
    }
    pub fn UpdateStyleAndLayoutTreeForElement(&self, node: u64) {
        let Some(focus) = &self.focus else {
            return;
        };
        focus.lifecycle.UpdateStyleAndLayoutTreeForElement(node);
    }
    // Document::FinalizeAutofocus() of an active Document (the topmost
    // autofocus candidates are done once a dialog or popover focuses).
    pub fn FinalizeAutofocusIfActive(&self) {
        self.Apply(dom::PopupMutation::FinalizeAutofocus);
    }
    pub fn Connected(&self, node: u64) -> bool {
        self.Read(|d| {
            d.FindNodeById(node)
                .is_some_and(|node| d.IsConnectedToDocument(node))
        })
    }
    pub fn FocusedElement(&self) -> Option<u64> {
        self.interaction_state
            .borrow()
            .focused_element
            .map(dom::Element::Id)
    }
    pub fn FlatTreeParent(&self, node: u64) -> Option<u64> {
        self.Read(|d| {
            d.FindNodeById(node)
                .and_then(|node| d.FlatTreeParent(node))
                .map(|node| d.Node(node).Id())
        })
    }
    pub fn PopoverOpen(&self, node: u64) -> bool {
        self.Read(|d| d.FindNodeById(node).is_some_and(|node| d.PopoverOpen(node)))
    }
    pub fn RemoveImmediately(&self, node: u64) {
        self.Apply(dom::PopupMutation::RemoveFromTopLayer(node));
    }
    pub fn InvalidateNodeStyle(&self, node: u64) {
        self.Apply(dom::PopupMutation::InvalidateStyle(node))
    }
    pub fn ParentElementOrLocalOwner(&self, node: u64) -> Option<u64> {
        self.Read(|d| {
            let mut parent = d.FindNodeById(node).and_then(|node| d.FlatTreeParent(node));
            while let Some(node) = parent {
                if d.Node(node).Type() == dom::DOMNodeType::kElement {
                    return Some(d.Node(node).Id());
                }
                parent = d.FlatTreeParent(node);
            }
            None
        })
    }
}
