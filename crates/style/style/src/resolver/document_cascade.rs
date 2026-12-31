// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Facade entry points into the cascade (`style_resolve::style_cascade`).
//! Rechrom glue: the facade wrapper that supplies the document's initial style.
//!
//! StyleCascade, StyleResolverState and the operations they perform live in
//! `style_cascade`, exposed by `style_resolve`. The document owns the initial
//! style used as the root element's parent (style_resolver.cc:1796-1802)
//! and the computed-value serialization of StyleResolver::ComputeValue.
#![allow(non_snake_case)]

use style_parser::css_value::ValueRef;
use crate::{
    css_property_name::CSSPropertyName,
    css_value::CSSValuePayload,
    css_values,
};
#[cfg(test)]
use crate::resolver::{
    cascade_filter::CascadeFilter, cascade_origin::CascadeOrigin, match_result::MatchedPropertiesData,
};
use layout_style::style::computed_style::ComputedStyle;
use std::rc::Rc;
use style_resolve::style_resolver::engine::{IStyleResolverEngine, StyleValueRequest};
use style_resolve::style_resolver_state::{
    ComputedStyleHandle, ElementResolveContext, StyleRequest, StyleResolverState,
};

#[cfg(test)]
use style_resolve::style_cascade::{
    ActiveInterpolationsMap, CascadeFallback, DocumentScope, StyleCascadeOutput,
};
pub(crate) use style_resolve::style_cascade::{
    ParseAnimationInterpolations, ParseTransitionInterpolations, StyleCascadeInputs,
};
pub(crate) use style_resolve::style_resolver_state::SupportsBaseAppearance;

fn StyleRef(handle: &ComputedStyleHandle) -> &ComputedStyle {
    unsafe { &*handle.Get() }
}

/// Applies an already-collected Blink `MatchResult` through StyleCascade.
#[cfg(test)]
fn ApplyMatchResult(
    inputs: StyleCascadeInputs<'_>,
) -> Result<StyleCascadeOutput, Vec<CascadeFallback>> {
    ApplyMatchResultWithFilter(inputs, CascadeFilter::new())
}

#[cfg(test)]
fn ApplyMatchResultWithFilter(
    mut inputs: StyleCascadeInputs<'_>,
    filter: CascadeFilter,
) -> Result<StyleCascadeOutput, Vec<CascadeFallback>> {
    // cpp: style_resolver.cc:1796-1802. The root element has no DOM parent,
    // but cascade inheritance and relative-value resolution use the
    // InitialStyleForElement result as its parent.
    if inputs.is_document_element && inputs.parent.is_none() {
        inputs.parent = Some(crate::resolver::style_resolver::InitialStyleForDocument(
            &inputs.media,
            inputs.color_scheme_settings,
        ));
    }
    style_resolve::style_cascade::ApplyMatchResultWithFilter(inputs, filter)
}

/// StyleResolver::ComputeValue (style_resolver.cc:3020-3086). The source
/// clones the already-computed style and applies exactly one declaration with
/// the existing cascade/substitution owners. It never rematches the element.
pub(crate) fn ComputeSerializationValue(
    resolver: &dyn IStyleResolverEngine,
    inputs: StyleCascadeInputs<'_>,
    name: &CSSPropertyName,
    value: ValueRef,
) -> Result<
    Option<ValueRef>,
    crate::serialization_style_query::SerializationValueError,
> {
    use crate::serialization_style_query::SerializationValueError;
    let element = Rc::new(ElementResolveContext::new(
        inputs.subject_node,
        inputs.parent.clone(),
        inputs.root_style.clone(),
        inputs.pseudo_id,
    ));
    let request = StyleRequest::default();
    let state = StyleResolverState::new(
        &inputs,
        inputs.media.clone(),
        inputs.custom_properties.cloned(),
        element,
        &request,
    );
    state.CreateNewClonedStyle(StyleRef(&inputs.base));
    state.StyleBuilderMut().SetIsEnsuredInDisplayNone();
    let applied = resolver.ComputeValue(StyleValueRequest::new(&state, name, value));
    let mut fallbacks = state.take_fallbacks();
    fallbacks.extend(applied.err());
    if !fallbacks.is_empty() {
        return Err(SerializationValueError::Cascade {
            property: name.Id(),
            operations: fallbacks
                .iter()
                .map(|fallback| format!("{fallback:?}"))
                .collect(),
        });
    }
    if state.HasUnsupportedGuaranteedInvalid() {
        return Ok(None);
    }
    if name.IsCustomProperty() {
        let custom = state.take_custom_properties();
        let name = name.RegisteredName().Utf8();
        if let Some(value) = custom.registered_values.get(&name) {
            return Ok(Some(value.clone()));
        }
        return Ok(custom.Get(&name).map(|data| {
            css_values::Value::Shared(
                CSSValuePayload::kUnparsedDeclarationClass(
                    css_values::CSSUnparsedDeclarationValue {
                        data: data.clone(),
                        mode: state.GetParserMode(),
                        base_url: css_values::KURL::Null,
                        resource_fetch_restriction:
                            crate::css_resource_fetch_restriction::ResourceFetchRestriction::kNone,
                    },
                ),
            )
        }));
    }
    let style = state
        .TakeStyle()
        .ok_or(SerializationValueError::MissingComputedStyle)?;
    crate::css_computed_style_declaration::CSSComputedStyleDeclaration::new(
        Some(StyleRef(&style)),
        crate::css_computed_style_declaration::ComputedStyleValueOptions {
            value_phase: crate::properties::css_property::CSSValuePhase::kComputedValue,
            ..Default::default()
        },
    )
    .GetPropertyCSSValue(name.Id())
    .map_err(SerializationValueError::Computed)
}

#[cfg(test)]
mod tests;
