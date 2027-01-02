// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium 6c1d401f, core/dom/node.cc:2238-2369 and element.cc:4164-4182.
use super::{DOMNode, DOMNodeType, PersistentDocument};
use foundation::AtomicString;

impl PersistentDocument {
    // Both locate algorithms walk parentElement. Stop at the actual DOM
    // parent boundary, including a shadow root. An Attr starts at its live
    // owner element, or has no context after detachment.
    fn NamespaceElements(&self, index: usize) -> impl Iterator<Item = &DOMNode> {
        let parent = move |node: &DOMNode| {
            let parent = self.Node(node.Parent()?);
            (parent.Type() == DOMNodeType::kElement).then_some(parent)
        };
        let node = self.Node(index);
        let context = match node.Type() {
            DOMNodeType::kElement => Some(node),
            DOMNodeType::kDocument => self.DocumentElementOf(index).map(|i| self.Node(i)),
            DOMNodeType::kDocumentType | DOMNodeType::kDocumentFragment => None,
            _ => parent(node),
        };
        std::iter::successors(context, move |element| parent(element))
    }

    // Node::lookupNamespaceURI. An empty declaration stops the search.
    pub fn LookupNamespaceURI(&self, index: usize, prefix: &AtomicString) -> AtomicString {
        let null = AtomicString::default();
        let prefix = if prefix.empty() { &null } else { prefix };
        for element in self.NamespaceElements(index) {
            if prefix == "xml" {
                return AtomicString::from_str("http://www.w3.org/XML/1998/namespace");
            }
            if prefix == "xmlns" {
                return AtomicString::from_str("http://www.w3.org/2000/xmlns/");
            }
            let tag = element.TagQName();
            if !tag.NamespaceURI().IsNull() && tag.Prefix() == prefix {
                return tag.NamespaceURI().clone();
            }
            for attr in element.AttributesUTF16() {
                let name = &attr.name;
                if (name.Prefix() == "xmlns" && name.LocalName() == prefix)
                    || (name.LocalName() == "xmlns" && prefix.IsNull())
                {
                    return if attr.value.is_empty() {
                        null
                    } else {
                        AtomicString::from_utf16(&attr.value)
                    };
                }
            }
        }
        null
    }

    // Node::lookupPrefix and Element::LocateNamespacePrefix. Attribute
    // order matters when two prefixes name the same namespace.
    pub fn LookupPrefix(&self, index: usize, uri: &AtomicString) -> AtomicString {
        if uri.empty() {
            return AtomicString::default();
        }
        for element in self.NamespaceElements(index) {
            let tag = element.TagQName();
            if !tag.Prefix().IsNull() && tag.NamespaceURI() == uri {
                return tag.Prefix().clone();
            }
            for attr in element.AttributesUTF16() {
                if attr.name.Prefix() == "xmlns" && Some(&*attr.value) == uri.utf16_units() {
                    return attr.name.LocalName().clone();
                }
            }
        }
        AtomicString::default()
    }

    pub fn IsDefaultNamespace(&self, index: usize, uri: &AtomicString) -> bool {
        let null = AtomicString::default();
        let uri = if uri.empty() { &null } else { uri };
        &self.LookupNamespaceURI(index, &null) == uri
    }
}
