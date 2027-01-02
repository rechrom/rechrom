//! ElementRareData's NamedNodeMap and AttrNodeList. The Document stores
//! the sparse lists by element id. Only materialized attributes have a
//! node. The attribute's current value stays in the element's storage.
//! Chromium 6c1d401fcca5, core/dom/{element.cc,attr.cc,named_node_map.cc}.
use super::{DOMAttribute, PersistentDocument};
use crate::node_references::NodeReferenceChange;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub struct NamedNodeMap {
    pub element: u64,
}

#[derive(Default)]
pub(super) struct ElementAttributes {
    map: Option<Rc<NamedNodeMap>>,
    nodes: Vec<Rc<Attr>>,
}

#[derive(Debug)]
pub struct AttrName {
    pub namespace: String,
    pub prefix: String,
    pub local: String,
}

impl AttrName {
    pub fn Of(attribute: &DOMAttribute) -> Self {
        Self {
            namespace: attribute.namespace_uri.clone(),
            prefix: attribute.prefix.clone(),
            local: attribute.local_name.clone(),
        }
    }

    pub fn Qualified(&self) -> String {
        if self.prefix.is_empty() {
            self.local.clone()
        } else {
            format!("{}:{}", self.prefix, self.local)
        }
    }
}

#[derive(Debug)]
pub struct Attr {
    name: AttrName,
    element: Cell<Option<u64>>,
    standalone_value: RefCell<String>,
}

impl Attr {
    pub fn Standalone(name: AttrName, value: String) -> Self {
        Self {
            name,
            element: Cell::new(None),
            standalone_value: RefCell::new(value),
        }
    }

    pub fn Name(&self) -> &AttrName {
        &self.name
    }

    pub fn OwnerElement(&self) -> Option<u64> {
        self.element.get()
    }

    // QualifiedName::Matches compares the namespace and local name only.
    pub fn Names(&self, attribute: &DOMAttribute) -> bool {
        attribute.namespace_uri == self.name.namespace && attribute.local_name == self.name.local
    }

    pub fn StandaloneAttribute(&self) -> DOMAttribute {
        DOMAttribute {
            prefix: self.name.prefix.clone(),
            local_name: self.name.local.clone(),
            namespace_uri: self.name.namespace.clone(),
            value: self.standalone_value.borrow().clone(),
        }
    }

    // Attr::value (attr.cc:67-72).
    pub fn Value(&self, document: &PersistentDocument) -> String {
        if let Some(owner) = self.OwnerElement() {
            return document
                .FindNodeById(owner)
                .and_then(|index| {
                    document
                        .Node(index)
                        .Attributes()
                        .iter()
                        .find(|a| self.Names(a))
                })
                .map(|a| a.value.clone())
                .unwrap_or_default();
        }
        self.standalone_value.borrow().clone()
    }

    pub fn SetStandaloneValue(&self, value: String) {
        debug_assert!(self.OwnerElement().is_none());
        *self.standalone_value.borrow_mut() = value;
    }
}

impl PersistentDocument {
    // Element::attributesForBindings (element.cc:1773-1782).
    pub fn AttributesForBindings(&self, element: u64) -> Rc<NamedNodeMap> {
        self.element_attributes
            .borrow_mut()
            .entry(element)
            .or_default()
            .map
            .get_or_insert_with(|| Rc::new(NamedNodeMap { element }))
            .clone()
    }

    // Element::AttrIfExists / EnsureAttr (element.cc:12236-12255).
    pub fn EnsureAttr(&self, element: u64, attribute: &DOMAttribute) -> Rc<Attr> {
        let mut table = self.element_attributes.borrow_mut();
        let list = &mut table.entry(element).or_default().nodes;
        if let Some(attr) = list.iter().find(|attr| attr.Names(attribute)) {
            return attr.clone();
        }
        let attr = Rc::new(Attr {
            name: AttrName::Of(attribute),
            element: Cell::new(Some(element)),
            standalone_value: RefCell::default(),
        });
        list.push(attr.clone());
        attr
    }

    // Element::DetachAttrNodeFromElementWithValue (element.cc:12257-12268)
    // and Attr::DetachFromElementWithValue (attr.cc:111-115). A regular
    // removeAttribute must never materialize a previously unread Attr.
    pub(super) fn DetachAttrIfExists(
        &self,
        element: u64,
        attribute: &DOMAttribute,
    ) -> Option<Rc<Attr>> {
        let mut table = self.element_attributes.borrow_mut();
        let entry = table.get_mut(&element)?;
        let index = entry.nodes.iter().position(|attr| attr.Names(attribute))?;
        let attr = entry.nodes.remove(index);
        if entry.nodes.is_empty() && entry.map.is_none() {
            table.remove(&element);
        }
        attr.element.set(None);
        attr.SetStandaloneValue(attribute.value.clone());
        self.NotifyNodeReference(NodeReferenceChange::Attr {
            element,
            attr: Rc::downgrade(&attr),
            attached: false,
        });
        Some(attr)
    }

    // The Attr-returning remove/replace operations also return a standalone
    // node when the old attribute had no node (element.cc:1282-1296,13841-13859).
    pub fn DetachAttribute(&self, element: u64, attribute: &DOMAttribute) -> Rc<Attr> {
        self.DetachAttrIfExists(element, attribute)
            .unwrap_or_else(|| {
                Rc::new(Attr::Standalone(
                    AttrName::Of(attribute),
                    attribute.value.clone(),
                ))
            })
    }

    // Element::setAttributeNode (element.cc:13801-13868), after detaching
    // the previous node. Only reattachment changes an existing node's owner.
    pub fn AttachAttrNodeToElement(&self, element: u64, attr: &Rc<Attr>) {
        debug_assert!(attr.OwnerElement().is_none());
        attr.element.set(Some(element));
        attr.standalone_value.take();
        self.element_attributes
            .borrow_mut()
            .entry(element)
            .or_default()
            .nodes
            .push(attr.clone());
        self.NotifyNodeReference(NodeReferenceChange::Attr {
            element,
            attr: Rc::downgrade(attr),
            attached: true,
        });
    }
}
