// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Document-owned registration state. CSSOM stores immutable rule requests only.
//! cpp: property_registry.h:16-114/.cc:9-140; property_registration.cc:31-77,165-285;
//! style_engine.cc:3391-3399,3499-3511,3621-3643.
#![allow(non_snake_case)]
// Custom-property resolution and container style() queries read this
// registry directly (style_resolve::custom_properties,
// style_resolve::media_queries::container_query_evaluation).
use style_parser::css_value::ValueRef;
use crate::{
    css_syntax_component::{CSSSyntaxComponent, CSSSyntaxRepeat as R, CSSSyntaxType as T},
    css_syntax_definition::{CSSSyntaxDefinition, SyntaxValueError},
    media_queries::media_values_dynamic::DocumentMediaValues,
    parser::media_query_parser::ParseMediaQuerySet,
    container_projection::RestoreContainerVariableData,
    css_values::CSSVariableData,
};
use style_model::cascade_origin::CascadeOrigin;
use cssom::{CSSPropertyRule, CSSPropertySyntaxRepeat as NR, CSSPropertySyntaxType as NT};
use foundation::{AtomicString, String};
use std::{cell::Cell, collections::HashMap, rc::Rc};

#[derive(Clone)]
pub struct PropertyRegistration {
    pub syntax: CSSSyntaxDefinition,
    pub inherits: bool,
    pub initial: Option<ValueRef>,
    pub initial_data: Option<Rc<CSSVariableData>>,
    referenced: Cell<bool>,
}
impl PropertyRegistration {
    pub fn Syntax(&self) -> &CSSSyntaxDefinition {
        &self.syntax
    }
    pub fn Inherits(&self) -> bool {
        self.inherits
    }
    pub fn Initial(&self) -> Option<&ValueRef> {
        self.initial.as_ref()
    }
    /// The typed CSS.registerProperty entry point validates through the same
    /// syntax and independence owners as stylesheet descriptor conversion.
    pub fn new(
        syntax: CSSSyntaxDefinition,
        inherits: bool,
        initial_data: Option<Rc<CSSVariableData>>,
    ) -> Result<Self, SyntaxValueError> {
        let initial = initial_data
            .as_ref()
            .map(|data| syntax.ParseTokens(data))
            .transpose()?;
        if initial
            .as_ref()
            .is_some_and(|v| !crate::property_registration::ComputationallyIndependent(v))
            || initial.is_none() && !syntax.IsUniversal()
        {
            return Err(SyntaxValueError::Invalid);
        }
        Ok(Self {
            syntax,
            inherits,
            initial,
            initial_data,
            referenced: Cell::new(false),
        })
    }
    fn FromRule(rule: &CSSPropertyRule) -> Self {
        let syntax = CSSSyntaxDefinition::new(
            rule.syntax
                .components
                .iter()
                .map(|c| {
                    let kind = match c.kind {
                        NT::kTokenStream => T::kTokenStream,
                        NT::kIdent => T::kIdent,
                        NT::kLength => T::kLength,
                        NT::kNumber => T::kNumber,
                        NT::kPercentage => T::kPercentage,
                        NT::kLengthPercentage => T::kLengthPercentage,
                        NT::kColor => T::kColor,
                        NT::kImage => T::kImage,
                        NT::kUrl => T::kUrl,
                        NT::kInteger => T::kInteger,
                        NT::kAngle => T::kAngle,
                        NT::kTime => T::kTime,
                        NT::kResolution => T::kResolution,
                        NT::kTransformFunction => T::kTransformFunction,
                        NT::kTransformList => T::kTransformList,
                        NT::kCustomIdent => T::kCustomIdent,
                        NT::kString => T::kString,
                    };
                    CSSSyntaxComponent::new(
                        kind,
                        &String::from(c.ident.Utf8().as_str()),
                        match c.repeat {
                            NR::None => R::kNone,
                            NR::SpaceSeparated => R::kSpaceSeparated,
                            NR::CommaSeparated => R::kCommaSeparated,
                        },
                    )
                })
                .collect(),
        );
        let data = rule
            .initial_value_data
            .as_ref()
            .map(|data| Rc::new(RestoreContainerVariableData(data)));
        // These are admitted, validated descriptor tokens, not stylesheet text.
        Self::new(syntax, rule.inherits, data)
            .expect("CSSOM property rule retains validated descriptor tokens")
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PropertyRegistryError {
    AlreadyRegistered(AtomicString),
}
// @property has a stylesheet lifetime. Script registrations are independent
// and still take precedence over the winning declaration of the same name.
#[derive(Default)]
struct DeclaredProperties {
    properties: HashMap<std::string::String, PropertyRegistration>,
    rules: HashMap<std::string::String, CSSPropertyRule>,
}

#[derive(Default)]
pub struct PropertyRegistry {
    registered_properties: HashMap<std::string::String, PropertyRegistration>,
    declared: style_model::css_module_storage!(PropertyRules, DeclaredProperties),
    version: u64,
}
impl PropertyRegistry {
    pub fn Version(&self) -> u64 {
        self.version
    }
    pub fn IsEmpty(&self) -> bool {
        self.registered_properties.is_empty()
            && self.declared.first().is_none_or(|d| d.properties.is_empty())
    }
    pub fn IsInRegisteredPropertySet(&self, name: &str) -> bool {
        self.registered_properties.contains_key(name)
    }
    pub fn MarkReferenced(&self, name: &str) {
        if let Some(r) = self.Registration(name) {
            r.referenced.set(true);
        }
    }
    pub fn WasReferenced(&self, name: &str) -> bool {
        self.Registration(name).is_some_and(|r| r.referenced.get())
    }
    pub fn Registration(&self, name: &str) -> Option<&PropertyRegistration> {
        self.registered_properties
            .get(name)
            .or_else(|| self.declared.first()?.properties.get(name))
    }
    pub fn Registrations(&self) -> impl Iterator<Item = (&str, &PropertyRegistration)> {
        self.registered_properties
            .iter()
            .chain(
                self.declared
                    .iter()
                    .flat_map(|d| d.properties.iter())
                    .filter(|(n, _)| !self.registered_properties.contains_key(*n)),
            )
            .map(|(n, r)| (n.as_str(), r))
    }
    pub fn RegisterProperty(
        &mut self,
        name: AtomicString,
        registration: PropertyRegistration,
    ) -> Result<(), PropertyRegistryError> {
        if self.registered_properties.contains_key(&name.Utf8()) {
            return Err(PropertyRegistryError::AlreadyRegistered(name));
        }
        let name = name.Utf8();
        self.registered_properties.insert(name, registration);
        self.version = self.version.wrapping_add(1);
        Ok(())
    }
    /// AtRuleCascadeMap: normal origin/layer priority, then last source wins.
    /// Replaces only declarations; script registrations survive every rebuild.
    pub fn UpdateDeclaredProperties<
        S: std::borrow::Borrow<cssom::css_style_sheet::CSSStyleSheet>,
    >(
        &mut self,
        sheets: &[(S, CascadeOrigin)],
        values: &DocumentMediaValues<'_>,
    ) -> bool {
        let Some(declared) = self.declared.first_mut() else {
            return false;
        };
        let evaluator = crate::media_queries::MediaQueryEvaluator::new(values);
        let mut layers = HashMap::new();
        for (sheet, origin) in sheets {
            let sheet = sheet.borrow();
            for layer in &sheet.layer_order {
                let next = layers.len() + 1;
                layers.entry((*origin as u8, layer.clone())).or_insert(next);
            }
        }
        let mut winners: HashMap<std::string::String, ((u8, usize, usize, u32), CSSPropertyRule)> =
            HashMap::new();
        for (sheet_index, (sheet, origin)) in sheets.iter().enumerate() {
            let sheet = sheet.borrow();
            // AtRuleCascadeMap only collects user and document author sheets.
            if *origin == CascadeOrigin::kUserAgent {
                continue;
            }
            for rule in &sheet.property_rules {
                if !rule
                    .media_conditions
                    .iter()
                    .all(|condition| evaluator.Eval(&ParseMediaQuerySet(condition)))
                {
                    continue;
                }
                let layer = if rule.layer_name.is_empty() {
                    usize::MAX
                } else {
                    *layers
                        .get(&(*origin as u8, rule.layer_name.clone()))
                        .expect("property layer has declared order")
                };
                let priority = (*origin as u8, layer, sheet_index, rule.source_order);
                let entry = winners
                    .entry(rule.name.Utf8())
                    .or_insert_with(|| (priority, rule.clone()));
                if priority >= entry.0 {
                    *entry = (priority, rule.clone());
                }
            }
        }
        let rules = winners
            .into_iter()
            .map(|(name, (_, rule))| (name, rule))
            .collect::<HashMap<_, _>>();
        if declared.rules == rules {
            return false;
        }
        declared.properties = rules
            .iter()
            .map(|(name, rule)| (name.clone(), PropertyRegistration::FromRule(rule)))
            .collect();
        declared.rules = rules;
        self.version = self.version.wrapping_add(1);
        true
    }
}
