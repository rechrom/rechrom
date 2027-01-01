//! TextFieldInputType's SpinButtonOwner and event projection.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! Source: core/html/forms/text_field_input_type.cc:816-861.
use crate::default_actions_unit::{DefaultEvent, InputTypeContext};
use interaction_event_dispatch::core::dom::events::event::EventRef;
use interaction_event_dispatch::core::dom::events::event_dispatch_result::DispatchEventResult;
use interaction_event_dispatch::core::events::input_event::{
    EventIsComposing, InputEvent, InputType as InputEventType,
};
use spin_button::{ISpinButtonOwner, SpinButtonInput, SpinButtonMouse};
use std::rc::Rc;

impl InputTypeContext<'_> {
    pub fn SpinInput(&self) -> SpinButtonInput<'_> {
        SpinButtonInput {
            document: &self.document,
            state: &self.default_action_state.spin_buttons,
            numbers: &self.default_action_state.numbers,
            frame: self.host,
            owner: self,
            use_system_repeat_timing: self
                .default_action_state
                .input_preferences
                .use_system_repeat_timing,
        }
    }
    pub(crate) fn HandleSpinMouse(&self, node: u64, event: &DefaultEvent<'_>) {
        let Some(engine) = self.SpinButtonEngine() else {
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
    fn BeginEventQueueScope(&self) -> spin_button::EventQueueScope<'_> {
        self.host.BeginEventQueueScope()
    }
    // HTMLInputElement::SetValue (html_input_element.cc:2019-2024) and
    // TextFieldInputType::SetValue (text_field_input_type.cc:173-238).
    fn SetNumberValue(&self, node: u64, value: String, user_edit: bool) {
        let changed = if user_edit {
            let mut owner = self.document.borrow_mut();
            let document = owner.GetDocumentMut();
            document.FindNodeById(node).is_some_and(|index| {
                let changed = value != document.ControlValue(index);
                document.SetValueBeforeFirstUserEditIfNotSet(index);
                changed
            })
        } else {
            false
        };
        let _scope = self.host.BeginEventQueueScope();
        (self.emit_mutation)(&dom::dom_mutation::DOMMutation {
            mutation_type: dom::dom_mutation::DOMMutationType::kSetControlValue,
            target_node_id: node,
            value,
            ..Default::default()
        });
        if changed {
            if self.IsFocused(node) {
                self.DispatchInputEvent(node);
            } else {
                self.DispatchFormControlChangeEvent(node);
            }
        }
    }
    // AXObjectCache::HandleValueChanged through the frame's OutputUnit.
    fn NotifyValueChanged(&self, node: u64) {
        if self.HasExistingAXObjectCache() {
            self.EmitOutput(interaction_output::ChromeEffect::ControlAccessibility {
                document: self.DocumentIdentity(),
                notification:
                    crate::default_actions_unit::select_control::SelectAccessibilityNotification::ControlValueChanged {
                        control: node,
                    },
            });
        }
    }

    // DispatchBeforeInputInsertText (editing_utilities.cc) at
    // EventTargetNodeForDocument (the focused element, else the body, else
    // the document element). A text control's inner editor is not richly
    // editable, so the event carries no target ranges.
    fn BeforeInputInsertText(&self, data: &str) -> bool {
        let focused = self
            .interaction_state
            .borrow()
            .focused_element
            .map(dom::Element::Id);
        let target = focused.or_else(|| {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            document
                .BodyElement()
                .or_else(|| document.DocumentElement())
                .map(|index| document.Node(index).Id())
        });
        let Some(target) = target else {
            return true;
        };
        let data: Rc<[u16]> = data.encode_utf16().collect::<Vec<_>>().into();
        let event = InputEvent::CreateBeforeInputUTF16(
            InputEventType::kInsertText,
            data,
            EventIsComposing::kNotComposing,
            None,
            self.clock.as_ref(),
        );
        self.DispatchEvent(target, EventRef::new(event)) == DispatchEventResult::kNotCanceled
    }

    fn DispatchChange(&self, node: u64) {
        self.DispatchFormControlChangeEvent(node);
    }
}
