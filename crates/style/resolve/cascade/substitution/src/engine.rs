// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Blink StyleCascade::ResolveVarInto and CascadeResolver::AllowSubstitution.
//! The owner resolves the binding and keeps its recursive parser and lock stack.
use foundation::AtomicString;
use std::rc::Rc;
use style_model::{css_property_name::CSSPropertyName, properties::css_property::CSSProperty};
use style_parser::css_values::CSSVariableData;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VariableSource {
    Local,
    Argument,
    CustomProperty,
    Inherited,
    Environment,
}

/// The current property is the outer lock restored after a reentrant lookup.
pub struct VariableSubstitutionContext<'a> {
    pub name: &'a AtomicString,
    pub source: VariableSource,
    pub current_property: Option<&'a CSSPropertyName>,
    pub data: Option<Rc<CSSVariableData>>,
    pub in_cycle: bool,
}

pub enum VariableSubstitution {
    Value(Rc<CSSVariableData>),
    Fallback,
    Invalid,
}

pub trait IVariableSubstitutionEngine {
    fn Substitute(&self, request: VariableSubstitutionContext<'_>) -> VariableSubstitution;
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
pub struct VariableSubstitutionEngine;
impl IVariableSubstitutionEngine for VariableSubstitutionEngine {
    fn Substitute(&self, request: VariableSubstitutionContext<'_>) -> VariableSubstitution {
        // cpp: style_cascade.cc:1744-1827,2097-2123. A cycle is invalid even
        // when a fallback was specified. A missing binding tries the fallback.
        if request.in_cycle {
            return VariableSubstitution::Invalid;
        }
        let Some(data) = request.data else {
            return VariableSubstitution::Fallback;
        };
        // cpp: cascade_resolver.cc:20-28. The animation taint check only
        // applies to var() after resolving a custom property on the element.
        if request.source == VariableSource::CustomProperty
            && data.is_animation_tainted
            && request.current_property.is_some_and(|current| {
                !current.IsCustomProperty() && CSSProperty::Get(current.Id()).IsAnimationProperty()
            })
        {
            return VariableSubstitution::Fallback;
        }
        VariableSubstitution::Value(data)
    }

    fn TracksVariableDependencies(&self) -> bool {
        true
    }
    fn CanReuseMatchedProperties(&self) -> bool {
        true
    }
}
