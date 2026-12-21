//! NamedNodeMap and Attr (Chromium core/dom/named_node_map.cc and attr.cc
//! at 6c1d401f) over the DOM owner's attribute storage. Element.attributes
//! (Element::attributesForBindings, element.cc:1773-1782) is the element's
//! one NamedNodeMap; an attribute's Attr is its one Attr node
//! (Element::EnsureAttr, kept in ElementRareData's AttrNodeList), which
//! reads the live attribute while attached and keeps its value once
//! removed (Attr::standalone_value_).
//!
//! Both are wrappers of the Window's store (`wrappers::DOMWrapperStore`);
//! the per-Window Attr node list is [`AttrNodes`], held by the facade.
//! A NamedNodeMap's indexed and named properties are its item() /
//! getNamedItem() ([`IndexedOrNamedProperty`]). Attr is a Node in Blink:
//! its Node members are answered by [`AttrNodeMember`] (nodeType 2,
//! nodeName / nodeValue / textContent are name and value); the other Node
//! members are not answered for an Attr.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use dom::dom_mutation::{DOMMutation, DOMMutationType};
use dom::persistent_document::{DOMAttribute, DOMNamespace, DOMNodeType};
use dom::Document;
use javascript::javascript_runtime::{HostObjectRef, HostResult, HostValue, JavaScriptNull};
use webapi_bindings::idl::{DOMString, IDLException, IDLOperation, IDLResult};

use crate::idl::{AttrImpl, NamedNodeMapImpl};
use crate::operations::DOMOperation;
use crate::wrappers::{DOMWrapperStore, NativeOf};

/// NamedNodeMap (named_node_map.h): `element_`.
pub struct NamedNodeMapOwner {
    pub element: u64,
}

/// The attribute an Attr names: (namespace, prefix, local name).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct AttrName {
    namespace: String,
    prefix: String,
    local: String,
}

impl AttrName {
    fn Of(attribute: &DOMAttribute) -> Self {
        Self {
            namespace: attribute.namespace_uri.clone(),
            prefix: attribute.prefix.clone(),
            local: attribute.local_name.clone(),
        }
    }
    fn Qualified(&self) -> String {
        if self.prefix.is_empty() {
            self.local.clone()
        } else {
            format!("{}:{}", self.prefix, self.local)
        }
    }
    fn Matches(&self, attribute: &DOMAttribute) -> bool {
        attribute.namespace_uri == self.namespace && attribute.local_name == self.local
    }
}

/// Attr (attr.h): its element while attached, its name and, once
/// detached, its standalone value.
pub struct AttrOwner {
    name: AttrName,
    element: RefCell<Option<u64>>,
    standalone_value: RefCell<String>,
}

impl AttrOwner {
    /// Attr::ownerElement (the element's id), while attached.
    pub(crate) fn OwnerElement(&self) -> Option<u64> {
        *self.element.borrow()
    }
    /// Whether `attribute` is the one this Attr names.
    pub(crate) fn Names(&self, attribute: &DOMAttribute) -> bool {
        self.name.Matches(attribute)
    }
    /// The Attr's name with its standalone value (Attr::value of a
    /// detached Attr).
    pub(crate) fn StandaloneAttribute(&self) -> DOMAttribute {
        DOMAttribute {
            prefix: self.name.prefix.clone(),
            local_name: self.name.local.clone(),
            namespace_uri: self.name.namespace.clone(),
            value: self.standalone_value.borrow().clone(),
        }
    }
}

/// The Window's Attr nodes (ElementRareData::GetAttrNodeList of each
/// element): one Attr per (element, attribute) while it is attached.
#[derive(Default)]
pub struct AttrNodes {
    nodes: RefCell<HashMap<(u64, AttrName), Rc<AttrOwner>>>,
    maps: RefCell<HashMap<u64, Rc<NamedNodeMapOwner>>>,
}

impl AttrNodes {
    /// Element::attributesForBindings: the element's one NamedNodeMap.
    pub fn NamedNodeMap(&self, element: u64) -> Rc<NamedNodeMapOwner> {
        self.maps
            .borrow_mut()
            .entry(element)
            .or_insert_with(|| Rc::new(NamedNodeMapOwner { element }))
            .clone()
    }
    /// Element::EnsureAttr (element.cc): the attached Attr of `attribute`.
    fn Ensure(&self, element: u64, attribute: &DOMAttribute) -> Rc<AttrOwner> {
        let name = AttrName::Of(attribute);
        self.nodes
            .borrow_mut()
            .entry((element, name.clone()))
            .or_insert_with(|| {
                Rc::new(AttrOwner {
                    name,
                    element: RefCell::new(Some(element)),
                    standalone_value: RefCell::new(String::new()),
                })
            })
            .clone()
    }
    /// Element::EnsureAttr for another member of this area (an XPath
    /// result's Attr nodes, `xpath_binding`).
    pub(crate) fn EnsureAttr(&self, element: u64, attribute: &DOMAttribute) -> Rc<AttrOwner> {
        self.Ensure(element, attribute)
    }
    /// Element::DetachAttrNodeAtIndex: the Attr keeps `value` and leaves
    /// the element's list.
    fn Detach(&self, element: u64, attribute: &DOMAttribute) -> Rc<AttrOwner> {
        let attr = self.Ensure(element, attribute);
        self.nodes.borrow_mut().remove(&(element, attr.name.clone()));
        *attr.element.borrow_mut() = None;
        *attr.standalone_value.borrow_mut() = attribute.value.clone();
        attr
    }
    /// Element::AttachAttrNodeToElement: `attr` becomes `element`'s.
    fn Attach(&self, element: u64, attr: &Rc<AttrOwner>) {
        *attr.element.borrow_mut() = Some(element);
        self.nodes
            .borrow_mut()
            .insert((element, attr.name.clone()), attr.clone());
    }
}

/// The receiver of one generated NamedNodeMap or Attr member.
pub struct AttrBinding<'a> {
    pub document: &'a Document,
    pub store: &'a dyn DOMWrapperStore,
    pub nodes: &'a AttrNodes,
    pub receiver: u64,
    pub mutation: Option<DOMMutation>,
}

impl AttrBinding<'_> {
    fn Map(&self) -> IDLResult<Rc<NamedNodeMapOwner>> {
        NativeOf::<NamedNodeMapOwner>(self.store, self.receiver)
    }
    fn Attr(&self) -> IDLResult<Rc<AttrOwner>> {
        NativeOf::<AttrOwner>(self.store, self.receiver)
    }
    /// The element node `element` (wrapper id) and its attributes.
    fn Attributes(&self, element: u64) -> Option<&[DOMAttribute]> {
        let index = self.document.FindNodeById(element)?;
        let node = self.document.Node(index);
        (node.Type() == DOMNodeType::kElement).then(|| node.Attributes())
    }
    /// Element::FindAttributeIndexByName's should_ignore_case: an HTML
    /// element in an HTML document lowercases the name.
    fn FoldName(&self, element: u64, name: &str) -> String {
        let html = self.document.FindNodeById(element).is_some_and(|index| {
            self.document.Node(index).Namespace() == DOMNamespace::kHTML
        });
        if html {
            name.to_ascii_lowercase()
        } else {
            name.to_owned()
        }
    }
    fn Wrap(&self, attr: Rc<AttrOwner>) -> HostObjectRef {
        self.store.Wrap("Attr", attr)
    }
    fn RemoveMutation(element: u64, attribute: &DOMAttribute) -> DOMMutation {
        DOMMutation {
            mutation_type: DOMMutationType::kRemoveAttribute,
            target_node_id: element,
            name: attribute.local_name.clone(),
            namespace_uri: attribute.namespace_uri.clone(),
            ..Default::default()
        }
    }
    /// The live value of an attached Attr, else its standalone value
    /// (Attr::value, attr.cc:67-72).
    fn Value(&self, attr: &AttrOwner) -> String {
        if let Some(element) = *attr.element.borrow() {
            if let Some(attribute) = self
                .Attributes(element)
                .and_then(|attributes| attributes.iter().find(|a| attr.name.Matches(a)))
            {
                return attribute.value.clone();
            }
        }
        attr.standalone_value.borrow().clone()
    }
    /// Element::setAttributeNode / setAttributeNodeNS (element.cc), shared
    /// by NamedNodeMap::setNamedItem(NS): the old Attr of the same name is
    /// detached and returned, `attr` takes its place.
    fn SetAttributeNode(&mut self, element: u64, attr: HostObjectRef) -> IDLResult<Option<HostObjectRef>> {
        let attr = NativeOf::<AttrOwner>(self.store, attr.id).map_err(|_| {
            IDLException::TypeError("parameter 1 is not of type 'Attr'.".into())
        })?;
        let owner = *attr.element.borrow();
        if owner.is_some_and(|owner| owner != element) {
            return Err(IDLException::DOM(
                "InUseAttributeError",
                "The node provided is an attribute node that is already an attribute of another Element; attribute nodes must be explicitly cloned.",
            ));
        }
        let value = self.Value(&attr);
        let old = self
            .Attributes(element)
            .and_then(|attributes| attributes.iter().find(|a| attr.name.Matches(a)).cloned());
        if owner == Some(element) {
            return Ok(Some(self.Wrap(attr)));
        }
        let previous = old.map(|old| self.nodes.Detach(element, &old));
        self.nodes.Attach(element, &attr);
        self.mutation = Some(DOMMutation {
            mutation_type: DOMMutationType::kSetAttribute,
            target_node_id: element,
            name: attr.name.local.clone(),
            prefix: attr.name.prefix.clone(),
            namespace_uri: attr.name.namespace.clone(),
            value,
            ..Default::default()
        });
        Ok(previous.map(|previous| self.Wrap(previous)))
    }
}

impl NamedNodeMapImpl for AttrBinding<'_> {
    // named_node_map.cc NamedNodeMap::length: the element's attribute count.
    fn length(&self) -> IDLResult<u32> {
        let map = self.Map()?;
        Ok(self.Attributes(map.element).map_or(0, |attributes| attributes.len() as u32))
    }
    // NamedNodeMap::item: the Attr at `index`, null past the end.
    fn item(&mut self, index: u32) -> IDLResult<Option<HostObjectRef>> {
        let map = self.Map()?;
        let attribute = self
            .Attributes(map.element)
            .and_then(|attributes| attributes.get(index as usize).cloned());
        Ok(attribute.map(|attribute| self.Wrap(self.nodes.Ensure(map.element, &attribute))))
    }
    // NamedNodeMap::getNamedItem -> Element::getAttributeNode.
    fn getNamedItem(&mut self, name: DOMString) -> IDLResult<Option<HostObjectRef>> {
        let map = self.Map()?;
        let name = self.FoldName(map.element, &name.ToText());
        let attribute = self.Attributes(map.element).and_then(|attributes| {
            attributes
                .iter()
                .find(|a| AttrName::Of(a).Qualified() == name)
                .cloned()
        });
        Ok(attribute.map(|attribute| self.Wrap(self.nodes.Ensure(map.element, &attribute))))
    }
    // NamedNodeMap::getNamedItemNS -> Element::getAttributeNodeNS.
    fn getNamedItemNS(
        &mut self,
        namespace: Option<DOMString>,
        local_name: DOMString,
    ) -> IDLResult<Option<HostObjectRef>> {
        let map = self.Map()?;
        let namespace = namespace.map(|n| n.ToText()).unwrap_or_default();
        let local_name = local_name.ToText();
        let attribute = self.Attributes(map.element).and_then(|attributes| {
            attributes
                .iter()
                .find(|a| a.namespace_uri == namespace && a.local_name == local_name)
                .cloned()
        });
        Ok(attribute.map(|attribute| self.Wrap(self.nodes.Ensure(map.element, &attribute))))
    }
    fn setNamedItem(&mut self, attr: HostObjectRef) -> IDLResult<Option<HostObjectRef>> {
        let map = self.Map()?;
        self.SetAttributeNode(map.element, attr)
    }
    fn setNamedItemNS(&mut self, attr: HostObjectRef) -> IDLResult<Option<HostObjectRef>> {
        let map = self.Map()?;
        self.SetAttributeNode(map.element, attr)
    }
    // NamedNodeMap::removeNamedItem: NotFoundError without the attribute;
    // otherwise Element::DetachAttribute.
    fn removeNamedItem(&mut self, name: DOMString) -> IDLResult<HostObjectRef> {
        let map = self.Map()?;
        let text = name.ToText();
        let folded = self.FoldName(map.element, &text);
        let attribute = self.Attributes(map.element).and_then(|attributes| {
            attributes
                .iter()
                .find(|a| AttrName::Of(a).Qualified() == folded)
                .cloned()
        });
        let Some(attribute) = attribute else {
            return Err(IDLException::DOM(
                "NotFoundError",
                format!("No item with name '{text}' was found."),
            ));
        };
        let attr = self.nodes.Detach(map.element, &attribute);
        self.mutation = Some(Self::RemoveMutation(map.element, &attribute));
        Ok(self.Wrap(attr))
    }
    fn removeNamedItemNS(
        &mut self,
        namespace: Option<DOMString>,
        local_name: DOMString,
    ) -> IDLResult<HostObjectRef> {
        let map = self.Map()?;
        let namespace = namespace.map(|n| n.ToText()).unwrap_or_default();
        let local_name = local_name.ToText();
        let attribute = self.Attributes(map.element).and_then(|attributes| {
            attributes
                .iter()
                .find(|a| a.namespace_uri == namespace && a.local_name == local_name)
                .cloned()
        });
        let Some(attribute) = attribute else {
            return Err(IDLException::DOM(
                "NotFoundError",
                format!("No item with name '{namespace}::{local_name}' was found."),
            ));
        };
        let attr = self.nodes.Detach(map.element, &attribute);
        self.mutation = Some(Self::RemoveMutation(map.element, &attribute));
        Ok(self.Wrap(attr))
    }
}

impl AttrImpl for AttrBinding<'_> {
    fn namespaceURI(&self) -> IDLResult<Option<DOMString>> {
        let attr = self.Attr()?;
        Ok((!attr.name.namespace.is_empty()).then(|| DOMString::Text(attr.name.namespace.clone())))
    }
    fn prefix(&self) -> IDLResult<Option<DOMString>> {
        let attr = self.Attr()?;
        Ok((!attr.name.prefix.is_empty()).then(|| DOMString::Text(attr.name.prefix.clone())))
    }
    fn localName(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.Attr()?.name.local.clone()))
    }
    fn name(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.Attr()?.name.Qualified()))
    }
    fn value(&self) -> IDLResult<DOMString> {
        let attr = self.Attr()?;
        Ok(DOMString::Text(self.Value(&attr)))
    }
    // Attr::setValue (attr.cc:74-88): an attached Attr sets its element's
    // attribute; a detached one its standalone value.
    fn setValue(&mut self, value: DOMString) -> IDLResult<()> {
        let attr = self.Attr()?;
        let value = value.ToText();
        let element = *attr.element.borrow();
        match element {
            Some(element) => {
                self.mutation = Some(DOMMutation {
                    mutation_type: DOMMutationType::kSetAttribute,
                    target_node_id: element,
                    name: attr.name.local.clone(),
                    prefix: attr.name.prefix.clone(),
                    namespace_uri: attr.name.namespace.clone(),
                    value,
                    ..Default::default()
                });
            }
            None => *attr.standalone_value.borrow_mut() = value,
        }
        Ok(())
    }
    fn ownerElement(&self) -> IDLResult<Option<HostObjectRef>> {
        let attr = self.Attr()?;
        let element = *attr.element.borrow();
        Ok(element.map(|id| HostObjectRef { id }))
    }
    // Attr::specified: always true.
    fn specified(&self) -> IDLResult<bool> {
        Ok(true)
    }
}

/// An Attr node member of Element (element.cc), answered over the
/// Window's Attr nodes by [`ElementAttrNode`].
pub enum ElementAttrOperation {
    /// Element::getAttributeNode (element.cc:8292-8304).
    Get { name: String },
    /// Element::getAttributeNodeNS (element.cc:8306-8318); "" is the null
    /// namespace.
    GetNS { namespace: String, local_name: String },
    /// Element::setAttributeNode / setAttributeNodeNS
    /// (element.cc:13801-13868; the NS variant is the same call).
    Set { attr: HostObjectRef },
    /// Element::removeAttributeNode (element.cc:8123-8146).
    Remove { attr: HostObjectRef },
    /// Document::createAttribute / createAttributeNS
    /// (document.cc:7844-7879): `MakeGarbageCollected<Attr>(*this, q_name,
    /// g_empty_atom)`, a new Attr of no element with an empty standalone
    /// value. The caller has validated the name; the element argument of
    /// [`ElementAttrNode`] is the Document and is not read.
    Create { namespace: String, prefix: String, local_name: String },
}

/// Element `element`'s Attr node member: the Attr wrapper it answers (or
/// none) and the attribute mutation it records, which the caller applies.
pub fn ElementAttrNode(
    document: &Document,
    store: &dyn DOMWrapperStore,
    nodes: &AttrNodes,
    element: u64,
    operation: ElementAttrOperation,
) -> IDLResult<(Option<HostObjectRef>, Option<DOMMutation>)> {
    let mut binding = AttrBinding {
        document,
        store,
        nodes,
        receiver: 0,
        mutation: None,
    };
    let answer = match operation {
        ElementAttrOperation::Get { name } => {
            // WeakLowercaseIfNecessary: an HTML element folds the name.
            let name = binding.FoldName(element, &name);
            let attribute = binding.Attributes(element).and_then(|attributes| {
                attributes.iter().find(|a| AttrName::Of(a).Qualified() == name).cloned()
            });
            attribute.map(|attribute| binding.Wrap(nodes.Ensure(element, &attribute)))
        }
        ElementAttrOperation::GetNS { namespace, local_name } => {
            let attribute = binding.Attributes(element).and_then(|attributes| {
                attributes
                    .iter()
                    .find(|a| a.namespace_uri == namespace && a.local_name == local_name)
                    .cloned()
            });
            attribute.map(|attribute| binding.Wrap(nodes.Ensure(element, &attribute)))
        }
        ElementAttrOperation::Set { attr } => binding.SetAttributeNode(element, attr)?,
        ElementAttrOperation::Remove { attr } => {
            let attr = NativeOf::<AttrOwner>(store, attr.id).map_err(|_| {
                IDLException::TypeError("parameter 1 is not of type 'Attr'.".into())
            })?;
            if *attr.element.borrow() != Some(element) {
                return Err(IDLException::DOM(
                    "NotFoundError",
                    "The node provided is owned by another element.",
                ));
            }
            let attribute = binding.Attributes(element).and_then(|attributes| {
                attributes.iter().find(|a| attr.name.Matches(a)).cloned()
            });
            let Some(attribute) = attribute else {
                return Err(IDLException::DOM(
                    "NotFoundError",
                    "The attribute was not found on this element.",
                ));
            };
            // Element::DetachAttrNodeAtIndex: the Attr keeps the value.
            let detached = nodes.Detach(element, &attribute);
            binding.mutation = Some(AttrBinding::RemoveMutation(element, &attribute));
            Some(binding.Wrap(detached))
        }
        ElementAttrOperation::Create { namespace, prefix, local_name } => {
            Some(binding.Wrap(Rc::new(AttrOwner {
                name: AttrName {
                    namespace,
                    prefix,
                    local: local_name,
                },
                element: RefCell::new(None),
                standalone_value: RefCell::new(String::new()),
            })))
        }
    };
    Ok((answer, binding.mutation))
}

/// Dispatch one generated NamedNodeMap or Attr member on wrapper
/// `receiver`; a mutation the member recorded is applied by the caller
/// through the returned operation.
pub fn DispatchAttr(
    document: &Document,
    store: &dyn DOMWrapperStore,
    nodes: &AttrNodes,
    interface: &str,
    receiver: u64,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<DOMOperation> {
    let mut binding = AttrBinding {
        document,
        store,
        nodes,
        receiver,
        mutation: None,
    };
    let result = match interface {
        "NamedNodeMap" => crate::idl::DispatchNamedNodeMap(&mut binding, operation, member, arguments),
        "Attr" => crate::idl::DispatchAttr(&mut binding, operation, member, arguments),
        _ => None,
    }?;
    Some(match binding.mutation {
        Some(mutation) if result.exception.is_none() && result.thrown.is_none() => {
            DOMOperation::Mutate {
                mutation,
                result,
                trace: true,
                catch_dom_exception: false,
            }
        }
        _ => DOMOperation::Done(result),
    })
}

/// A NamedNodeMap wrapper's indexed property (item) or named property
/// (getNamedItem, [LegacyUnenumerableNamedProperties]): `None` when
/// `member` is neither, so the property resolves on the prototype (a named
/// property never shadows an interface member).
pub fn IndexedOrNamedProperty(
    document: &Document,
    store: &dyn DOMWrapperStore,
    nodes: &AttrNodes,
    receiver: u64,
    member: &str,
) -> Option<HostResult> {
    const RESERVED: &[&str] = &[
        "length", "item", "getNamedItem", "getNamedItemNS", "setNamedItem", "setNamedItemNS",
        "removeNamedItem", "removeNamedItemNS", "constructor", "toString", "valueOf",
        "hasOwnProperty", "isPrototypeOf", "propertyIsEnumerable", "toLocaleString", "__proto__",
    ];
    if RESERVED.contains(&member) {
        return None;
    }
    let mut binding = AttrBinding {
        document,
        store,
        nodes,
        receiver,
        mutation: None,
    };
    let found = match member.parse::<u32>() {
        Ok(index) if index.to_string() == member && index != u32::MAX => binding.item(index),
        _ => binding.getNamedItem(DOMString::Text(member.to_owned())),
    };
    match found {
        Ok(Some(attr)) => Some(webapi_bindings::host_result::value(HostValue::Object(attr))),
        _ => None,
    }
}

/// The Node members of an Attr (attr.cc / node.cc for ATTRIBUTE_NODE):
/// nodeType 2, nodeName is the qualified name, nodeValue and textContent
/// the value; an Attr has no parent, siblings or children. `None` for a
/// Node member this does not answer.
pub fn AttrNodeMember(
    document: &Document,
    store: &dyn DOMWrapperStore,
    nodes: &AttrNodes,
    receiver: u64,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<DOMOperation> {
    let mut binding = AttrBinding {
        document,
        store,
        nodes,
        receiver,
        mutation: None,
    };
    let attr = binding.Attr().ok()?;
    let value = |value: HostValue| Some(DOMOperation::Done(webapi_bindings::host_result::value(value)));
    match (operation, member) {
        (IDLOperation::Get, "nodeType") => value(HostValue::Number(2.0)),
        (IDLOperation::Get, "nodeName") => value(HostValue::String(attr.name.Qualified())),
        (IDLOperation::Get, "nodeValue" | "textContent") => {
            value(HostValue::String(binding.Value(&attr)))
        }
        (IDLOperation::Set, "nodeValue" | "textContent") => {
            let text = match arguments.first() {
                Some(HostValue::String(text)) => text.clone(),
                Some(HostValue::String16(units)) => String::from_utf16_lossy(units),
                _ => String::new(),
            };
            binding.setValue(DOMString::Text(text)).ok()?;
            Some(match binding.mutation {
                Some(mutation) => DOMOperation::Mutate {
                    mutation,
                    result: HostResult::default(),
                    trace: true,
                    catch_dom_exception: false,
                },
                None => DOMOperation::Done(HostResult::default()),
            })
        }
        (IDLOperation::Get, "ownerDocument") => {
            let element = *attr.element.borrow();
            let owner = element
                .and_then(|element| document.FindNodeById(element))
                .and_then(|index| document.Node(index).OwnerDocumentNode())
                .map(|owner| owner.Id())
                .unwrap_or_else(|| document.Node(document.Root()).Id());
            value(HostValue::Object(HostObjectRef { id: owner }))
        }
        (IDLOperation::Get, "isConnected") => value(HostValue::Boolean(false)),
        (
            IDLOperation::Get,
            "parentNode" | "parentElement" | "firstChild" | "lastChild" | "previousSibling"
            | "nextSibling",
        ) => value(HostValue::Null(JavaScriptNull)),
        (IDLOperation::Call, "hasChildNodes") => value(HostValue::Boolean(false)),
        _ => None,
    }
}
