//! HTMLDocument::AddNamedItem / RemoveNamedItem (html_document.cc:96-116)
//! and DocumentNameCollection::ElementMatches (document_name_collection.cc).
use super::{DOMDocumentType, DOMNamespace, DOMNode, DOMNodeType, PersistentDocument};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

type NamedItemObserver = dyn Fn(&str, bool);

#[derive(Default)]
pub(super) struct NamedItems {
    counts: HashMap<String, usize>,
    observers: RefCell<Vec<Weak<NamedItemObserver>>>,
}

fn attribute<'a>(node: &'a DOMNode, key: &str) -> Option<&'a str> {
    let value = match key {
        "id" => node.GetIdAttribute(),
        _ => node.FindAttribute(key).map(|a| a.value.as_str()),
    };
    value.filter(|v| !v.is_empty())
}

// Element::GetNamedItemType and UpdateIdNamedItemRegistration
// (element.cc:12172-12219). Register the id of an image only with a name.
fn registers_name(node: &DOMNode) -> bool {
    node.Type() == DOMNodeType::kElement
        && node.Namespace() == DOMNamespace::kHTML
        && matches!(node.Name(), "embed" | "form" | "iframe" | "img" | "object")
}

fn registers_id(node: &DOMNode) -> bool {
    node.IsHTMLElement("object") || (node.IsHTMLElement("img") && attribute(node, "name").is_some())
}

impl NamedItems {
    // Every addition installs the native property again (including after
    // author deletion). Only the last removal deletes it.
    fn update(&mut self, key: &str, add: bool) {
        if key.is_empty() {
            return;
        }
        if add {
            *self.counts.entry(key.to_owned()).or_default() += 1;
        } else {
            let Some(count) = self.counts.get_mut(key) else {
                return;
            };
            *count -= 1;
            if *count != 0 {
                return;
            }
            self.counts.remove(key);
        }
        self.observers.get_mut().retain(|observer| {
            let Some(observer) = observer.upgrade() else {
                return false;
            };
            observer(key, add);
            true
        });
    }

    pub(super) fn change(&mut self, old: Option<&str>, new: Option<&str>) {
        if old != new {
            if let Some(key) = old {
                self.update(key, false);
            }
            if let Some(key) = new {
                self.update(key, true);
            }
        }
    }

    pub(super) fn register(&mut self, node: &DOMNode, add: bool) {
        if !registers_name(node) {
            return;
        }
        if registers_id(node) {
            if let Some(id) = attribute(node, "id") {
                self.update(id, add);
            }
        }
        if let Some(name) = attribute(node, "name") {
            self.update(name, add);
        }
    }
}

impl PersistentDocument {
    pub fn HasNamedItem(&self, name: &str) -> bool {
        self.named_items.counts.contains_key(name)
    }

    /// LocalWindowProxy::NamedItemAdded/Removed. Only the active HTML
    /// Document wrapper subscribes. Observers queue changes without running
    /// author code during a tree mutation. Replay names parsed before wrap.
    pub fn ObserveNamedItems(&self, observer: &Rc<dyn Fn(&str, bool)>) -> bool {
        if self.DocumentType(self.root) != DOMDocumentType::kHTML {
            return false;
        }
        self.named_items
            .observers
            .borrow_mut()
            .push(Rc::downgrade(observer));
        if !self.named_items.counts.is_empty() {
            let mut current = self.NextNodeWithin(self.root, Some(self.root), false);
            while let Some(i) = current {
                let node = self.Node(i);
                if registers_name(node) {
                    if let Some(id) = attribute(node, "id").filter(|_| registers_id(node)) {
                        observer(id, true);
                    }
                    if let Some(name) = attribute(node, "name") {
                        observer(name, true);
                    }
                }
                current = self.NextNodeWithin(i, Some(self.root), false);
            }
        }
        true
    }

    pub(super) fn UpdateElementNamedItem(
        &mut self,
        element: usize,
        old: Option<&str>,
        new: Option<&str>,
    ) {
        let node = &self.arena[element];
        if old == new
            || !registers_name(node)
            || self.RegisteredTreeScope(element) != Some(self.root)
        {
            return;
        }
        self.named_items.change(old, new);
        let had_name = old.is_some_and(|v| !v.is_empty());
        let has_name = new.is_some_and(|v| !v.is_empty());
        if node.IsHTMLElement("img") && had_name != has_name {
            if let Some(id) = attribute(node, "id") {
                self.named_items.update(id, has_name);
            }
        }
    }

    pub(super) fn UpdateIdNamedItemRegistration(
        &mut self,
        element: usize,
        old: Option<&str>,
        new: Option<&str>,
    ) {
        if registers_id(&self.arena[element]) {
            self.named_items.change(old, new);
        }
    }

    pub fn DocumentNameMatches(&self, element: usize, key: &str) -> bool {
        let node = self.Node(element);
        if !registers_name(node)
            || !(attribute(node, "name") == Some(key)
                || (registers_id(node) && attribute(node, "id") == Some(key)))
        {
            return false;
        }
        // HTMLObjectElement::IsExposed / HTMLEmbedElement::IsExposed.
        // An object ancestor of either already contains an object/embed,
        // so cannot itself be exposed. Only an object's descendants remain.
        if node.IsHTMLElement("object") {
            let mut current = self.NextNodeWithin(element, Some(element), false);
            while let Some(i) = current {
                let child = self.Node(i);
                if child.IsHTMLElement("object") || child.IsHTMLElement("embed") {
                    return false;
                }
                current = self.NextNodeWithin(i, Some(element), false);
            }
        }
        true
    }
}
