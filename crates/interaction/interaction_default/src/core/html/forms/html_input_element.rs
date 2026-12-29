/*
 * Copyright (C) 1999 Lars Knoll (knoll@kde.org)
 * Copyright (C) 2004-2012 Apple Inc. All rights reserved.
 * Copyright (C) 2010-2012 Google Inc. All rights reserved.
 *
 * Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the source copyright and this
 * notice are retained. THIS SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY.
 */
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/html/forms/html_input_element.h:423-425
// Source: third_party/blink/renderer/core/html/forms/html_input_element.cc:1566-1701
// Source: third_party/blink/renderer/core/html/forms/html_input_element.cc
// SetChecked, DispatchInputAndChangeEventIfNeeded, IsTextField,
// CanTriggerImplicitSubmission (the element accessors the input types call).
//
// `HTMLInputElement` is Blink's `Member<HTMLInputElement>` for one dispatch
// turn: the frame's live DOM owner and the element's node id, with the
// turn's default-action context for the effects DOM does not own (the
// frame's dispatcher through `DefaultActionsHost`). Every read goes to the
// live Document; every write is the DOM owner's mutation or a host edge.


use crate::core::html::forms::text_control_element::TextFieldEventBehavior;
use crate::public::web::web_autofill_state::WebAutofillState;
use dom::dom_mutation::{DOMMutation, DOMMutationType};
use interaction_event_dispatch::core::dom::events::event::EventRef;

use super::input_type::{InputType, Type};
use super::input_type_view::{ClickHandlingState, InputTypeView};
use crate::default_actions_unit::{DefaultEvent, InputTypeContext, ReadNode};

#[derive(Clone)]
pub struct HTMLInputElement<'a> {
    context: InputTypeContext<'a>,
    node: u64,
}

impl<'a> HTMLInputElement<'a> {
    pub fn new(context: InputTypeContext<'a>, node: u64) -> Self {
        Self { context, node }
    }
    pub fn NodeId(&self) -> u64 {
        self.node
    }
    /// The turn's default-action context the element's effects go through.
    pub fn Context(&self) -> &InputTypeContext<'a> {
        &self.context
    }
    fn Read<T>(&self, read: impl FnOnce(&dom::Document, usize) -> T) -> Option<T> {
        ReadNode(&self.context.document, self.node, |document, _, index| {
            read(document, index)
        })
    }
    fn EmitFlag(&self, mutation_type: DOMMutationType, value: bool) {
        (self.context.emit_mutation)(&DOMMutation {
            mutation_type,
            target_node_id: self.node,
            bool_value: value,
            ..Default::default()
        });
    }

    // HTMLInputElement::FormControlType(): the type the DOM parsed from the
    // type attribute (input_type_names; unknown values are text).
    pub fn FormControlType(&self) -> Option<Type> {
        self.Read(|document, index| document.InputType(index))
            .flatten()
            .map(crate::default_actions_unit::input_types::SourceType)
    }
    pub fn FastGetAttribute(&self, name: &str) -> String {
        crate::default_actions_unit::Attribute(&self.context.document, self.node, name)
    }
    /// Element::FastHasAttribute(name).
    pub fn FastHasAttribute(&self, name: &str) -> bool {
        self.Read(|document, index| document.Node(index).FindAttribute(name).is_some())
            .unwrap_or(false)
    }
    /// HTMLInputElement::files(): the FileInputType's file_list_ the DOM
    /// owner keeps on the element; None for another type.
    pub fn Files(
        &self,
    ) -> Option<std::rc::Rc<interaction_event_dispatch::core::fileapi::file_list::FileList>> {
        self.Read(|document, index| document.InputFiles(index))
            .flatten()
    }
    /// Document::Url() of the element's Document.
    pub fn DocumentURL(&self) -> String {
        self.Read(|document, _| document.DocumentURL().to_owned())
            .unwrap_or_default()
    }
    /// HTMLInputElement::AcceptMIMETypes / AcceptFileExtensions
    /// (html_input_element.cc:1736-1793) of the accept attribute.
    pub fn AcceptMIMETypes(&self) -> Vec<String> {
        InputAcceptMIMETypes(&self.FastGetAttribute("accept"))
    }
    pub fn AcceptFileExtensions(&self) -> Vec<String> {
        InputAcceptFileExtensions(&self.FastGetAttribute("accept"))
    }
    pub fn Value(&self) -> String {
        self.Read(|document, index| document.ControlValue(index))
            .unwrap_or_default()
    }
    pub fn isConnected(&self) -> bool {
        self.Read(|document, index| document.IsConnectedToDocument(index))
            .unwrap_or(false)
    }
    pub fn IsDisabledFormControl(&self) -> bool {
        crate::default_actions_unit::input_types::IsDisabledFormControl(
            &self.context.document,
            self.node,
        )
    }
    // HTMLFormControlElement::IsDisabledOrReadOnly: IsDisabledFormControl()
    // || IsReadOnly() (the readonly content attribute).
    pub fn IsDisabledOrReadOnly(&self) -> bool {
        self.IsDisabledFormControl()
            || self
                .Read(|document, index| document.Node(index).AttributeValueUTF16("readonly").is_some())
                .unwrap_or(false)
    }
    // Element::IsFocused: the Document's focused element is this element.
    pub fn IsFocused(&self) -> bool {
        self.context
            .interaction_state
            .borrow()
            .focused_element
            .map(dom::Element::Id)
            == Some(self.node)
    }
    // HTMLInputElement::IsTextField: input_type_->IsTextField().
    pub fn IsTextField(&self) -> bool {
        self.Read(|document, index| {
            document
                .InputType(index)
                .is_some_and(dom::persistent_document::DOMInputType::IsTextFieldInputType)
        })
        .unwrap_or(false)
    }
    // HTMLInputElement::CanTriggerImplicitSubmission:
    // input_type_->CanTriggerImplicitSubmission(), true for the text-field
    // types (TextFieldInputType) and false in InputType.
    pub fn CanTriggerImplicitSubmission(&self) -> bool {
        self.IsTextField()
    }
    // HTMLInputElement::SetValueForUser (html_input_element.cc:1325-1328).
    // Search cancel and Escape share TextFieldInputType::SetValue's
    // kDispatchChangeEvent behavior (text_field_input_type.cc:173-238).
    pub(crate) fn SetValueForUser(&self, value: &[u16]) {
        let value = String::from_utf16_lossy(value);
        let changed = self.Value() != value;
        (self.context.emit_mutation)(&DOMMutation {
            mutation_type: DOMMutationType::kSetControlValue,
            target_node_id: self.node,
            value,
            ..Default::default()
        });
        if changed {
            if self.IsFocused() {
                self.context.DispatchInputEvent(self.node);
            } else {
                self.context.DispatchChangeEvent(self.node);
            }
        }
    }
    pub(crate) fn SetAutofillState(&self, state: WebAutofillState) {
        (self.context.emit_mutation)(&DOMMutation {
            mutation_type: DOMMutationType::kSetControlAutofillState,
            target_node_id: self.node,
            autofill_state: match state {
                WebAutofillState::kNotFilled => dom::DOMAutofillState::kNotFilled,
                WebAutofillState::kPreviewed => dom::DOMAutofillState::kPreviewed,
                WebAutofillState::kAutofilled => dom::DOMAutofillState::kAutofilled,
            },
            ..Default::default()
        });
    }
    // HTMLInputElement::OnSearch (html_input_element.cc:1885-1887).
    // Listeners can change the input type before the posted task runs.
    pub fn OnSearch(&self) {
        if self.FormControlType() == Some(Type::kSearch) {
            super::search_input_type::SearchInputType::DispatchSearchEvent(self);
        }
    }
    // ListedElement::Form(): the form owner.
    pub fn Form(&self) -> Option<u64> {
        self.Read(|document, index| {
            document
                .FormOwner(index)
                .map(|form| document.Node(form).Id())
        })
        .flatten()
    }

    // Checkedness (html_input_element.cc checked / SetChecked / indeterminate).
    pub fn Checked(&self) -> bool {
        self.Read(|document, index| document.ControlChecked(index))
            .unwrap_or(false)
    }
    /// HTMLInputElement::SetChecked. The DOM owner applies the checkedness,
    /// the dirty flag and the radio group's exclusivity; with the behaviours
    /// the default actions pass (kDispatchNoEvent, kDispatchChangeEvent)
    /// SetChecked dispatches nothing itself: the change event follows from
    /// DispatchInputAndChangeEventIfNeeded after the click.
    pub fn SetChecked(&self, checked: bool, _behavior: TextFieldEventBehavior) {
        self.EmitFlag(DOMMutationType::kSetControlChecked, checked);
    }
    pub fn indeterminate(&self) -> bool {
        self.Read(|document, index| document.ControlIndeterminate(index))
            .unwrap_or(false)
    }
    pub fn setIndeterminate(&self, value: bool) {
        self.EmitFlag(DOMMutationType::kSetControlIndeterminate, value);
    }
    pub fn SetUserHasEditedTheField(&self) {
        self.EmitFlag(DOMMutationType::kSetControlUserEdited, true);
    }
    // InputType::ShouldSendChangeEventAfterCheckedChanged (input_type.cc:
    // 841-843) and RadioInputType's override (radio_input_type.cc:245-249).
    fn ShouldSendChangeEventAfterCheckedChanged(&self) -> bool {
        self.FormControlType() != Some(Type::kRadio) || self.Checked()
    }
    // HTMLInputElement::DispatchInputAndChangeEventIfNeeded: input, then
    // change, while the element stays connected.
    pub fn DispatchInputAndChangeEventIfNeeded(&self) {
        if self.isConnected() && self.ShouldSendChangeEventAfterCheckedChanged() {
            self.context.DispatchInputEvent(self.node);
            self.context.DispatchChangeEvent(self.node);
        }
    }
    /// HTMLInputElement::DispatchCancelEvent: DispatchEvent(
    /// *Event::CreateBubble(event_type_names::kCancel)), a trusted Event.
    pub fn DispatchCancelEvent(&self) {
        let event = interaction_event_dispatch::core::dom::events::event::Event::CreateBubble(
            "cancel",
            self.context.clock.as_ref(),
        );
        self.context.DispatchEvent(self.node, EventRef::new(event));
    }
    /// The radio button group the DOM owner keeps for this element
    /// (RadioButtonGroupScope), in tree order; empty for a non-radio.
    pub fn RadioButtonGroup(&self) -> Vec<u64> {
        self.Read(|document, index| document.RadioGroupNodeIds(index))
            .unwrap_or_default()
    }

    // Element::IsActive / SetActive (element.h, element.cc:13146-13193): the
    // element's UserActionElementSet flag, not Document::active_element_
    // (the pointer active chain a hover recompute clears).
    pub fn IsActive(&self) -> bool {
        self.Read(|document, index| document.IsElementActive(index))
            .unwrap_or(false)
    }
    pub fn SetActive(&self, active: bool) {
        let mut document = self.context.document.borrow_mut();
        let document = document.GetDocumentMut();
        if let Some(index) = document.FindNodeById(self.node) {
            document.SetElementActive(index, active);
        }
    }
    /// HTMLElement::DispatchSimulatedClick(underlying_event).
    pub fn DispatchSimulatedClick(&self, underlying: Option<&EventRef>) {
        match underlying {
            Some(event) => self.context.host.DispatchSimulatedClick(self.node, event),
            None => self.context.host.DispatchSimulatedClickWithoutEvent(self.node),
        }
    }
    /// Node::GetLayoutObject() is not null (the turn's resident Layout).
    pub fn GetLayoutObject(&self) -> bool {
        self.context.host.HasLayoutObject(self.node)
    }
    /// The element's computed direction is rtl
    /// (InputTypeView::ComputedTextDirectionIsRtl).
    pub fn IsRightToLeft(&self) -> bool {
        self.Read(|document, index| {
            document
                .ResolvedStyleFor(index)
                .and_then(|style| style.ComputedStyle())
                .is_some_and(|style| style.Direction() == foundation::TextDirection::kRtl)
        })
        .unwrap_or(false)
    }
    /// Element::IsFocusable() for a form control: enabled, rendered and
    /// visible (the facts the turn's resident Layout and Style provide).
    pub fn IsFocusable(&self) -> bool {
        !self.IsDisabledFormControl()
            && self.GetLayoutObject()
            && self
                .Read(|document, index| {
                    document
                        .ResolvedStyleFor(index)
                        .and_then(|style| style.ComputedStyle())
                        .is_none_or(|style| {
                            style.Visibility() == style_values::style_constants::EVisibility::kVisible
                        })
                })
                .unwrap_or(false)
    }
    /// Element::Focus(FocusParams(SelectionBehaviorOnFocus::kRestore,
    /// mojom::blink::FocusType::kNone, nullptr)), radio_input_type.cc:166-168.
    pub fn FocusRestoringSelection(&self) {
        self.context.host.Focus(self.node, true);
    }

    /// The element's InputTypeView: InputType::Create over the DOM's type,
    /// whose concrete types are their own views.
    pub fn CreateInputTypeView(&self) -> Box<dyn InputTypeView<'a> + 'a> {
        InputType::CreateView(self.clone())
    }

    /// Node::HasActivationBehavior for this element (see
    /// InputTypeView::HasActivationBehavior).
    pub fn HasActivationBehavior(&self) -> bool {
        self.CreateInputTypeView().HasActivationBehavior()
    }

    // Source: html_input_element.cc:1566-1582 (PreDispatchEventHandler).
    pub fn LegacyPreActivationBehavior(
        &self,
        view: &dyn InputTypeView<'a>,
        event: &DefaultEvent<'_>,
    ) -> Option<ClickHandlingState> {
        if event.IsType("textInput") && view.ShouldSubmitImplicitly(event) {
            event.Native().borrow_mut().BaseEventMut().stopPropagation();
            return None;
        }
        if !event.IsType("click") {
            return None;
        }
        if !event.Native().borrow().IsMouseEvent() || event.Button() != Some(0) {
            return None;
        }
        view.LegacyPreActivationBehavior()
    }

    // Source: html_input_element.cc:1584-1600 (PostDispatchEventHandler).
    pub fn RunActivationBehavior(
        &self,
        view: &dyn InputTypeView<'a>,
        event: &DefaultEvent<'_>,
        state: Option<&ClickHandlingState>,
    ) {
        let Some(state) = state else {
            return;
        };
        view.RunInputActivationBehavior(event, state);
    }

    /// html_input_element.cc:1629-1631 `call_base_class_early`: a text
    /// field's keydown or keypress runs the base (editing) default handler
    /// before the input type's own key handling.
    pub fn CallsBaseClassEarly(is_keyboard: bool, event: &DefaultEvent<'_>, is_text_field: bool) -> bool {
        is_keyboard && is_text_field && (event.IsType("keydown") || event.IsType("keypress"))
    }

    /// HTMLInputElement::DispatchFocusInEvent (html_input_element.cc:
    /// 402-415): before DOMFocusIn is dispatched at this input, its view
    /// takes the element losing focus and the focus type.
    pub fn HandleFocusInEvent(
        &self,
        old_focused_element: Option<u64>,
        focus_type: crate::public::mojom::input::focus_type::FocusType,
    ) {
        self.CreateInputTypeView()
            .HandleFocusInEvent(old_focused_element, focus_type);
    }

    // Source: html_input_element.h:423-425; html_input_element.cc:1603-1701.
    // The disabled-control return (InputDisabledHandlerFix) is the class
    // dispatch's, before this runs.
    pub fn DefaultEventHandler(&self, event: &DefaultEvent<'_>) {
        let view = self.CreateInputTypeView();
        // TextControlElement::DispatchBlurEvent runs HandleBlurEvent as the
        // element dispatches blur. The FocusUnit dispatches it without the
        // element hook, so the view takes it when it reaches the element it
        // was fired at. (DOMFocusIn reaches the view before its dispatch:
        // `HandleFocusInEvent`.)
        if event.RawTargetNodeId() == Some(self.node) && event.IsType("blur") {
            view.HandleBlurEvent();
        }
        let (is_mouse, is_keyboard, is_before_text_inserted) = {
            let native = event.Native().borrow();
            (
                native.IsMouseEvent(),
                native.IsKeyboardEvent(),
                native.IsBeforeTextInsertedEvent(),
            )
        };

        if is_mouse && event.IsType("click") && event.Button() == Some(0) {
            view.HandleClickEvent(event);
            if event.DefaultHandled() {
                return;
            }
        }

        if is_keyboard && event.IsType("keydown") {
            view.HandleKeydownEvent(event);
            if event.DefaultHandled() {
                return;
            }
        }

        // cc:1626-1634: "Call the base event handler before any of our own
        // event handling for almost all events in text fields. Makes editing
        // keyboard handling take precedence over the keydown and keypress
        // handling in this function." TextControlElement::DefaultEventHandler
        // reaches Node::DefaultEventHandler (node.cc:3398-3413), whose
        // keyboard half is EventHandler::DefaultKeyboardEventHandler -> Editor
        // at the event's own target. DefaultActions::DefaultEventHandler skips
        // its Node tail for these events (cc:1700 `!call_base_class_early`).
        if Self::CallsBaseClassEarly(is_keyboard, event, self.IsTextField()) {
            // Node::DefaultEventHandler acts only at the event's own target
            // (node.cc `event.target() != this`), the same raw-target check
            // as DefaultActions' Node tail.
            let raw_target = event
                .Native()
                .borrow()
                .BaseEvent()
                .RawTarget()
                .and_then(|target| {
                    interaction_event_dispatch::core::dom::events::node_event_targets::HostTargetId(
                        &target,
                    )
                });
            if raw_target == Some(self.node) {
                if let Some(keyboard) = event.Native().Typed::<
                    interaction_event_dispatch::core::events::keyboard_event::KeyboardEvent,
                >() {
                    self.context
                        .host
                        .KeyboardEventDefaultHandler(&keyboard, self.node);
                }
            }
            if event.DefaultHandled() {
                return;
            }
        }

        if event.IsType("DOMActivate") {
            view.HandleDOMActivateEvent(event);
            if event.DefaultHandled() {
                return;
            }
        }

        if is_keyboard && event.IsType("keypress") {
            view.HandleKeypressEvent(event);
            if event.DefaultHandled() {
                return;
            }
        }

        if is_keyboard && event.IsType("keyup") {
            view.HandleKeyupEvent(event);
            if event.DefaultHandled() {
                return;
            }
        }

        if view.ShouldSubmitImplicitly(event) {
            // html_input_element.cc:1662-1669. Post before change or submit
            // listeners run, even if there is no form or submission is canceled.
            if self.FormControlType() == Some(Type::kSearch) {
                self.context.host.PostSearchTask(self.node);
            }
            // html_input_element.cc:1669-1672: form submission finishes
            // editing, just as loss of focus does; a change is sent now.
            self.context.DispatchFormControlChangeEvent(self.node);
            // The form may be gone after the change listeners.
            if let Some(form) = view.FormForSubmission() {
                crate::default_actions_unit::input_types::SubmitImplicitly(
                    &self.context,
                    form,
                    Some(event.Native().clone()),
                    self.CanTriggerImplicitSubmission(),
                );
            }
            event.SetDefaultHandled();
            return;
        }

        if is_before_text_inserted {
            view.HandleBeforeTextInsertedEvent(event);
        }

        if is_mouse && event.IsType("mousedown") {
            view.HandleMouseDownEvent(event);
            if event.DefaultHandled() {
                return;
            }
        }

        view.ForwardEvent(event);
    }
}

// Source: html_input_element.cc:2559-2569: FocusUnit code
// (interaction_focus core/html/forms/html_input_element.rs).
pub use interaction_focus::core::html::forms::html_input_element::NativeArrowKeyAxes;

/// Source: html_input_element.cc:1137-1147. The same retained class owns its
/// value mode, checkable state and base form-control reset, in source order.
pub(crate) fn ResetInputElement(
    owner: &crate::default_actions_unit::input_types::PageControlReset<'_, '_>,
) {
    use super::input_type::ValueMode;
    match owner.ValueMode() {
        ValueMode::kValue => {
            owner.SetNonDirtyValue(&owner.DefaultValue());
            owner.SetNeedsValidityCheck();
        }
        ValueMode::kFilename => {
            owner.SetNonDirtyValue(&foundation::NullableUTF16String::Null());
            owner.SetNeedsValidityCheck();
        }
        _ => {}
    }
    owner.SetCheckedFromDefaultAttribute();
    owner.ClearDirtyCheckedness();
    owner.BaseResetImpl();
}

// Source: html_input_element.cc:1736-1793. MIME token grammar is RFC2616;
// extensions deliberately accept every value beginning with a dot (length>=2).
fn IsRFC2616TokenCharacter(ch: u16) -> bool {
    ch <= 0x7f
        && ch > 0x20
        && !matches!(ch, 0x22 | 0x28 | 0x29 | 0x2c | 0x2f | 0x7b | 0x7d | 0x7f)
        && !(0x3a..=0x40).contains(&ch)
        && !(0x5b..=0x5d).contains(&ch)
}
fn ParseAcceptAttribute(value: &str, predicate: impl Fn(&[u16]) -> bool) -> Vec<String> {
    let mut types = Vec::new();
    for part in value.split(',') {
        let part = part.trim_matches(|ch| matches!(ch, '\t' | '\n' | '\u{000c}' | '\r' | ' '));
        if part.is_empty() || !predicate(&part.encode_utf16().collect::<Vec<_>>()) {
            continue;
        }
        types.push(
            foundation::String::FromUtf8(part.as_bytes())
                .DeprecatedLower()
                .Utf8(),
        );
    }
    types
}
pub fn InputAcceptMIMETypes(value: &str) -> Vec<String> {
    ParseAcceptAttribute(value, |value| {
        let Some(slash) = value.iter().position(|ch| *ch == 0x2f) else {
            return false;
        };
        slash != 0
            && slash + 1 != value.len()
            && value
                .iter()
                .enumerate()
                .all(|(i, ch)| i == slash || IsRFC2616TokenCharacter(*ch))
    })
}
pub fn InputAcceptFileExtensions(value: &str) -> Vec<String> {
    ParseAcceptAttribute(value, |value| value.len() >= 2 && value[0] == 0x2e)
}

