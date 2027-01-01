//! Blink core/editing/frame_selection.cc:1206-1248,1444-1470 and
//! core/dom/element.cc:8696-8760. Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! Frame effects live with the Document. A focus target is borrowed once,
//! after the selection parent restores any text control offsets.

#![allow(non_snake_case)]

mod element;
mod frame_selection_focus;

pub use frame_selection_focus::SelectionFocusFrame;
pub use interaction_editing_core::core::editing::{
    frame_selection::SelectionFocusEffects, local_frame_selection::FrameSelectionValue,
};
use interaction_editing_core::core::editing::{
    frame_selection::{RevealExtentOption, SelectionAlignment},
    local_frame_selection::PageFrameSelection,
    set_selection_options::SetSelectionOptions,
};
use interaction_focus::core::{
    dom::{element_focusability::ElementFocusLayout, focus_params::FocusParams},
    page::focus_navigation_owner::PageFocusNavigationActions,
};
use layout::values::DOMSelection;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionFocusKind {
    Element,
    TextControl,
}

pub struct SelectionFocusTarget<'a> {
    pub actions: &'a PageFocusNavigationActions,
    pub selection: &'a PageFrameSelection,
    pub element: u64,
    pub kind: SelectionFocusKind,
}

// Kept: bind long-lived frame effects and handle individual focused elements
// without taking ownership of the selection or its control range writer.
pub trait ISelectionFocusEngine {
    fn BindFrame(
        &self,
        frame: SelectionFocusFrame,
    ) -> Rc<dyn SelectionFocusEffects<FrameSelectionValue>>;
    fn UpdateSelectionOnFocus(&self, target: &SelectionFocusTarget<'_>, params: &FocusParams);
}

pub struct SelectionFocusEngine;

impl ISelectionFocusEngine for SelectionFocusEngine {
    fn BindFrame(
        &self,
        frame: SelectionFocusFrame,
    ) -> Rc<dyn SelectionFocusEffects<FrameSelectionValue>> {
        Rc::new(frame)
    }

    fn UpdateSelectionOnFocus(&self, target: &SelectionFocusTarget<'_>, params: &FocusParams) {
        use element::ElementSelectionOnFocus;
        if target.kind == SelectionFocusKind::Element {
            element::UpdateSelectionOnFocus(target, params.selection_behavior, &params.options);
            return;
        }
        // HTMLInputElement::UpdateSelectionOnFocus (html_input_element.cc:
        // 371-381) first scrolls the field into view (crbug.com/443061).
        // Both kinds of control then reveal the selection
        // (html_text_area_element.cc:411-414).
        if params.options.prevent_scroll {
            return;
        }
        if !interaction_editing_core::core::editing::editing_owners::IsTextAreaElement(
            target.actions.DOMOwner(),
            target.element,
        ) && target.HasLayoutObject()
        {
            target.ScrollBoundingBoxForFocusIntoView();
        }
        if target.HasFrame() {
            target.RevealSelection();
        }
    }
}

impl element::ElementSelectionOnFocus for SelectionFocusTarget<'_> {
    type Selection = Option<DOMSelection>;
    fn IsRootEditableElement(&self) -> bool {
        interaction_focus::core::dom::element::IsRootEditableElement(
            self.actions.DOMOwner(),
            self.element,
        )
    }
    fn HasFrame(&self) -> bool {
        self.actions.Layout().HasFrame()
    }
    fn VisibleSelectionRootEditableElementIsThis(&self) -> bool {
        self.selection.VisibleSelectionRootEditableElement() == Some(self.element)
    }
    fn SelectionAtFirstPositionInOrBeforeNode(&self) -> Self::Selection {
        self.selection
            .SelectionAtFirstPositionInOrBeforeNode(self.element)
    }
    fn RemoveVisibleSelectionInDOMSelectionEnabled(&self) -> bool {
        self.selection.RemoveVisibleSelectionInDOMSelectionEnabled()
    }
    fn CreateVisibleSelection(&self, selection: Self::Selection) -> Self::Selection {
        self.selection.CreateVisibleSelection(selection)
    }
    fn SetSelection(&self, selection: Self::Selection, options: SetSelectionOptions) {
        self.selection.SetSelection(selection, options)
    }
    fn RevealSelection(&self) {
        self.selection.RevealSelection(
            SelectionAlignment::CenterIfNeeded,
            RevealExtentOption::kDoNotRevealExtent,
        )
    }
    fn HasLayoutObject(&self) -> bool {
        self.actions.Layout().HasLayoutObject(self.element)
    }
    fn IsLayoutEmbeddedContent(&self) -> bool {
        self.actions.Layout().IsLayoutEmbeddedContent(self.element)
    }
    fn ScrollBoundingBoxForFocusIntoView(&self) {
        self.actions
            .Layout()
            .ScrollBoundingBoxForFocusIntoView(self.element)
    }
}
