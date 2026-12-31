//! FrameCaret receives live inputs only for the duration of this update.
use crate::frame::Interaction;
use crate::ownership::InteractionDocument;

impl interaction_editing::ICaretFrame for Interaction<'_> {
    fn FocusedElement(&self) -> Option<dom::Element> {
        self.units.state.borrow().focused_element
    }
    fn DragCaretSelection(&self) -> Option<layout::values::DOMSelection> {
        Interaction::DragCaretSelection(self)
    }
    fn HasTextInputState(&self, document: &InteractionDocument) -> bool {
        Interaction::HasTextInputState(self, document)
    }
}

impl crate::engine::InteractionEngine {
    /// Whether `frame`'s FrameCaret appearance inputs changed since its last
    /// `UpdateAppearance` (the blink timer fired, or the selection, focused
    /// element or drag caret moved): a deferred task turn then runs the
    /// update outside a BeginFrame.
    pub fn NeedsAppearanceUpdate(&self, frame: crate::InteractionFrameId) -> bool {
        self.Frame(&frame).is_some_and(|interaction| {
            self.components
                .editing
                .as_ref()
                .is_some_and(|editing| editing.NeedsAppearanceUpdate(&interaction))
        })
    }
}
