//! Call-scoped Page ports for MouseEventManager::HandleMouseFocus.
//!
//! Chromium source: core/input/mouse_event_manager.cc:541-639. The Element
//! focus queries are the Document's focus owner's (`interaction_focus`
//! element_mouse_focus: IsMouseFocusable, GetFocusableArea, ...) and the
//! selection containment is editing's IsNodeFullyContained, both over the
//! live Document; this binding only names each EventTarget's Node in the
//! frame's Document (Blink's Node is its own EventTarget) and retains no
//! tree.

use crate::{
    event_dispatch_unit::dom_event::DomEventTargets,
    event_dispatch_unit::dispatcher::MouseFrameGeometryRef,
};
use crate::editing_owners::PageEditingOwners;
use interaction_focus::core::{
    dom::{document_focus::DocumentFocus, element::SelectionBehaviorOnFocus, focus_params::FocusTrigger},
    page::focus_navigation_owner::PageFocusNavigation,
};
use interaction_event_dispatch::core::{
    dom::events::event::EventTargetRef, events::ui_event::InputDeviceCapabilitiesRef,
    input::event_handling_util::WebInputEventResult,
};
use layout::editing::SelectionState;
use std::rc::Rc;

use crate::core::input::mouse_event_manager::{
    MouseEventManager, MouseEventManagerState, MouseFocusFeatures, MouseFocusHitTest,
    MouseFocusPagePort, MouseFocusPort, MouseFocusPorts, MouseFocusSelectionPort,
};

pub(crate) struct PageMouseFocus<'a> {
    /// frame_->GetDocument(): the frame's live Document and its Nodes'
    /// EventTargets.
    document: Rc<DomEventTargets>,
    editor: Rc<PageEditingOwners>,
    selections: Rc<SelectionState>,
    /// ◆ FocusUnit: the Document's one focus owner, the frame's
    /// FocusController and this turn's focus event dispatcher.
    focus: Rc<DocumentFocus>,
    navigation: Rc<PageFocusNavigation>,
    focus_dispatch: Rc<dyn interaction_focus::core::page::focus_controller::FocusEventDispatch + 'a>,
    frame: Option<MouseFrameGeometryRef>,
    focus_document_view: Rc<dyn Fn() + 'a>,
}

impl<'a> PageMouseFocus<'a> {
    pub(crate) fn new(
        document: Rc<DomEventTargets>,
        editor: Rc<PageEditingOwners>,
        selections: Rc<SelectionState>,
        frame: Option<MouseFrameGeometryRef>,
        focus_services: Rc<DocumentFocus>,
        navigation: Rc<PageFocusNavigation>,
        focus_document_view: Rc<dyn Fn() + 'a>,
        focus_dispatch: Rc<
            dyn interaction_focus::core::page::focus_controller::FocusEventDispatch + 'a,
        >,
    ) -> Self {
        Self {
            document,
            editor,
            selections,
            focus: focus_services,
            navigation,
            focus_dispatch,
            frame,
            focus_document_view,
        }
    }

    /// The Document node id of the Element `target` names.
    fn Id(&self, target: &EventTargetRef) -> Option<u64> {
        self.document.TargetNodeId(target)
    }

    /// The EventTarget of the Document's node `id`.
    fn Target(&self, id: u64) -> Option<EventTargetRef> {
        self.document.ResolveTarget(id)
    }
}

impl MouseFocusPagePort for PageMouseFocus<'_> {
    fn HasPage(&self) -> bool {
        self.frame.is_some()
    }
}

impl MouseFocusSelectionPort for PageMouseFocus<'_> {
    fn IsRange(&self) -> bool {
        self.editor.DocumentSelectionIsRange()
    }
    fn Clear(&self) {
        self.selections.Clear()
    }
}

impl MouseFocusFeatures for PageMouseFocus<'_> {
    fn PseudoElementsFocusableEnabled(&self) -> bool {
        foundation::RuntimeEnabledFeatures::PseudoElementsFocusableEnabled()
    }
}

impl MouseFocusPort for PageMouseFocus<'_> {
    fn IsMouseFocusable(&self, element: &EventTargetRef) -> bool {
        self.Id(element).is_some_and(|id| self.focus.IsMouseFocusable(id))
    }

    fn IsFocusedElementInDocument(&self, element: &EventTargetRef) -> bool {
        self.Id(element)
            .is_some_and(|id| self.focus.IsFocusedElementInDocument(id))
    }

    fn IsShadowHostWithDelegatesFocus(&self, element: &EventTargetRef) -> bool {
        self.Id(element)
            .is_some_and(|id| self.focus.IsShadowHostWithDelegatesFocus(id))
    }

    fn FlatTreeParentElement(&self, element: &EventTargetRef) -> Option<EventTargetRef> {
        let parent = self.focus.FlatTreeParentElement(self.Id(element)?)?;
        self.Target(parent)
    }

    fn IsScrollControlPseudoElement(&self, element: &EventTargetRef) -> bool {
        self.Id(element)
            .is_some_and(|id| self.focus.IsScrollControlPseudoElement(id))
    }

    fn IsNodeFullyContainedInSelection(&self, element: &EventTargetRef) -> bool {
        let Some(selection) = self.selections.DOMSelection() else {
            return false;
        };
        self.document
            .ReadNode(element, |document, index| {
                interaction_editing::core::editing::editing_utilities::IsNodeFullyContainedInDOMSelection(
                    document, &selection, index,
                )
            })
            .unwrap_or(false)
    }

    fn IsDescendantOfFocusedElement(&self, element: &EventTargetRef) -> bool {
        self.Id(element)
            .is_some_and(|id| self.focus.IsDescendantOfFocusedElement(id))
    }

    fn GetFocusableArea(&self, element: &EventTargetRef) -> Option<EventTargetRef> {
        let area = self.focus.GetFocusableArea(self.Id(element)?, &self.navigation)?;
        self.Target(area)
    }

    fn FocusDelegatedTargetWithMouseAndResetSelection(&self, element: &EventTargetRef) {
        if let Some(id) = self.Id(element) {
            self.focus.SetFocusedElementWithMouse(
                Some(id),
                SelectionBehaviorOnFocus::kReset,
                None,
                FocusTrigger::kUserGesture,
                self.focus_dispatch.as_ref(),
            );
        }
    }

    // Source: mouse_event_manager.cc:541-639: IsTextControl(element), read
    // on the Element's live node (a textarea or a text-field input).
    fn IsTextControl(&self, element: &EventTargetRef) -> bool {
        self.document
            .ReadNode(element, |document, index| {
                document.Node(index).IsHTMLElement("textarea")
                    || document
                        .InputType(index)
                        .is_some_and(dom::persistent_document::DOMInputType::IsTextFieldInputType)
            })
            .unwrap_or(false)
    }

    fn SetFocusedElementWithMouse(
        &self,
        element: Option<&EventTargetRef>,
        source_capabilities: Option<&InputDeviceCapabilitiesRef>,
    ) -> bool {
        self.focus.SetFocusedElementWithMouse(
            element.and_then(|element| self.Id(element)),
            SelectionBehaviorOnFocus::kNone,
            source_capabilities.cloned(),
            FocusTrigger::kScript,
            self.focus_dispatch.as_ref(),
        )
    }

    fn FocusDocumentView(&self) {
        (self.focus_document_view)();
    }

    // Source: mouse_event_manager.cc:724-727; document.cc:6232-6247.
    // Keep Chromium's live Range owner on PersistentDocument. The target is
    // resolved again under the mutation borrow because focus listeners may
    // have synchronously detached it before this stage of the transaction.
    fn SetSequentialFocusNavigationStartingPoint(&self, element: Option<&EventTargetRef>) {
        let id = element.and_then(|element| self.Id(element));
        interaction_focus::core::dom::document_focus::SetSequentialFocusNavigationStartingPoint(
            &self.document.DocumentOwner(),
            id,
        );
    }
}

pub(crate) struct PageMouseFocusHit {
    pub over_scrollbar: bool,
    pub frame_view_scrollbar: bool,
}
impl MouseFocusHitTest for PageMouseFocusHit {
    fn HasScrollbar(&self) -> bool {
        self.over_scrollbar
    }
    fn ScrollbarIsFrameViewScrollbar(&self) -> bool {
        self.frame_view_scrollbar
    }
}

impl PageMouseFocus<'_> {
    /// The frame's focus owners MouseEventManager::HandleMouseFocus runs over.
    pub(crate) fn Ports(&self) -> MouseFocusPorts<'_> {
        MouseFocusPorts {
            page: self,
            focus: self,
            selection: self,
            features: self,
        }
    }
}

pub(crate) fn HandleMouseFocus(
    mouse: &Rc<MouseEventManagerState>,
    ports: &PageMouseFocus<'_>,
    hit: &PageMouseFocusHit,
    capabilities: Option<&InputDeviceCapabilitiesRef>,
) -> WebInputEventResult {
    MouseEventManager::WithState(mouse.clone()).HandleMouseFocusWithPorts(
        &ports.Ports(),
        hit,
        capabilities,
    )
}
