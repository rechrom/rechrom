// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/dom/document.cc:5896-6157
// (SetFocusedElement / ClearFocusedElement), 6017-6030,6232-6247
// (SetSequentialFocusNavigationStartingPoint, last focus type),
// element.cc:8696-8760 (UpdateSelectionOnFocus call point),
// html_select_element.cc:1159 (DispatchBlurEvent).
//
// ◆ FocusUnit: the Document's focus transaction owner. Blink keeps
// Document::SetFocusedElement, ClearFocusedElement and focused_element_ on the
// Document itself; Rechrom's DOM arena does not run interaction code, so this
// one owner per Document holds the live DOM owner, its interaction state, the
// Document's resident Layout and lifecycle leaves, and the Editor /
// FrameSelection / control-state leaves (`DocumentFocusClient`, implemented by
// the facade's FocusUnit because those owners live above this crate). The
// document retains focus; the transaction holds no borrow over callbacks.
// Nothing of one input lives here: every entry takes the turn's focus event
// dispatcher as an argument or in its `FocusDispatchScope`.

use std::{cell::RefCell, rc::Rc};

use dom::UserInteractionState;
use interaction_event_dispatch::core::events::ui_event::InputDeviceCapabilitiesRef;

use super::{
    document::DOMOwner,
    element::{
        self, FocusWithinSnapUpdate, SelectionBehaviorOnFocus, StoreElementFocusedState,
        StoreFocusWithinUpToAncestor,
    },
    element_focusability::{ElementFocusLayout, ElementFocusability},
    focus_params::{FocusParams, FocusTrigger},
};
use crate::core::page::focus_controller::{
    FocusController, FocusDispatchScope, FocusElementRef, FocusEventDispatch, FocusFrameRef,
};
use crate::public::mojom::input::focus_type::FocusType;

/// Synchronous Document/LocalFrame effects outside the DOM transaction owner.
/// Implementations enter the existing lifecycle and embedder owners at each
/// source call point. These operations must not be queued until after
/// focus/blur listeners, and none has a successful missing-owner default.
pub trait DocumentFocusLifecycle {
    fn PageFocusTarget(
        &self,
        _node: u64,
    ) -> Option<(Rc<FocusController>, FocusFrameRef, FocusElementRef)> {
        None
    }

    fn StopClearFocusedElementTimer(&self);
    fn HasFrame(&self) -> bool;
    fn IsPageFocused(&self) -> bool;
    fn UpdateStyleAndLayoutTreeForElement(&self, node_id: u64);
    fn UpdateStyleAndLayoutForNode(&self, node_id: u64);
    fn UpdateStyleAndLayoutTree(&self);
    fn IsLayoutEmbeddedContent(&self, node_id: u64) -> bool;
    /// Call the resident Layout scroll owner with partial horizontal scrolling
    /// disabled (NativeScrollSource::ScrollFocusIntoView(true)).
    fn ScrollBoundingBoxForFocusIntoView(&self, node_id: u64);
    fn UpdateFocusDataForSnapAreas(&self, update: FocusWithinSnapUpdate);
    fn NotifyFocusedElementChanged(
        &self,
        old_node_id: Option<u64>,
        new_node_id: Option<u64>,
        focus_type: FocusType,
    );
}

/// The Editor, FrameSelection and form-control leaves of the Document focus
/// transaction and of LocalFrame's focus notifications. Those owners belong to
/// the EditingUnit and DefaultActionsUnit, above this crate; the facade's
/// FocusUnit implements this for the Document (one implementation per
/// Document, built with its `DocumentFocus`).
pub trait DocumentFocusClient {
    /// HTMLSelectElement::DispatchBlurEvent (html_select_element.cc:1159)
    /// resets the element's retained TypeAhead before author blur listeners.
    fn ResetSelectTypeAheadForBlur(&self, element: u64);
    /// Element::BlurEditContext's composition half: the Editor finishes the
    /// element's composition when it loses focus.
    fn FinishComposition(&self, element: u64);
    /// Element::UpdateSelectionOnFocus (element.cc:8696-8760) or the
    /// TextControlElement override, after the Document has cleared
    /// selection-after-layout and updated style and layout for the node.
    fn UpdateSelectionOnFocus(&self, element: u64, params: &FocusParams);
    /// FrameSelection::DidChangeFocus (document.cc:6150).
    fn SelectionDidChangeFocus(&self);
    /// FrameSelection::SetFrameIsFocused (focus_controller.cc FocusHasChanged).
    fn SetSelectionFrameIsFocused(&self, focused: bool);
    /// FrameSelection::PageActivationChanged.
    fn SelectionPageActivationChanged(&self);
}

/// Store Chromium's mutation-aware sequential-focus Range on the canonical
/// Document owner. Callers pass an identity captured before listener reentry;
/// a detached identity is therefore rejected by the live lookup.
pub fn SetSequentialFocusNavigationStartingPoint(document: &DOMOwner, node_id: Option<u64>) {
    let mut owner = document.borrow_mut();
    let document = owner.GetDocumentMut();
    let node = node_id.and_then(|id| document.FindNodeById(id));
    document.SetSequentialFocusNavigationStartingPoint(node);
}

fn ReadNode<R>(
    document: &DOMOwner,
    id: u64,
    read: impl FnOnce(&dom::Document, usize) -> R,
) -> Option<R> {
    let owner = document.borrow();
    let document = owner.GetDocument();
    let index = document.FindNodeById(id)?;
    Some(read(document, index))
}

/// The Document's focus owner lent to one turn together with that turn's
/// focus event dispatcher, for owners that are themselves still rebuilt per
/// dispatch (`InputTypeContext`, C6b). Clones share both; never kept past
/// the turn.
#[derive(Clone)]
pub struct DocumentFocusTurn<'a> {
    pub owner: Rc<DocumentFocus>,
    pub events: Rc<dyn FocusEventDispatch + 'a>,
}

impl DocumentFocusTurn<'_> {
    pub fn ValidationAnchorIsFocusable(&self, id: u64) -> bool {
        self.owner.ValidationAnchorIsFocusable(id)
    }
    pub fn Focus(&self, id: u64, focus_visible: bool) {
        self.owner.Focus(id, focus_visible, self.events.as_ref())
    }
    pub fn FocusWithScriptTrigger(&self, id: u64) {
        self.owner.FocusWithScriptTrigger(id, self.events.as_ref())
    }
    pub fn FocusWithParams(&self, id: u64, params: &FocusParams) -> bool {
        self.owner.FocusWithParams(id, params, self.events.as_ref())
    }
}

/// An identity into the existing document, carrying only its existing state
/// owner. The source transaction never needs a projected element/frame tree.
#[derive(Clone)]
pub struct FocusElementIdentity {
    id: u64,
    document: DOMOwner,
    state: Rc<RefCell<UserInteractionState>>,
}

impl FocusElementIdentity {
    pub fn NodeId(&self) -> u64 {
        self.id
    }
    fn Same(&self, other: &Self) -> bool {
        self.id == other.id && Rc::ptr_eq(&self.state, &other.state)
    }
    fn IsRootEditableElement(&self) -> bool {
        element::IsRootEditableElement(&self.document, self.id)
    }
    fn SetFocused(&self, focused: bool, _: FocusType) {
        StoreElementFocusedState(&self.document, &self.state, self.id, focused)
    }
}

/// ◆ FocusUnit: the Document's one focus transaction owner, constructed once
/// per Document by `Interaction::BindFocusNavigation` and kept by the frame's
/// `FrameFocus`; the frame's `FrameEventDispatcher`, focus navigation and
/// mouse focus share it.
pub struct DocumentFocus {
    document: DOMOwner,
    state: Rc<RefCell<UserInteractionState>>,
    client: Rc<dyn DocumentFocusClient>,
    pub layout: Rc<dyn ElementFocusLayout>,
    pub lifecycle: Rc<dyn DocumentFocusLifecycle>,
}

impl DocumentFocus {
    pub fn new(
        document: DOMOwner,
        state: Rc<RefCell<UserInteractionState>>,
        client: Rc<dyn DocumentFocusClient>,
        layout: Rc<dyn ElementFocusLayout>,
        lifecycle: Rc<dyn DocumentFocusLifecycle>,
    ) -> Rc<Self> {
        Rc::new(Self {
            document,
            state,
            client,
            layout,
            lifecycle,
        })
    }
    pub fn DOMOwner(&self) -> &DOMOwner {
        &self.document
    }
    /// The Editor / FrameSelection / control-state leaves of this Document.
    pub fn Client(&self) -> &Rc<dyn DocumentFocusClient> {
        &self.client
    }
    /// This owner lent to one turn with that turn's focus event dispatcher.
    pub fn ForTurn<'a>(self: &Rc<Self>, events: Rc<dyn FocusEventDispatch + 'a>) -> DocumentFocusTurn<'a> {
        DocumentFocusTurn {
            owner: self.clone(),
            events,
        }
    }
    fn Element(&self, id: u64) -> FocusElementIdentity {
        FocusElementIdentity {
            id,
            document: self.document.clone(),
            state: self.state.clone(),
        }
    }
    fn Scope<'e>(events: &'e dyn FocusEventDispatch) -> FocusDispatchScope<'e> {
        FocusDispatchScope {
            focus_events: Some(events),
            ..Default::default()
        }
    }
    fn NotifyDisplayLockFocusChanged(&self, element: &FocusElementIdentity, focused: bool) {
        let mut owner = self.document.borrow_mut();
        let document = owner.GetDocumentMut();
        if let Some(index) = document.FindNodeById(element.id) {
            document.NotifyDisplayLockFocusChanged(index, focused);
        }
    }
    fn EditContext(
        &self,
        element: &FocusElementIdentity,
    ) -> Option<Rc<dyn foundation::focus::ElementEditContextFocus>> {
        ReadNode(&self.document, element.id, |document, index| {
            document.ElementEditContext(index)
        })
        .flatten()
    }
    pub fn ValidationAnchorIsFocusable(&self, id: u64) -> bool {
        self.IsFocusable(&self.Element(id))
    }
    pub fn Focus(&self, id: u64, focus_visible: bool, events: &dyn FocusEventDispatch) {
        let params = FocusParams {
            r#type: if focus_visible {
                FocusType::kForward
            } else {
                FocusType::kMouse
            },
            ..FocusParams::default()
        };
        self.FocusWithParams(id, &params, events);
    }
    pub fn FocusWithScriptTrigger(&self, id: u64, events: &dyn FocusEventDispatch) {
        self.FocusWithParams(id, &FocusParams::WithTrigger(FocusTrigger::kScript), events);
    }
    pub fn FocusWithParams(
        &self,
        id: u64,
        params: &FocusParams,
        events: &dyn FocusEventDispatch,
    ) -> bool {
        self.FocusWithParamsAndScope(id, params, &Self::Scope(events))
    }
    pub fn FocusWithParamsAndScope(
        &self,
        id: u64,
        params: &FocusParams,
        scope: &FocusDispatchScope<'_>,
    ) -> bool {
        let element = self.Element(id);
        // Element::Focus rejects ineligible requests before document focus.
        if !self.IsFocusable(&element) {
            return false;
        }
        if let Some((controller, frame, target)) = self.lifecycle.PageFocusTarget(id) {
            return controller.SetFocusedElementWithParamsAndScope(
                Some(target),
                Some(frame),
                params,
                scope,
            );
        }
        SetFocusedElementWithScope(self, Some(element), params, scope)
    }
    pub fn SetFocusedElementWithScope(
        &self,
        id: Option<u64>,
        params: &FocusParams,
        scope: &FocusDispatchScope<'_>,
    ) -> bool {
        SetFocusedElementWithScope(self, id.map(|id| self.Element(id)), params, scope)
    }
    pub fn ClearFocusedElementWithScope(&self, scope: &FocusDispatchScope<'_>) {
        ClearFocusedElementWithScope(self, scope)
    }
    // Source: focus_controller.cc:1167-1235; mouse_event_manager.cc:617-638.
    pub fn SetFocusedElementWithMouse(
        &self,
        id: Option<u64>,
        selection_behavior: SelectionBehaviorOnFocus,
        source_capabilities: Option<InputDeviceCapabilitiesRef>,
        focus_trigger: FocusTrigger,
        events: &dyn FocusEventDispatch,
    ) -> bool {
        let params = FocusParams {
            selection_behavior,
            r#type: FocusType::kMouse,
            source_capabilities,
            focus_trigger,
            ..FocusParams::default()
        };
        let scope = Self::Scope(events);
        if let Some(id) = id {
            if let Some((controller, frame, target)) = self.lifecycle.PageFocusTarget(id) {
                return controller.SetFocusedElementWithParamsAndScope(
                    Some(target),
                    Some(frame),
                    &params,
                    &scope,
                );
            }
        }
        SetFocusedElementWithScope(self, id.map(|id| self.Element(id)), &params, &scope)
    }
    pub fn Blur(&self, id: u64, events: &dyn FocusEventDispatch) {
        if self.state.borrow().focused_node_id == Some(id) {
            ClearFocusedElementWithScope(self, &Self::Scope(events));
        }
    }
}

// The Document members the transaction below reads and writes
// (document.cc:5896-6157). Element state stays on the canonical DOM owner.
impl DocumentFocus {
    fn StopClearFocusedElementTimer(&self) {
        self.lifecycle.StopClearFocusedElementTimer()
    }
    fn FocusedElement(&self) -> Option<FocusElementIdentity> {
        self.state
            .borrow()
            .focused_node_id
            .map(|id| self.Element(id))
    }
    fn BelongsToDocument(&self, element: &FocusElementIdentity) -> bool {
        ReadNode(&self.document, element.id, |document, index| {
            document.NodeDocumentHandle(index) == document.RootHandle()
        })
        .unwrap_or(false)
    }
    fn IsBeingRemoved(&self, element: &FocusElementIdentity) -> bool {
        ReadNode(&self.document, element.id, |document, index| {
            document.IsBeingRemoved(index)
        })
        .unwrap_or(false)
    }
    fn StoreFocusedElement(
        &self,
        element: Option<FocusElementIdentity>,
        params: Option<&FocusParams>,
    ) {
        {
            let mut state = self.state.borrow_mut();
            let next = element.as_ref().map(|element| element.id);
            // The same-element fast path changes only Document.focus_options_.
            if state.focused_node_id != next {
                state.focused_node_id = next;
                state.focus_visible_node_id = element
                    .filter(|_| {
                        params.is_some_and(|params| {
                            matches!(params.r#type, FocusType::kForward | FocusType::kBackward)
                        })
                    })
                    .map(|element| element.id);
            }
        }
        self.document
            .borrow_mut()
            .GetDocumentMut()
            .SetFocusOptions(params.map(|params| params.options.clone()));
    }
    fn CommonAncestor(
        &self,
        old: &FocusElementIdentity,
        new: &FocusElementIdentity,
    ) -> Option<FocusElementIdentity> {
        ReadNode(&self.document, old.id, |document, old_index| {
            if !document.IsConnectedToDocument(old_index) {
                return None;
            }
            let new_index = document.FindNodeById(new.id)?;
            document
                .UserActionElementCommonAncestor(old_index, new_index)
                .map(|index| self.Element(document.Node(index).Id()))
        })
        .flatten()
    }
    // Element's flags and ancestor relation stay on the canonical DOM owner.
    fn SetFocusWithin(
        &self,
        element: &FocusElementIdentity,
        focused: bool,
        ancestor: Option<&FocusElementIdentity>,
        search_snap_container: bool,
    ) {
        let snap_update = StoreFocusWithinUpToAncestor(
            &self.document,
            element.id,
            focused,
            ancestor.map(|ancestor| ancestor.id),
            search_snap_container,
        );
        if search_snap_container {
            self.lifecycle.UpdateFocusDataForSnapAreas(snap_update);
        }
    }
    fn ElementLostFocus(&self, element: &FocusElementIdentity) {
        self.NotifyDisplayLockFocusChanged(element, false);
        self.client.FinishComposition(element.id);
    }
    fn ElementGainedFocus(&self, element: &FocusElementIdentity) {
        self.NotifyDisplayLockFocusChanged(element, true);
    }
    fn UpdateFocusgroupLastFocused(&self, element: &FocusElementIdentity) {
        if !self
            .document
            .borrow()
            .GetDocument()
            .FocusgroupFeatures()
            .enabled
        {
            return;
        }
        // GetFocusgroupOwnerOfItem rechecks Element::IsFocusable at this call
        // site, after SetFocused and display-lock notifications may reenter.
        let is_focusable = self.IsFocusable(element);
        let mut owner = self.document.borrow_mut();
        let document = owner.GetDocumentMut();
        if let Some(index) = document.FindNodeById(element.id) {
            document.UpdateFocusgroupLastFocused(index, is_focusable);
        }
    }
    fn IsPageFocused(&self) -> bool {
        self.lifecycle.IsPageFocused()
    }
    fn DispatchFocusEvent(
        &self,
        element: &FocusElementIdentity,
        kind: &'static str,
        related: Option<&FocusElementIdentity>,
        params: &FocusParams,
        scope: &FocusDispatchScope<'_>,
    ) {
        // HTMLSelectElement::DispatchBlurEvent, cc:1159, resets the
        // element's retained TypeAhead before author blur listeners run.
        if kind == "blur" {
            self.client.ResetSelectTypeAheadForBlur(element.id);
        }
        // The turn's FocusEventDispatch, carried by every entry's scope,
        // creates the Blink FocusEvent (Element::DispatchFocusEvent and
        // friends) and dispatches it.
        let events = scope
            .focus_events
            .expect("focus transaction requires the turn's FocusEventDispatch");
        let document = self.document.borrow().GetDocument().RootHandle().Identity();
        events.DispatchElementFocusEventInDocument(
            document,
            element.id,
            kind,
            related.map(|element| element.id),
            params.r#type,
        );
    }
    fn BlurEditContext(&self, element: &FocusElementIdentity) {
        // Clone the actual EditContext owner before invoking it: Blur can
        // synchronously dispatch composition events and reenter this Document.
        if let Some(context) = self.EditContext(element) {
            context.Blur();
        }
    }
    fn FocusEditContext(&self, element: &FocusElementIdentity) {
        if let Some(context) = self.EditContext(element) {
            context.Focus();
        }
    }
    fn UpdateStyleAndLayoutTreeForElement(&self, element: &FocusElementIdentity) {
        self.lifecycle.UpdateStyleAndLayoutTreeForElement(element.id)
    }
    pub fn IsFocusable(&self, element: &FocusElementIdentity) -> bool {
        self.lifecycle.UpdateStyleAndLayoutForNode(element.id);
        ReadNode(&self.document, element.id, |document, index| {
            ElementFocusability::new(
                document,
                self.layout.as_ref(),
                self.state.borrow().focused_node_id,
            )
            .IsFocusable(index)
        })
        .unwrap_or(false)
    }
    fn AcceptsEditingFocus(&self, element: &FocusElementIdentity) -> bool {
        // document.cc:742-746 checks only the actual frame and editable root;
        // this is not an embedder veto or a second editing-focus policy.
        self.lifecycle.HasFrame()
            && ReadNode(&self.document, element.id, |document, _| {
                foundation::editable::RootEditableElement(
                    &dom::persistent_document::DOMEditableFacts(document),
                    element.id,
                    foundation::editable::EditableFeatures::default(),
                )
                .is_some()
            })
            .unwrap_or(false)
    }
    // Source: document.cc:6017-6030,6232-6247. This callback is deliberately
    // after StoreFocusedElement and before Element::SetFocused: temporary
    // clears and same-element early returns must not discard the live Range.
    fn DidStoreFocusedElement(&self, element: &FocusElementIdentity, params: &FocusParams) {
        SetSequentialFocusNavigationStartingPoint(&self.document, Some(element.id));
        let observers = {
            let mut owner = self.document.borrow_mut();
            let document = owner.GetDocumentMut();
            if !matches!(params.r#type, FocusType::kNone | FocusType::kScript) {
                document.SetLastFocusType(params.r#type);
            }
            document.FocusedElementChangeObservers()
        };
        for observer in observers {
            observer.DidChangeFocus();
        }
    }
    /// Clear selection-after-layout, update style/layout for this node, and
    /// invoke its UpdateSelectionOnFocus with the original options/behavior.
    fn UpdateSelectionOnFocus(&self, element: &FocusElementIdentity, params: &FocusParams) {
        self.document
            .borrow_mut()
            .GetDocumentMut()
            .SetShouldUpdateSelectionAfterLayout(false);
        self.lifecycle.UpdateStyleAndLayoutForNode(element.id);
        self.client.UpdateSelectionOnFocus(element.id, params);
    }
    fn NotifyFocusedElementChanged(
        &self,
        old: Option<&FocusElementIdentity>,
        new: Option<&FocusElementIdentity>,
        params: &FocusParams,
    ) {
        self.lifecycle.NotifyFocusedElementChanged(
            old.map(|element| element.id),
            new.map(|element| element.id),
            params.r#type,
        )
    }
    fn UpdateStyleAndLayoutTree(&self) {
        self.lifecycle.UpdateStyleAndLayoutTree()
    }
    fn SelectionDidChangeFocus(&self) {
        self.client.SelectionDidChangeFocus();
    }
}

fn Same(a: Option<&FocusElementIdentity>, b: Option<&FocusElementIdentity>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a.Same(b),
        (None, None) => true,
        _ => false,
    }
}
fn Finish(owner: &DocumentFocus) {
    owner.UpdateStyleAndLayoutTree();
    owner.SelectionDidChangeFocus();
}
fn ClearAncestor(owner: &DocumentFocus, ancestor: Option<&FocusElementIdentity>) {
    if let (Some(ancestor), Some(focused)) = (ancestor, owner.FocusedElement()) {
        let next = owner.CommonAncestor(ancestor, &focused);
        if !Same(Some(ancestor), next.as_ref()) {
            owner.SetFocusWithin(ancestor, false, next.as_ref(), false);
        }
    }
}
// Every entry carries the turn's focus event dispatcher in `scope`; there is
// no unscoped form (the Document's focus owner keeps no dispatcher).
pub fn SetFocusedElementWithScope(
    owner: &DocumentFocus,
    mut new: Option<FocusElementIdentity>,
    params: &FocusParams,
    scope: &FocusDispatchScope<'_>,
) -> bool {
    owner.StopClearFocusedElementTimer();
    if new
        .as_ref()
        .is_some_and(|e| !owner.BelongsToDocument(e) || owner.IsBeingRemoved(e))
    {
        return true;
    }
    let old = owner.FocusedElement();
    if Same(old.as_ref(), new.as_ref()) {
        owner.StoreFocusedElement(new, Some(params));
        return true;
    }
    owner.StoreFocusedElement(None, None);
    let ancestor = old
        .as_ref()
        .zip(new.as_ref())
        .and_then(|(a, b)| owner.CommonAncestor(a, b));
    let mut blocked = false;
    if let Some(old) = &old {
        old.SetFocused(false, params.r#type);
        owner.SetFocusWithin(old, false, ancestor.as_ref(), true);
        owner.ElementLostFocus(old);
        if !params.omit_blur_events && owner.IsPageFocused() {
            owner.DispatchFocusEvent(old, "blur", new.as_ref(), params, scope);
            if owner.FocusedElement().is_some() {
                blocked = true;
                new = None;
                ClearAncestor(owner, ancestor.as_ref());
            }
            owner.DispatchFocusEvent(old, "focusout", new.as_ref(), params, scope);
            owner.DispatchFocusEvent(old, "DOMFocusOut", new.as_ref(), params, scope);
            if owner.FocusedElement().is_some() {
                blocked = true;
                new = None;
                ClearAncestor(owner, ancestor.as_ref());
            }
        }
        owner.BlurEditContext(old);
    }
    if new.as_ref().is_some_and(|e| !owner.BelongsToDocument(e)) {
        return true;
    }
    if let Some(new) = &new {
        owner.UpdateStyleAndLayoutTreeForElement(new);
    }
    if let Some(new) = new.as_ref().filter(|e| owner.IsFocusable(e)) {
        if new.IsRootEditableElement() && !owner.AcceptsEditingFocus(new) {
            Finish(owner);
            return false;
        }
        owner.StoreFocusedElement(Some(new.clone()), Some(params));
        owner.DidStoreFocusedElement(new, params);
        new.SetFocused(true, params.r#type);
        let Some(current) = owner.FocusedElement() else {
            return false;
        };
        owner.SetFocusWithin(&current, true, ancestor.as_ref(), true);
        owner.ElementGainedFocus(&current);
        owner.UpdateFocusgroupLastFocused(&current);
        if !Same(owner.FocusedElement().as_ref(), Some(new)) {
            Finish(owner);
            return false;
        }
        owner.UpdateSelectionOnFocus(new, params);
        if owner.IsPageFocused() {
            for kind in ["focus", "focusin", "DOMFocusIn"] {
                owner.DispatchFocusEvent(new, kind, old.as_ref(), params, scope);
                if !Same(owner.FocusedElement().as_ref(), Some(new)) {
                    Finish(owner);
                    return false;
                }
            }
        }
    }
    if !blocked {
        owner.NotifyFocusedElementChanged(old.as_ref(), owner.FocusedElement().as_ref(), params);
    }
    Finish(owner);
    if let Some(new) = &new {
        owner.FocusEditContext(new);
    }
    !blocked
}
pub fn ClearFocusedElementWithScope(owner: &DocumentFocus, scope: &FocusDispatchScope<'_>) {
    SetFocusedElementWithScope(
        owner,
        None,
        &FocusParams {
            selection_behavior: SelectionBehaviorOnFocus::kNone,
            ..FocusParams::default()
        },
        scope,
    );
}
