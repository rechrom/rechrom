//! FrameSelection and Document focus notify each other through one
//! Document-scoped binding. Navigation keeps a weak link to the client.
use crate::{FocusEngines, SelectionFocusKind, SelectionFocusTarget, TextControlSelectionContext};
use interaction_editing_core::core::editing::editing_owners::{self, InteractionDocument};
use interaction_editing_core::core::editing::local_frame_selection::PageFrameSelection;
use interaction_focus::core::{
    dom::{element::SelectionBehaviorOnFocus, focus_params::FocusParams},
    page::{
        focus_controller::{FocusDispatchScope, FocusEventDispatch},
        focus_navigation_owner::PageFocusNavigationActions,
    },
};
use interaction_focus::ISelectionFocus;
use std::rc::{Rc, Weak};

impl ISelectionFocus for SelectionFocusActions {
    fn DidAttachFocusedDocument(&self) {
        self.selection.DidAttachDocumentInFrame(true);
    }
    fn UpdateSelectionOnFocus(&self, element: u64, params: &FocusParams) {
        if params.selection_behavior == SelectionBehaviorOnFocus::kNone {
            return;
        }
        let Some(engines) = self.engines.upgrade() else {
            return;
        };
        let kind = if editing_owners::IsTextControl(self.actions.DOMOwner(), element) {
            // HTMLInputElement / HTMLTextAreaElement::UpdateSelectionOnFocus
            // (html_input_element.cc:358-387, html_text_area_element.cc:
            // 400-415): kReset selects a text field's whole value, otherwise
            // the cached range is restored through SetSelectionRange, whose
            // FrameSelection::SetSelection schedules selectionchange at the
            // control when the frame's selection moved.
            let Some(client) = self.selection.Host().Client() else {
                return;
            };
            engines.controls.UpdateSelectionOnFocus(
                &TextControlSelectionContext {
                    document: self.selection.DocumentOwner(),
                    id: element,
                    selections: self.selection.Host().Selections(),
                    focused_selection: Some(&self.selection),
                    client: &*client,
                },
                params.selection_behavior == SelectionBehaviorOnFocus::kReset,
            );
            SelectionFocusKind::TextControl
        } else {
            SelectionFocusKind::Element
        };
        engines.focus.UpdateSelectionOnFocus(
            &SelectionFocusTarget {
                actions: &self.actions,
                selection: &self.selection,
                element,
                kind,
            },
            params,
        );
    }
    fn DidChangeFocus(&self) {
        self.selection.DidChangeFocus();
    }
    fn SetFrameIsFocused(&self, focused: bool) {
        self.selection.SetFrameIsFocused(focused);
    }
    fn PageActivationChanged(&self) {
        self.selection.PageActivationChanged();
    }
}

/// FrameSelection::SetFocusedNodeIfNeeded (frame_selection.cc:1283-1313)
/// over the frame's focus navigation actions: the selection's focus
/// transaction owner, bound once per Document to its FrameSelection.
pub(super) struct SelectionFocusActions {
    actions: Rc<PageFocusNavigationActions>,
    selection: Rc<PageFrameSelection>,
    engines: Weak<FocusEngines>,
}

impl SelectionFocusActions {
    pub(super) fn new(
        actions: Rc<PageFocusNavigationActions>,
        selection: Rc<PageFrameSelection>,
        engines: Weak<FocusEngines>,
    ) -> Rc<Self> {
        let owner = Rc::new(Self {
            actions,
            selection,
            engines,
        });
        owner.selection.BindFocusActions(&owner);
        owner
    }

    fn SelectionFocusEvents(&self) -> Rc<dyn FocusEventDispatch> {
        let identity = self
            .actions
            .DOMOwner()
            .borrow()
            .GetDocument()
            .RootHandle()
            .Identity();
        self.selection
            .Host()
            .Client()
            .and_then(|client| client.DocumentEvents(identity))
            .expect("native selection focus has its live Document event owner")
    }
}

impl interaction_editing_core::core::editing::selection_focus::FocusedNodeSelectionSource
    for SelectionFocusActions
{
    fn DocumentOwner(&self) -> &InteractionDocument {
        self.actions.DOMOwner()
    }
    fn VisibleSelectionIsNone(&self) -> bool {
        self.selection
            .CreateVisibleSelection(self.selection.Current())
            .is_none()
    }
    fn FrameIsFocused(&self) -> bool {
        self.selection.FrameIsFocused()
    }
    fn VisibleSelectionRootEditableElement(&self) -> Option<u64> {
        self.selection.VisibleSelectionRootEditableElement()
    }
    fn IsFocusable(&self, target: u64) -> bool {
        self.actions.IsFocusable(target)
    }
    fn IsFrameElement(&self, target: u64) -> bool {
        self.actions
            .Layout()
            .Facts(target)
            .is_some_and(|facts| facts.is_embedded_content)
    }
    fn SetFocusedElement(&self, target: u64) {
        let events = self.SelectionFocusEvents();
        let scope = FocusDispatchScope {
            focus_events: Some(events.as_ref()),
            ..Default::default()
        };
        let focus = self.actions.DocumentFocus();
        if let Some((controller, frame, element)) = focus.lifecycle.PageFocusTarget(target) {
            controller.SetFocusedElementWithScope(Some(element), Some(frame), &scope);
        } else {
            focus.SetFocusedElementWithScope(
                Some(target),
                &FocusParams {
                    selection_behavior: SelectionBehaviorOnFocus::kNone,
                    ..Default::default()
                },
                &scope,
            );
        }
    }
    fn ClearFocusedElement(&self) {
        let events = self.SelectionFocusEvents();
        let scope = FocusDispatchScope {
            focus_events: Some(events.as_ref()),
            ..Default::default()
        };
        self.actions
            .DocumentFocus()
            .ClearFocusedElementWithScope(&scope);
    }
}
