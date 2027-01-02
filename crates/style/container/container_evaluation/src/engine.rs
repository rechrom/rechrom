// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Blink ContainerQueryEvaluator::Eval. All document facts are lent for one condition.
use crate::media_queries::container_query_evaluation::{
    ContainerStyleResolver, DocumentMediaValues,
};
use style_contracts::values::DOMNamespace;
use std::cell::Cell;
use style_model::kleene_value::KleeneValue;
use style_sheets::{
    media_queries::media_query_evaluator::MediaQueryEvaluator,
    media_query_result::MediaQueryResultFlags, property_registry::PropertyRegistry,
    style_rule::ContainerQuery,
};
use style_variables::{
    attribute_source::PersistentAttributeSource,
    custom_properties::{
        AttributeResolutionState, AttributeResolver, CustomProperties, EnvironmentVariableResolver,
        SubstitutionContext,
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContainerQueryResult {
    pub value: KleeneValue,
    pub unit_flags: u32,
}

pub struct ContainerEvaluationContext<'a> {
    pub document: &'a style_contracts::style_document::StyleDocument,
    pub container: style_contracts::Element,
    pub query: &'a ContainerQuery,
    pub values: &'a DocumentMediaValues<'a>,
    pub custom: Option<&'a CustomProperties>,
    pub parent_custom: Option<&'a CustomProperties>,
    pub environment: Option<&'a dyn EnvironmentVariableResolver>,
    pub registered: Option<&'a PropertyRegistry>,
}

pub trait IContainerEvaluationEngine {
    fn Evaluate(
        &self,
        request: &ContainerEvaluationContext<'_>,
    ) -> Result<ContainerQueryResult, &'static str>;
    fn DidDetach(&self, _document: style_contracts::Node) {}
}

#[derive(Default)]
pub struct ContainerEvaluationEngine;
impl IContainerEvaluationEngine for ContainerEvaluationEngine {
    fn Evaluate(
        &self,
        request: &ContainerEvaluationContext<'_>,
    ) -> Result<ContainerQueryResult, &'static str> {
        let container = request
            .container
            .StyleIndex(request.document)
            .ok_or("container-style-unavailable")?;
        let Some(condition) = request.query.Query() else {
            return Ok(ContainerQueryResult {
                value: KleeneValue::kTrue,
                unit_flags: 0,
            });
        };
        let values = request.values;
        let empty = CustomProperties::default();
        let custom = request.custom.unwrap_or(&empty);
        let parent_custom = request.parent_custom;
        let source = PersistentAttributeSource::new(
            request.document,
            container,
            request.document.Query(container).node.Namespace() == DOMNamespace::kHTML,
        );
        let attribute_state = AttributeResolutionState::new();
        let attributes = AttributeResolver::new(&source, &attribute_state, false);
        let unsupported = Cell::new(None);
        let resolver = ContainerStyleResolver {
            node: container,
            values,
            custom,
            parent_custom,
            substitution: SubstitutionContext {
                environment: request.environment,
                attributes: Some(&attributes),
            },
            registered: request.registered,
            unsupported: &unsupported,
        };
        // cpp: container_query_evaluator.cc:572-586 UpdateContainerValues: the evaluator reads the
        // container's CSSContainerValues.
        let evaluator = MediaQueryEvaluator::new(values);
        let mut flags = MediaQueryResultFlags::default();
        let value = crate::media_queries::media_query_container::EvalContainerNode(
            &evaluator,
            condition,
            Some(&mut flags),
            &resolver,
        );
        if attribute_state.HasAttrFunction() {
            unsupported.set(Some("container-query-attr-dependency"));
        }
        if let Some(operation) = unsupported.get() {
            return Err(operation);
        }
        Ok(ContainerQueryResult {
            value,
            unit_flags: flags.unit_flags,
        })
    }
}
