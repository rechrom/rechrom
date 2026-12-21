//! HTMLOptionElement (Blink core/html/forms/html_option_element.cc) behind
//! the generated `HTMLOptionElementImpl` (idl/html_option_element.idl), over
//! the option and select state on the `dom` owner.

use dom::dom_mutation::{DOMMutation, DOMMutationType};
use webapi_bindings::idl::{DOMString, HostObjectRef, IDLResult};

use crate::bindings::{reflect_boolean, HTMLElementBinding, Pending, SetAttributeMutation};
use crate::idl::HTMLOptionElementImpl;

impl HTMLOptionElementImpl for HTMLElementBinding<'_> {
    // cpp: html_option_element.cc HTMLOptionElement::CreateForJSConstructor
    // (the [LegacyFactoryFunction=Option(...)] of html_option_element.idl,
    // [CallWith=Document]): a new <option> in the Window's document; a
    // non-empty `data` becomes its one Text child, a present `value` its
    // value attribute, `defaultSelected` its selected attribute, then
    // SetSelected(selected). The receiver is the Window's document node
    // (`bindings::ConstructFactory`).
    fn Option(
        &mut self,
        data: DOMString,
        value: Option<DOMString>,
        default_selected: bool,
        selected: bool,
    ) -> IDLResult<HostObjectRef> {
        let id = self.document.NextNodeId();
        let mut mutations = vec![DOMMutation {
            mutation_type: DOMMutationType::kCreateElement,
            target_node_id: self.receiver,
            child_node_id: id,
            name: "option".into(),
            ..Default::default()
        }];
        if !data.ToText().is_empty() {
            mutations.push(DOMMutation {
                mutation_type: DOMMutationType::kSetTextContent,
                target_node_id: id,
                value: data.ToText(),
                utf16_value: data.Units(),
                ..Default::default()
            });
        }
        if let Some(value) = value {
            mutations.push(SetAttributeMutation(id, "value", &value));
        }
        if default_selected {
            mutations.push(SetAttributeMutation(id, "selected", &DOMString::Text(String::new())));
        }
        // SetSelected(selected) returns early when the selectedness the
        // selected attribute gave is already `selected`; the new option has
        // no owner select, so only its selectedness changes (not its
        // dirtiness, which the selected IDL attribute's setter sets).
        if selected != default_selected {
            mutations.push(DOMMutation {
                mutation_type: DOMMutationType::kSetOptionSelectedState,
                target_node_id: id,
                bool_value: selected,
                ..Default::default()
            });
        }
        self.Record(Pending::Mutations(mutations));
        Ok(HostObjectRef { id })
    }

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
