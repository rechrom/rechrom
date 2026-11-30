//! HTMLSelectElement (Blink core/html/forms/html_select_element.cc) behind
//! the generated `HTMLSelectElementImpl` (idl/html_select_element.idl), over
//! the select's option list (GetOptionList: the DOM owner's
//! SelectOptionNodeIds) and option state on the `dom` owner.

use dom::dom_mutation::{DOMMutation, DOMMutationType};
use webapi_bindings::idl::{DOMString, HostObjectRef, HostValue, IDLException, IDLResult};

use crate::bindings::{
    declined_getters, declined_operations, declined_setters, reflect_boolean, reflect_string,
    HTMLElementBinding, Pending,
};
use crate::idl::HTMLSelectElementImpl;

impl HTMLElementBinding<'_> {
    /// HTMLSelectElement::GetOptionList (html_select_element.h): the node
    /// ids of the select's options in tree order.
    fn OptionList(&self) -> Vec<u64> {
        self.document.SelectOptionNodeIds(self.index)
    }

    // cpp: html_select_element.cc:824-831 SelectedOption: the first
    // selected option of the option list.
    // Returns (position in the option list, option node).
    fn SelectedOption(&self) -> Option<(usize, usize)> {
        self.OptionList()
            .into_iter()
            .enumerate()
            .filter_map(|(position, id)| Some((position, self.document.FindNodeById(id)?)))
            .find(|&(_, option)| self.document.OptionSelected(option))
    }
}

#[allow(unused_variables)]
impl HTMLSelectElementImpl for HTMLElementBinding<'_> {
    // [HTMLConstructor]: the bootstrap's constructHTMLElement.
    fn Constructor(&mut self) -> IDLResult<HostObjectRef> {
        Err(IDLException::NotImplemented)
    }

    reflect_boolean! {
        disabled / setDisabled = "disabled",
        multiple / setMultiple = "multiple",
        required / setRequired = "required",
    }
    reflect_string! {
        name / setName = "name",
    }

    // ListedElement::formForBinding: the form owner.
    fn formForBinding(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(self
            .document
            .FormOwner(self.index)
            .map(|form| self.NodeReference(form)))
    }

    // cpp: html_select_element.cc:108-111 FormControlType, serialized by
    // HTMLFormControlElement::type() (FormControlTypeToString).
    fn r#type(&self) -> IDLResult<DOMString> {
        Ok(if self.document.SelectIsMultiple(self.index) {
            "select-multiple"
        } else {
            "select-one"
        }
        .into())
    }

    // cpp: html_select_element.cc:1543-1545 length.
    fn length(&self) -> IDLResult<u32> {
        Ok(self.OptionList().len() as u32)
    }

    // cpp: html_select_element.cc:561-563 item: options()->item(index).
    fn item(&mut self, index: u32) -> IDLResult<Option<HostObjectRef>> {
        Ok(self
            .OptionList()
            .get(index as usize)
            .map(|&id| HostObjectRef { id }))
    }

    // cpp: html_select_element.cc:557-559 namedItem:
    // options()->namedItem(name). HTMLCollection::namedItem returns the
    // first element whose id is `name`, else the first whose name
    // attribute is `name`; an empty name matches nothing.
    fn namedItem(&mut self, name: DOMString) -> IDLResult<Option<HostObjectRef>> {
        let name = name.ToUnits();
        if name.is_empty() {
            return Ok(None);
        }
        let options: Vec<usize> = self
            .OptionList()
            .into_iter()
            .filter_map(|id| self.document.FindNodeById(id))
            .collect();
        let has = |option: usize, attribute: &str| {
            self.document
                .Node(option)
                .AttributeValueUTF16(attribute)
                .is_some_and(|value| value[..] == name[..])
        };
        Ok(options
            .iter()
            .find(|&&option| has(option, "id"))
            .or_else(|| options.iter().find(|&&option| has(option, "name")))
            .map(|&option| self.NodeReference(option)))
    }

    // cpp: html_select_element.cc:873-885 selectedIndex.
    fn selectedIndex(&self) -> IDLResult<i32> {
        Ok(self.SelectedOption().map_or(-1, |(position, _)| position as i32))
    }
    // cpp: html_select_element.cc:887-889 setSelectedIndex:
    // SelectOption(item(index), kDeselectOtherOptionsFlag |
    // kMakeOptionDirtyFlag). item() takes the index as unsigned, so a
    // negative index selects no option (and deselects every option).
    fn setSelectedIndex(&mut self, value: i32) -> IDLResult<()> {
        let option = u32::try_from(value)
            .ok()
            .and_then(|index| self.OptionList().get(index as usize).copied());
        self.Mutate(DOMMutation {
            mutation_type: DOMMutationType::kSelectOption,
            target_node_id: self.receiver,
            child_node_id: option.unwrap_or(0),
            ..Default::default()
        })
    }

    // cpp: html_select_element.cc:290-294 Value: the selected option's
    // value, or the empty string.
    fn valueForBinding(&self) -> IDLResult<DOMString> {
        Ok(self
            .SelectedOption()
            .map_or_else(DOMString::default, |(_, option)| {
                DOMString::Units(self.document.OptionValueUTF16(option))
            }))
    }
    // cpp: html_select_element.cc:296-322 setValueForBinding ->
    // SelectOptionByValue: the DOM owner's SetControlValue on a select
    // selects the first option whose value matches (or none).
    fn setValueForBinding(&mut self, value: DOMString) -> IDLResult<()> {
        self.Mutate(DOMMutation {
            mutation_type: DOMMutationType::kSetControlValue,
            target_node_id: self.receiver,
            value: value.ToText(),
            utf16_value: value.Units(),
            ..Default::default()
        })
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
        IDLExposedAutofillValue -> DOMString,
        size -> u32,
        options -> HostObjectRef,
        selectedOptions -> HostObjectRef,
        validity -> HostObjectRef,
        labels -> HostObjectRef,
        selectedContentElement -> Option<HostObjectRef>,
    }
    declined_setters! {
        setIDLExposedAutofillValue(DOMString),
        setSize(u32),
        setLength(u32),
        setSelectedContentElement(Option<HostObjectRef>),
    }
    declined_operations! {
        add(element: HostValue, before: HostValue) -> (),
        remove() -> (),
        remove_1(index: i32) -> (),
        showPicker() -> (),
    }
}
