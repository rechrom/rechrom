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

use dom::{Element, UserInteractionState};
use interaction_event_dispatch::core::events::ui_event::InputDeviceCapabilitiesRef;

use super::{
    document::DOMOwner,
    element::{
        self, SelectionBehaviorOnFocus, StoreElementFocusedState,
        StoreFocusWithinUpToAncestor,
    },
    element_focusability::{ElementFocusLayout, ElementFocusability},
    focus_params::{FocusParams, FocusTrigger},
};
use crate::core::frame::local_frame_focus::LocalFrameFocus;
use crate::core::page::focus_controller::{FocusDispatchScope, FocusEventDispatch};
use crate::core::page::focus_navigation_owner::FocusNavigationFrameEffect;
use crate::public::mojom::input::focus_type::FocusType;

/// The Editor, FrameSelection and form-control leaves of the Document focus
/// transaction and of LocalFrame's focus notifications. Those owners belong to
/// the EditingUnit and DefaultActionsUnit, above this crate; the facade's
/// FocusUnit implements this for the Document (one implementation per
/// Document, built with its `DocumentFocus`).
// Kept: upward facet (Document focus -> the EditingUnit and DefaultActionsUnit
// owners above this crate, through the facade's FocusUnit).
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

fn ReadElement<R>(
    document: &DOMOwner,
    element: Element,
    read: impl FnOnce(&dom::Document, usize) -> R,
) -> Option<R> {
    let owner = document.borrow();
    let document = owner.GetDocument();
    let index = element.Index(document)?;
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

/// ◆ FocusUnit: the Document's one focus transaction owner, constructed once
/// per Document by `Interaction::BindFocusNavigation` and kept by the frame's
/// `FrameFocus`; the frame's `FrameEventDispatcher`, focus navigation and
/// mouse focus share it.
pub struct DocumentFocus {
    document: DOMOwner,
    state: Rc<RefCell<UserInteractionState>>,
    client: Rc<dyn DocumentFocusClient>,
    pub layout: Rc<dyn ElementFocusLayout>,
    /// The LocalFrame's lifecycle, LayoutObject and embedder leaves of the
    /// transaction (Document::GetFrame, UpdateStyleAndLayout*, the
    /// FocusController and ChromeClient notifications).
    pub lifecycle: Rc<LocalFrameFocus>,
}

impl DocumentFocus {
    pub fn new(
        document: DOMOwner,
        state: Rc<RefCell<UserInteractionState>>,
        client: Rc<dyn DocumentFocusClient>,
        layout: Rc<dyn ElementFocusLayout>,
        lifecycle: Rc<LocalFrameFocus>,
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
    /// The Document's interaction state (its focused element).
    pub fn InteractionState(&self) -> &Rc<RefCell<UserInteractionState>> {
        &self.state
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
    /// The live Element `id` names in this Document, if any (Blink callers
    /// hold an `Element*`, never a dangling or non-element node).
    fn ElementForId(&self, id: u64) -> Option<Element> {
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        document.ElementHandle(document.FindNodeById(id)?)
    }
    /// Element::SetFocused (element.cc) over this Document's state.
    fn SetFocused(&self, element: &Element, focused: bool, focus_type: FocusType) {
        // element.cc:8605-8614: a real focus-state change by mouse clears the
        // Document's had-keyboard-event bit, so :focus-visible
        // (SelectorChecker::MatchesFocusVisiblePseudoClass) stops matching a
        // mouse-focused non-text control after earlier typing.
        if focus_type == FocusType::kMouse {
            let mut owner = self.document.borrow_mut();
            let document = owner.GetDocumentMut();
            if let Some(index) = element.Index(document) {
                if document.IsElementFocused(index) != focused {
                    document.SetHadKeyboardEvent(false);
                }
            }
        }
        // DateTimeFieldElement::SetFocused (date_time_field_element.cc) ->
        // DateTimeEditElement::FieldDidFocus / FieldDidBlur ->
        // MultipleFieldsTemporalInputTypeView::DidFocusOnControl /
        // DidBlurFromControl (multiple_fields_temporal_input_type_view.cc:
        // 181-203): the owner input matches :focus while an element of its
        // shadow subtree is the Document's focused element.
        if let Some(owner) = self.DateTimeFieldOwnerElement(element) {
            let contains_focused = self.ContainsFocusedShadowElement(&owner);
            if focused == contains_focused {
                StoreElementFocusedState(&self.document, &self.state, owner.Id(), focused);
            }
        }
        StoreElementFocusedState(&self.document, &self.state, element.Id(), focused)
    }
    /// The temporal input owning DateTimeFieldElement `element`, if it is one.
    fn DateTimeFieldOwnerElement(&self, element: &Element) -> Option<Element> {
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        let host = document.DateTimeFieldOwner(element.Index(document)?)?;
        document.ElementHandle(host)
    }
    /// MultipleFieldsTemporalInputTypeView::ContainsFocusedShadowElement:
    /// the Document's focused element lies in `owner`'s shadow subtree.
    fn ContainsFocusedShadowElement(&self, owner: &Element) -> bool {
        let Some(focused) = self.FocusedElement() else {
            return false;
        };
        let document_owner = self.document.borrow();
        let document = document_owner.GetDocument();
        let (Some(host), Some(mut node)) = (owner.Index(document), focused.Index(document)) else {
            return false;
        };
        loop {
            let Some(root) = document.ContainingShadowRoot(node) else {
                return false;
            };
            let Some(shadow_host) = document.ShadowHost(root) else {
                return false;
            };
            if shadow_host == host {
                return true;
            }
            node = shadow_host;
        }
    }
    /// TextControlElement::SetFocused(false) → DispatchFormControlChangeEvent
    /// (text_control_element.cc:376-395): losing focus finishes editing, so a
    /// text control whose value differs from its value before the first user
    /// edit fires `change` before blur and focusout.
    fn DispatchFormControlChangeEventOnBlur(
        &self,
        element: &Element,
        scope: &FocusDispatchScope<'_>,
    ) {
        let changed = {
            let mut owner = self.document.borrow_mut();
            let document = owner.GetDocumentMut();
            element
                .Index(document)
                .is_some_and(|index| document.TakeFormControlChangeSinceFirstUserEdit(index))
        };
        if changed {
            if let Some(events) = scope.focus_events {
                events.DispatchFormControlChangeEvent(element.Id());
            }
        }
    }
    fn IsRootEditableElement(&self, element: &Element) -> bool {
        element::IsRootEditableElement(&self.document, element.Id())
    }
    fn Scope<'e>(events: &'e dyn FocusEventDispatch) -> FocusDispatchScope<'e> {
        FocusDispatchScope {
            focus_events: Some(events),
            ..Default::default()
        }
    }
    fn NotifyDisplayLockFocusChanged(&self, element: &Element, focused: bool) {
        let mut owner = self.document.borrow_mut();
        let document = owner.GetDocumentMut();
        if let Some(index) = element.Index(document) {
            document.NotifyDisplayLockFocusChanged(index, focused);
        }
    }
    fn EditContext(
        &self,
        element: &Element,
    ) -> Option<Rc<dyn dom_values::focus::ElementEditContextFocus>> {
        ReadElement(&self.document, *element, |document, index| {
            document.ElementEditContext(index)
        })
        .flatten()
    }
    pub fn ValidationAnchorIsFocusable(&self, id: u64) -> bool {
        self.ElementForId(id)
            .is_some_and(|element| self.IsFocusable(&element))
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
        // Element::Focus rejects ineligible requests before document focus.
        let Some(element) = self
            .ElementForId(id)
            .filter(|element| self.IsFocusable(element))
        else {
            return false;
        };
        // Element::Focus (element.cc:8450-8452,8517-8533). Focus listeners
        // may redirect focus before SetFocusedElement returns.
        let was_focused = self.IsFocusedElementInDocument(id);
        let accepted = if let Some((controller, frame, target)) = self.lifecycle.PageFocusTarget(id) {
            controller.SetFocusedElementWithParamsAndScope(
                Some(target),
                Some(frame),
                params,
                scope,
            )
        } else {
            SetFocusedElementWithScope(self, Some(element), params, scope)
        };
        if accepted && !was_focused && self.IsFocusedElementInDocument(id) {
            self.lifecycle.FrameEffect(FocusNavigationFrameEffect::ShowVirtualKeyboardOnElementFocus);
        }
        accepted
    }
    pub fn SetFocusedElementWithScope(
        &self,
        id: Option<u64>,
        params: &FocusParams,
        scope: &FocusDispatchScope<'_>,
    ) -> bool {
        let element = match id {
            // A node that is no live element of this Document is never
            // focused (SetFocusedElement's "not in this document" return).
            Some(id) => match self.ElementForId(id) {
                Some(element) => Some(element),
                None => return true,
            },
            None => None,
        };
        SetFocusedElementWithScope(self, element, params, scope)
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
        let element = match id {
            Some(id) => match self.ElementForId(id) {
                Some(element) => Some(element),
                None => return true,
            },
            None => None,
        };
        SetFocusedElementWithScope(self, element, &params, &scope)
    }
    /// Element::blur (element.cc at 6c1d401f): `if
    /// (AdjustedFocusedElementInTreeScope() == this)` the focused element is
    /// cleared. AdjustedFocusedElementInTreeScope is
    /// GetTreeScope().AdjustedFocusedElement(): the Document's focused
    /// element retargeted to this element's TreeScope, so a shadow host
    /// whose shadow tree holds the focus blurs it.
    pub fn Blur(&self, id: u64, events: &dyn FocusEventDispatch) {
        let Some(focused) = self.state.borrow().focused_element else {
            return;
        };
        let adjusted_is_this = {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            document
                .FindNodeById(id)
                .and_then(|scope_element| {
                    document.AdjustedFocusedElementForTreeScope(focused.Id(), scope_element)
                })
                .is_some_and(|adjusted| document.Node(adjusted).Id() == id)
        };
        if adjusted_is_this {
            ClearFocusedElementWithScope(self, &Self::Scope(events));
        }
    }
    /// Document::ClearFocusedElementIfNeeded's test (document.cc:3207-3214):
    /// the focused element is no longer focusable, read with
    /// Element::UpdateBehavior::kNoneForFocusManagement (the current style
    /// and LayoutObject, no lifecycle update: the caller is the end of
    /// LocalFrameView::UpdateStyleAndLayout, local_frame_view.cc:3510-3514).
    /// False while an owner is borrowed up the stack.
    pub fn FocusedElementIsUnfocusableWithoutUpdate(&self) -> bool {
        let Some(focused) = self.state.try_borrow().ok().and_then(|state| state.focused_element)
        else {
            return false;
        };
        let Ok(owner) = self.document.try_borrow() else {
            return false;
        };
        let document = owner.GetDocument();
        let Some(index) = focused.Index(document) else {
            return false;
        };
        !ElementFocusability::new(document, self.layout.as_ref(), Some(focused)).IsFocusable(index)
    }
    /// Document::ClearFocusedElementTimerFired's test (document.cc:3216-3221):
    /// after UpdateStyleAndLayoutTree, the focused element, when it is not
    /// focusable (Element::IsFocusable with kStyleAndLayout).
    pub fn UnfocusableFocusedElement(&self) -> Option<u64> {
        let focused = self.FocusedElement()?;
        (!self.IsFocusable(&focused)).then(|| focused.Id())
    }
}

// The Document members the transaction below reads and writes
// (document.cc:5896-6157). Element state stays on the canonical DOM owner.
impl DocumentFocus {
    fn StopClearFocusedElementTimer(&self) {
        self.lifecycle.StopClearFocusedElementTimer()
    }
    fn FocusedElement(&self) -> Option<Element> {
        self.state
            .borrow()
            .focused_element
            .filter(|focused| focused.Index(self.document.borrow().GetDocument()).is_some())
    }
    fn BelongsToDocument(&self, element: &Element) -> bool {
        ReadElement(&self.document, *element, |document, index| {
            document.NodeDocumentHandle(index) == document.RootHandle()
        })
        .unwrap_or(false)
    }
    fn IsBeingRemoved(&self, element: &Element) -> bool {
        ReadElement(&self.document, *element, |document, index| {
            document.IsBeingRemoved(index)
        })
        .unwrap_or(false)
    }
    fn StoreFocusedElement(
        &self,
        element: Option<Element>,
        params: Option<&FocusParams>,
    ) {
        {
            let mut state = self.state.borrow_mut();
            let next = element;
            // The same-element fast path changes only Document.focus_options_.
            if state.focused_element != next {
                state.focused_element = next;
                state.focus_visible_element = element
                    .filter(|_| {
                        params.is_some_and(|params| {
                            matches!(params.r#type, FocusType::kForward | FocusType::kBackward)
                        })
                    });
            }
        }
        self.document
            .borrow_mut()
            .GetDocumentMut()
            .SetFocusOptions(params.map(|params| params.options.clone()));
    }
    fn CommonAncestor(
        &self,
        old: &Element,
        new: &Element,
    ) -> Option<Element> {
        ReadElement(&self.document, *old, |document, old_index| {
            if !document.IsConnectedToDocument(old_index) {
                return None;
            }
            let new_index = new.Index(document)?;
            document
                .UserActionElementCommonAncestor(old_index, new_index)
                .and_then(|index| document.ElementHandle(index))
        })
        .flatten()
    }
    // Element's flags and ancestor relation stay on the canonical DOM owner.
    fn SetFocusWithin(
        &self,
        element: &Element,
        focused: bool,
        ancestor: Option<&Element>,
        search_snap_container: bool,
    ) {
        let snap_update = StoreFocusWithinUpToAncestor(
            &self.document,
            element.Id(),
            focused,
            ancestor.map(|ancestor| ancestor.Id()),
            search_snap_container,
        );
        if search_snap_container {
            self.lifecycle.UpdateFocusDataForSnapAreas(snap_update);
        }
    }
    fn ElementLostFocus(&self, element: &Element) {
        self.NotifyDisplayLockFocusChanged(element, false);
        self.client.FinishComposition(element.Id());
    }
    fn ElementGainedFocus(&self, element: &Element) {
        self.NotifyDisplayLockFocusChanged(element, true);
    }
    fn UpdateFocusgroupLastFocused(&self, element: &Element) {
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
        if let Some(index) = element.Index(document) {
            document.UpdateFocusgroupLastFocused(index, is_focusable);
        }
    }
    fn IsPageFocused(&self) -> bool {
        self.lifecycle.IsPageFocused()
    }
    fn DispatchFocusEvent(
        &self,
        element: &Element,
        kind: &'static str,
        related: Option<&Element>,
        params: &FocusParams,
        scope: &FocusDispatchScope<'_>,
    ) {
        // HTMLSelectElement::DispatchBlurEvent, cc:1159, resets the
        // element's retained TypeAhead before author blur listeners run.
        if kind == "blur" {
            self.client.ResetSelectTypeAheadForBlur(element.Id());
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
            element.Id(),
            kind,
            related.map(|element| element.Id()),
            params.r#type,
        );
    }
    fn BlurEditContext(&self, element: &Element) {
        // Clone the actual EditContext owner before invoking it: Blur can
        // synchronously dispatch composition events and reenter this Document.
        if let Some(context) = self.EditContext(element) {
            context.Blur();
        }
    }
    fn FocusEditContext(&self, element: &Element) {
        if let Some(context) = self.EditContext(element) {
            context.Focus();
        }
    }
    fn UpdateStyleAndLayoutTreeForElement(&self, element: &Element) {
        self.lifecycle.UpdateStyleAndLayoutTreeForElement(element.Id())
    }
    pub fn IsFocusable(&self, element: &Element) -> bool {
        self.lifecycle.UpdateStyleAndLayoutForNode(element.Id());
        ReadElement(&self.document, *element, |document, index| {
            ElementFocusability::new(
                document,
                self.layout.as_ref(),
                self.state.borrow().focused_element,
            )
            .IsFocusable(index)
        })
        .unwrap_or(false)
    }
    fn AcceptsEditingFocus(&self, element: &Element) -> bool {
        // document.cc:742-746 checks only the actual frame and editable root;
        // this is not an embedder veto or a second editing-focus policy.
        self.lifecycle.HasFrame()
            && ReadElement(&self.document, *element, |document, _| {
                dom_values::editable::RootEditableElement(
                    &dom::persistent_document::DOMEditableFacts(document),
                    element.Id(),
                    dom_values::editable::EditableFeatures::default(),
                )
                .is_some()
            })
            .unwrap_or(false)
    }
    // Source: document.cc:6017-6030,6232-6247. This callback is deliberately
    // after StoreFocusedElement and before Element::SetFocused: temporary
    // clears and same-element early returns must not discard the live Range.
    fn DidStoreFocusedElement(&self, element: &Element, params: &FocusParams) {
        SetSequentialFocusNavigationStartingPoint(&self.document, Some(element.Id()));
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
    fn UpdateSelectionOnFocus(&self, element: &Element, params: &FocusParams) {
        self.document
            .borrow_mut()
            .GetDocumentMut()
            .SetShouldUpdateSelectionAfterLayout(false);
        self.lifecycle.UpdateStyleAndLayoutForNode(element.Id());
        self.client.UpdateSelectionOnFocus(element.Id(), params);
    }
    fn NotifyFocusedElementChanged(
        &self,
        old: Option<&Element>,
        new: Option<&Element>,
        params: &FocusParams,
    ) {
        self.lifecycle.NotifyFocusedElementChanged(
            old.map(|element| element.Id()),
            new.map(|element| element.Id()),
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

fn Same(a: Option<&Element>, b: Option<&Element>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a == b,
        (None, None) => true,
        _ => false,
    }
}
fn Finish(owner: &DocumentFocus) {
    owner.UpdateStyleAndLayoutTree();
    owner.SelectionDidChangeFocus();
}
fn ClearAncestor(owner: &DocumentFocus, ancestor: Option<&Element>) {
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
    mut new: Option<Element>,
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
        owner.SetFocused(old, false, params.r#type);
        owner.DispatchFormControlChangeEventOnBlur(old, scope);
        // A field's blur clears its owner input's focus state
        // (DidBlurFromControl -> HTMLInputElement::SetFocused(false)), which
        // finishes the input's editing as TextControlElement::SetFocused does.
        if let Some(host) = owner.DateTimeFieldOwnerElement(old) {
            owner.DispatchFormControlChangeEventOnBlur(&host, scope);
        }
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
        if owner.IsRootEditableElement(new) && !owner.AcceptsEditingFocus(new) {
            Finish(owner);
            return false;
        }
        owner.StoreFocusedElement(Some(*new), Some(params));
        owner.DidStoreFocusedElement(new, params);
        owner.SetFocused(new, true, params.r#type);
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
