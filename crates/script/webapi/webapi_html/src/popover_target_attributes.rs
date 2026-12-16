//! The PopoverTargetAttributes mixin (idl/popover_target_attributes.idl,
//! Blink core/dom/popover_target_attributes.idl) of HTMLButtonElement and
//! HTMLInputElement: popoverTargetElement, reflected through Element's
//! element-reference attribute owner (Element::GetElementAttribute /
//! SetElementAttribute over the `dom` owner's explicitly set attr-elements),
//! and popoverTargetAction, a keyword-limited reflection. The popover
//! invoker's activation behaviour reads the same owner
//! (HTMLFormControlElement::popoverTargetElement through
//! GetElementAttributeResolvingReferenceTarget in Interaction).

use dom::dom_mutation::{DOMMutation, DOMMutationType};
use dom::persistent_document::DOMNodeType;
use webapi_bindings::idl::{DOMString, HostObjectRef, IDLException, IDLResult};

use crate::bindings::HTMLElementBinding;

impl HTMLElementBinding<'_> {
    // cpp: third_party/blink/renderer/core/dom/element.cc
    // Element::GetElementAttribute (the [Reflect=popovertarget] Element?
    // getter bind_gen generates): the explicitly set element while it is in
    // a shadow-including ancestor scope, else the element whose id is the
    // content attribute in this element's tree scope.
    pub(crate) fn PopoverTargetElement(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(self
            .document
            .GetElementAttribute(self.index, "popovertarget")
            .map(|element| self.NodeReference(element)))
    }

    // cpp: third_party/blink/renderer/core/dom/element.cc
    // Element::SetElementAttribute: null removes the attribute and the
    // explicitly set element; an element sets the content attribute to the
    // empty string and records it as the explicitly set element.
    pub(crate) fn SetPopoverTargetElement(&self, value: Option<HostObjectRef>) -> IDLResult<()> {
        let Some(object) = value else {
            if self.Node().AttributeValueUTF16("popovertarget").is_none() {
                return Ok(());
            }
            return self.RemoveAttribute("popovertarget");
        };
        let element = self
            .document
            .FindNodeById(object.id)
            .filter(|&index| self.document.Node(index).Type() == DOMNodeType::kElement)
            .ok_or_else(|| {
                IDLException::TypeError(
                    "Failed to set the 'popoverTargetElement' property: \
                     The provided value is not of type 'Element'."
                        .into(),
                )
            })?;
        self.Mutate(DOMMutation {
            mutation_type: DOMMutationType::kSetAttribute,
            target_node_id: self.receiver,
            name: "popovertarget".into(),
            source_node_id: self.document.Node(element).Id(),
            ..Default::default()
        })
    }

    // cpp: popover_target_attributes.idl [Reflect, ReflectOnly=("toggle",
    // "show","hide"), ReflectEmpty / ReflectInvalid / ReflectMissing =
    // "toggle"] popoverTargetAction.
    pub(crate) fn PopoverTargetAction(&self) -> IDLResult<DOMString> {
        Ok(self
            .ReflectEnumerated(
                "popovertargetaction",
                &["toggle", "show", "hide"],
                Some("toggle"),
                "toggle",
                Some("toggle"),
            )
            .expect("a missing popovertargetaction reflects toggle"))
    }

    pub(crate) fn SetPopoverTargetAction(&self, value: DOMString) -> IDLResult<()> {
        self.SetAttribute("popovertargetaction", value)
    }
}
