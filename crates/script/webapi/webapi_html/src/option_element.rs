//! HTMLOptionElement (Blink core/html/forms/html_option_element.cc) behind
//! the generated `HTMLOptionElementImpl` (idl/html_option_element.idl), over
//! the option and select state on the `dom` owner.

use dom::dom_mutation::{DOMMutation, DOMMutationType};
use webapi_bindings::idl::{DOMString, HostObjectRef, IDLResult};

use crate::bindings::{reflect_boolean, HTMLElementBinding};
use crate::idl::HTMLOptionElementImpl;

impl HTMLOptionElementImpl for HTMLElementBinding<'_> {
    reflect_boolean! {
        disabled / setDisabled = "disabled",
        defaultSelected / setDefaultSelected = "selected",
    }

    // cpp: html_option_element.cc:565-570 formForBinding: the owner
    // select's form.
    fn formForBinding(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(self
            .document
            .OptionOwnerSelect(self.index)
            .and_then(|select| self.document.FormOwner(select))
            .map(|form| self.NodeReference(form)))
    }

    // cpp: html_option_element.cc:513-524 label / setLabel.
    fn label(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Units(self.document.OptionLabelUTF16(self.index)))
    }
    fn setLabel(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetAttribute("label", value)
    }

    // cpp: html_option_element.cc:367-384 selectedForBinding /
    // setSelectedForBinding: the DOM owner's SetOptionSelected runs
    // SetSelected and the dirtiness rule.
    fn selectedForBinding(&self) -> IDLResult<bool> {
        Ok(self.document.OptionSelected(self.index))
    }
    fn setSelectedForBinding(&mut self, value: bool) -> IDLResult<()> {
        self.Mutate(DOMMutation {
            mutation_type: DOMMutationType::kSetOptionSelected,
            target_node_id: self.receiver,
            bool_value: value,
            ..Default::default()
        })
    }

    // cpp: html_option_element.cc:339-350 value / setValue.
    fn value(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Units(self.document.OptionValueUTF16(self.index)))
    }
    fn setValue(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetAttribute("value", value)
    }

    // cpp: html_option_element.cc:260-264 text: CollectOptionInnerText,
    // stripped and simplified (the DOM owner's OptionInnerTextUTF16).
    fn text(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Units(self.document.OptionInnerTextUTF16(self.index)))
    }
    // cpp: html_option_element.cc setText: the option's children become
    // one Text node with `text` (Node::setTextContent's replace-all).
    fn setText(&mut self, value: DOMString) -> IDLResult<()> {
        self.Mutate(DOMMutation {
            mutation_type: DOMMutationType::kSetTextContent,
            target_node_id: self.receiver,
            value: value.ToText(),
            utf16_value: value.Units(),
            ..Default::default()
        })
    }

    // cpp: html_option_element.cc:286-302 index: the position in the owner
    // select's option list, 0 without a select.
    fn index(&self) -> IDLResult<i32> {
        let Some(select) = self.document.OptionOwnerSelect(self.index) else {
            return Ok(0);
        };
        let id = self.Node().Id();
        Ok(self
            .document
            .SelectOptionNodeIds(select)
            .iter()
            .position(|&option| option == id)
            .map_or(0, |position| position as i32))
    }

    // html_option_element.cc:266-284 setText preserves the owner select's
    // selected index across the text replacement; the DOM owner has no
    // such transaction yet.
}
