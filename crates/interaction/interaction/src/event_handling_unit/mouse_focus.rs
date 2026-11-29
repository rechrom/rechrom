//! Call-scoped Page ports for MouseEventManager::HandleMouseFocus.
//!
//! Chromium source: core/input/mouse_event_manager.cc:541-639. The Element
//! focus queries are the Document's focus owner's (`interaction_focus`
//! element_mouse_focus: IsMouseFocusable, GetFocusableArea, ...) and the
//! selection containment is editing's IsNodeFullyContained, both over the
//! live Document; this binding only resolves EventTargets to their nodes and
//! retains no tree.

use crate::{
    event_dispatch_unit::dom_event::DomEventTargets, event_dispatch_unit::event::EventTargetResolver,
    event_dispatch_unit::dispatcher::MouseFrameGeometryRef,
};
use crate::{
    editing_owners::PageEditingOwners,
    input_type::IsTextField,
    ownership::InteractionDocument,
};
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
    document: InteractionDocument,
    targets: Rc<DomEventTargets>,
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
        document: InteractionDocument,
        targets: Rc<DomEventTargets>,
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
            targets,
            editor,
            selections,
            focus: focus_services,
            navigation,
            focus_dispatch,
            frame,
            focus_document_view,
        }
    }

    fn Id(&self, target: &EventTargetRef) -> Option<u64> {
        self.targets.NodeId(target)
    }

    fn Target(&self, id: u64) -> Option<EventTargetRef> {
        let owner = self.document.borrow();
        self.targets.TargetFromBorrowedDocument(owner.GetDocument(), id)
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
        let Some(id) = self.Id(element) else {
            return false;
        };
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        document.FindNodeById(id).is_some_and(|index| {
            interaction_editing::core::editing::editing_utilities::IsNodeFullyContainedInDOMSelection(
                document, &selection, index,
            )
        })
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

    fn IsTextControl(&self, element: &EventTargetRef) -> bool {
        self.Id(element)
            .is_some_and(|id| IsTextField(&self.document, id))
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
        interaction_focus::core::dom::document_focus::SetSequentialFocusNavigationStartingPoint(&self.document, id);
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
