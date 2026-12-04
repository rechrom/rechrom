//! DOMStringMap of HTMLOrSVGOrMathMLElement.dataset (idl/dom_string_map.idl):
//! Blink core/dom/dataset_dom_string_map.cc at 6c1d401fcca5. The named
//! properties of an element's dataset map to its `data-*` attributes; the
//! facade's named-property wrapper (V8DOMStringMap's interceptors) calls
//! these over the element's attributes, and the setter / deleter return
//! the attribute mutation the facade runs.

use dom::Document;

/// The native object of an element's dataset ([SameObject]: one per
/// element, DatasetDOMStringMap's `element_`).
pub struct DatasetDOMStringMap {
    pub element: u64,
}

/// IsValidAttributeName (dataset_dom_string_map.cc:36-49).
fn IsValidAttributeName(name: &[u16]) -> bool {
    let prefix: Vec<u16> = "data-".encode_utf16().collect();
    name.starts_with(&prefix) && !name[5..].iter().any(|&c| (b'A' as u16..=b'Z' as u16).contains(&c))
}

fn IsAsciiLower(c: u16) -> bool {
    (b'a' as u16..=b'z' as u16).contains(&c)
}

fn IsAsciiUpper(c: u16) -> bool {
    (b'A' as u16..=b'Z' as u16).contains(&c)
}

/// ConvertAttributeNameToPropertyName (dataset_dom_string_map.cc:51-70).
fn ConvertAttributeNameToPropertyName(name: &[u16]) -> Vec<u16> {
    let mut result = Vec::with_capacity(name.len());
    let mut i = 5;
    while i < name.len() {
        let character = name[i];
        if character == '-' as u16 && i + 1 < name.len() && IsAsciiLower(name[i + 1]) {
            result.push(name[i + 1] - 32);
            i += 1;
        } else {
            result.push(character);
        }
        i += 1;
    }
    result
}

/// PropertyNameMatchesAttributeName (dataset_dom_string_map.cc:72-121).
fn PropertyNameMatchesAttributeName(property: &[u16], attribute: &[u16]) -> bool {
    let prefix: Vec<u16> = "data-".encode_utf16().collect();
    if !attribute.starts_with(&prefix) {
        return false;
    }
    let (mut a, mut p) = (5, 0);
    let mut word_boundary = false;
    while a < attribute.len() && p < property.len() {
        let current = attribute[a];
        if current == '-' as u16 && a + 1 < attribute.len() && IsAsciiLower(attribute[a + 1]) {
            word_boundary = true;
        } else {
            let compare = if word_boundary && IsAsciiLower(current) { current - 32 } else { current };
            if compare != property[p] {
                return false;
            }
            p += 1;
            word_boundary = false;
        }
        a += 1;
    }
    a == attribute.len() && p == property.len()
}

/// IsValidPropertyName (dataset_dom_string_map.cc:123-131).
pub fn IsValidPropertyName(name: &[u16]) -> bool {
    !name
        .windows(2)
        .any(|pair| pair[0] == '-' as u16 && IsAsciiLower(pair[1]))
}

/// ConvertPropertyNameToAttributeName (dataset_dom_string_map.cc:135-151).
pub fn ConvertPropertyNameToAttributeName(name: &[u16]) -> String {
    let mut result: Vec<u16> = "data-".encode_utf16().collect();
    for &character in name {
        if IsAsciiUpper(character) {
            result.push('-' as u16);
            result.push(character + 32);
        } else {
            result.push(character);
        }
    }
    String::from_utf16_lossy(&result)
}

/// The element's attributes as (local name, value) UTF-16 pairs.
fn Attributes(document: &Document, element: u64) -> Vec<(Vec<u16>, String)> {
    let Some(index) = document.FindNodeById(element) else {
        return Vec::new();
    };
    document
        .Node(index)
        .Attributes()
        .iter()
        .map(|attribute| (attribute.local_name.encode_utf16().collect(), attribute.value.clone()))
        .collect()
}

/// DatasetDOMStringMap::GetNames (dataset_dom_string_map.cc:153-159).
pub fn Names(document: &Document, element: u64) -> Vec<String> {
    Attributes(document, element)
        .into_iter()
        .filter(|(name, _)| IsValidAttributeName(name))
        .map(|(name, _)| String::from_utf16_lossy(&ConvertAttributeNameToPropertyName(&name)))
        .collect()
}

/// DatasetDOMStringMap::item (dataset_dom_string_map.cc:161-169): the
/// value of the first matching attribute, `None` without one.
pub fn Item(document: &Document, element: u64, name: &str) -> Option<String> {
    let property: Vec<u16> = name.encode_utf16().collect();
    Attributes(document, element)
        .into_iter()
        .find(|(attribute, _)| PropertyNameMatchesAttributeName(&property, attribute))
        .map(|(_, value)| value)
}

/// DatasetDOMStringMap::Contains (dataset_dom_string_map.cc:171-178).
pub fn Contains(document: &Document, element: u64, name: &str) -> bool {
    Item(document, element, name).is_some()
}

/// DatasetDOMStringMap::SetItem (dataset_dom_string_map.cc:180-192): the
/// attribute name to set, or the SyntaxError message.
pub fn SetItemAttribute(name: &str) -> Result<String, String> {
    let property: Vec<u16> = name.encode_utf16().collect();
    if !IsValidPropertyName(&property) {
        return Err(format!("'{name}' is not a valid property name."));
    }
    Ok(ConvertPropertyNameToAttributeName(&property))
}

/// DatasetDOMStringMap::DeleteItem (dataset_dom_string_map.cc:194-203):
/// the attribute to remove, `None` when nothing is deleted.
pub fn DeleteItemAttribute(document: &Document, element: u64, name: &str) -> Option<String> {
    let property: Vec<u16> = name.encode_utf16().collect();
    if !IsValidPropertyName(&property) {
        return None;
    }
    let attribute = ConvertPropertyNameToAttributeName(&property);
    let index = document.FindNodeById(element)?;
    document
        .Node(index)
        .Attributes()
        .iter()
        .any(|existing| existing.local_name == attribute && existing.namespace_uri.is_empty())
        .then_some(attribute)
}
