// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! The live-DOM attribute source for attr() substitution and container
//! style() queries (StyleCascade reads Element::getAttribute).
//! Rechrom glue: the document-backed reader StyleCascade's attr() uses in place
//! of Element::getAttribute.
#![allow(non_snake_case)]
use foundation::{AtomicString, String};
pub use crate::custom_properties::{
    AttributeResolutionState, AttributeResolver, AttributeType, ConsumeAttributeHeader,
    ConsumeAttributeType, ParseAttributeValue, StringData,
};

/// Uses the admitted DOM owner directly. Attribute namespaces other than null
/// are excluded, matching getAttributeNS(g_null_atom, ...) in StyleCascade.
pub struct PersistentAttributeSource<'a> {
    document: &'a style_contracts::style_document::StyleDocument,
    ultimate_originating_element: usize,
    lowercase_names: bool,
}
impl<'a> PersistentAttributeSource<'a> {
    pub fn new(
        document: &'a style_contracts::style_document::StyleDocument,
        ultimate_originating_element: usize,
        lowercase_names: bool,
    ) -> Self {
        assert_eq!(
            document.Query(ultimate_originating_element).node.Type(),
            style_contracts::values::DOMNodeType::kElement
        );
        Self {
            document,
            ultimate_originating_element,
            lowercase_names,
        }
    }
}
impl PersistentAttributeSource<'_> {
    // cpp: Element::getAttributeNS(g_null_atom, name). A null string means
    // no attribute; an empty string is a present value.
    pub fn GetAttribute(&self, local_name: &AtomicString) -> String {
        let name = if self.lowercase_names {
            local_name.Utf8().to_ascii_lowercase()
        } else {
            local_name.Utf8()
        };
        // style_cascade.cc:2441-2445, css_attr_type.cc:81-86. attr() reads
        // the DOMString itself. The WTF char* constructor would interpret
        // the bytes of the UTF-8 projection as Latin-1.
        self.document
            .Query(self.ultimate_originating_element).node
            .AttributeValueUTF16Slice(&name)
            .map_or_else(String::default, String::from_utf16)
    }
}

#[cfg(test)]
mod tests {
    use style_parser::css_value::ValueRef;
    use crate::custom_properties::{
        CustomProperties, ResolvePropertyValueWithContext, SubstitutionContext,
    };
    use super::*;
    use style_sheets::parser::css_parser_token::CSSParserTokenType::kStringToken;
    use crate::css_values::{self as values, CSSVariableData};
    use crate::{
        css_primitive_value::UnitType,
        css_value::CSSValuePayload,
        parser::{
            css_parser_mode::CSSParserMode,
            property_parser::{
                ParseCustomProperty, ParseDeclarationList, ParseProperty,
            },
        },
    };
    use style_values::CSSPropertyID;
    use std::rc::Rc;
    use crate::custom_properties::VariableResolutionError;
    use style_contracts::values::{DOMAttribute, DOMNamespace};
    // An HTML element carrying the attributes attr() reads.
    struct Source {
        owner: dom::DOM,
        index: usize,
    }
    impl Source {
        fn new(entries: &[(&str, &str)]) -> Self {
            let mut owner = dom::DOM::new();
            let d = owner.GetDocumentMut();
            let index = d.CreateElementDefault(DOMNamespace::kHTML, "div".into());
            for (name, value) in entries {
                d.SetAttribute(
                    index,
                    DOMAttribute {
                        local_name: (*name).into(),
                        value: (*value).into(),
                        ..Default::default()
                    },
                );
            }
            Self { owner, index }
        }
        fn reader(&self) -> PersistentAttributeSource<'_> {
            PersistentAttributeSource::new(self.owner.GetDocument(), self.index, false)
        }
    }
    impl Default for Source {
        fn default() -> Self {
            Self::new(&[])
        }
    }
    fn data(css: &str) -> Rc<CSSVariableData> {
        let property = ParseCustomProperty(
            "--fixture",
            &String::from(css),
            false,
            CSSParserMode::kHTMLStandardMode,
        )
        .unwrap();
        let CSSValuePayload::kUnparsedDeclarationClass(declaration) = property.Value().Payload()
        else {
            panic!("token declaration")
        };
        declaration.data.clone()
    }
    fn substitute(
        css: &str,
        source: &Source,
        grammar: bool,
    ) -> Result<CSSVariableData, VariableResolutionError> {
        let state = AttributeResolutionState::new();
        let reader = source.reader();
        let attributes = AttributeResolver::new(&reader, &state, grammar);
        let result = CustomProperties::default().SubstituteWithContext(
            &data(css),
            SubstitutionContext {
                attributes: Some(&attributes),
                environment: None,
            },
        );
        assert!(state.HasAttrFunction());
        result
    }
    fn resolve(id: CSSPropertyID, css: &str, source: &Source) -> ValueRef {
        let state = AttributeResolutionState::new();
        let reader = source.reader();
        let attributes = AttributeResolver::new(&reader, &state, false);
        let parsed = ParseProperty(
            id,
            &String::from(css),
            false,
            CSSParserMode::kHTMLStandardMode,
        )
        .unwrap();
        ResolvePropertyValueWithContext(
            id,
            &parsed[0].ValueRef(),
            &CustomProperties::default(),
            SubstitutionContext {
                attributes: Some(&attributes),
                environment: None,
            },
        )
        .unwrap()
    }
    #[test]
    fn literal_units_replay_into_computed_style_property_consumers() {
        let source = Source::new(&[("size", "12"), ("fraction", ".25"), ("percent", "50")]);
        for (id, css, expected) in [
            (CSSPropertyID::kWidth, "attr(size px)", "12px"),
            (CSSPropertyID::kOpacity, "attr(fraction number)", "0.25"),
            (CSSPropertyID::kWidth, "attr(percent %)", "50%"),
        ] {
            assert_eq!(resolve(id, css, &source).CssText().Utf8(), expected);
        }
        assert_eq!(
            substitute("attr(size fr)", &source, false).unwrap().tokens[0]
                .token
                .GetUnitType(),
            UnitType::kFlex
        );
        assert_eq!(
            substitute("attr(size __qem)", &source, false)
                .unwrap()
                .tokens[0]
                .token
                .GetUnitType(),
            UnitType::kEms
        );
    }
    #[test]
    fn raw_string_attributes_keep_dom_code_units() {
        let label = "阳光学院 Straße 🌿";
        let mut source = Source::new(&[("data-label", label)]);
        let data = substitute("attr(data-label)", &source, false).unwrap();
        assert_eq!(data.tokens[0].token.Value().ToString().Utf8(), label);

        let units = [0xd800, 0x61, 0xdc00];
        source.owner.GetDocumentMut().SetAttributeUTF16(
            source.index,
            DOMAttribute {
                local_name: "data-label".into(),
                ..Default::default()
            },
            &units,
        );
        let value = source.reader().GetAttribute(&AtomicString::from_str("data-label"));
        assert_eq!(value.Span16(), Some(units.as_slice()));
    }
    #[test]
    fn null_empty_and_explicit_type_have_distinct_fallbacks() {
        let source = Source::new(&[("empty", "")]);
        assert_eq!(
            substitute("attr(missing)", &source, false)
                .unwrap()
                .original_text
                .Utf8(),
            "''"
        );
        let present = substitute("attr(empty raw-string,wrong)", &source, false).unwrap();
        assert_eq!(present.tokens[0].token.Value().ToString(), String::from(""));
        assert!(matches!(
            substitute("attr(missing raw-string)", &source, false),
            Err(VariableResolutionError::Invalid)
        ));
        let empty = substitute("attr(missing px,)", &source, false).unwrap();
        assert!(empty.tokens.is_empty());
        assert!(empty.is_attr_tainted);
        assert_eq!(
            resolve(CSSPropertyID::kWidth, "attr(missing px,7px)", &source)
                .CssText()
                .Utf8(),
            "7px"
        );
    }
    #[test]
    fn numeric_attribute_uses_literal_dynamic_type_and_first_number() {
        let source = Source::new(&[
            ("dimension", "12px"),
            ("math", "calc(5)"),
            ("trailing", "12 trailing"),
            ("comment", "/*x*/-0"),
            ("leading", " 12"),
        ]);
        for css in [
            "attr(dimension px,7px)",
            "attr(math px,7px)",
            "attr(trailing unknown,7px)",
            "attr(leading px,7px)",
        ] {
            assert_eq!(
                resolve(CSSPropertyID::kWidth, css, &source)
                    .CssText()
                    .Utf8(),
                "7px"
            );
        }
        assert_eq!(
            resolve(CSSPropertyID::kWidth, "attr(trailing px)", &source)
                .CssText()
                .Utf8(),
            "12px"
        );
        assert_eq!(
            resolve(CSSPropertyID::kWidth, "attr(comment px)", &source)
                .CssText()
                .Utf8(),
            "0px"
        );
    }
    #[test]
    fn substitution_keeps_token_boundaries_and_taints_fallback() {
        let source = Source::new(&[("size", "12")]);
        assert_eq!(
            substitute("attr(size number)px", &source, false)
                .unwrap()
                .original_text
                .Utf8(),
            "12/**/px"
        );
        assert!(resolve(CSSPropertyID::kWidth, "attr(size number)px", &source).IsUnsetValue());
        let fallback = substitute("attr(missing px,8px)", &source, false).unwrap();
        assert!(fallback.is_attr_tainted);
    }
    #[test]
    fn argument_grammar_runtime_gate_substitutes_typed_header() {
        use style_sheets::parser::property_parser::ParseCustomPropertyWithArgumentGrammar;
        let source = Source::new(&[("size", "23")]);
        let css = String::from("attr(var(--missing,size) px)");
        assert!(
            ParseCustomProperty("--fixture", &css, false, CSSParserMode::kHTMLStandardMode)
                .is_err()
        );
        let parsed = ParseCustomPropertyWithArgumentGrammar(
            "--fixture",
            &css,
            false,
            CSSParserMode::kHTMLStandardMode,
            true,
        )
        .unwrap();
        let CSSValuePayload::kUnparsedDeclarationClass(declaration) = parsed.Value().Payload()
        else {
            panic!("argument grammar declaration");
        };
        let substitute = |enabled| {
            let state = AttributeResolutionState::new();
            let reader = source.reader();
            let attributes = AttributeResolver::new(&reader, &state, enabled);
            CustomProperties::default().SubstituteWithContext(
                &declaration.data,
                SubstitutionContext {
                    attributes: Some(&attributes),
                    environment: None,
                },
            )
        };
        assert!(matches!(
            substitute(false),
            Err(VariableResolutionError::Invalid)
        ));
        assert_eq!(substitute(true).unwrap().original_text.Utf8(), "23px");
    }
    #[test]
    fn attribute_cycles_in_fallback_invalidate_custom_cycle_members() {
        let source = Source::default();
        assert!(matches!(
            substitute("attr(missing px,attr(missing px,7px))", &source, false),
            Err(VariableResolutionError::Cyclic)
        ));
        let parsed = ParseDeclarationList(
            &String::from(
                "--a:attr(missing px,var(--b));--b:attr(missing px,7px);--c:var(--a,9px);",
            ),
            CSSParserMode::kHTMLStandardMode,
        );
        assert!(parsed.errors.is_empty());
        let state = AttributeResolutionState::new();
        let reader = source.reader();
        let attributes = AttributeResolver::new(&reader, &state, false);
        let custom = CustomProperties::ComputeWithContext(
            None,
            parsed.properties.iter(),
            SubstitutionContext {
                attributes: Some(&attributes),
                environment: None,
            },
        );
        assert!(custom.Get("--a").is_none());
        assert!(custom.Get("--b").is_none());
        assert_eq!(custom.Get("--c").unwrap().original_text.Utf8(), "9px");
    }
    #[test]
    fn missing_owners_and_syntax_definition_stay_typed_unsupported() {
        assert!(matches!(
            CustomProperties::default().Substitute(&data("attr(size px,7px)")),
            Err(VariableResolutionError::Unsupported(
                "StyleCascade::ResolveAttrInto attribute owner/state"
            ))
        ));
        assert!(matches!(
            substitute(
                "attr(size type(<length>),7px)",
                &Source::new(&[("size", "12px")]),
                false
            ),
            Err(VariableResolutionError::Unsupported(
                "CSSAttrType::Consume CSSSyntaxDefinition::Consume/Parse"
            ))
        ));
    }
    #[test]
    fn persistent_dom_lookup_preserves_namespace_and_case_policy() {
        use style_contracts::values::{DOMAttribute, DOMNamespace};
        let mut owner = dom::DOM::new();
        let d = owner.GetDocumentMut();
        let index = d.CreateElementDefault(DOMNamespace::kHTML, "div".into());
        d.SetAttribute(
            index,
            DOMAttribute {
                local_name: "data-size".into(),
                value: "17".into(),
                ..Default::default()
            },
        );
        d.SetAttribute(
            index,
            DOMAttribute {
                local_name: "foreign".into(),
                namespace_uri: "urn:test".into(),
                value: "wrong".into(),
                ..Default::default()
            },
        );
        let html = PersistentAttributeSource::new(d, index, true);
        assert_eq!(
            html.GetAttribute(&AtomicString::from_str("DATA-SIZE")),
            String::from("17")
        );
        assert!(html
            .GetAttribute(&AtomicString::from_str("foreign"))
            .IsNull());
        let exact = PersistentAttributeSource::new(d, index, false);
        assert!(exact
            .GetAttribute(&AtomicString::from_str("DATA-SIZE"))
            .IsNull());
    }
}
