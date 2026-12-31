//! TextFieldInputType's SpinButtonOwner and event projection.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! Source: core/html/forms/text_field_input_type.cc:816-861.
use crate::core::html::forms::{
    html_input_element::HTMLInputElement, number_input_type::NumberInputType,
};
use crate::default_actions_unit::{DefaultEvent, InputTypeContext};
use spin_button::{ISpinButtonOwner, SpinButtonInput, SpinButtonMouse};

impl InputTypeContext<'_> {
    pub fn SpinInput(&self) -> SpinButtonInput<'_> {
        SpinButtonInput {
            document: &self.document,
            state: &self.default_action_state.spin_buttons,
            frame: self.host.as_ref(),
            owner: self,
            use_system_repeat_timing: self
                .default_action_state
                .input_preferences
                .get()
                .use_system_repeat_timing,
        }
    }
    pub(crate) fn HandleSpinMouse(&self, node: u64, event: &DefaultEvent<'_>) {
        let Some(engine) = self.host.SpinButtonEngine() else {
            return;
        };
        let kind = if event.IsType("mousedown") {
            SpinButtonMouse::Down
        } else if event.IsType("mouseup") {
            SpinButtonMouse::Up
        } else if event.IsType("mousemove") {
            SpinButtonMouse::Move
        } else {
            return;
        };
        let (button, absolute) = {
            let native = event.Native().borrow();
            let Some(mouse) = native.AsMouseEvent() else {
                return;
            };
            (mouse.button(), *mouse.AbsoluteLocation())
        };
        if engine.HandleMouse(&self.SpinInput(), node, kind, button, absolute) {
            event.SetDefaultHandled();
        }
    }
}
impl ISpinButtonOwner for InputTypeContext<'_> {
    fn IsFocused(&self, node: u64) -> bool {
        self.interaction_state
            .borrow()
            .focused_element
            .map(dom::Element::Id)
            == Some(node)
    }
    fn FocusAndSelect(&self, node: u64) {
        use interaction_focus::core::dom::focus_params::{FocusParams, FocusTrigger};
        self.host
            .FocusWithParams(node, &FocusParams::WithTrigger(FocusTrigger::kUserGesture));
        self.host
            .SetTextControlSelectionRange(node, 0, i32::MAX as usize);
    }
    fn Step(&self, node: u64, direction: i32) {
        // The element owns its dispatch context across synchronous beforeinput.
        NumberInputType::new(HTMLInputElement::new(self.clone(), node))
            .StepUpFromLayoutObject(direction);
    }
    fn DispatchChange(&self, node: u64) {
        self.DispatchFormControlChangeEvent(node);
    }
}
