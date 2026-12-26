// Copyright (C) 2010 Google Inc. All rights reserved.
// Copyright (C) 2011 Apple Inc. All rights reserved.
// BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/html/forms/number_input_type.cc:59-61,125-129,179-188,227-232
// Source: third_party/blink/renderer/core/html/forms/text_field_input_type.cc:338-385,816-855
// Source: third_party/blink/renderer/core/html/forms/input_type.cc:487-489,1038-1141,1178-1272,1274-1282,1306-1336
// Source: third_party/blink/renderer/core/html/forms/text_field_input_type.cc:136-144,404-411,844-879,938-955 (the SpinButtonOwner half)
// Source: third_party/blink/renderer/core/html/forms/html_input_element.cc:2019-2024 (SetNonAttributeValueByUserEdit)
// Source: third_party/blink/renderer/core/html/forms/text_field_input_type.cc:173-238 (SetValue's event behaviours)
//
// NumberInputType as the input's InputTypeView for one dispatch: the
// TextFieldInputType view plus the spin-button half Blink gives the
// steppable text field (its keyboard stepping, the inner spin button's wheel
// forwarding and the shared StepUpFromLayoutObject / ApplyStep step code).

use super::html_input_element::HTMLInputElement;
use super::input_type::{EventQueueScope, Type};
use super::input_type_view::InputTypeView;
use super::spin_button_element::{EventDispatch, SpinButtonElement};
use super::step_range::{AnyStepHandling, StepDescription, StepRange, StepValueShouldBe};
use super::text_control_element::TextFieldEventBehavior;
use super::text_field_input_type::{SpinButtonKeyDirections, TextFieldInputTypeView};
use crate::core::html::parser::html_parser_idioms::NumberTypeParser;
use crate::default_actions_unit::{DefaultEvent, ReadNode};
use crate::platform::wtf::decimal::Decimal;
use interaction_event_dispatch::core::dom::events::event::EventRef;
use interaction_event_dispatch::core::dom::events::event_dispatch_result::DispatchEventResult;
use interaction_event_dispatch::core::events::input_event::{
    EventIsComposing, InputEvent, InputType as InputEventType,
};
use std::rc::Rc;

// Source: number_input_type.cc:59-61.
const kNumberDefaultStep: i32 = 1;
const kNumberDefaultStepBase: i32 = 0;
const kNumberStepScaleFactor: i32 = 1;

pub struct NumberInputType<'a> {
    text_field: TextFieldInputTypeView<'a>,
}

impl<'a> NumberInputType<'a> {
    pub fn new(element: HTMLInputElement<'a>) -> Self {
        Self {
            text_field: TextFieldInputTypeView::new(Type::kNumber, element),
        }
    }
    fn Element(&self) -> &HTMLInputElement<'a> {
        self.text_field.GetElement()
    }
    fn Numbers(&self) -> &NumberTypeParser {
        &self.Element().Context().default_action_state.numbers
    }
    // NumberInputType::ParseToNumber (number_input_type.cc) with
    // InputType::ParseToNumberOrNaN's NaN default.
    fn ParseToNumberOrNaN(&self, value: &str) -> Decimal {
        self.Numbers().ParseToDecimalForNumberType(value, Decimal::Nan())
    }
    // Source: input_type.cc:1274-1282.
    fn FindStepBase(&self, default_value: Decimal) -> Decimal {
        super::input_type::FindStepBase(
            &self.Element().FastGetAttribute("min"),
            &self.Element().FastGetAttribute("value"),
            default_value,
            self.Numbers(),
        )
    }
    // Source: number_input_type.cc:179-188 over input_type.cc:1306-1336.
    pub fn CreateStepRange(&self, any_step_handling: AnyStepHandling) -> StepRange {
        let step_description = StepDescription::new(
            kNumberDefaultStep,
            kNumberDefaultStepBase,
            kNumberStepScaleFactor,
            StepValueShouldBe::kStepValueShouldBeReal,
        );
        let double_max = self.Numbers().FromDouble(f64::MAX);
        let minimum_default = -double_max;
        let maximum_default = double_max;
        let step_base = self.FindStepBase(Decimal::FromInt(kNumberDefaultStepBase));
        let mut has_min = false;
        let mut has_max = false;
        let mut minimum = self.ParseToNumberOrNaN(&self.Element().FastGetAttribute("min"));
        if minimum.IsFinite() {
            has_min = true;
        } else {
            minimum = minimum_default;
        }
        let mut maximum = self.ParseToNumberOrNaN(&self.Element().FastGetAttribute("max"));
        if maximum.IsFinite() {
            has_max = true;
        } else {
            maximum = maximum_default;
        }
        let step = StepRange::ParseStep(
            any_step_handling,
            step_description,
            &self.Element().FastGetAttribute("step"),
            self.Numbers(),
        );
        // CreateStepRange(..., supports_reversed_range=false).
        StepRange::new(
            step_base,
            minimum,
            maximum,
            has_min,
            has_max,
            false,
            step,
            step_description,
        )
    }

    // NumberInputType::SetValueAsDecimal (number_input_type.cc:125-129) ->
    // HTMLInputElement::SetValue -> TextFieldInputType::SetValue
    // (text_field_input_type.cc:173-238). A user-edit behaviour stores the
    // value through SetNonAttributeValueByUserEdit, which records the value
    // before the first user edit that DispatchFormControlChangeEvent
    // compares against.
    fn SetValueAsDecimal(&self, new_value: Decimal, event_behavior: TextFieldEventBehavior) {
        let element = self.Element();
        let context = element.Context();
        let node = element.NodeId();
        let serialized = self.Numbers().SerializeForNumberType(new_value);
        let value_changed = serialized != element.Value();
        if event_behavior != TextFieldEventBehavior::kDispatchNoEvent {
            let mut owner = context.document.borrow_mut();
            let document = owner.GetDocumentMut();
            if let Some(index) = document.FindNodeById(node) {
                document.SetValueBeforeFirstUserEditIfNotSet(index);
            }
        }
        // HTMLInputElement::SetValue's own EventQueueScope.
        let _scope = self.BeginEventQueueScope();
        (context.emit_mutation)(&dom::dom_mutation::DOMMutation {
            mutation_type: dom::dom_mutation::DOMMutationType::kSetControlValue,
            target_node_id: node,
            value: serialized,
            ..Default::default()
        });
        if !value_changed {
            return;
        }
        match event_behavior {
            // "If the user is still editing this field, dispatch an input
            // event rather than a change event. The change event will be
            // dispatched when editing finishes."
            TextFieldEventBehavior::kDispatchChangeEvent => {
                if element.IsFocused() {
                    context.DispatchInputEvent(node);
                } else {
                    context.DispatchFormControlChangeEvent(node);
                }
            }
            TextFieldEventBehavior::kDispatchInputEvent => context.DispatchInputEvent(node),
            TextFieldEventBehavior::kDispatchInputAndChangeEvent => {
                context.DispatchInputEvent(node);
                context.DispatchFormControlChangeEvent(node);
            }
            TextFieldEventBehavior::kDispatchNoEvent => {}
        }
    }

    fn BeginEventQueueScope(&self) -> EventQueueScope<'_> {
        self.Element().Context().host.BeginEventQueueScope()
    }

    // AXObjectCache::HandleValueChanged through the frame's OutputUnit.
    fn NotifyAccessibilityValueChanged(&self) {
        let context = self.Element().Context();
        if context.HasExistingAXObjectCache() {
            context.EmitOutput(interaction_output::ChromeEffect::ControlAccessibility {
                document: context.DocumentIdentity(),
                notification:
                    crate::default_actions_unit::select_control::SelectAccessibilityNotification::ControlValueChanged {
                        control: self.Element().NodeId(),
                    },
            });
        }
    }

    // DispatchBeforeInputInsertText (editing_utilities.cc) at
    // EventTargetNodeForDocument (the focused element, else the body, else
    // the document element). A text control's inner editor is not richly
    // editable, so the event carries no target ranges.
    fn DispatchBeforeInputInsertText(&self, data: &str) -> DispatchEventResult {
        let context = self.Element().Context();
        let focused = context
            .interaction_state
            .borrow()
            .focused_element
            .map(dom::Element::Id);
        let target = focused.or_else(|| {
            let owner = context.document.borrow();
            let document = owner.GetDocument();
            document
                .BodyElement()
                .or_else(|| document.DocumentElement())
                .map(|index| document.Node(index).Id())
        });
        let Some(target) = target else {
            return DispatchEventResult::kNotCanceled;
        };
        let data: Rc<[u16]> = data.encode_utf16().collect::<Vec<_>>().into();
        let event = InputEvent::CreateBeforeInputUTF16(
            InputEventType::kInsertText,
            data,
            EventIsComposing::kNotComposing,
            None,
            context.clock.as_ref(),
        );
        context.DispatchEvent(target, EventRef::new(event))
    }

    // Source: input_type.cc:1038-1141 (ApplyStep). Exceptions are the
    // stepUp()/stepDown() binding's; StepUpFromLayoutObject ignores them.
    fn ApplyStep(
        &self,
        current: Decimal,
        current_was_invalid: bool,
        count: f64,
        any_step_handling: AnyStepHandling,
        event_behavior: TextFieldEventBehavior,
    ) {
        let step_range = self.CreateStepRange(any_step_handling);
        // 2. No allowed value step: InvalidStateError.
        if !step_range.HasStep() {
            return;
        }
        // 3.
        if step_range.Minimum() > step_range.Maximum() {
            return;
        }
        // 4.
        let aligned_maximum = step_range.StepSnappedMaximum();
        if !aligned_maximum.IsFinite() {
            return;
        }
        let base = step_range.StepBase();
        let step = step_range.Step();
        let _scope = self.BeginEventQueueScope();
        let mut count = count;
        let mut new_value = current;
        let step_is_any = self
            .Element()
            .FastGetAttribute("step")
            .eq_ignore_ascii_case("any");
        if !step_is_any && step_range.StepMismatch(current) {
            debug_assert!(!step.IsZero());
            if count < 0.0 {
                new_value = base + ((new_value - base) / step).Floor() * step;
                count += 1.0;
            } else if count > 0.0 {
                new_value = base + ((new_value - base) / step).Ceil() * step;
                count -= 1.0;
            }
        }
        new_value = new_value + step_range.Step() * self.Numbers().FromDouble(count);
        if !step_is_any {
            new_value = step_range.AlignValueForStep(current, new_value);
        }
        // 8.
        if new_value < step_range.Minimum() {
            let aligned_minimum = base + ((step_range.Minimum() - base) / step).Ceil() * step;
            debug_assert!(aligned_minimum >= step_range.Minimum());
            new_value = aligned_minimum;
        }
        // 9.
        if new_value > step_range.Maximum() {
            new_value = aligned_maximum;
        }
        // 10.
        debug_assert!(!current_was_invalid || current == Decimal::FromInt(0));
        if !current_was_invalid
            && ((count < 0.0 && current < new_value) || (count > 0.0 && current > new_value))
        {
            return;
        }
        // 11-12.
        if event_behavior == TextFieldEventBehavior::kDispatchChangeEvent
            && self.DispatchBeforeInputInsertText(&new_value.ToString())
                != DispatchEventResult::kNotCanceled
        {
            return;
        }
        self.SetValueAsDecimal(new_value, event_behavior);
        self.NotifyAccessibilityValueChanged();
    }

    // Source: input_type.cc:1178-1272 (StepUpFromLayoutObject), shared by
    // the keyboard (HandleKeydownEventForSpinButton), the inner spin
    // button's wheel forwarding and its mouse steps (SpinButtonStepUp /
    // SpinButtonStepDown).
    pub fn StepUpFromLayoutObject(&self, n: i32) {
        debug_assert!(n != 0);
        if n == 0 {
            return;
        }
        let step_range = self.CreateStepRange(AnyStepHandling::kAnyIsDefaultStep);
        if !step_range.HasStep() {
            return;
        }
        let _scope = self.BeginEventQueueScope();
        let step = step_range.Step();
        let zero = Decimal::FromInt(0);
        let sign = if step > zero {
            n
        } else if step < zero {
            -n
        } else {
            0
        };
        let mut current = self.ParseToNumberOrNaN(&self.Element().Value());
        if !current.IsFinite() {
            // InputType::DefaultValueForStepUp (input_type.cc:487-489).
            current = zero;
            let next_diff = step * Decimal::FromInt(n);
            if current < step_range.Minimum() - next_diff {
                current = step_range.Minimum() - next_diff;
            }
            if current > step_range.Maximum() - next_diff {
                current = step_range.Maximum() - next_diff;
            }
            self.SetValueAsDecimal(current, TextFieldEventBehavior::kDispatchNoEvent);
        }
        if (sign > 0 && current < step_range.Minimum())
            || (sign < 0 && current > step_range.Maximum())
        {
            self.SetValueAsDecimal(
                if sign > 0 {
                    step_range.Minimum()
                } else {
                    step_range.Maximum()
                },
                TextFieldEventBehavior::kDispatchChangeEvent,
            );
            return;
        }
        if (sign > 0 && current >= step_range.Maximum())
            || (sign < 0 && current <= step_range.Minimum())
        {
            return;
        }
        self.ApplyStep(
            current,
            false,
            f64::from(n),
            AnyStepHandling::kAnyIsDefaultStep,
            TextFieldEventBehavior::kDispatchChangeEvent,
        );
    }

    // Source: text_field_input_type.cc:816-828. The accessibility event
    // intent (ScopedBlinkAXEventIntent) is not carried.
    pub fn SpinButtonStepDown(&self) {
        self.StepUpFromLayoutObject(-1);
    }
    pub fn SpinButtonStepUp(&self) {
        self.StepUpFromLayoutObject(1);
    }

    // Source: text_field_input_type.cc:844-847. SetSelectionRange(0,
    // std::numeric_limits<int>::max()).
    pub(crate) fn FocusAndSelectSpinButtonOwner(&self) {
        use interaction_focus::core::dom::focus_params::{FocusParams, FocusTrigger};
        let element = self.Element();
        let context = element.Context();
        context.host.FocusWithParams(
            element.NodeId(),
            &FocusParams::WithTrigger(FocusTrigger::kUserGesture),
        );
        context
            .host
            .SetTextControlSelectionRange(element.NodeId(), 0, i32::MAX as usize);
    }
    // Source: text_field_input_type.cc:849-855.
    pub(crate) fn ShouldSpinButtonRespondToMouseEvents(&self) -> bool {
        !self.Element().IsDisabledOrReadOnly()
    }
    pub(crate) fn ShouldSpinButtonRespondToWheelEvents(&self) -> bool {
        self.ShouldSpinButtonRespondToMouseEvents() && self.Element().IsFocused()
    }
    // Source: text_field_input_type.cc:857-861.
    pub(crate) fn SpinButtonDidReleaseMouseCapture(&self, event_dispatch: EventDispatch) {
        if event_dispatch == EventDispatch::kEventDispatchAllowed {
            let element = self.Element();
            element.Context().DispatchFormControlChangeEvent(element.NodeId());
        }
    }

    // Source: text_field_input_type.cc:938-955. The frame check is the
    // host's (a frame not attached yet has no EventHandlerRegistry).
    fn UpdateWheelEventRegistration(&self, is_detaching: bool) {
        let element = self.Element();
        let context = element.Context();
        let node = element.NodeId();
        let should_register = !is_detaching
            && self.GetSpinButtonElement().is_some()
            && context
                .host
                .LayoutBoxLocalPointAndStitchedSize(node, gfx::PointF::new(0.0, 0.0))
                .is_some()
            && self.ShouldSpinButtonRespondToWheelEvents();
        let state = &context.default_action_state;
        let registered = state.HasRegisteredWheelEventHandler(node);
        if should_register && !registered {
            context.host.UpdateBlockingWheelEventHandler(node, true);
            state.SetRegisteredWheelEventHandler(node, true);
        } else if !should_register && registered {
            context.host.UpdateBlockingWheelEventHandler(node, false);
            state.SetRegisteredWheelEventHandler(node, false);
        }
    }

    // Source: text_field_input_type.cc:338-361.
    fn HandleKeydownEventForSpinButton(&self, event: &DefaultEvent<'_>) {
        let element = self.Element();
        if element.IsDisabledOrReadOnly() {
            return;
        }
        let key = event.Key();
        let direction = ReadNode(&element.Context().document, element.NodeId(), |document, _, index| {
            document
                .ResolvedStyleFor(index)
                .and_then(|style| style.ComputedStyle())
                .map(|style| style.GetWritingDirection())
        })
        .flatten();
        let (key_up, key_down) = SpinButtonKeyDirections(direction);
        if key == key_up {
            self.SpinButtonStepUp();
        } else if key == key_down && !event.Modifiers().alt {
            self.SpinButtonStepDown();
        } else {
            return;
        }
        element.Context().DispatchFormControlChangeEvent(element.NodeId());
        event.SetDefaultHandled();
    }

    // Source: text_field_input_type.cc:136-144
    // (TextFieldInputType::GetSpinButtonElement): the UA shadow tree's
    // #spin-button element.
    fn GetSpinButtonElement(&self) -> Option<SpinButtonElement<'a>> {
        let element = self.Element();
        let spin = ReadNode(&element.Context().document, element.NodeId(), |document, _, index| {
            document
                .TextFieldSpinButton(index)
                .map(|spin| document.Node(spin).Id())
        })
        .flatten()?;
        Some(SpinButtonElement::new(element.Context().clone(), spin))
    }
}

impl<'a> InputTypeView<'a> for NumberInputType<'a> {
    fn GetElement(&self) -> &HTMLInputElement<'a> {
        self.text_field.GetElement()
    }
    // Source: number_input_type.cc:227-232. TextFieldInputType's own
    // keydown half (datalist / customizable combobox / ChromeClient's
    // HandleKeyboardEventOnEditableElement) is not connected.
    fn HandleKeydownEvent(&self, event: &DefaultEvent<'_>) {
        let _scope = self.BeginEventQueueScope();
        self.HandleKeydownEventForSpinButton(event);
    }
    // Source: text_field_input_type.cc:363-370: the spin button first.
    fn ForwardEvent(&self, event: &DefaultEvent<'_>) {
        if let Some(spin_button) = self.GetSpinButtonElement() {
            spin_button.ForwardEvent(event);
            if event.DefaultHandled() {
                return;
            }
        }
        self.text_field.ForwardEvent(event);
    }
    // Source: text_field_input_type.cc:863-879. The datalist / filter
    // half (IsBaseAppearanceCombobox, FilterTarget) is not connected.
    fn HandleFocusInEvent(
        &self,
        _old_focused_element: Option<u64>,
        _type: crate::public::mojom::input::focus_type::FocusType,
    ) {
        self.UpdateWheelEventRegistration(false);
    }
    // Source: text_field_input_type.cc:404-411. EndEditing and the
    // base-appearance combobox half run elsewhere or are not connected.
    fn HandleBlurEvent(&self) {
        if let Some(spin_button) = self.GetSpinButtonElement() {
            spin_button.ReleaseCapture(EventDispatch::kEventDispatchAllowed);
        }
        self.UpdateWheelEventRegistration(false);
    }
    fn ShouldSubmitImplicitly(&self, event: &DefaultEvent<'_>) -> bool {
        self.text_field.ShouldSubmitImplicitly(event)
    }
}
