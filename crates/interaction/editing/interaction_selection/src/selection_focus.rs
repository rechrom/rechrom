//! FrameSelection and Document focus notify each other through one
//! Document-scoped binding. Navigation keeps a weak link to the client.
use interaction_editing_core::core::editing::editing_owners::{self, InteractionDocument};
use interaction_editing_core::core::editing::local_frame_selection::PageFrameSelection;
use interaction_editing_core::core::editing::{
    frame_selection::{RevealExtentOption, SelectionAlignment},
    set_selection_options::SetSelectionOptions,
};
use interaction_focus::core::{
    dom::{
        element::SelectionBehaviorOnFocus, element_focusability::ElementFocusLayout,
        focus_params::FocusParams,
    },
    page::{
        focus_controller::{FocusDispatchScope, FocusEventDispatch},
        focus_navigation_owner::PageFocusNavigationActions,
    },
};
use interaction_focus::ISelectionFocus;
use layout::values::DOMSelection;
use std::rc::Rc;

impl ISelectionFocus for SelectionFocusActions {
    fn DidAttachFocusedDocument(&self) {
        self.selection.DidAttachDocumentInFrame(true);
    }
    fn UpdateSelectionOnFocus(&self, element: u64, params: &FocusParams) {
        if editing_owners::IsTextControl(self.actions.DOMOwner(), element) {
            // TextControlElement supplies a subclass override. Its retained
            // editing owner remains isolated from Element's generic editable-
            // root and ordinary-element scroll algorithm below.
            if params.selection_behavior == SelectionBehaviorOnFocus::kNone {
                return;
            }
            // HTMLInputElement / HTMLTextAreaElement::UpdateSelectionOnFocus
            // (html_input_element.cc:358-387, html_text_area_element.cc:
            // 400-415): kReset selects a text field's whole value, otherwise
            // the cached range is restored through SetSelectionRange, whose
            // FrameSelection::SetSelection schedules selectionchange at the
            // control when the frame's selection moved.
            let Some(client) = self.selection.Host().Client() else {
                return;
            };
            crate::TextControlElement {
                document: self.selection.DocumentOwner(),
                id: element,
                selections: self.selection.Host().Selections(),
                focused_selection: Some(&self.selection),
                client: &*client,
            }
            .UpdateSelectionOnFocus(params.selection_behavior == SelectionBehaviorOnFocus::kReset);
            if !params.options.prevent_scroll {
                // HTMLInputElement::UpdateSelectionOnFocus (html_input_element.cc:
                // 371-381): a text field first scrolls its bounding box into
                // view (ScrollRectToVisible, the crbug.com/443061 workaround);
                // both it and HTMLTextAreaElement::UpdateSelectionOnFocus
                // (html_text_area_element.cc:411-414) then reveal the
                // selection.
                if !editing_owners::IsTextAreaElement(self.actions.DOMOwner(), element)
                    && self.actions.Layout().HasLayoutObject(element)
                {
                    self.actions
                        .Layout()
                        .ScrollBoundingBoxForFocusIntoView(element);
                }
                if self.actions.Layout().HasFrame() {
                    self.selection.RevealSelection(
                        SelectionAlignment::CenterIfNeeded,
                        RevealExtentOption::kDoNotRevealExtent,
                    );
                }
            }
            return;
        }
        crate::element::UpdateSelectionOnFocus(
            &ElementSelectionOnFocusView {
                client: self,
                element,
            },
            params.selection_behavior,
            &params.options,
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

/// Element::UpdateSelectionOnFocus's FrameSelection and LayoutObject leaves
/// (element.cc:8696-8760) for one element.
struct ElementSelectionOnFocusView<'a> {
    client: &'a SelectionFocusActions,
    element: u64,
}

impl crate::element::ElementSelectionOnFocus for ElementSelectionOnFocusView<'_> {
    type Selection = Option<DOMSelection>;
    fn IsRootEditableElement(&self) -> bool {
        interaction_focus::core::dom::element::IsRootEditableElement(
            self.client.actions.DOMOwner(),
            self.element,
        )
    }
    fn HasFrame(&self) -> bool {
        self.client.actions.Layout().HasFrame()
    }
    fn VisibleSelectionRootEditableElementIsThis(&self) -> bool {
        self.client.selection.VisibleSelectionRootEditableElement() == Some(self.element)
    }
    fn SelectionAtFirstPositionInOrBeforeNode(&self) -> Self::Selection {
        self.client
            .selection
            .SelectionAtFirstPositionInOrBeforeNode(self.element)
    }
    fn RemoveVisibleSelectionInDOMSelectionEnabled(&self) -> bool {
        self.client
            .selection
            .RemoveVisibleSelectionInDOMSelectionEnabled()
    }
    fn CreateVisibleSelection(&self, selection: Self::Selection) -> Self::Selection {
        self.client.selection.CreateVisibleSelection(selection)
    }
    fn SetSelection(&self, selection: Self::Selection, options: SetSelectionOptions) {
        self.client.selection.SetSelection(selection, options)
    }
    fn RevealSelection(&self) {
        self.client.selection.RevealSelection(
            SelectionAlignment::CenterIfNeeded,
            RevealExtentOption::kDoNotRevealExtent,
        )
    }
    fn HasLayoutObject(&self) -> bool {
        self.client.actions.Layout().HasLayoutObject(self.element)
    }
    fn IsLayoutEmbeddedContent(&self) -> bool {
        self.client
            .actions
            .Layout()
            .IsLayoutEmbeddedContent(self.element)
    }
    fn ScrollBoundingBoxForFocusIntoView(&self) {
        self.client
            .actions
            .Layout()
            .ScrollBoundingBoxForFocusIntoView(self.element)
    }
}

/// FrameSelection::SetFocusedNodeIfNeeded (frame_selection.cc:1283-1313)
/// over the frame's focus navigation actions: the selection's focus
/// transaction owner, bound once per Document to its FrameSelection.
pub(super) struct SelectionFocusActions {
    actions: Rc<PageFocusNavigationActions>,
    selection: Rc<PageFrameSelection>,
}

impl SelectionFocusActions {
    pub(super) fn new(
        actions: Rc<PageFocusNavigationActions>,
        selection: Rc<PageFrameSelection>,
    ) -> Rc<Self> {
        let owner = Rc::new(Self {
            actions,
            selection,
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
