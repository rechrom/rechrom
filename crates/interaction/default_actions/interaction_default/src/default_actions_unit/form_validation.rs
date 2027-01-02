//! Live DOM projection into Chromium's ListedElement and InputType validity.
//! No value, checkedness, custom error or validity result is owned by bindings.
use ::dom::IDocumentToken as _;
use super::default_event::DefaultEvent;
use super::{DefaultActionState, InputTypeContext, InteractionDocument, ReadNode};
use crate::core::html::forms::base_text_input_type::ScriptRegexpFactory;
pub use crate::core::html::forms::constraint_validation_message::{
    ConstraintValidationLocale, ConstraintValidationText,
};
use crate::core::html::forms::{
    base_text_input_type::NeedsToCheckDirtyFlag::kCheckDirtyFlag,
    html_text_area_element::HTMLTextAreaElement,
    input_validation::{self, InputValidationFacts},
    listed_element::ValidityState,
};
use crate::core::html::forms::{
    html_input_element::HTMLInputElement, input_type_view::InputTypeView,
};
use crate::core::html::parser::html_parser_idioms::NumberTypeParser;
use dom::{DOMFormControlClass as C, DOMInputType as T};
pub use input_validation::ValidationRequired;
pub use input_values::date::DateTimeField;
use interaction_form_validation::{
    ControlValidationInput, FormValidationEngine, FormValidationInput, IFormValidationEngine,
    IFormValidationFrame, ValidationPatterns, ValidationTarget,
};
use std::{
    cell::RefCell,
    collections::HashSet,
    rc::Rc,
};
use temporal_input::{
    ITemporalInputFrame, ITemporalInputSession, TemporalFocus, TemporalInput, TemporalKey,
};
/// ListedElement services shared by style and the Window. The caller
/// cannot reach input managers or mutate the underlying default actions.
pub struct FormValidation(Rc<DefaultActionState>);

impl FormValidation {
    pub fn Standalone(
        document: &InteractionDocument,
        patterns: Rc<dyn ScriptRegexpFactory>,
    ) -> Self {
        let state = Rc::new(DefaultActionState::new(
            Some(&crate::TemporalInputEngine),
            Default::default(),
        ));
        state.SetValidationPatternEngine(patterns);
        InstallStandaloneInputValueSanitizer(document, state.clone());
        Self(state)
    }

    pub fn ForFrame(state: Rc<DefaultActionState>) -> Self {
        Self(state)
    }

    pub fn RefreshControlValidity(
        &self,
        document: &InteractionDocument,
    ) -> Result<(), ValidationRequired> {
        RefreshWith(document, &self.0, self.Engine())
    }

    pub fn ControlValidity(
        &self,
        document: &InteractionDocument,
        id: u64,
    ) -> Result<ControlValidation, ValidationRequired> {
        EvaluateWith(document, &self.0, id, self.Engine())
    }

    // A Window can be created without an InteractionEngine. Only the script
    // entry point supplies the standalone policy for that configuration.
    fn Engine(&self) -> &dyn IFormValidationEngine {
        self.0.ValidationEngine().unwrap_or(&FormValidationEngine)
    }

    pub fn MetaAccelerator(&self) -> bool {
        self.0.input_preferences.keyboard.meta_accelerator
    }
}

pub struct FormValidationState {
    patterns: ValidationPatterns,
    input_values: Rc<PageInputValueSanitizer>,
    message_anchors: RefCell<HashSet<dom::Node>>,
}
impl FormValidationState {
    pub(super) fn new(
        numbers: NumberTypeParser,
        engine: Option<&dyn crate::ITemporalInputEngine>,
    ) -> Self {
        Self {
            patterns: ValidationPatterns::default(),
            input_values: Rc::new(PageInputValueSanitizer {
                temporal: engine.map(|engine| engine.Attach(&numbers)),
                numbers,
            }),
            message_anchors: RefCell::new(HashSet::new()),
        }
    }
}
impl DefaultActionState {
    pub fn SetTemporalInputLocale(
        &self,
        locale: Rc<super::temporal_input_locale::TemporalInputLocaleData>,
    ) {
        if let Some(session) = self.TemporalInput() {
            session.SetLocale(locale);
        }
    }
    fn TemporalInput(&self) -> Option<&dyn ITemporalInputSession> {
        self.validation.input_values.temporal.as_deref()
    }

    pub(super) fn ValidationEngine(&self) -> Option<&dyn IFormValidationEngine> {
        self.controls.as_ref().map(|controls| controls.form_validation.as_ref())
    }

    pub fn SetValidationPatternEngine(&self, engine: Rc<dyn ScriptRegexpFactory>) {
        self.validation.patterns.SetFactory(engine);
    }
}
pub use crate::core::html::forms::input_validation::StepUpError;

/// HTMLInputElement::stepUp(n) / stepDown(n) (html_input_element.cc:
/// 321-327: `input_type_->StepUp(n)` / `StepUp(-1.0 * n)`) on the input
/// `index`: InputType::StepUp over the live element's type, value and
/// min / max / step / value attributes (`input_validation::StepUp`).
/// Returns the value to store with HTMLInputElement::SetValue(value,
/// kDispatchNoEvent), None when the step leaves the value as it is.
/// The NumberTypeParser is the stateless HTML number parser every
/// DefaultActionState builds.
pub fn StepUpControl(
    document: &dom::Document,
    index: usize,
    n: f64,
) -> Result<Option<Vec<u16>>, StepUpError> {
    let Some(kind) = document.InputType(index) else {
        return Err(StepUpError::NotSteppable);
    };
    let node = document.Node(index);
    let attribute = |name: &str| node.AttributeValueUTF16Slice(name).unwrap_or_default();
    let value = document.ControlValueUTF16(index);
    let min = attribute("min");
    let max = attribute("max");
    let original = attribute("value");
    let step = node.FindAttribute("step").map_or("", |a| a.value.as_str());
    let facts = InputValidationFacts {
        kind: super::input_types::SourceType(kind),
        value: &value,
        inner_editor_value: &[],
        required: false,
        disabled_or_readonly: false,
        checked: false,
        radio_group_value_missing: false,
        files_empty: true,
        multiple: false,
        dirty: false,
        user_edit: false,
        min_length: -1,
        max_length: -1,
        pattern: None,
        minimum: min,
        maximum: max,
        step,
        value_attribute: original,
    };
    let parser =
        crate::core::html::parser::html_parser_idioms::NumberTypeParser::FromDoubleConversion(
            Rc::new(foundation::number_conversion::double_conversion::ChromiumDoubleConversion),
        );
    input_validation::StepUp(&facts, n, &parser)
}

pub use interaction_form_validation::ControlValidation;
// ValidationMessageClientImpl queries ListedElement after layout. Keep the
// validity algorithm and the input type caches in their owning package.
impl crate::validation::ValidationMessageSource for DefaultActionState {
    fn Message(
        &self,
        document: &InteractionDocument,
        control: u64,
    ) -> crate::validation::ControlMessage {
        use crate::validation::ControlMessage;
        let Ok(value) = ControlValidity(document, self, control) else {
            return ControlMessage::Unavailable;
        };
        if !value.will_validate || value.validity.valid() || value.message.is_empty() {
            return ControlMessage::Hidden;
        }
        ControlMessage::Invalid {
            message: value.message,
            sub_message: value.sub_message,
        }
    }
}

/// Finish dirty ListedElement caches before lending the immutable DOM to
/// selector matching. This reuses IDL/submission's owning validity evaluator.
pub fn RefreshControlValidity(
    document: &InteractionDocument,
    state: &DefaultActionState,
) -> Result<(), ValidationRequired> {
    RefreshWith(document, state, state.ValidationEngine().ok_or(ValidationRequired::FormValidationEngine)?)
}

fn RefreshWith(
    document: &InteractionDocument,
    state: &DefaultActionState,
    engine: &dyn IFormValidationEngine,
) -> Result<(), ValidationRequired> {
    let pending = document
        .borrow()
        .GetDocument()
        .PendingControlValidityNodeIds();
    for id in pending {
        EvaluateWith(document, state, id, engine)?;
    }
    Ok(())
}
/// Element getters and submission share InputType state and canonical DOM
/// owners, including the compiled pattern and partial date/time field editor.
pub fn ControlValidity(
    document: &InteractionDocument,
    state: &DefaultActionState,
    id: u64,
) -> Result<ControlValidation, ValidationRequired> {
    EvaluateWith(document, state, id, state.ValidationEngine().ok_or(ValidationRequired::FormValidationEngine)?)
}

fn EvaluateWith(
    document: &InteractionDocument,
    state: &DefaultActionState,
    id: u64,
    engine: &dyn IFormValidationEngine,
) -> Result<ControlValidation, ValidationRequired> {
    use dom::control_mutation::ControlMutation;
    ControlMutation::RefreshWillValidate.Emit(document, id);
    let owner = document.borrow();
    let d = owner.GetDocument();
    let Some(i) = d.FindNodeById(id) else {
        return Ok(ControlValidation {
            will_validate: false,
            in_range: false,
            out_of_range: false,
            validity: ValidityState::default(),
            message: Rc::from([]),
            sub_message: Rc::from([]),
        });
    };
    let will_validate = d.CachedControlWillValidate(i).unwrap_or(false);
    let result = engine.EvaluateControl(ControlValidationInput {
        document: d,
        index: i,
        will_validate,
        numbers: &state.numbers,
        patterns: &state.validation.patterns,
        temporal_bad_input: &|value| state.TemporalInput()
            .is_some_and(|session| session.HasBadInput(d, i, value)),
        textarea_limits: &|value| {
            let user_edit = d.TextControlLastChangeWasUserEdit(i);
            (
                HTMLTextAreaElement::TooLongWithState(
                    value, d.TextControlMaxLength(i), kCheckDirtyFlag, user_edit,
                ),
                HTMLTextAreaElement::TooShortWithState(
                    value, d.TextControlMinLength(i), kCheckDirtyFlag, user_edit,
                ),
            )
        },
    })?;
    drop(owner);
    ControlMutation::Validity {
        valid: result.validity.valid(),
        in_range: result.in_range,
        out_of_range: result.out_of_range,
    }
    .Emit(document, id);
    Ok(result)
}

/// One dispatch context supplies the same control facts that CSS and script
/// read, without retaining a DOM borrow across an invalid listener.
impl IFormValidationFrame for InputTypeContext<'_> {
    fn ListedElements(&self, form: u64) -> Rc<Vec<u64>> {
        super::input_types::ListedControlIds(self, form)
    }
    fn IsOwnedByForm(&self, form: u64, control: u64) -> bool {
        ReadNode(&self.document, control, |d, _, i| {
            d.FormOwner(i)
                .is_some_and(|owner| d.Node(owner).Id() == form)
        })
        .unwrap_or(false)
    }
    fn ShouldCheckValidity(&self, control: u64) -> bool {
        ReadNode(&self.document, control, |d, _, i| {
            d.IsFormAssociatedCustomElement(i)
                || matches!(
                    d.FormControlClass(i),
                    Some(C::Input | C::TextArea | C::Select | C::Button | C::Object)
                )
        })
        .unwrap_or(false)
    }
    fn IsInvalid(&self, control: u64) -> Result<bool, ValidationRequired> {
        let value = ControlValidity(&self.document, self.default_action_state, control)?;
        Ok(value.will_validate && !value.validity.valid())
    }
    fn DocumentIdentity(&self) -> [u64; 2] {
        self.document.borrow().GetDocument().Token()
    }
    fn IsConnected(&self, control: u64) -> bool {
        ReadNode(&self.document, control, |d, _, i| {
            d.IsConnectedToDocument(i)
        })
        .unwrap_or(false)
    }
    fn DispatchInvalid(&self, control: u64) -> bool {
        // Source listed_element.cc checkValidity:
        // DispatchEvent(*Event::CreateCancelable(event_type_names::kInvalid));
        // anything but kNotCanceled suppresses the default action.
        use interaction_event_dispatch::core::dom::events::{
            event::{Event, EventRef},
            event_dispatch_result::DispatchEventResult,
        };
        let invalid = Event::CreateCancelable("invalid", self.clock.as_ref());
        self.DispatchEvent(control, EventRef::new(invalid)) != DispatchEventResult::kNotCanceled
    }
    fn HideValidationMessage(&self, control: u64) -> Result<(), ValidationRequired> {
        HideValidationMessage(self, control)
    }
    fn ValidationAnchorIsFocusable(&self, control: u64) -> bool {
        self.host.ElementIsFocusable(control)
    }
    fn ShowValidationMessage(&self, control: u64) -> Result<(), ValidationRequired> {
        ShowValidationMessage(self, control)
    }
}

pub fn CheckValidity(
    c: &InputTypeContext<'_>,
    target: ValidationTarget,
    report: bool,
) -> Result<bool, ValidationRequired> {
    let engine = c
        .FormValidationEngine()
        .ok_or(ValidationRequired::FormValidationEngine)?;
    engine.CheckValidity(&FormValidationInput {
        target,
        report,
        frame: c,
    })
}

fn ShowValidationMessage(c: &InputTypeContext<'_>, id: u64) -> Result<(), ValidationRequired> {
    // ValidationMessageClient is the OutputUnit's: the bubble leaves as an
    // effect of the frame's output handle.
    let output = c
        .output
        .clone()
        .ok_or(ValidationRequired::ValidationMessageClient)?;
    let anchor = ReadNode(&c.document, id, |d, _, i| {
        d.Node(d.ElementInternalsValidationAnchor(i)).Id()
    })
    .unwrap_or(id);
    c.FocusWithScriptTrigger(anchor);
    // Focus listeners may change constraints or detach the control. Re-read
    // the same ListedElement before showing its current message.
    let value = ControlValidity(&c.document, c.default_action_state, id)?;
    let Some(identity) = ReadNode(&c.document, id, |d, _, i| {
        d.IsConnectedToDocument(i).then(|| d.NodeHandle(i))
    })
    .flatten() else {
        return Ok(());
    };
    c.default_action_state
        .validation
        .message_anchors
        .borrow_mut()
        .insert(identity);
    let document = c.DocumentIdentity();
    output.Emit(if value.message.is_empty() {
        interaction_output::ChromeEffect::HideValidationMessage {
            document,
            anchor: id,
        }
    } else {
        interaction_output::ChromeEffect::ShowValidationMessage {
            document,
            anchor: id,
            message: std::sync::Arc::from(&*value.message),
            sub_message: std::sync::Arc::from(&*value.sub_message),
        }
    });
    Ok(())
}
fn HideValidationMessage(c: &InputTypeContext<'_>, id: u64) -> Result<(), ValidationRequired> {
    let known = ReadNode(&c.document, id, |d, _, i| {
        c.default_action_state
            .validation
            .message_anchors
            .borrow()
            .contains(&d.NodeHandle(i))
    })
    .unwrap_or(false);
    if !known {
        return Ok(());
    }
    c.output
        .as_ref()
        .ok_or(ValidationRequired::ValidationMessageClient)?
        .Emit(interaction_output::ChromeEffect::HideValidationMessage {
            document: c.DocumentIdentity(),
            anchor: id,
        });
    Ok(())
}

/// The InputTypeView of a date, datetime-local, month, time or week input
/// (MultipleFieldsTemporalInputTypeBase over its DateTimeEditElement fields;
/// InputType::CreateView).
pub fn CreateTemporalInputTypeView<'a>(
    element: HTMLInputElement<'a>,
) -> Box<dyn InputTypeView<'a> + 'a> {
    Box::new(PageTemporalInput { element })
}
struct PageTemporalInput<'a> {
    element: HTMLInputElement<'a>,
}
impl<'a> InputTypeView<'a> for PageTemporalInput<'a> {
    fn GetElement(&self) -> &HTMLInputElement<'a> {
        &self.element
    }
    // MultipleFieldsTemporalInputTypeView::HandleKeydownEvent
    // (multiple_fields_temporal_input_type_view.cc) -> ForwardEvent ->
    // DateTimeEditElement::DefaultEventHandler: the event goes to the focused
    // field. A key at a focused field is handled by that field's own default
    // handler first (`HandleDateTimeFieldKeyboardEvent`), so only an event
    // dispatched at the input itself while one of its fields has focus
    // reaches the field from here.
    fn HandleKeydownEvent(&self, event: &DefaultEvent<'_>) {
        self.ForwardToFocusedField(event);
    }
    fn HandleKeypressEvent(&self, event: &DefaultEvent<'_>) {
        self.ForwardToFocusedField(event);
    }
    // Source: multiple_fields_temporal_input_type_view.cc:413-428.
    fn HandleFocusInEvent(
        &self,
        old_focused_element: Option<u64>,
        focus_type: crate::public::mojom::input::focus_type::FocusType,
    ) {
        use crate::public::mojom::input::focus_type::FocusType;

        let c = self.element.Context();
        if let Some(editor) = c.default_action_state.TemporalInput() {
            editor.Focus(
                c.TemporalControl(self.element.NodeId()),
                match focus_type {
                    FocusType::kBackward => TemporalFocus::Backward,
                    FocusType::kForward => TemporalFocus::Forward,
                    _ => TemporalFocus::Other(old_focused_element),
                },
            );
        }
    }
}
impl PageTemporalInput<'_> {
    fn ForwardToFocusedField(&self, event: &DefaultEvent<'_>) {
        let Some(field) = event.RawTargetNodeId() else {
            return;
        };
        let c = self.element.Context();
        let host = self.element.NodeId();
        if field != host
            && ReadNode(&c.document, host, |d, _, i| {
                d.DateTimeEditFields(i)
                    .into_iter()
                    .any(|(index, _)| d.Node(index).Id() == field)
            }) == Some(true)
        {
            c.TemporalFieldKey(host, field, event);
        }
    }
}
/// DateTimeFieldElement::DefaultEventHandler (date_time_field_element.cc:
/// 54-70) for field `field` of a temporal input: its keydown / keypress edit
/// that field, or move focus to the previous or next field.
pub(crate) fn HandleDateTimeFieldKeyboardEvent<'a>(
    c: &InputTypeContext<'a>,
    field: u64,
    event: &DefaultEvent<'_>,
) {
    let Some(host) = ReadNode(&c.document, field, |d, _, i| {
        d.DateTimeFieldOwner(i).map(|host| d.Node(host).Id())
    })
    .flatten() else {
        return;
    };
    c.TemporalFieldKey(host, field, event);
}
impl InputTypeContext<'_> {
    fn TemporalControl(&self, node: u64) -> TemporalInput<'_> {
        TemporalInput {
            document: &self.document,
            node,
            frame: self,
        }
    }
    fn TemporalFieldKey(&self, host: u64, field: u64, event: &DefaultEvent<'_>) {
        let Some(editor) = self.default_action_state.TemporalInput() else {
            return;
        };
        let modifiers = event.Modifiers();
        let name;
        let key = if event.IsType("keydown") {
            name = event.Key();
            TemporalKey::Down {
                key: &name,
                alt: modifiers.alt,
            }
        } else if event.IsType("keypress") {
            TemporalKey::Press {
                code: event.CharCode(),
                timestamp: event
                    .Native()
                    .borrow()
                    .BaseEvent()
                    .PlatformTimeStamp()
                    .ToInternalValue(),
                modified: modifiers.control || modifiers.meta || modifiers.alt,
            }
        } else {
            return;
        };
        editor.HandleKey(self.TemporalControl(host), field, key, &|| {
            event.SetDefaultHandled()
        });
    }
}
impl ITemporalInputFrame for InputTypeContext<'_> {
    fn AdvanceBackward(&self) {
        self.host
            .AdvanceFocus(crate::public::mojom::input::focus_type::FocusType::kBackward);
    }
    fn FocusField(&self, field: u64) -> bool {
        use interaction_focus::core::dom::focus_params::{FocusParams, FocusTrigger};
        self.host
            .FocusWithParams(field, &FocusParams::WithTrigger(FocusTrigger::kUserGesture))
    }

    fn TypeAheadSettings(&self) -> Option<temporal_input::InteractionTextSettings> {
        self.default_action_state.TypeAheadSettings()
    }
    fn InvalidateValidity(&self, node: u64) {
        (self.emit_mutation)(&dom::dom_mutation::DOMMutation {
            mutation_type: dom::dom_mutation::DOMMutationType::kSetControlNeedsValidityCheck,
            target_node_id: node,
            ..Default::default()
        });
    }
    fn DispatchInputEvent(&self, node: u64) {
        InputTypeContext::DispatchInputEvent(self, node);
    }
    fn DispatchFormControlChangeEvent(&self, node: u64) {
        InputTypeContext::DispatchFormControlChangeEvent(self, node);
    }
}
// The Document keeps this service alive, including after frame detachment.
// Share only the converters and temporal controls needed for value updates.
struct PageInputValueSanitizer {
    numbers: NumberTypeParser,
    temporal: Option<Box<dyn ITemporalInputSession>>,
}
impl dom::input_value::DOMInputValueSanitizer for PageInputValueSanitizer {
    fn ValueMode(&self, kind: T) -> dom::input_value::DOMInputValueMode {
        super::input_types::InputValueMode(kind)
    }
    fn SanitizeValue(&self, request: dom::input_value::DOMInputValueRequest<'_>) -> Rc<[u16]> {
        let facts = InputValidationFacts {
            kind: super::input_types::SourceType(request.kind),
            value: &request.proposed,
            inner_editor_value: &[],
            required: false,
            disabled_or_readonly: false,
            checked: false,
            radio_group_value_missing: false,
            files_empty: true,
            multiple: request.multiple,
            dirty: false,
            user_edit: false,
            min_length: -1,
            max_length: -1,
            pattern: None,
            minimum: request.minimum,
            maximum: request.maximum,
            step: request.step,
            value_attribute: request.value_attribute,
        };
        let value = crate::core::html::forms::input_value::SanitizeValue(&facts, &self.numbers);
        if value.as_slice() == request.proposed.as_ref() {
            request.proposed
        } else {
            value.into()
        }
    }
    fn DidCommitValue(&self, identity: dom::Node, kind: T, value: &[u16], revision: u64) {
        if let Some(session) = &self.temporal {
            session.DidCommitValue(identity, kind, value, revision);
        }
    }
}
pub fn InstallInputValueSanitizer(document: &InteractionDocument, state: Rc<DefaultActionState>) {
    document
        .borrow_mut()
        .GetDocumentMut()
        .InstallInputValueSanitizer(state.validation.input_values.clone());
}

/// Standalone DOM bindings use the identical source value lifecycle.
pub fn InstallStandaloneInputValueSanitizer(
    document: &InteractionDocument,
    state: Rc<DefaultActionState>,
) {
    InstallInputValueSanitizer(document, state);
}

pub fn SaveTemporalFields(c: &InputTypeContext<'_>, node: u64) -> Option<Vec<Rc<[u16]>>> {
    let editor = c.default_action_state.TemporalInput()?;
    ReadNode(&c.document, node, |d, _, i| editor.SaveFields(d, i)).flatten()
}
pub fn RestoreTemporalFields(c: &InputTypeContext<'_>, node: u64, state: &[Rc<[u16]>]) -> bool {
    c.default_action_state
        .TemporalInput()
        .is_some_and(|editor| editor.RestoreFields(c.TemporalControl(node), state))
}
