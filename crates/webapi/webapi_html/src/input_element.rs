//! HTMLInputElement (Blink core/html/forms/html_input_element.cc) behind the
//! generated `HTMLInputElementImpl` (idl/html_input_element.idl).
//!
//! Bound here: the [Reflect] attributes, value / checked / indeterminate
//! (the control state on the `dom` owner, written through the same
//! `DOMMutation`s as `forms`), form, and the ListedElement validity members
//! (deferred to `form_validation` / the FormValidationHandler door).
//! Everything else answers NotImplemented and keeps its hand-written path.

use dom::dom_mutation::{DOMMutation, DOMMutationType};
use dom::DOMInputType;
use webapi_bindings::idl::{DOMString, HostObjectRef, HostValue, IDLException, IDLResult};

use crate::bindings::{
    declined_getters, declined_operations, declined_setters, reflect_boolean, reflect_string,
    HTMLElementBinding, Pending,
};
use crate::idl::{HTMLInputElementImpl, SelectionMode};

#[allow(unused_variables)]
impl HTMLInputElementImpl for HTMLElementBinding<'_> {
    // [HTMLConstructor]: the bootstrap's constructHTMLElement.
    fn Constructor(&mut self) -> IDLResult<HostObjectRef> {
        Err(IDLException::NotImplemented)
    }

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
        capture / setCapture = "capture",
    }
    reflect_boolean! {
        alpha / setAlpha = "alpha",
        defaultChecked / setDefaultChecked = "checked",
        disabled / setDisabled = "disabled",
        formNoValidate / setFormNoValidate = "formnovalidate",
        multiple / setMultiple = "multiple",
        readOnly / setReadOnly = "readonly",
        required / setRequired = "required",
        switch / setSwitch = "switch",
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

    // ListedElement::formForBinding: the form owner.
    fn formForBinding(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(self
            .document
            .FormOwner(self.index)
            .map(|form| self.NodeReference(form)))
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

    declined_getters! {
        colorSpace -> DOMString,
        IDLExposedAutofillValue -> DOMString,
        files -> Option<HostObjectRef>,
        formAction -> DOMString,
        formEnctype -> DOMString,
        formMethod -> DOMString,
        height -> u32,
        listForBinding -> Option<HostObjectRef>,
        maxLength -> i32,
        minLength -> i32,
        size -> u32,
        src -> DOMString,
        r#type -> DOMString,
        valueAsDate -> HostValue,
        valueAsNumber -> f64,
        width -> u32,
        validity -> HostObjectRef,
        labels -> HostObjectRef,
        selectionStartForBinding -> Option<u32>,
        selectionEndForBinding -> Option<u32>,
        selectionDirectionForBinding -> Option<DOMString>,
    }
    declined_setters! {
        setColorSpace(DOMString),
        setIDLExposedAutofillValue(DOMString),
        setFiles(Option<HostObjectRef>),
        setFormAction(DOMString),
        setFormEnctype(DOMString),
        setFormMethod(DOMString),
        setHeight(u32),
        setMaxLength(i32),
        setMinLength(i32),
        setSize(u32),
        setSrc(DOMString),
        setType(DOMString),
        setValueAsDate(HostValue),
        setValueAsNumber(f64),
        setWidth(u32),
        setSelectionStartForBinding(Option<u32>),
        setSelectionEndForBinding(Option<u32>),
        setSelectionDirectionForBinding(Option<DOMString>),
    }
    declined_operations! {
        stepUp(n: i32) -> (),
        stepDown(n: i32) -> (),
        select() -> (),
        setRangeText(replacement: DOMString) -> (),
        setRangeText_1(replacement: DOMString, start: u32, end: u32, selectionMode: SelectionMode) -> (),
        setSelectionRangeForBinding(start: u32, end: u32, direction: Option<DOMString>) -> (),
        showPicker() -> (),
    }
}
