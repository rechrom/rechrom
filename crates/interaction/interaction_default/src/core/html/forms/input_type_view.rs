/*
 * Copyright (C) 2010 Google Inc. All rights reserved.
 * Copyright (C) 2011 Apple Inc. All rights reserved.
 * Copyright (C) 2012 Samsung Electronics. All rights reserved.
 *
 * Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the following conditions are
 * met:
 *
 *     * Redistributions of source code must retain the above copyright
 * notice, this list of conditions and the following disclaimer.
 *     * Redistributions in binary form must reproduce the above
 * copyright notice, this list of conditions and the following disclaimer
 * in the documentation and/or other materials provided with the
 * distribution.
 *     * Neither the name of Google Inc. nor the names of its
 * contributors may be used to endorse or promote products derived from
 * this software without specific prior written permission.
 *
 * THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
 * "AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
 * LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
 * A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
 * OWNER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
 * SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
 * LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
 * DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
 * THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
 * (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
 * OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
 */
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/html/forms/input_type_view.h:65-77,92-118,177-178
// Source: third_party/blink/renderer/core/html/forms/input_type_view.cc:57-102,192-197,235-257
// InputTypeView is the virtual base each concrete InputType also derives from
// (checkbox_input_type.h, keyboard_clickable_input_type_view.h, ...). Its
// virtuals are this trait's provided methods; the concrete types override
// them. A view lives for one dispatch over the element it was created for
// (`HTMLInputElement`: the live DOM node plus the turn's default actions).

use super::html_input_element::HTMLInputElement;
use crate::default_actions_unit::DefaultEvent;
use interaction_event_dispatch::core::dom::events::event_dispatcher::EventDispatchHandlingState;

// Source: input_type_view.h:65-72; input_type_view.cc:254-257.
// `checked_radio_button` is the Member<HTMLInputElement>: its node id.
pub struct ClickHandlingState<E = u64> {
    pub checked: bool,
    pub indeterminate: bool,
    pub checked_radio_button: Option<E>,
}
impl<E> Default for ClickHandlingState<E> {
    fn default() -> Self {
        Self {
            checked: false,
            indeterminate: false,
            checked_radio_button: None,
        }
    }
}
impl<E: 'static> EventDispatchHandlingState for ClickHandlingState<E> {}

// Source: input_type_view.cc:235-244 (SaveFormControlState). The value owner
// preserves WTF-16.
pub fn SaveFormControlStateWithValues(
    current: std::rc::Rc<[u16]>,
    default: std::rc::Rc<[u16]>,
) -> Vec<std::rc::Rc<[u16]>> {
    if current == default {
        Vec::new()
    } else {
        vec![current]
    }
}

// Source: input_type_view.cc:73-77. No Event borrow crosses the simulated
// dispatch: a listener may synchronously reenter the same event owner.
pub fn DispatchSimulatedClickIfActive(element: &HTMLInputElement<'_>, event: &DefaultEvent<'_>) {
    if element.IsActive() {
        element.DispatchSimulatedClick(Some(event.Native()));
    }
    event.SetDefaultHandled();
}

// Source: input_type_view.h:92-118 (the event-handling virtuals) and
// input_type_view.cc:57-102,192-197 (their base bodies).
// Kept: Blink InputTypeView (virtual, input_type_view.h), impls in interaction_default per input type.
pub trait InputTypeView<'a> {
    fn GetElement(&self) -> &HTMLInputElement<'a>;

    /// Whether the element, with this type, is an activation target. Blink's
    /// HTMLInputElement answers for every type; Rechrom keeps the per-type
    /// answer of the model it replaced (checkable and button types) until
    /// the text types' textInput activation is wired (C6b).
    fn HasActivationBehavior(&self) -> bool {
        false
    }
    // Source: input_type_view.cc:57-65,122.
    fn HandleClickEvent(&self, _event: &DefaultEvent<'_>) {}
    fn HandleMouseDownEvent(&self, _event: &DefaultEvent<'_>) {}
    fn HandleKeydownEvent(&self, _event: &DefaultEvent<'_>) {}
    fn HandleKeypressEvent(&self, _event: &DefaultEvent<'_>) {}
    fn HandleKeyupEvent(&self, _event: &DefaultEvent<'_>) {}
    fn HandleBlurEvent(&self) {}
    // Source: input_type_view.cc HandleFocusInEvent (empty base): the
    // element losing focus and the focus type, as HTMLInputElement::
    // DispatchFocusInEvent passes them.
    fn HandleFocusInEvent(
        &self,
        _old_focused_element: Option<u64>,
        _type: crate::public::mojom::input::focus_type::FocusType,
    ) {
    }
    // Source: input_type_view.cc:67-71.
    fn HandleBeforeTextInsertedEvent(&self, _event: &DefaultEvent<'_>) {}
    fn HandleDOMActivateEvent(&self, _event: &DefaultEvent<'_>) {}
    /// InputTypeView::OpenPopupView (input_type_view.h; empty base): the
    /// type's picker, which HTMLInputElement::showPicker and the showPicker
    /// command open (html_input_element.cc:2663,2726). FileInputType and
    /// ColorInputType override it here; the date and datalist pickers are
    /// not translated.
    fn OpenPopupView(&self) {}
    fn ForwardEvent(&self, _event: &DefaultEvent<'_>) {}
    // Source: input_type_view.cc:94-98.
    fn ShouldSubmitImplicitly(&self, event: &DefaultEvent<'_>) -> bool {
        event.IsType("keypress")
            && event.Native().borrow().IsKeyboardEvent()
            && event.CharCode() == u32::from('\r')
    }
    // Source: input_type_view.cc:100-102.
    fn FormForSubmission(&self) -> Option<u64> {
        self.GetElement().Form()
    }
    // Source: input_type_view.cc:192-197 (WillDispatchClick / DidDispatchClick).
    fn LegacyPreActivationBehavior(&self) -> Option<ClickHandlingState> {
        None
    }
    fn RunInputActivationBehavior(&self, _event: &DefaultEvent<'_>, _state: &ClickHandlingState) {}
    // Source: input_type_view.cc:110-112.
    fn ComputedTextDirectionIsRtl(&self) -> bool {
        self.GetElement().IsRightToLeft()
    }
}

/// The InputTypeView base itself: the view of a type that overrides none of
/// its virtuals (HiddenInputType, and the types not translated further).
pub struct BaseInputTypeView<'a> {
    element: HTMLInputElement<'a>,
}
impl<'a> BaseInputTypeView<'a> {
    pub fn new(element: HTMLInputElement<'a>) -> Self {
        Self { element }
    }
}
impl<'a> InputTypeView<'a> for BaseInputTypeView<'a> {
    fn GetElement(&self) -> &HTMLInputElement<'a> {
        &self.element
    }
}
