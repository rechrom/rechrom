// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! SVGLengthContext::MaybeResolveUnparsedValue (svg_length_context.cc:65-85).
//! The document selects changed SVG resources and publishes the resolved
//! lengths. Only unparsed batches need the resolver's substitution machinery.
use std::sync::Arc;
use style_contracts::{style_document::StyleDocument, values::DOMNamespace};
use style_parser::{
    css_numeric_literal_value::CSSNumericLiteralValue, css_parser_mode::CSSParserMode,
    svg_length_parser::SVGLengthInput,
};
use style_variables::{
    attribute_source::{AttributeResolutionState, AttributeResolver, PersistentAttributeSource},
    custom_properties::{
        CustomProperties, EnvironmentVariableResolver, SubstitutionContext, VariableResolutionError,
    },
};

pub struct SVGLengthRequest<'a> {
    pub document: &'a StyleDocument,
    pub node: usize,
    pub inputs: &'a [&'a SVGLengthInput],
    pub custom: Option<&'a CustomProperties>,
    pub environment: Option<&'a dyn EnvironmentVariableResolver>,
    pub mode: CSSParserMode,
}

pub type SVGLengthResult = Result<Vec<Arc<CSSNumericLiteralValue>>, &'static str>;

impl SVGLengthRequest<'_> {
    pub(super) fn Resolve(self) -> SVGLengthResult {
        let empty = CustomProperties::default();
        let custom = self.custom.unwrap_or(&empty);
        // Attribute lookup uses the actual context element and null namespace.
        let source = PersistentAttributeSource::new(
            self.document,
            self.node,
            self.document.Query(self.node).node.Namespace() == DOMNamespace::kHTML,
        );
        let state = AttributeResolutionState::new();
        let attributes = AttributeResolver::new(&source, &state, false);
        let substitution = SubstitutionContext {
            environment: self.environment,
            attributes: Some(&attributes),
        };
        self.inputs
            .iter()
            .map(|input| match input {
                SVGLengthInput::Numeric(value) => Ok(Arc::clone(value)),
                SVGLengthInput::Unparsed(value) => {
                    match custom.SubstituteWithContext(&value.data, substitution) {
                        Ok(data) => Ok(value.ResolveTokens(data, self.mode)),
                        Err(VariableResolutionError::Unsupported(operation)) => Err(operation),
                        Err(_) => Ok(value.Unresolved()),
                    }
                }
            })
            .collect()
    }
}
