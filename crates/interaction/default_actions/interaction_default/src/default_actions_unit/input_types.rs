//! The DefaultActionsUnit's form owners over the live DOM owner (moved from
//! the facade's `page_input_type`; C6b): form submission, reset, implicit
//! submission and entry lists.
//!
//! The InputTypes themselves are the translated classes in
//! `core/html/forms` (InputType::CreateView, HTMLInputElement); this module
//! keeps only the form-side ports those classes and the Page call.

use interaction_output::core::editing::editing_behavior::InteractionTextSettings;
use interaction_form_submission::{
    FormSubmissionInput, FormSubmissionTrigger, IFormSubmissionFrame, ImplicitControl,
    OwnedEntryListScope,
};
pub use crate::select_frame::{
    RefreshSelectTextStyleAndContent, ResetSelectControl, SelectAllSelectControl,
    SelectDefaultEventHandler, SelectFinishedParsingChildren, SelectPopupMenuDidClose,
    StopSelectControlAutoscroll,
};
use interaction_event_dispatch::core::dom::events::{
    event::{Event as NativeEvent, EventInit, EventRef},
    event_dispatch_result::DispatchEventResult as NativeDispatchEventResult,
};
use interaction_event_dispatch::core::fileapi::form_data_object::FormDataObject;
use interaction_event_dispatch::core::events::submit_event::{SubmitEvent, SubmitEventInit};
use super::{
    Attribute, HasAttribute, InputTypeContext, InteractionDocument, IsElement, ReadNode,
};
pub use crate::core::html::forms::html_form_element::RequestSubmitError;
use crate::core::html::forms::{
    html_form_element::{FormResetState, FormSubmissionState},
    input_type::{
        ValueMode, ValueModeForType,
    },
};
use crate::core::html::parser::html_parser_idioms::NumberTypeParser as HTMLNumberParser;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};
/// Only native source default-action state and element owners are retained
/// here, keyed by canonical identities. No DOM tree, control value, fragment
/// geometry or selection is copied into these maps.
pub struct DefaultActionState {
    pub(super) controls: Option<Rc<crate::ControlEngines>>,
    pub(crate) input_preferences: interaction_input::host::input_preferences::InputPreferences,
    pub select_controls: select_control::SelectControlState,
    pub numbers: HTMLNumberParser,
    pub validation: super::form_validation::FormValidationState,
    form_resets: FormResetState,
    forms: RefCell<HashMap<dom::Node, Rc<FormSubmissionState>>>,
    form_controls: RefCell<
        HashMap<dom::Node, Rc<RetainedFormControlSubmission>>,
    >,
    pub(super) labels: crate::activation::LabelActivationState,
    pub(crate) spin_buttons: spin_button::SpinButtonState,
}
#[derive(Default)]
pub(crate) struct RetainedFormControlSubmission {
    pub(crate) image_point: Cell<(i32, i32)>,
}
impl DefaultActionState {
    pub(super) fn new(
        temporal: Option<&dyn crate::ITemporalInputEngine>,
        input_preferences: interaction_input::host::input_preferences::InputPreferences,
    ) -> Self {
        let numbers = HTMLNumberParser::FromDoubleConversion(Rc::new(
            foundation::number_conversion::double_conversion::ChromiumDoubleConversion,
        ));
        Self {
            controls: None,
            input_preferences,
            select_controls: Default::default(),
            validation: super::form_validation::FormValidationState::new(numbers.clone(), temporal),
            numbers,
            labels: Default::default(),
            form_controls: RefCell::new(HashMap::new()),
            form_resets: FormResetState::default(),
            forms: RefCell::new(HashMap::new()),
            spin_buttons: Default::default(),
        }
    }
}
impl DefaultActionState {
    pub(super) fn TypeAheadSettings(&self) -> Option<InteractionTextSettings> {
        self.select_controls.TypeAheadSettings()
    }

    fn FormSubmission(
        &self,
        document: &InteractionDocument,
        id: u64,
    ) -> Option<Rc<FormSubmissionState>> {
        let identity = ReadNode(document, id, |document, node, index| {
            IsElement(node, "form").then(|| document.NodeHandle(index))
        })
        .flatten()?;
        Some(self.forms.borrow_mut().entry(identity).or_default().clone())
    }
    pub(crate) fn FormControl(
        &self,
        document: &InteractionDocument,
        id: u64,
    ) -> Option<Rc<RetainedFormControlSubmission>> {
        let identity = ReadNode(document, id, |document, _, index| {
            document.NodeHandle(index)
        })?;
        Some(
            self.form_controls
                .borrow_mut()
                .entry(identity)
                .or_default()
                .clone(),
        )
    }
    /// Document::ExistingAXObjectCache() is present (a turn borrow of the
    /// SelectControlHost).
    pub fn HasExistingAXObjectCache(&self) -> bool {
        self.select_controls.HasExistingAXObjectCache()
    }
}

fn AttributeValue(c: &InputTypeContext<'_>, id: u64, name: &str) -> String {
    Attribute(&c.document, id, name)
}
/// The Blink class HTMLElementFactory constructed element `id` as
/// (`HTMLElementClass`); control behaviour is chosen by it, not by tag strings.
pub fn ElementClass(
    c: &InputTypeContext<'_>,
    id: u64,
) -> crate::core::html::html_element_class::HTMLElementClass {
    use crate::core::html::html_element_class::HTMLElementClass;
    ReadNode(&c.document, id, |_, n, _| {
        if n.Type() == dom::persistent_document::DOMNodeType::kElement
            && n.Namespace() == dom::persistent_document::DOMNamespace::kHTML
        {
            HTMLElementClass::ForHTMLLocalName(n.Name())
        } else {
            HTMLElementClass::Other
        }
    })
    .unwrap_or(HTMLElementClass::Other)
}
// cpp: interaction/input_type.cc:66-90
pub(crate) fn FormOwner(c: &InputTypeContext<'_>, id: u64) -> Option<u64> {
    ReadNode(&c.document, id, |document, _, index| {
        document
            .FormOwner(index)
            .map(|index| document.Node(index).Id())
    })
    .flatten()
}
/// Script and native reset activation select the same Page policy.
pub fn ResetForm(form: u64, c: &InputTypeContext<'_>) {
    let Some(engine) = c.FormResetEngine() else {
        return;
    };
    engine.Reset(&form_reset::FormResetInput {
        form,
        document: c.document.as_ref(),
        state: &c.default_action_state.form_resets,
        emit_mutation: c.emit_mutation.as_ref(),
        frame: c,
    });
}
/// requestSubmit's source admission, shared with the native HTMLFormElement.
/// The subsequent preparation bridge retains the same form transaction state.
pub fn RequestSubmit(
    c: &InputTypeContext<'_>,
    form: u64,
    submitter: Option<u64>,
) -> Result<(), RequestSubmitError> {
    Submit(c, form, submitter, FormSubmissionTrigger::Request, None)
}
/// HTMLFormElement::requestSubmit and FormData(form, submitter) share the
/// same checks, in source order. No listener runs during this DOM read.
pub fn CheckSubmitter(
    document: &dom::Document,
    form: u64,
    control: u64,
) -> Result<(), RequestSubmitError> {
    let index = document.FindNodeById(control).ok_or(RequestSubmitError::NotSubmitButton)?;
    if !document.IsFormControlElement(index) || !document.CanBeSuccessfulSubmitButton(index) {
        return Err(RequestSubmitError::NotSubmitButton);
    }
    if document.FormOwner(index).map(|owner| document.Node(owner).Id()) != Some(form) {
        return Err(RequestSubmitError::NotOwnedByForm);
    }
    Ok(())
}

pub fn SubmitFromScript(
    c: &InputTypeContext<'_>,
    form: u64,
    submitter: Option<u64>,
) -> Result<(), RequestSubmitError> {
    Submit(c, form, submitter, FormSubmissionTrigger::Script, None)
}

pub(crate) fn PrepareForSubmission(c: &InputTypeContext<'_>, form: u64, submitter: u64) {
    let _ = Submit(c, form, Some(submitter), FormSubmissionTrigger::Activation, None);
}

fn Submit(
    c: &InputTypeContext<'_>,
    form: u64,
    submitter: Option<u64>,
    trigger: FormSubmissionTrigger,
    event: Option<&EventRef>,
) -> Result<(), RequestSubmitError> {
    let engine = c.FormSubmissionEngine().ok_or(RequestSubmitError::Unavailable)?;
    engine.Submit(&FormSubmissionInput {
        form, submitter, trigger,
        frame: &SubmissionFrame { c, form, event },
    })
}

struct SubmissionFrame<'a, 'b> {
    c: &'a InputTypeContext<'b>,
    form: u64,
    event: Option<&'a EventRef>,
}

impl IFormSubmissionFrame for SubmissionFrame<'_, '_> {
    fn State(&self) -> Option<Rc<FormSubmissionState>> {
        self.c.default_action_state.FormSubmission(&self.c.document, self.form)
    }
    fn IsConnected(&self) -> bool {
        ReadNode(&self.c.document, self.form, |document, _, index| {
            document.IsActive() && document.IsConnectedToDocument(index)
        }).unwrap_or(false)
    }
    fn IsSandboxed(&self) -> bool {
        ReadNode(&self.c.document, self.form, |document, _, _| {
            document.SecurityContext().IsSandboxed(weborigin::security::SandboxFlags::FORMS)
        }).unwrap_or(true)
    }
    fn CheckSubmitter(&self, control: u64) -> Result<(), RequestSubmitError> {
        CheckSubmitter(self.c.document.borrow().GetDocument(), self.form, control)
    }
    fn ListedElements(&self) -> Rc<Vec<u64>> {
        ListedControlIds(self.c, self.form)
    }
    fn ImplicitControl(&self, control: u64) -> ImplicitControl {
        ReadNode(&self.c.document, control, |document, _, index| {
            if !document.IsFormControlElement(index) {
                return ImplicitControl::Other;
            }
            if document.CanBeSuccessfulSubmitButton(index) {
                return ImplicitControl::SubmitButton { disabled: document.IsDisabledFormControl(index) };
            }
            if document.InputType(index).is_some_and(dom::persistent_document::DOMInputType::IsTextFieldInputType) {
                return ImplicitControl::Trigger;
            }
            ImplicitControl::Other
        }).unwrap_or(ImplicitControl::Other)
    }
    fn DispatchSimulatedClick(&self, control: u64) {
        match self.event {
            Some(event) => self.c.host.DispatchSimulatedClick(control, event),
            None => self.c.host.DispatchSimulatedClickWithoutEvent(control),
        }
    }
    fn ForceUserValid(&self, control: u64) {
        let mut owner = self.c.document.borrow_mut();
        let document = owner.GetDocumentMut();
        if let Some(index) = document.FindNodeById(control) {
            if document.ClassSupportsFormStateRestore(index) {
                document.ForceControlUserValid(index);
            }
        }
    }
    fn SkipValidation(&self, submitter: Option<u64>) -> bool {
        HasAttribute(&self.c.document, self.form, "novalidate")
            || submitter.is_some_and(|control| HasAttribute(&self.c.document, control, "formnovalidate"))
    }
    fn ValidateInteractively(&self) -> bool {
        use interaction_form_validation::ValidationTarget;
        match super::form_validation::CheckValidity(self.c, ValidationTarget::Form(self.form), true) {
            Ok(valid) => valid,
            Err(error) => {
                if let Some(callback) = &self.c.submit_form {
                    callback(Err(FormDataAdmission::NeedsValidation(error)));
                }
                false
            }
        }
    }
    fn DispatchSubmit(&self, submitter: Option<u64>) -> bool {
        let (c, form) = (self.c, self.form);
        let init = SubmitEventInit {
            event_init: EventInit {
                bubbles: true,
                cancelable: true,
                composed: false,
            },
            submitter: submitter.and_then(|submitter| c.event_targets.ResolveTarget(submitter)),
        };
        let submit = EventRef::new(SubmitEvent::Create("submit", &init, c.clock.as_ref()));
        c.DispatchEvent(form, submit) == NativeDispatchEventResult::kNotCanceled
    }
    fn Schedule(&self, state: &Rc<FormSubmissionState>, submitter: Option<u64>) {
        let (c, form) = (self.c, self.form);
        // Source cc:915-916: release is_submitting before flushing dialog events.
        let _dialog_scope = c.host.BeginEventQueueScope();
        let submit_scope = state.EnterOwnedSubmission();
        let task_token = state.BeginScheduledSubmission();
        // FormSubmission::Create cc:262-272: dialog returns before entry-list
        // construction, so neither formdata nor URL/body encoding runs.
        let method = submitter
            .filter(|submitter| HasAttribute(&c.document, *submitter, "formmethod"))
            .map(|submitter| AttributeValue(c, submitter, "formmethod"))
            .unwrap_or_else(|| AttributeValue(c, form, "method"));
        if crate::core::loader::form_submission::FormSubmissionAttributes::ParseMethod(
            &method,
        ) == crate::core::html::forms::html_form_element::SubmitMethod::Dialog
        {
            CloseFormDialog(c, form, submitter);
            return;
        }
        if self.IsSandboxed() { return; }
        // The typed entry-list continuation carries source ownership through
        // lifecycle preparation; FrameLoader performs target scheduling only once.
        if let Some(callback) = &c.submit_form {
            let encoding = ReadNode(&c.document, form, |document, node, _| {
                interaction_event_dispatch::core::fileapi::form_data::FormData::EncodingFromAcceptCharset(
                    node.FindAttribute("accept-charset")
                        .map_or("", |attribute| attribute.value.as_str()),
                    document.EncodingName(),
                )
            })
            .unwrap_or("UTF-8");
            let mut prepared = PrepareFormEntryList(c, form, submitter, encoding);
            if let Ok(Some(prepared)) = &mut prepared {
                let token = match prepared {
                    PrepareFormEntryListResult::Ready(pending) => &mut pending.token,
                    PrepareFormEntryListResult::NeedsLifecycle(token) => token,
                };
                token.submission_scope = Some(submit_scope.clone());
                token.task_token = Some(task_token);
            }
            callback(prepared);
        }
    }
}

/// HTMLFormElement::SubmitDialog cc:875-879. Ordinary ancestors, including
/// the nearest closed dialog, are selected by the DOM owner. Closing itself
/// uses the existing source dialog lifecycle and queued close event.
pub fn CloseFormDialog(c: &InputTypeContext<'_>, form: u64, submitter: Option<u64>) {
    let dialog = ReadNode(&c.document, form, |document, _, index| {
        let mut parent = document.Node(index).Parent();
        while let Some(index) = parent {
            let node = document.Node(index);
            if IsElement(node, "dialog") {
                return Some(node.Id());
            }
            parent = node.Parent();
        }
        None
    })
    .flatten();
    let Some(dialog) = dialog else {
        return;
    };
    let result = submitter
        .and_then(|submitter| {
            ReadNode(&c.document, submitter, |_, node, _| {
                if IsElement(node, "input")
                    && node
                        .FindAttribute("type")
                        .is_some_and(|attribute| attribute.value.eq_ignore_ascii_case("image"))
                {
                    let point = c
                        .default_action_state
                        .FormControl(&c.document, submitter)
                        .map_or((0, 0), |state| state.image_point.get());
                    Rc::from(
                        format!("{},{}", point.0, point.1)
                            .encode_utf16()
                            .collect::<Vec<_>>(),
                    )
                } else {
                    Rc::from(node.AttributeValueUTF16Slice("value").unwrap_or_default())
                }
            })
        })
        .unwrap_or_else(|| Rc::from([]));
    c.host.CloseDialog(dialog, result);
}

// cpp: interaction/input_type.cc:442-466
pub fn IsDisabledFormControl(document: &InteractionDocument, id: u64) -> bool {
    ReadNode(document, id, |document, _, index| {
        document.IsDisabledFormControl(index)
    })
    .unwrap_or(false)
}
// cpp: interaction/input_type.cc:468-473
pub fn IsTextField(document: &InteractionDocument, id: u64) -> bool {
    ReadNode(document, id, |document, node, index| {
        node.IsHTMLElement("textarea")
            || document
                .InputType(index)
                .is_some_and(dom::persistent_document::DOMInputType::IsTextFieldInputType)
    })
    .unwrap_or(false)
}

/// HTMLFormElement::SubmitImplicitly(event, from_implicit_submission_trigger)
/// for `form`; `event` is the event the control's default handler received.
pub fn SubmitImplicitly(
    c: &InputTypeContext<'_>,
    form: u64,
    event: Option<EventRef>,
    from_implicit_submission_trigger: bool,
) {
    let _ = Submit(
        c, form, None,
        FormSubmissionTrigger::Implicit { from_trigger: from_implicit_submission_trigger },
        event.as_ref(),
    );
}

pub(super) fn ListedControlIds(c: &InputTypeContext<'_>, form: u64) -> Rc<Vec<u64>> {
    ReadNode(&c.document, form, |document, _, index| {
        document.ListedFormControlNodeIds(index)
    }).unwrap_or_default()
}

pub(super) fn InputValueMode(
    kind: dom::persistent_document::DOMInputType,
) -> dom::input_value::DOMInputValueMode {
    use dom::input_value::DOMInputValueMode as M;
    match ValueModeForType(SourceType(kind)) {
        ValueMode::kValue => M::Value,
        ValueMode::kDefault => M::Default,
        ValueMode::kDefaultOn => M::DefaultOn,
        ValueMode::kFilename => M::Filename,
    }
}

impl form_reset::IFormResetFrame for InputTypeContext<'_> {
    fn DispatchReset(&self, form: u64) -> bool {
        let reset = NativeEvent::CreateCancelableBubble("reset", self.clock.as_ref());
        self.DispatchEvent(form, EventRef::new(reset)) == NativeDispatchEventResult::kNotCanceled
    }
    fn InputValueMode(
        &self,
        kind: dom::persistent_document::DOMInputType,
    ) -> dom::input_value::DOMInputValueMode {
        InputValueMode(kind)
    }
    fn DidResetControlValue(&self, node: u64) {
        self.host.DidResetControlValue(node);
    }
    fn ResetSelect(&self, node: u64) {
        ResetSelectControl(self, node);
    }
    fn CancelActiveTool(&self, form: u64) {
        self.EmitOutput(interaction_output::ChromeEffect::CancelActiveScriptTool {
            document: self.DocumentIdentity(),
            form,
        });
    }
    fn FormElementReset(&self, form: u64) {
        if self.default_action_state.select_controls.HasHost() {
            self.EmitOutput(interaction_output::ChromeEffect::DidResetFormElement {
                document: self.DocumentIdentity(),
                form,
            });
        }
    }
}

pub use input_values::kind::SourceType;

/// Missing source payload/lifecycle input; no fallback data is synthesized.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormDataAdmission {
    Unavailable,
    NotAForm { node: u64 },
    NeedsFormDataLayout { control: u64 },
    NeedsFileList { control: u64 },
    NeedsImageCoordinates { control: u64 },
    StaleSubmission { form: u64 },
    NeedsValidation(super::form_validation::ValidationRequired),
}
/// The frame task retains the submission version and the source Document.
/// Form attachment is checked synchronously by FinishEntryList, including
/// after formdata dispatch (html_form_element.cc:892-899,942-952).
#[derive(Clone, Debug)]
pub struct FormSubmissionScheduling {
    pub task: crate::core::html::forms::html_form_element::FormSubmissionTaskToken,
    pub document_token: [u64; 2],
}
/// A source form submission's stable identity across lifecycle preparation.
/// Values remain on the live DOM until the entry-list append stage.
#[derive(Clone)]
pub struct FormSubmissionToken {
    identity: dom::Node,
    document_token: [u64; 2],
    require_active_connected: bool,
    task_token:
        Option<crate::core::html::forms::html_form_element::FormSubmissionTaskToken>,
    form: u64,
    submitter: Option<u64>,
    encoding: Rc<str>,
    state: Rc<FormSubmissionState>,
    submission_scope: Option<
        Rc<crate::core::html::forms::html_form_element::OwnedFormSubmissionScope>,
    >,
}
impl FormSubmissionToken {
    pub fn SubmissionScope(
        &self,
    ) -> Option<
        Rc<crate::core::html::forms::html_form_element::OwnedFormSubmissionScope>,
    > {
        self.submission_scope.clone()
    }
    pub fn Scheduling(&self) -> Option<FormSubmissionScheduling> {
        Some(FormSubmissionScheduling {
            task: self.task_token.clone()?,
            document_token: self.document_token,
        })
    }
    pub fn Form(&self) -> u64 {
        self.form
    }
    pub fn Submitter(&self) -> Option<u64> {
        self.submitter
    }
    pub fn Encoding(&self) -> &str {
        &self.encoding
    }
    fn IsCurrent(&self, c: &InputTypeContext<'_>) -> bool {
        ReadNode(&c.document, self.form, |document, node, index| {
            document.Token() == self.document_token
                && document.NodeHandle(index) == self.identity
                && IsElement(node, "form")
                && (!self.require_active_connected
                    || (document.IsActive() && document.IsConnectedToDocument(index)))
        })
        .unwrap_or(false)
    }
}
impl std::fmt::Debug for FormSubmissionToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FormSubmissionToken")
            .field("form", &self.form)
            .field("submitter", &self.submitter)
            .finish()
    }
}
/// Single-use entry-list continuation. Clones retain one source transaction;
/// only its first Finish can consume the mutable formdata owner.
#[derive(Clone)]
pub struct PendingFormEntryList {
    token: FormSubmissionToken,
    entries: Rc<Cell<Option<EntryTransaction>>>,
}

/// Only the form guard and completed values cross the handoff. Dispatch
/// after the DOM and geometry borrows have ended, still inside the guard.
struct EntryTransaction {
    _scope: OwnedEntryListScope,
    data: form_data::FormData,
}
impl EntryTransaction {
    fn Dispatch(self, c: &InputTypeContext<'_>, form: u64) -> Rc<FormDataObject> {
        let data = FormDataObject::new(self.data);
        c.host.DispatchFormData(form, data.clone());
        data
    }
}

impl PendingFormEntryList {
    pub fn Token(&self) -> &FormSubmissionToken {
        &self.token
    }
    pub fn Form(&self) -> u64 {
        self.token.Form()
    }
    pub fn Submitter(&self) -> Option<u64> {
        self.token.Submitter()
    }
}
impl std::fmt::Debug for PendingFormEntryList {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PendingFormEntryList")
            .field("token", &self.token)
            .finish()
    }
}
#[derive(Clone, Debug)]
pub enum PrepareFormEntryListResult {
    Ready(PendingFormEntryList),
    NeedsLifecycle(FormSubmissionToken),
}
/// FormData::Create validates its optional submitter without preparing or
/// dispatching a form submission. Both paths share the source entry loop.
pub fn PrepareFormData(
    c: &InputTypeContext<'_>,
    form: u64,
    submitter: Option<u64>,
) -> Result<
    PrepareFormEntryListResult,
    interaction_event_dispatch::core::fileapi::form_data_object::FormDataConstructionError,
> {
    use interaction_event_dispatch::core::fileapi::form_data_object::FormDataConstructionError as E;
    if !ReadNode(&c.document, form, |_, node, _| IsElement(node, "form")).unwrap_or(false) {
        return Err(E::TypeError("The specified element is not a form element."));
    }
    if let Some(submitter) = submitter {
        CheckSubmitter(c.document.borrow().GetDocument(), form, submitter)
            .map_err(|error| match error {
                RequestSubmitError::NotOwnedByForm => E::NotFound(error.message()),
                _ => E::TypeError(error.message()),
            })?;
    }
    PrepareFormEntryListForPurpose(c, form, submitter, "UTF-8", false)
        .map_err(FormDataConstructionErrorFor)?
        .ok_or(E::InvalidState("The form is constructing entry list."))
}
pub fn FormDataConstructionErrorFor(
    error: FormDataAdmission,
) -> interaction_event_dispatch::core::fileapi::form_data_object::FormDataConstructionError {
    use interaction_event_dispatch::core::fileapi::form_data_object::FormDataConstructionError as E;
    match error {
        FormDataAdmission::Unavailable => E::InvalidState("Form data construction is unavailable."),
        FormDataAdmission::NotAForm { .. } => {
            E::TypeError("The specified element is not a form element.")
        }
        FormDataAdmission::StaleSubmission { .. } => {
            E::InvalidState("The form's Document changed during entry construction.")
        }
        FormDataAdmission::NeedsFormDataLayout { .. } => {
            E::InvalidState("FormData requires current form layout.")
        }
        FormDataAdmission::NeedsFileList { .. } => {
            E::InvalidState("FormData requires the input's FileList.")
        }
        FormDataAdmission::NeedsImageCoordinates { .. } => {
            E::InvalidState("FormData requires the image submitter's coordinates.")
        }
        FormDataAdmission::NeedsValidation(_) => {
            E::InvalidState("FormData entry construction cannot require constraint validation.")
        }
    }
}
pub fn PrepareFormEntryList(
    c: &InputTypeContext<'_>,
    form: u64,
    submitter: Option<u64>,
    encoding: &str,
) -> Result<Option<PrepareFormEntryListResult>, FormDataAdmission> {
    PrepareFormEntryListForPurpose(c, form, submitter, encoding, true)
}
fn PrepareFormEntryListForPurpose(
    c: &InputTypeContext<'_>,
    form: u64,
    submitter: Option<u64>,
    encoding: &str,
    require_active_connected: bool,
) -> Result<Option<PrepareFormEntryListResult>, FormDataAdmission> {
    let state = c
        .default_action_state
        .FormSubmission(&c.document, form)
        .ok_or(FormDataAdmission::NotAForm { node: form })?;
    let (identity, document_token) = ReadNode(&c.document, form, |document, _, index| {
        (document.NodeHandle(index), document.Token())
    })
    .ok_or(FormDataAdmission::NotAForm { node: form })?;
    ResumeFormEntryList(
        c,
        FormSubmissionToken {
            identity,
            document_token,
            require_active_connected,
            task_token: None,
            form,
            submitter,
            encoding: Rc::from(encoding),
            state,
            submission_scope: None,
        },
    )
}
pub fn ResumeFormEntryList(
    c: &InputTypeContext<'_>,
    token: FormSubmissionToken,
) -> Result<Option<PrepareFormEntryListResult>, FormDataAdmission> {
    if !token.IsCurrent(c) {
        return Err(FormDataAdmission::StaleSubmission { form: token.form });
    }
    let entries = match BuildEntries(c, &token.state, token.form, token.submitter, &token.encoding) {
        // The embedding updates lifecycle outside the Interaction/Layout borrow.
        // Retry with live controls and the same Document identity.
        Err(FormDataAdmission::NeedsFormDataLayout { .. }) => {
            return Ok(Some(PrepareFormEntryListResult::NeedsLifecycle(token)));
        }
        result => result?,
    };
    Ok(entries.map(|entries| {
        PrepareFormEntryListResult::Ready(PendingFormEntryList {
            token,
            entries: Rc::new(Cell::new(Some(entries))),
        })
    }))
}
pub fn FinishEntryList(
    c: &InputTypeContext<'_>,
    pending: PendingFormEntryList,
) -> Result<Rc<interaction_event_dispatch::core::fileapi::form_data::FormData>, FormDataAdmission> {
    Ok(Rc::new(DispatchEntryList(c, pending)?.IntoData()))
}

pub fn DispatchEntryList(
    c: &InputTypeContext<'_>,
    pending: PendingFormEntryList,
) -> Result<Rc<FormDataObject>, FormDataAdmission> {
    let entries = pending.entries.take().ok_or(FormDataAdmission::StaleSubmission {
        form: pending.token.form,
    })?;
    if !pending.token.IsCurrent(c) {
        return Err(FormDataAdmission::StaleSubmission {
            form: pending.token.form,
        });
    }
    let data = entries.Dispatch(c, pending.token.form);
    if !pending.token.IsCurrent(c) {
        return Err(FormDataAdmission::StaleSubmission {
            form: pending.token.form,
        });
    }
    Ok(data)
}

/// The Navigation API supplies its encoding and has no submitter.
pub fn PrepareNavigationEntries(
    c: &InputTypeContext<'_>,
    form: u64,
    encoding: &str,
) -> Result<Option<PrepareFormEntryListResult>, FormDataAdmission> {
    PrepareFormEntryListForPurpose(c, form, None, encoding, false)
}

fn BuildEntries(
    c: &InputTypeContext<'_>,
    state: &Rc<FormSubmissionState>,
    form: u64,
    submitter: Option<u64>,
    encoding: &str,
) -> Result<Option<EntryTransaction>, FormDataAdmission> {
    use form_data::FormDataError;
    let Some(engine) = c.FormDataEngine() else {
        return Err(FormDataAdmission::Unavailable);
    };
    let Some(scope) = state.clone().EnterEntryList() else {
        return Ok(None);
    };
    let controls = ListedControlIds(c, form);
    let owner = c.document.borrow();
    let data = engine.Construct(&form_data::FormDataInput {
        document: owner.GetDocument(),
        form,
        controls: &controls,
        submitter,
        encoding,
        frame: c,
    }).map_err(|error| match error {
        FormDataError::NeedsLayout { control } => FormDataAdmission::NeedsFormDataLayout { control },
        FormDataError::NeedsFileList { control } => FormDataAdmission::NeedsFileList { control },
        FormDataError::NeedsImageCoordinates { control } => FormDataAdmission::NeedsImageCoordinates { control },
    })?;
    Ok(Some(EntryTransaction { _scope: scope, data }))
}

impl form_data::IFormDataFrame for InputTypeContext<'_> {
    fn LayoutIsCurrent(&self) -> bool {
        let owner = self.document.borrow();
        let style = owner.GetDocument().StyleState();
        self.host.HasEditingGeometry()
            && self.host.EditingGeometryRevision() == Some(owner.GetMeasurementGeometryRevision())
            && !style.all_dirty
            && style.changes.is_empty()
            && style.geometry_input_nodes.is_empty()
            && style.editing_input_nodes.is_empty()
            && self.host.AssertEditingGeometryPrepared()
    }

    fn HardWrappedValue(&self, editor: u64) -> Option<Rc<[u16]>> {
        self.host.TextControlValueWithHardLineBreaks(editor).flatten()
    }

    fn ImageCoordinates(&self, control: u64) -> Option<(i32, i32)> {
        self.default_action_state
            .FormControl(&self.document, control)
            .map(|state| state.image_point.get())
    }
}
