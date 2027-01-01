//! HTMLInputElement (Blink core/html/forms/html_input_element.cc) behind the
//! generated `HTMLInputElementImpl` (idl/html_input_element.idl).
//!
//! Bound here: the [Reflect] attributes, value / checked / indeterminate
//! (the control state on the `dom` owner, written through the same
//! `DOMMutation`s as `forms`), form, and the ListedElement validity members
//! (deferred to `form_validation` / the FormValidationHandler door).
//! The other members are not bound (build.rs) and keep their hand-written
//! bootstrap script.

use dom::dom_mutation::{DOMMutation, DOMMutationType};
use dom::DOMInputType;
use javascript::javascript_runtime::HostResult;
use webapi_bindings::idl::{DOMString, HostObjectRef, IDLException, IDLResult};

use crate::bindings::{reflect_boolean, reflect_string, HTMLElementBinding, Pending};
use crate::idl::HTMLInputElementImpl;
use crate::text_control_selection::{SelectionField, SelectionMode, SelectionRequest};

impl HTMLElementBinding<'_> {
    /// HTMLInputElement::InputSupportsSelectionAPI
    /// (html_input_element.cc:1154-1156): InputType::SupportsSelectionAPI
    /// is false (input_type.cc:1022) except for BaseTextInputType
    /// (base_text_input_type.cc:146: text, search, url, tel, password);
    /// EmailInputType (email_input_type.cc:283) and NumberInputType
    /// (number_input_type.cc:434) return false again.
    fn InputSupportsSelectionAPI(&self) -> bool {
        matches!(
            self.document.InputType(self.index).unwrap_or(DOMInputType::kText),
            DOMInputType::kText
                | DOMInputType::kSearch
                | DOMInputType::kURL
                | DOMInputType::kTelephone
                | DOMInputType::kPassword
        )
    }

    /// HTMLInputElement::stepUp(n) / stepDown(n) (html_input_element.cc:
    /// 321-327) -> InputType::StepUp (input_type.cc:1153-1176) over the
    /// live element (`interaction::forms::StepUpControl`): an
    /// InvalidStateError for a type that is not steppable or has no allowed
    /// value step, else ApplyStep's value stored by
    /// SetValueAsDecimal(kDispatchNoEvent) -> HTMLInputElement::SetValue,
    /// the DOM owner's SetControlValue (the value setter's mutation).
    /// ApplyStep's AXObjectCache::HandleValueChanged is not carried.
    fn StepUp(&self, n: f64) -> IDLResult<()> {
        match interaction::forms::StepUpControl(self.document, self.index, n) {
            Err(error) => Err(IDLException::DOM("InvalidStateError", error.Message())),
            Ok(None) => Ok(()),
            Ok(Some(value)) => self.Mutate(DOMMutation {
                mutation_type: DOMMutationType::kSetControlValue,
                target_node_id: self.receiver,
                value: String::from_utf16_lossy(&value),
                utf16_value: Some(value.into()),
                ..Default::default()
            }),
        }
    }

    /// The InvalidStateError the selection setters, setSelectionRange and
    /// setRangeText throw for a type without the selection API
    /// (html_input_element.cc:746-815, 2399-2405).
    fn CheckInputSelectionAPI(&self) -> IDLResult<()> {
        if self.InputSupportsSelectionAPI() {
            return Ok(());
        }
        let input_type = self.document.InputType(self.index);
        Err(IDLException::DOM(
            "InvalidStateError",
            format!(
                "The input element's type ('{}') does not support selection.",
                FormControlType(input_type)
            ),
        ))
    }
}

/// HTMLInputElement::showPicker's checks (html_input_element.cc:2634-2660)
/// on the input element `index`, a host member of the generated
/// HTMLInputElement that the facade answers with the frame's transient user
/// activation (LocalFrame::HasTransientUserActivation, read from
/// Interaction). None when the checks pass: the facade then runs the last
/// steps (cc:2661-2663) on the frame's Interaction
/// (`Interaction::ShowPicker`: ConsumeTransientUserActivation, then
/// InputTypeView::OpenPopupView, which opens the file chooser of a file
/// input and the color chooser of a color input).
///
/// Gaps: the cross-origin iframe SecurityError (2639-2646) is not checked
/// (the bindings carry no frame-origin fact), and the date and datalist
/// pickers are not translated (their OpenPopupView opens nothing).
pub fn ShowPicker(
    document: &dom::Document,
    index: usize,
    has_transient_user_activation: bool,
) -> Option<HostResult> {
    // HTMLFormControlElement::IsDisabledOrReadOnly: !isMutable().
    let mutable = !document.IsDisabledFormControl(index)
        && document.Node(index).AttributeValueUTF16("readonly").is_none();
    if !mutable {
        return Some(webapi_bindings::dom_exception::DOMExceptionRecord(
            "InvalidStateError",
            "HTMLInputElement::showPicker() cannot be used on immutable controls.",
        ));
    }
    if !has_transient_user_activation {
        return Some(webapi_bindings::dom_exception::DOMExceptionRecord(
            "NotAllowedError",
            "HTMLInputElement::showPicker() requires a user gesture.",
        ));
    }
    None
}

// InputType::FormControlTypeAsString (core/html/forms/*_input_type.cc,
// mojom FormControlType) of the DOM owner's input type.
fn FormControlType(input_type: Option<DOMInputType>) -> &'static str {
    match input_type.unwrap_or(DOMInputType::kText) {
        DOMInputType::kButton => "button",
        DOMInputType::kColor => "color",
        DOMInputType::kFile => "file",
        DOMInputType::kHidden => "hidden",
        DOMInputType::kImage => "image",
        DOMInputType::kNumber => "number",
        DOMInputType::kRange => "range",
        DOMInputType::kReset => "reset",
        DOMInputType::kSubmit => "submit",
        DOMInputType::kRadio => "radio",
        DOMInputType::kCheckbox => "checkbox",
        DOMInputType::kDate => "date",
        DOMInputType::kDateTimeLocal => "datetime-local",
        DOMInputType::kMonth => "month",
        DOMInputType::kTime => "time",
        DOMInputType::kWeek => "week",
        DOMInputType::kEmail => "email",
        DOMInputType::kPassword => "password",
        DOMInputType::kSearch => "search",
        DOMInputType::kTelephone => "tel",
        DOMInputType::kURL => "url",
        DOMInputType::kText => "text",
    }
}

#[allow(unused_variables)]
impl HTMLInputElementImpl for HTMLElementBinding<'_> {
    // [Reflect] attributes (bind_gen reflects the lowercase IDL name, or
    // the [Reflect=name] value).
    reflect_string! {
        accept / setAccept = "accept",
        alt / setAlt = "alt",
        dirName / setDirName = "dirname",
        formTarget / setFormTarget = "formtarget",
        max / setMax = "max",
        min / setMin = "min",
        name / setName = "name",
        pattern / setPattern = "pattern",
        placeholder / setPlaceholder = "placeholder",
        step / setStep = "step",
        defaultValue / setDefaultValue = "value",
        align / setAlign = "align",
        useMap / setUseMap = "usemap",
    }
    reflect_boolean! {
        defaultChecked / setDefaultChecked = "checked",
        disabled / setDisabled = "disabled",
        formNoValidate / setFormNoValidate = "formnovalidate",
        multiple / setMultiple = "multiple",
        readOnly / setReadOnly = "readonly",
        required / setRequired = "required",
        webkitdirectory / setWebkitdirectory = "webkitdirectory",
        incremental / setIncremental = "incremental",
    }

    // cpp: html_input_element.cc:1205-1214 checkedForBinding /
    // setCheckedForBinding -> SetChecked (dirty checkedness, radio group
    // update) on the DOM control-state owner.
    fn checkedForBinding(&self) -> IDLResult<bool> {
        Ok(self.document.ControlChecked(self.index))
    }
    fn setCheckedForBinding(&mut self, value: bool) -> IDLResult<()> {
        self.Mutate(DOMMutation {
            mutation_type: DOMMutationType::kSetControlChecked,
            target_node_id: self.receiver,
            bool_value: value,
            ..Default::default()
        })
    }

    // cpp: html_input_element.cc:1263-1275 setIndeterminate.
    fn indeterminate(&self) -> IDLResult<bool> {
        Ok(self.document.ControlIndeterminate(self.index))
    }
    fn setIndeterminate(&mut self, value: bool) -> IDLResult<()> {
        self.Mutate(DOMMutation {
            mutation_type: DOMMutationType::kSetControlIndeterminate,
            target_node_id: self.receiver,
            bool_value: value,
            ..Default::default()
        })
    }

    // HTMLInputElement::valueForBinding: the value in the input type's
    // value mode (the DOM owner's ControlValueUTF16).
    fn valueForBinding(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Units(self.document.ControlValueUTF16(self.index)))
    }
    // cpp: html_input_element.cc:1388-1410 setValueForBinding. The DOM
    // owner's SetControlValue runs HTMLInputElement::SetValue (sanitizing,
    // value mode, dirty flag, selection to end).
    fn setValueForBinding(&mut self, value: DOMString) -> IDLResult<()> {
        if self.document.InputType(self.index) == Some(DOMInputType::kFile) && value.Length() != 0 {
            return Err(IDLException::DOM(
                "InvalidStateError",
                "This input element accepts a filename, which may only be programmatically set to the empty string.",
            ));
        }
        self.Mutate(DOMMutation {
            mutation_type: DOMMutationType::kSetControlValue,
            target_node_id: self.receiver,
            value: value.ToText(),
            utf16_value: value.Units(),
            ..Default::default()
        })
    }

    // cpp: html_input_element.cc:321-327 stepUp / stepDown:
    // input_type_->StepUp(n) and StepUp(-1.0 * n).
    fn stepUp(&mut self, n: i32) -> IDLResult<()> {
        self.StepUp(f64::from(n))
    }
    fn stepDown(&mut self, n: i32) -> IDLResult<()> {
        self.StepUp(-1.0 * f64::from(n))
    }

    // HTMLInputElement::type (html_input_element.cc): the input type's
    // FormControlType; setType sets the content attribute.
    fn r#type(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(
            FormControlType(self.document.InputType(self.index)).into(),
        ))
    }
    fn setType(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetAttribute("type", value)
    }

    // HTMLFormControlElement's form submission attributes
    // (`form_controls`).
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

    // cpp: html_input_element.cc:725-787 the selection members: null for a
    // type without the selection API, an InvalidStateError from its
    // setters (`text_control_selection`, through Interaction's selection
    // owner).
    fn select(&mut self) -> IDLResult<()> {
        self.DeferSelection(SelectionRequest::Select)
    }
    // The input type decides here, before the deferred read: the retained
    // selection exists for every text field (number and email are text
    // controls), so Interaction's door cannot answer SupportsSelectionAPI.
    fn selectionStartForBinding(&self) -> IDLResult<Option<u32>> {
        if !self.InputSupportsSelectionAPI() {
            return Ok(None);
        }
        self.DeferSelection(SelectionRequest::Get {
            field: SelectionField::Start,
            nullable: true,
        })
    }
    fn setSelectionStartForBinding(&mut self, value: Option<u32>) -> IDLResult<()> {
        self.CheckInputSelectionAPI()?;
        self.DeferSelection(SelectionRequest::SetStart(value.unwrap_or(0)))
    }
    fn selectionEndForBinding(&self) -> IDLResult<Option<u32>> {
        if !self.InputSupportsSelectionAPI() {
            return Ok(None);
        }
        self.DeferSelection(SelectionRequest::Get {
            field: SelectionField::End,
            nullable: true,
        })
    }
    fn setSelectionEndForBinding(&mut self, value: Option<u32>) -> IDLResult<()> {
        self.CheckInputSelectionAPI()?;
        self.DeferSelection(SelectionRequest::SetEnd(value.unwrap_or(0)))
    }
    fn selectionDirectionForBinding(&self) -> IDLResult<Option<DOMString>> {
        if !self.InputSupportsSelectionAPI() {
            return Ok(None);
        }
        self.DeferSelection(SelectionRequest::Get {
            field: SelectionField::Direction,
            nullable: true,
        })
    }
    fn setSelectionDirectionForBinding(&mut self, value: Option<DOMString>) -> IDLResult<()> {
        self.CheckInputSelectionAPI()?;
        self.DeferSelection(SelectionRequest::SetDirection(value.unwrap_or_default()))
    }
    fn setSelectionRangeForBinding(
        &mut self,
        start: u32,
        end: u32,
        direction: Option<DOMString>,
    ) -> IDLResult<()> {
        self.CheckInputSelectionAPI()?;
        self.DeferSelection(SelectionRequest::SetRange {
            start,
            end,
            direction,
        })
    }

    // cpp: html_input_element.cc:2397-2427 setRangeText: an input type
    // without the selection API throws InvalidStateError, then
    // TextControlElement::setRangeText (text_control_element.cc:406-479).
    fn setRangeText(&mut self, replacement: DOMString) -> IDLResult<()> {
        self.CheckInputSelectionAPI()?;
        self.DeferSelection(SelectionRequest::SetRangeText {
            replacement,
            range: None,
            mode: SelectionMode::Preserve,
        })
    }
    fn setRangeText_1(
        &mut self,
        replacement: DOMString,
        start: u32,
        end: u32,
        selectionMode: SelectionMode,
    ) -> IDLResult<()> {
        self.CheckInputSelectionAPI()?;
        crate::text_control_selection::CheckRangeTextBounds(start, end)?;
        self.DeferSelection(SelectionRequest::SetRangeText {
            replacement,
            range: Some((start, end)),
            mode: selectionMode,
        })
    }

    // cpp: html_input_element.cc:2064-2098. Validate the resolved
    // datalist using the DOM owner (including input type and tree scope).
    // With shadow reference targets, expose only the referenced host.
    fn listForBinding(&self) -> IDLResult<Option<HostObjectRef>> {
        use dom::persistent_document::DOMNamespace;
        let Some(list) = self.document.InputDataList(self.index) else {
            return Ok(None);
        };
        if !self.document.ShadowRootReferenceTargetEnabled() {
            return Ok(Some(self.NodeReference(list)));
        }
        Ok(self
            .document
            .GetElementAttribute(self.index, "list")
            .filter(|&target| self.document.Node(target).Namespace() == DOMNamespace::kHTML)
            .map(|target| self.NodeReference(target)))
    }

    // ListedElement::formForBinding: the form owner.
    fn formForBinding(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(self
            .document
            .FormOwner(self.index)
            .map(|form| self.NodeReference(form)))
    }

    // cpp: html_form_control_element_with_state.cc:154-313
    // IDLExposedAutofillValue / setIDLExposedAutofillValue.
    fn IDLExposedAutofillValue(&self) -> IDLResult<DOMString> {
        self.IDLExposedAutofill()
    }
    fn setIDLExposedAutofillValue(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetAttribute("autocomplete", value)
    }

    // ListedElement validity (listed_element.cc), answered after the
    // document borrow by form_validation / the FormValidationHandler door.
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
