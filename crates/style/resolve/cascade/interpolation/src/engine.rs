// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! The animation owner has already sampled the effects. Select the replacement
//! in composite order and prepare its typed value for the current cascade.
use style_model::css_property_name::CSSPropertyName;
use style_parser::{
    css_value::{CSSValuePayload, ValueRef},
    css_values,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InterpolationKind {
    Invalidatable,
    Transition,
}

pub struct InterpolationContext<'a> {
    pub property: &'a CSSPropertyName,
    pub kind: InterpolationKind,
    pub values: &'a [ValueRef],
}

pub trait IInterpolationApplicationEngine {
    fn Apply(&self, context: &InterpolationContext<'_>) -> Result<ValueRef, &'static str>;
    /// Opt in only when tracked reads account for all variable dependencies.
    fn TracksVariableDependencies(&self) -> bool {
        false
    }
    /// The existing matched-properties key must also cover every other input.
    fn CanReuseMatchedProperties(&self) -> bool {
        false
    }
    fn DidDetach(&self, _document: style_contracts::Node) {}
}

#[derive(Default)]
pub struct InterpolationApplicationEngine;
impl IInterpolationApplicationEngine for InterpolationApplicationEngine {
    fn Apply(&self, context: &InterpolationContext<'_>) -> Result<ValueRef, &'static str> {
        // cpp: style_cascade.cc:897-934. Only replace composites cross the
        // sampled-value boundary. Transitions supply exactly one value.
        let value = match context.kind {
            InterpolationKind::Invalidatable => context
                .values
                .last()
                .ok_or("empty-invalidatable-interpolation-stack")?,
            InterpolationKind::Transition => {
                let [value] = context.values else {
                    return Err("transition-interpolation-stack");
                };
                value
            }
        };
        // cpp: css_default_interpolation_type.cc:58-76, custom_property.cc:107-207.
        // Never taint the original sampled declaration.
        if context.property.IsCustomProperty() {
            if let CSSValuePayload::kUnparsedDeclarationClass(unparsed) = value.Payload() {
                let mut data = (*unparsed.data).clone();
                data.is_animation_tainted = true;
                return Ok(css_values::unparsed_with_context(
                    data,
                    unparsed.mode,
                    unparsed.base_url.clone(),
                    unparsed.resource_fetch_restriction,
                ));
            }
        }
        Ok(value.clone())
    }

    fn TracksVariableDependencies(&self) -> bool {
        true
    }
    fn CanReuseMatchedProperties(&self) -> bool {
        true
    }
}
