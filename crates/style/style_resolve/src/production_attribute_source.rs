// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! The live-DOM attribute source for attr() substitution and container
//! style() queries (StyleCascade reads Element::getAttribute).
#![allow(non_snake_case)]
use crate::custom_properties::AttributeSource;
use foundation::{AtomicString, String};

/// Uses the admitted DOM owner directly. Attribute namespaces other than null
/// are excluded, matching getAttributeNS(g_null_atom, ...) in StyleCascade.
pub struct PersistentAttributeSource<'a> {
    document: &'a dom::Document,
    ultimate_originating_element: usize,
    lowercase_names: bool,
}
impl<'a> PersistentAttributeSource<'a> {
    pub fn new(
        document: &'a dom::Document,
        ultimate_originating_element: usize,
        lowercase_names: bool,
    ) -> Self {
        assert_eq!(
            document.Node(ultimate_originating_element).Type(),
            dom::persistent_document::DOMNodeType::kElement
        );
        Self {
            document,
            ultimate_originating_element,
            lowercase_names,
        }
    }
}
impl AttributeSource for PersistentAttributeSource<'_> {
    fn GetAttribute(&self, local_name: &AtomicString) -> String {
        let name = if self.lowercase_names {
            local_name.Utf8().to_ascii_lowercase()
        } else {
            local_name.Utf8()
        };
        self.document
            .Node(self.ultimate_originating_element)
            .Attributes()
            .iter()
            .find(|attribute| attribute.namespace_uri.is_empty() && attribute.local_name == name)
            .map_or_else(String::default, |attribute| {
                String::from(attribute.value.as_str())
            })
    }
}
