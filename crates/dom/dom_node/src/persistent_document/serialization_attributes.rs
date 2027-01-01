// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Retained typed values of EditingStyle's HTML attribute equivalents.
//! Chromium editing_style.cc:337-416,1198-1227; html_font_element.cc:53-156;
//! styled_markup_serializer.cc:278-304. Parse once per original attribute
//! mutation, in the DOM owner; serialization borrows/clones canonical values.
use style_parser::css_property_value_set::RulePropertySetRef;
use style_parser::css_value::ValueRef;
use super::*;
use style_values::{CSSPropertyID, CSSValueID};
use style_parser::{
    css_parser_context::{CSSParserContext, SecureContextMode},
    css_values,
    property_parser::{
        ParsePropertyWithContext, PropertyParseError,
        PropertyParseErrorKind,
    },
};
use style_parser::{
    css_parser_mode::CSSParserMode,
    css_property_value_set::{CSSPropertyValueSetRuleHandle, MutableCSSPropertyValueSet},
};

impl crate::supplementable::Supplement<DOMNode> for SerializationAttributeValues {}

impl DOMNode {
    // The parser below reads only null-namespace attribute equivalents.
    // A removed attribute must invalidate the same values as a replacement.
    pub(super) fn InvalidateSerializationAttributeValues(&mut self, name: &str, namespace: &str) {
        if namespace.is_empty() && matches!(name, "color" | "face" | "size" | "dir" | "background") {
            self.supplements.Remove::<SerializationAttributeValues>();
        }
    }
}

struct SerializationAttributeValues {
    secure: bool,
    implicit: Option<RulePropertySetRef>,
    background: Option<ValueRef>,
    // HtmlAttributeEquivalent parses dir independently as direction and
    // unicode-bidi. Keep these separate from serializer wrapping style.
    direction: Option<ValueRef>,
    unicode_bidi: Option<ValueRef>,
}

/// HTMLFontElement::ParseFontSize and CssValueFromFontSizeNumber
/// (core/html/html_font_element.cc:44-114,131-157 at 6c1d401f).
/// Only the ASCII prefix matters for both UTF-8 and WTF-16 attributes.
pub fn CssValueFromFontSizeNumber<T: Copy + Into<u16>>(units: &[T]) -> Option<CSSValueID> {
    let mut chars = units.iter().copied().map(Into::into).peekable();
    while chars.next_if(|c| matches!(*c, 9 | 10 | 12 | 13 | 32)).is_some() {}
    let mode = match chars.next_if(|c| matches!(*c, 43 | 45)) {
        Some(43) => 1,
        Some(45) => -1,
        _ => 0,
    };
    let mut digits = chars.take_while(|c| (48..=57).contains(c));
    let first = i32::from(digits.next()? - 48);
    let mut value = digits
        .try_fold(first, |n, c| n.checked_mul(10)?.checked_add(i32::from(c - 48)))
        .unwrap_or(0);
    value = match mode {
        1 => value.checked_add(3).unwrap_or(value),
        -1 => 3i32.checked_sub(value).unwrap_or(value),
        _ => value,
    };
    Some(match value.clamp(1, 7) {
        1 => CSSValueID::kXSmall,
        2 => CSSValueID::kSmall,
        3 => CSSValueID::kMedium,
        4 => CSSValueID::kLarge,
        5 => CSSValueID::kXLarge,
        6 => CSSValueID::kXxLarge,
        _ => CSSValueID::kXxxLarge,
    })
}

impl PersistentDocument {
    fn EnsureSerializationAttributeValues(
        &self,
        element: usize,
    ) -> Result<Rc<SerializationAttributeValues>, PropertyParseError> {
        let node = &self.arena[element];
        let secure = self.SecurityContext().IsSecureContext();
        if let Some(values) = node.supplements.Get::<SerializationAttributeValues>() {
            if values.secure == secure {
                return Ok(values);
            }
            node.supplements.Remove::<SerializationAttributeValues>();
        }
        let context = CSSParserContext::FromMode(
            CSSParserMode::kHTMLQuirksMode,
            if secure {
                SecureContextMode::kSecureContext
            } else {
                SecureContextMode::kInsecureContext
            },
            None,
        );
        let mut implicit = MutableCSSPropertyValueSet::new_in(
            CSSParserMode::kHTMLQuirksMode,
            self.MatchedPropertiesAllocator().clone(),
        );
        let mut background = None;
        let mut direction = None;
        let mut unicode_bidi = None;
        for (attribute, utf16) in node.attributes.iter().zip(&node.attribute_utf16) {
            if !attribute.namespace_uri.is_empty() {
                continue;
            }
            let property = if node.IsHTMLElement("font") {
                match attribute.local_name.as_str() {
                    "color" => Some(CSSPropertyID::kColor),
                    "face" => Some(CSSPropertyID::kFontFamily),
                    "size" => {
                        if let Some(id) = CssValueFromFontSizeNumber(&utf16.value) {
                            implicit.SetProperty(
                                CSSPropertyID::kFontSize,
                                css_values::identifier(id),
                                false,
                            );
                        }
                        continue;
                    }
                    _ => None,
                }
            } else {
                None
            };
            if let Some(property) = property {
                match ParsePropertyWithContext(
                    property,
                    &foundation::String::from_utf16(&utf16.value),
                    false,
                    &context,
                ) {
                    Ok(properties) => {
                        for property in properties {
                            implicit.SetLonghandProperty(property);
                        }
                    }
                    Err(error) if error.kind == PropertyParseErrorKind::Invalid => {}
                    Err(error) => return Err(error),
                }
            }
            if attribute.local_name == "dir" {
                for property in [CSSPropertyID::kDirection, CSSPropertyID::kUnicodeBidi] {
                    match ParsePropertyWithContext(
                        property,
                        &foundation::String::from_utf16(&utf16.value),
                        false,
                        &context,
                    ) {
                        Ok(properties) => {
                            let value = properties
                                .into_iter()
                                .find(|value| value.PropertyID() == property)
                                .map(|value| value.ValueRef());
                            match property {
                                CSSPropertyID::kDirection => direction = value,
                                CSSPropertyID::kUnicodeBidi => unicode_bidi = value,
                                _ => unreachable!(),
                            }
                        }
                        Err(error) if error.kind == PropertyParseErrorKind::Invalid => {}
                        Err(error) => return Err(error),
                    }
                }
            }
            if attribute.local_name == "background" {
                // Exact source ParseAndSetProperty input. The raw attribute is
                // intentionally not escaped: malformed quote/backslash syntax
                // has the same CSS parser invalid-value result as Blink.
                let mut units: Vec<u16> = "url('".encode_utf16().collect();
                units.extend_from_slice(&utf16.value);
                units.extend("')".encode_utf16());
                match ParsePropertyWithContext(
                    CSSPropertyID::kBackgroundImage,
                    &foundation::String::from_utf16(&units),
                    false,
                    &context,
                ) {
                    Ok(properties) => {
                        background = properties
                            .into_iter()
                            .find(|property| {
                                property.PropertyID() == CSSPropertyID::kBackgroundImage
                            })
                            .map(|property| property.ValueRef())
                    }
                    Err(error) if error.kind == PropertyParseErrorKind::Invalid => {}
                    Err(error) => return Err(error),
                }
            }
        }
        let implicit = (!implicit.Properties().is_empty()).then(|| {
            CSSPropertyValueSetRuleHandle::FromMutable(implicit.IntoShared())
        });
        let values = Rc::new(SerializationAttributeValues {
            secure,
            implicit,
            background,
            direction,
            unicode_bidi,
        });
        node.supplements.Provide(values.clone());
        Ok(values)
    }
    pub fn ImplicitSerializationStyle(
        &self,
        element: usize,
    ) -> Result<
        Option<RulePropertySetRef>,
        PropertyParseError,
    > {
        Ok(self.EnsureSerializationAttributeValues(element)?.implicit.clone())
    }
    pub fn BackgroundAttributeImage(
        &self,
        element: usize,
    ) -> Result<Option<ValueRef>, PropertyParseError> {
        Ok(self.EnsureSerializationAttributeValues(element)?.background.clone())
    }
    /// editing_style.cc:337-416. Reuses the original attribute mutation's
    /// compiled CSSValue (including HTMLFontElement's legacy size parser).
    pub fn EditingStyleAttributeCSSValue(
        &self,
        element: usize,
        property: CSSPropertyID,
    ) -> Result<Option<ValueRef>, PropertyParseError> {
        let values = self.EnsureSerializationAttributeValues(element)?;
        Ok(match property {
            CSSPropertyID::kDirection => values.direction.clone(),
            CSSPropertyID::kUnicodeBidi => values.unicode_bidi.clone(),
            CSSPropertyID::kFontSize | CSSPropertyID::kFontFamily | CSSPropertyID::kColor => {
                values.implicit.as_ref().and_then(|style| {
                    style.WithPropertySet(|style| style.GetPropertyValueRef(property))
                })
            }
            _ => unreachable!("HtmlAttributeEquivalent's five source properties"),
        })
    }
    /// Element.cc:4138-4150, ElementData.cc:98-112 and Attribute::Matches.
    /// The canonical UTF-16 attribute values are compared by qualified local
    /// name and namespace; prefixes and iteration order do not affect equality.
    pub fn HasEquivalentAttributesForEditing(&self, first: usize, second: usize) -> bool {
        if first == second {
            return true;
        }
        let first = self.Node(first).AttributesUTF16();
        let second = self.Node(second).AttributesUTF16();
        first.len() == second.len()
            && first.iter().all(|attribute| {
                second.iter().any(|other| {
                    attribute.QualifiedNameUTF16().local_name == other.QualifiedNameUTF16().local_name
                        && attribute.QualifiedNameUTF16().namespace_uri == other.QualifiedNameUTF16().namespace_uri
                        && attribute.value == other.value
                })
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attribute(name: &str, value: &str) -> DOMAttribute {
        DOMAttribute {
            local_name: name.into(),
            value: value.into(),
            ..Default::default()
        }
    }

    #[test]
    fn direction_changes_invalidate_only_serialization_values() {
        let mut dom = DOM::new();
        let doc = dom.GetDocumentMut();
        let node = doc.CreateElementDefault(DOMNamespace::kHTML, "div".into());
        let resize = doc.EnsureResizeObserverData(node);
        let intersection = doc.EnsureIntersectionObserverData(node);
        let direction = |d: &PersistentDocument| {
            d.EditingStyleAttributeCSSValue(node, CSSPropertyID::kDirection).unwrap()
        };

        assert!(direction(doc).is_none());
        doc.SetAttribute(node, attribute("dir", "ltr"));
        let first = direction(doc).unwrap();
        doc.SetAttribute(node, attribute("title", "unrelated"));
        assert!(Rc::ptr_eq(&first, &direction(doc).unwrap()));
        doc.SetAttribute(node, attribute("dir", "rtl"));
        assert!(matches!(
            direction(doc).unwrap().Payload(),
            style_parser::css_value::CSSValuePayload::kIdentifierClass(id) if id.0 == CSSValueID::kRtl
        ));
        assert!(matches!(
            first.Payload(),
            style_parser::css_value::CSSValuePayload::kIdentifierClass(id) if id.0 == CSSValueID::kLtr
        ));
        doc.RemoveAttributeDefault(node, "dir");
        assert!(direction(doc).is_none());
        assert!(Rc::ptr_eq(&resize, &doc.EnsureResizeObserverData(node)));
        assert!(Rc::ptr_eq(&intersection, &doc.EnsureIntersectionObserverData(node)));
    }

    #[test]
    fn removing_a_font_attribute_rebuilds_the_retained_property_set() {
        let mut dom = DOM::new();
        let doc = dom.GetDocumentMut();
        let node = doc.CreateElementDefault(DOMNamespace::kHTML, "font".into());
        doc.SetAttribute(node, attribute("size", "4"));
        let first = doc.ImplicitSerializationStyle(node).unwrap().unwrap();
        assert!(Rc::ptr_eq(&first, &doc.ImplicitSerializationStyle(node).unwrap().unwrap()));
        doc.RemoveAttributeDefault(node, "size");
        assert!(doc.ImplicitSerializationStyle(node).unwrap().is_none());
        assert!(first.WithPropertySet(|style| style.GetPropertyValueRef(CSSPropertyID::kFontSize)).is_some());
    }

    #[test]
    fn font_loading_follows_the_document_through_parser_handoff() {
        let owner = Rc::new(RefCell::new(DOM::new()));
        let original = owner.borrow().GetDocument().FontLoading();
        let mut parser = DOM::new();
        let replacement = parser.GetDocument().FontLoading();
        assert!(!Rc::ptr_eq(&original, &replacement));
        DOM::WithDocument(&owner, parser.GetDocumentMut(), || {
            assert!(Rc::ptr_eq(&replacement, &owner.borrow().GetDocument().FontLoading()));
        });
        assert!(Rc::ptr_eq(&original, &owner.borrow().GetDocument().FontLoading()));
        assert!(Rc::ptr_eq(&replacement, &parser.GetDocument().FontLoading()));
    }
}
