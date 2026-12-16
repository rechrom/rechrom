//! HTMLTextAreaElement, HTMLButtonElement, HTMLFormElement and
//! HTMLLabelElement (Blink core/html/forms) behind their generated
//! `<Name>Impl` traits, the HTMLFormControlElement form submission
//! attributes shared with HTMLInputElement, and HTMLFormElement::
//! requestSubmit's submitter checks. The [Reflect] attributes are the
//! generated defaults; the control value, validity and selection members
//! use the same DOM owner, deferred validity work and selection door as
//! HTMLInputElement (`input_element`). Form submission itself (submit /
//! requestSubmit) and the form-controls collection are host members of the
//! facade (the SubmitFormHandler door, the live collection table).

use dom::dom_mutation::{DOMMutation, DOMMutationType};
use dom::{DOMInputType, Document};
use javascript::javascript_runtime::{HostObjectRef, HostResult};
use webapi_bindings::host_result::type_error;
use webapi_bindings::idl::{DOMString, IDLResult, Reflection};

use crate::bindings::{HTMLElementBinding, Pending};
use crate::idl::{
    HTMLButtonElementImpl, HTMLFormElementImpl, HTMLLabelElementImpl, HTMLTextAreaElementImpl,
};
use crate::text_control_selection::{SelectionField, SelectionRequest};

// cpp: core/loader/form_submission.cc:113-121 ParseEncodingType.
pub(crate) fn ParseEncodingType(value: &str) -> &'static str {
    if value.eq_ignore_ascii_case("multipart/form-data") {
        "multipart/form-data"
    } else if value.eq_ignore_ascii_case("text/plain") {
        "text/plain"
    } else {
        "application/x-www-form-urlencoded"
    }
}

// cpp: core/loader/form_submission.cc:128-153 ParseMethodType and
// MethodString.
pub(crate) fn ParseMethod(value: &str) -> &'static str {
    if value.eq_ignore_ascii_case("post") {
        "post"
    } else if value.eq_ignore_ascii_case("dialog") {
        "dialog"
    } else {
        "get"
    }
}

// cpp: html_form_control_element_with_state.cc:38-145 AutoCompleteCategory,
// GetAutoCompleteCategory and GetMaxTokensForCategory.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum AutofillCategory {
    None,
    Off,
    Automatic,
    Normal,
    Contact,
    Credential,
}

fn AutoCompleteCategory(token: &str) -> AutofillCategory {
    match token {
        "off" => AutofillCategory::Off,
        "on" => AutofillCategory::Automatic,
        "name" | "honorific-prefix" | "given-name" | "additional-name" | "family-name"
        | "honorific-suffix" | "nickname" | "organization-title" | "username"
        | "new-password" | "current-password" | "one-time-code" | "organization"
        | "street-address" | "address-line1" | "address-line2" | "address-line3"
        | "address-level4" | "address-level3" | "address-level2" | "address-level1"
        | "country" | "country-name" | "postal-code" | "cc-name" | "cc-given-name"
        | "cc-additional-name" | "cc-family-name" | "cc-number" | "cc-exp"
        | "cc-exp-month" | "cc-exp-year" | "cc-csc" | "cc-type" | "transaction-currency"
        | "transaction-amount" | "language" | "bday" | "bday-day" | "bday-month"
        | "bday-year" | "sex" | "url" | "photo" => AutofillCategory::Normal,
        "tel" | "tel-country-code" | "tel-national" | "tel-area-code" | "tel-local"
        | "tel-local-prefix" | "tel-local-suffix" | "tel-extension" | "email" | "impp" => {
            AutofillCategory::Contact
        }
        "webauthn" => AutofillCategory::Credential,
        _ => AutofillCategory::None,
    }
}

fn MaxTokensForCategory(category: AutofillCategory) -> usize {
    match category {
        AutofillCategory::None => 0,
        AutofillCategory::Off | AutofillCategory::Automatic => 1,
        AutofillCategory::Normal => 3,
        AutofillCategory::Contact => 4,
        AutofillCategory::Credential => 5,
    }
}

impl HTMLElementBinding<'_> {
    /// The document's URL (Document::Url).
    pub(crate) fn DocumentURL(&self) -> DOMString {
        DOMString::Text(self.document.DocumentURL().into())
    }

    // cpp: html_form_control_element.cc:82-88 formAction: the document's
    // URL for a missing or empty formaction, else the completed URL.
    pub(crate) fn FormAction(&self) -> IDLResult<DOMString> {
        match self.Node().AttributeValueUTF16("formaction") {
            Some(action) if !action.is_empty() => Ok(self.CompleteURL(&action)),
            _ => Ok(self.DocumentURL()),
        }
    }
    // cpp: html_form_control_element.cc:94-100 formEnctype.
    pub(crate) fn FormEnctype(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(
            self.AttributeText("formenctype")
                .map_or("", |value| ParseEncodingType(&value))
                .into(),
        ))
    }
    // cpp: html_form_control_element.cc:106-113 formMethod.
    pub(crate) fn FormMethod(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(
            self.AttributeText("formmethod")
                .map_or("", |value| ParseMethod(&value))
                .into(),
        ))
    }

    // cpp: html_form_control_element_with_state.cc:154-308
    // IDLExposedAutofillValue (the HTML autofill processing model's
    // IDL-exposed autofill value); the input's hidden type wears the
    // autofill anchor mantle (IsWearingAutofillAnchorMantle).
    pub(crate) fn IDLExposedAutofill(&self) -> IDLResult<DOMString> {
        let empty = Ok(DOMString::default());
        let Some(value) = self.AttributeText("autocomplete") else {
            return empty;
        };
        let lowered = value.to_ascii_lowercase();
        let tokens: Vec<&str> = lowered
            .split(|c: char| matches!(c, '\t' | '\n' | '\x0C' | '\r' | ' '))
            .filter(|token| !token.is_empty())
            .collect();
        if tokens.is_empty() {
            return empty;
        }
        let mut index = tokens.len() - 1;
        let field = tokens[index];
        let mut category = AutoCompleteCategory(field);
        let max_tokens = MaxTokensForCategory(category);
        if category == AutofillCategory::None || tokens.len() > max_tokens {
            return empty;
        }
        let anchor_mantle = self.Node().IsHTMLElement("input")
            && self
                .AttributeText("type")
                .is_some_and(|kind| kind.eq_ignore_ascii_case("hidden"));
        if matches!(category, AutofillCategory::Off | AutofillCategory::Automatic) && anchor_mantle {
            return empty;
        }
        if category == AutofillCategory::Off {
            return Ok(DOMString::Text("off".into()));
        }
        if category == AutofillCategory::Automatic {
            return Ok(DOMString::Text("on".into()));
        }
        let mut idl_value = field.to_string();
        if category == AutofillCategory::Credential && index != 0 {
            index -= 1;
            category = AutoCompleteCategory(tokens[index]);
            if category != AutofillCategory::Normal && category != AutofillCategory::Contact {
                return empty;
            }
            if index > MaxTokensForCategory(category) - 1 {
                return empty;
            }
            idl_value = format!("{} {idl_value}", tokens[index]);
        }
        if index != 0 {
            index -= 1;
            if category == AutofillCategory::Contact
                && ["home", "work", "mobile", "fax", "pager"].contains(&tokens[index])
            {
                idl_value = format!("{} {idl_value}", tokens[index]);
                if index == 0 {
                    return Ok(DOMString::Text(idl_value));
                }
                index -= 1;
            }
            if ["shipping", "billing"].contains(&tokens[index]) {
                idl_value = format!("{} {idl_value}", tokens[index]);
                if index == 0 {
                    return Ok(DOMString::Text(idl_value));
                }
                index -= 1;
            }
            if index != 0 || !tokens[index].starts_with("section-") {
                return empty;
            }
            idl_value = format!("{} {idl_value}", tokens[index]);
        }
        Ok(DOMString::Text(idl_value))
    }

    /// ListedElement::formForBinding: the form owner.
    pub(crate) fn FormOwner(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(self
            .document
            .FormOwner(self.index)
            .map(|form| self.NodeReference(form)))
    }

    /// HTMLTextAreaElement's cols / rows (text_area_element.cc:294-315):
    /// the non-negative integer when it is in 1..=2147483647, else the
    /// default.
    fn TextAreaDimension(&self, name: &str, default: u32) -> u32 {
        match self.ReflectedUnsignedLong(name) {
            Ok(value) if value > 0 && self.Node().AttributeValueUTF16(name).is_some() => value,
            _ => default,
        }
    }
}

// cpp: html_text_area_element.cc:89-90 kDefaultRows / kDefaultCols.
const DEFAULT_ROWS: u32 = 2;
const DEFAULT_COLS: u32 = 20;

#[allow(unused_variables)]
impl HTMLTextAreaElementImpl for HTMLElementBinding<'_> {
    fn cols(&self) -> IDLResult<u32> {
        Ok(self.TextAreaDimension("cols", DEFAULT_COLS))
    }
    // cpp: html_text_area_element.cc:814-817 setCols.
    fn setCols(&mut self, value: u32) -> IDLResult<()> {
        let value = if value == 0 || value > i32::MAX as u32 { DEFAULT_COLS } else { value };
        self.SetAttribute("cols", DOMString::Text(value.to_string()))
    }
    fn rows(&self) -> IDLResult<u32> {
        Ok(self.TextAreaDimension("rows", DEFAULT_ROWS))
    }
    // cpp: html_text_area_element.cc:819-822 setRows.
    fn setRows(&mut self, value: u32) -> IDLResult<()> {
        let value = if value == 0 || value > i32::MAX as u32 { DEFAULT_ROWS } else { value };
        self.SetAttribute("rows", DOMString::Text(value.to_string()))
    }
    fn formForBinding(&self) -> IDLResult<Option<HostObjectRef>> {
        self.FormOwner()
    }
    fn IDLExposedAutofillValue(&self) -> IDLResult<DOMString> {
        self.IDLExposedAutofill()
    }
    // cpp: html_form_control_element_with_state.cc:310-313.
    fn setIDLExposedAutofillValue(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetAttribute("autocomplete", value)
    }
    // HTMLTextAreaElement::FormControlType: "textarea".
    fn r#type(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text("textarea".into()))
    }
    // cpp: html_text_area_element.cc:687-701 defaultValue (the child Text
    // nodes' data) / setDefaultValue (setTextContent).
    fn defaultValue(&self) -> IDLResult<DOMString> {
        Ok(self.ChildTextContent())
    }
    fn setDefaultValue(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetTextContent(value)
    }
    // HTMLTextAreaElement::value / setValue on the DOM control-state owner
    // (the same kSetControlValue as HTMLInputElement).
    fn valueForBinding(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Units(self.document.ControlValueUTF16(self.index)))
    }
    fn setValueForBinding(&mut self, value: DOMString) -> IDLResult<()> {
        self.Mutate(DOMMutation {
            mutation_type: DOMMutationType::kSetControlValue,
            target_node_id: self.receiver,
            value: value.ToText(),
            utf16_value: value.Units(),
            ..Default::default()
        })
    }
    // HTMLTextAreaElement::textLength: the value's length.
    fn textLength(&self) -> IDLResult<u32> {
        Ok(self.document.ControlValueUTF16(self.index).len() as u32)
    }

    fn willValidate(&self) -> IDLResult<bool> {
        self.DeferValidityRead("willValidate")
    }
    fn validationMessage(&self) -> IDLResult<DOMString> {
        self.DeferValidityRead("validationMessage")
    }
    fn checkValidity(&mut self) -> IDLResult<bool> {
        self.Defer(Pending::CheckValidity { report: false })
    }
    fn reportValidity(&mut self) -> IDLResult<bool> {
        self.Defer(Pending::CheckValidity { report: true })
    }
    fn setCustomValidity(&mut self, error: DOMString) -> IDLResult<()> {
        self.DeferSetCustomValidity(error)
    }

    fn select(&mut self) -> IDLResult<()> {
        self.DeferSelection(SelectionRequest::Select)
    }
    fn selectionStart(&self) -> IDLResult<u32> {
        self.DeferSelection(SelectionRequest::Get {
            field: SelectionField::Start,
            nullable: false,
        })
    }
    fn setSelectionStart(&mut self, value: u32) -> IDLResult<()> {
        self.DeferSelection(SelectionRequest::SetStart(value))
    }
    fn selectionEnd(&self) -> IDLResult<u32> {
        self.DeferSelection(SelectionRequest::Get {
            field: SelectionField::End,
            nullable: false,
        })
    }
    fn setSelectionEnd(&mut self, value: u32) -> IDLResult<()> {
        self.DeferSelection(SelectionRequest::SetEnd(value))
    }
    fn selectionDirection(&self) -> IDLResult<DOMString> {
        self.DeferSelection(SelectionRequest::Get {
            field: SelectionField::Direction,
            nullable: false,
        })
    }
    fn setSelectionDirection(&mut self, value: DOMString) -> IDLResult<()> {
        self.DeferSelection(SelectionRequest::SetDirection(value))
    }
    // TextControlElement::setRangeText (text_control_element.cc:406-479).
    fn setRangeText(&mut self, replacement: DOMString) -> IDLResult<()> {
        self.DeferSelection(SelectionRequest::SetRangeText {
            replacement,
            range: None,
            mode: crate::text_control_selection::SelectionMode::Preserve,
        })
    }
    fn setRangeText_1(
        &mut self,
        replacement: DOMString,
        start: u32,
        end: u32,
        selectionMode: crate::text_control_selection::SelectionMode,
    ) -> IDLResult<()> {
        crate::text_control_selection::CheckRangeTextBounds(start, end)?;
        self.DeferSelection(SelectionRequest::SetRangeText {
            replacement,
            range: Some((start, end)),
            mode: selectionMode,
        })
    }
    fn setSelectionRangeForBinding(
        &mut self,
        start: u32,
        end: u32,
        direction: Option<DOMString>,
    ) -> IDLResult<()> {
        self.DeferSelection(SelectionRequest::SetRange {
            start,
            end,
            direction,
        })
    }
}

#[allow(unused_variables)]
impl HTMLButtonElementImpl for HTMLElementBinding<'_> {
    fn formForBinding(&self) -> IDLResult<Option<HostObjectRef>> {
        self.FormOwner()
    }
    fn formAction(&self) -> IDLResult<DOMString> {
        self.FormAction()
    }
    fn setFormAction(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetAttribute("formaction", value)
    }
    fn formEnctype(&self) -> IDLResult<DOMString> {
        self.FormEnctype()
    }
    fn setFormEnctype(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetAttribute("formenctype", value)
    }
    fn formMethod(&self) -> IDLResult<DOMString> {
        self.FormMethod()
    }
    fn setFormMethod(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetAttribute("formmethod", value)
    }
    // cpp: html_button_element.cc:82-125 type: the type attribute's
    // reset / button / submit keyword, submit for any other value (button
    // when a command / commandfor attribute is present).
    fn r#type(&self) -> IDLResult<DOMString> {
        let value = self.AttributeText("type").unwrap_or_default();
        let keyword = ["reset", "button", "submit"]
            .into_iter()
            .find(|keyword| keyword.eq_ignore_ascii_case(&value))
            .unwrap_or_else(|| {
                if self.Node().AttributeValueUTF16("command").is_some()
                    || self.Node().AttributeValueUTF16("commandfor").is_some()
                {
                    "button"
                } else {
                    "submit"
                }
            });
        Ok(DOMString::Text(keyword.into()))
    }
    fn setType(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetAttribute("type", value)
    }

    fn willValidate(&self) -> IDLResult<bool> {
        self.DeferValidityRead("willValidate")
    }
    fn validationMessage(&self) -> IDLResult<DOMString> {
        self.DeferValidityRead("validationMessage")
    }
    fn checkValidity(&mut self) -> IDLResult<bool> {
        self.Defer(Pending::CheckValidity { report: false })
    }
    fn reportValidity(&mut self) -> IDLResult<bool> {
        self.Defer(Pending::CheckValidity { report: true })
    }
    fn setCustomValidity(&mut self, error: DOMString) -> IDLResult<()> {
        self.DeferSetCustomValidity(error)
    }

    // PopoverTargetAttributes (`popover_target_attributes`).
    fn popoverTargetElement(&self) -> IDLResult<Option<HostObjectRef>> {
        self.PopoverTargetElement()
    }
    fn setPopoverTargetElement(&mut self, value: Option<HostObjectRef>) -> IDLResult<()> {
        self.SetPopoverTargetElement(value)
    }
    fn popoverTargetAction(&self) -> IDLResult<DOMString> {
        self.PopoverTargetAction()
    }
    fn setPopoverTargetAction(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetPopoverTargetAction(value)
    }
}

#[allow(unused_variables)]
impl HTMLFormElementImpl for HTMLElementBinding<'_> {
    // cpp: html_form_element.cc:1461-1467 action: the action attribute
    // (stripped of HTML whitespace), or the document's URL when empty,
    // completed against the base URL.
    fn action(&self) -> IDLResult<DOMString> {
        match self.Node().AttributeValueUTF16("action") {
            Some(action) if !webapi_bindings::idl::StripHTMLSpaces(&action).is_empty() => {
                Ok(self.CompleteURL(&action))
            }
            _ => Ok(self.CompleteURL(&self.DocumentURL().ToUnits())),
        }
    }
    fn setAction(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetAttribute("action", value)
    }
    // [Reflect, ReflectOnly=("on","off"), ReflectMissing="on",
    // ReflectInvalid="on"] autocomplete.
    fn autocomplete(&self) -> IDLResult<DOMString> {
        Ok(self
            .ReflectEnumerated("autocomplete", &["on", "off"], Some("on"), "on", None)
            .unwrap_or_default())
    }
    fn setAutocomplete(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetAttribute("autocomplete", value)
    }
    // html_form_element.h enctype() / encoding(): the parsed encoding type
    // (FormSubmission::Attributes::EncodingType).
    fn enctype(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(
            ParseEncodingType(&self.AttributeText("enctype").unwrap_or_default()).into(),
        ))
    }
    fn setEnctype(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetAttribute("enctype", value)
    }
    fn encoding(&self) -> IDLResult<DOMString> {
        HTMLFormElementImpl::enctype(self)
    }
    fn setEncoding(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetAttribute("enctype", value)
    }
    // cpp: html_form_element.cc:1477-1479 method.
    fn method(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(
            ParseMethod(&self.AttributeText("method").unwrap_or_default()).into(),
        ))
    }
    fn setMethod(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetAttribute("method", value)
    }
    fn checkValidity(&mut self) -> IDLResult<bool> {
        self.Defer(Pending::CheckValidity { report: false })
    }
    fn reportValidity(&mut self) -> IDLResult<bool> {
        self.Defer(Pending::CheckValidity { report: true })
    }
}

#[allow(unused_variables)]
impl HTMLLabelElementImpl for HTMLElementBinding<'_> {
    // cpp: html_label_element.cc:60-98 controlForBinding (the DOM owner's
    // labeled control).
    fn controlForBinding(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(self
            .document
            .LabelControl(self.index)
            .map(|control| self.NodeReference(control)))
    }
    // cpp: html_label_element.cc:113-125 formForBinding: the control's
    // form owner.
    fn formForBinding(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(self
            .document
            .LabelControl(self.index)
            .and_then(|control| self.document.FormOwner(control))
            .map(|form| self.NodeReference(form)))
    }
}

/// Whether `node` can be a successful submit button
/// (HTMLFormControlElement::CanBeSuccessfulSubmitButton): a submit-type
/// button, or an input of type submit or image.
fn CanBeSuccessfulSubmitButton(document: &Document, node: usize) -> bool {
    let element = document.Node(node);
    if element.IsHTMLElement("button") {
        let value = element
            .AttributeValueUTF16("type")
            .map(|value| String::from_utf16_lossy(&value))
            .unwrap_or_default();
        return !value.eq_ignore_ascii_case("button") && !value.eq_ignore_ascii_case("reset");
    }
    element.IsHTMLElement("input")
        && matches!(
            document.InputType(node),
            Some(DOMInputType::kSubmit | DOMInputType::kImage)
        )
}

/// HTMLFormElement::requestSubmit's submitter checks
/// (html_form_element.cc requestSubmit): a submitter must be a submit
/// button (TypeError) owned by this form (NotFoundError).
pub fn CheckSubmitter(document: &Document, form: u64, submitter: Option<u64>) -> Result<(), HostResult> {
    let Some(submitter) = submitter else {
        return Ok(());
    };
    let Some(index) = document.FindNodeById(submitter) else {
        return Err(type_error("The specified element is not a submit button."));
    };
    if !CanBeSuccessfulSubmitButton(document, index) {
        return Err(type_error("The specified element is not a submit button."));
    }
    let owner = document.FormOwner(index).map(|owner| document.Node(owner).Id());
    if owner != Some(form) {
        return Err(webapi_bindings::dom_exception::DOMExceptionRecord(
            "NotFoundError",
            "The specified element is not owned by this form element.",
        ));
    }
    Ok(())
}
