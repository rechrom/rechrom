//! ColorInputType view over the frame's installed picker.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
//! third_party/blink/renderer/core/html/forms/color_input_type.cc.
use super::html_input_element::HTMLInputElement;
use super::input_type::{InputType, Type};
use super::input_type_view::InputTypeView;
use super::keyboard_clickable_input_type_view::KeyboardClickableInputTypeView;
use crate::default_actions_unit::DefaultEvent;
use picker::PickerTarget;

/// ColorInputType's view half for one dispatch over its element.
pub struct ColorInputType<'a> {
    input_type: InputType<'a>,
}

impl<'a> ColorInputType<'a> {
    pub fn new(element: HTMLInputElement<'a>) -> Self {
        Self {
            input_type: InputType::new(Type::kColor, element),
        }
    }
}

impl<'a> InputTypeView<'a> for ColorInputType<'a> {
    fn GetElement(&self) -> &HTMLInputElement<'a> {
        self.input_type.GetElement()
    }
    fn HandleKeydownEvent(&self, event: &DefaultEvent<'_>) {
        KeyboardClickableInputTypeView::HandleActivation(self.GetElement(), event);
    }
    fn HandleKeypressEvent(&self, event: &DefaultEvent<'_>) {
        KeyboardClickableInputTypeView::HandleActivation(self.GetElement(), event);
    }
    fn HandleKeyupEvent(&self, event: &DefaultEvent<'_>) {
        KeyboardClickableInputTypeView::HandleActivation(self.GetElement(), event);
    }
    /// ColorInputType::HandleDOMActivateEvent (color_input_type.cc:248-274).
    fn HandleDOMActivateEvent(&self, event: &DefaultEvent<'_>) {
        let input = self.GetElement();
        if let Some(picker) = input.Context().host.PickerEngine() {
            if picker.HandleDOMActivateEvent(input, PickerTarget::Color(input)) {
                event.SetDefaultHandled();
            }
        }
    }
    fn OpenPopupView(&self) {
        let input = self.GetElement();
        if let Some(picker) = input.Context().host.PickerEngine() {
            picker.OpenPopupView(PickerTarget::Color(input));
        }
    }
}

impl picker::IColorPickerInput for HTMLInputElement<'_> {
    fn NodeId(&self) -> u64 {
        self.NodeId()
    }
    fn Document(&self) -> &std::cell::RefCell<dom::DOM> {
        &self.Context().document
    }
    fn OpenColorChooser(&self, request: picker::ColorChooserRequest) -> bool {
        self.Context().host.OpenColorChooser(request)
    }
    fn BeginEventQueueScope(&self) -> picker::EventQueueScope<'_> {
        self.Context().host.BeginEventQueueScope()
    }
    fn SetControlValue(&self, value: String) {
        (self.Context().emit_mutation)(&dom::dom_mutation::DOMMutation {
            mutation_type: dom::dom_mutation::DOMMutationType::kSetControlValue,
            target_node_id: self.NodeId(),
            value,
            ..Default::default()
        });
    }
    fn DispatchInputEvent(&self) {
        self.Context().DispatchInputEvent(self.NodeId());
    }
}
