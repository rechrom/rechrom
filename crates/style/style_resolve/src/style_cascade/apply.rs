// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// cpp: third_party/blink/renderer/core/css/resolver/style_resolver.cc
// StyleResolver::ApplyBaseStyle / ApplyMatchedProperties' cascade step: one
// StyleResolverState and one StyleCascade over an already-collected
// MatchResult (and the MISU inline-property application, which applies the
// declarations through the same StyleBuilder without cascading).
#![allow(non_snake_case)]

use style_parser::css_property_value_set::RulePropertySetRef;
use style_parser::css_value::ValueRef;
use super::active_interpolations::ActiveInterpolationsMap;
use super::StyleCascade;
use crate::cascade_filter::CascadeFilter;
use crate::cascade_origin::CascadeOrigin;
use crate::css_property_name::CSSPropertyName;
use crate::css_property_value::CSSPropertyValue;
use crate::custom_properties::{CustomProperties, SubstitutionContext};
use crate::layout_theme::SystemColorContext;
use crate::match_result::{MatchResult, TreeScope};
use crate::container_query_evaluator::ContainerQueryEvaluator;
use crate::css_values;
use crate::style_builder::{ColorSchemeSettings, ElementStyleResources, FontMetricsResolver};
use crate::properties::css_property::CSSProperty;
use crate::style_resolver_state::{
    ComputedStyleHandle, ElementResolveContext, StyleRequest, StyleResolverState,
};
use style_values::{CSSBitset, CSSPropertyID};
use layout_style::style::computed_style::{ComputedStyle, ComputedStyleBuilder};
use layout_style::style::computed_style_constants::PseudoId;
use std::collections::HashSet;
use std::rc::Rc;
use style_model::css_parser_mode::CSSParserMode;
use style_parser::css_property_value_set::{
    CSSPropertyValueSetRuleHandle, ImmutableCSSPropertyValueSet,
};
use style_sheets::media_queries::MediaValuesCachedData;
use style_sheets::parsed_style_sheet::ScopedFunctionRuleMap;
use style_sheets::property_registry::PropertyRegistry;

/// cpp: the Document is a TreeScope. Declarations without a shadow scope
/// (presentational hints, the serialization query) cascade in it.
#[derive(Default)]
pub struct DocumentScope;
impl TreeScope for DocumentScope {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CascadeFallback {
    UnsupportedFeature(&'static str),
    UnsupportedProperty(CSSPropertyID),
    InvalidProperty(CSSPropertyID),
}

/// Complete private input carried from `DocumentStyleEngine` into one
/// translated `StyleCascade::Apply` attempt. The public StyleEngine boundary
/// stays unchanged; borrowed document collaborators are available only for
/// the duration of this all-or-fallback trial.
pub struct StyleCascadeInputs<'a> {
    /// The retained DOM owner used by element-specific cascade callbacks.
    /// `subject_node` is an arena index in this document; keeping the pair
    /// inside Style avoids projecting HTML element behavior into CSS text.
    pub document: Option<&'a dom::Document>,
    pub media: MediaValuesCachedData,
    pub base: ComputedStyleHandle,
    pub parent: Option<ComputedStyleHandle>,
    pub root_style: Option<ComputedStyleHandle>,
    pub match_result: MatchResult,
    pub root_font_size: f32,
    pub color_scheme_settings: ColorSchemeSettings,
    pub system_colors: SystemColorContext,
    pub text_link_text_color: Option<foundation::Color>,
    pub link_color: Option<foundation::Color>,
    pub visited_link_color: Option<foundation::Color>,
    pub active_link_color: Option<foundation::Color>,
    pub is_document_element: bool,
    pub pseudo_id: PseudoId,
    pub originating_style: Option<ComputedStyleHandle>,
    pub subject_node: Option<usize>,
    pub container_runtime: Option<&'a ContainerQueryEvaluator<'a>>,
    pub custom_properties: Option<&'a CustomProperties>,
    pub parent_custom_properties: Option<&'a CustomProperties>,
    pub substitution_context: SubstitutionContext<'a>,
    pub image_resolver: Option<&'a ElementStyleResources<'a>>,
    pub property_registry: Option<&'a PropertyRegistry>,
    pub function_registry: Option<&'a ScopedFunctionRuleMap>,
    pub animations: Option<&'a ActiveInterpolationsMap>,
    pub transitions: Option<&'a ActiveInterpolationsMap>,
    pub font_metrics: Option<&'a dyn FontMetricsResolver>,
}

/// The two values produced by one source `StyleCascade::Apply` operation.
/// Chromium stores custom-property data inside `ComputedStyle`; this port
/// keeps that data in the document-owned side table, so it must cross the
/// adapter boundary beside the computed style style without replaying the cascade.
pub struct StyleCascadeOutput {
    pub style: ComputedStyleHandle,
    pub custom_properties: Rc<CustomProperties>,
    pub matched_property_sets: usize,
    pub registry_dependent: bool,
    pub has_animations: bool,
    pub important_set: Option<CSSBitset>,
    pub inline_style_lost: bool,
    pub rejected_legacy_overlapping: bool,
    pub length_conversion_flags: u32,
    /// Custom properties actually read while resolving this cascade and the
    /// winning local declarations installed by it. DocumentStyleEngine keeps
    /// these private dependency facts beside the retained match signature.
    pub referenced_custom_properties: HashSet<std::string::String>,
    pub local_custom_properties: HashSet<std::string::String>,
}

impl StyleCascadeOutput {
    pub fn Get(&self) -> *mut ComputedStyle {
        self.style.Get()
    }
}

impl std::ops::Deref for StyleCascadeOutput {
    type Target = ComputedStyleHandle;
    fn deref(&self) -> &Self::Target {
        &self.style
    }
}

thread_local! {
    // cpp: style_resolver.cc:593-602. Source keeps this declaration block in a
    // process cache; the Rust production path keeps the same immutable typed
    // property-set identity per style thread.
    static DOCUMENT_ELEMENT_USER_AGENT_DECLARATIONS:
        RulePropertySetRef = {
            let property = CSSPropertyValue::new(
                &CSSPropertyName::new(CSSPropertyID::kColor),
                css_values::initial_color(),
                false,
                false,
                0,
                false,
            );
            CSSPropertyValueSetRuleHandle::FromImmutable(
                ImmutableCSSPropertyValueSet::Create(
                    &[property],
                    CSSParserMode::kHTMLStandardMode,
                    false,
                ),
            )
        };
}

// cpp: style_resolver.cc:593-602. StyleResolver::ApplyBaseStyleNoCache
// (style_resolver.cc:1767-1776) adds it to the cascade's MatchResult for the
// document element, after the forced-colors declarations.
pub fn DocumentElementUserAgentDeclarations() -> RulePropertySetRef {
    DOCUMENT_ELEMENT_USER_AGENT_DECLARATIONS.with(Clone::clone)
}

/// Applies an already-collected Blink `MatchResult` through the translated
/// `StyleCascade::Apply` implementation.  The caller keeps ownership of rule
/// matching and the public `StyleEngine` boundary; this adapter owns only the
/// resolver state needed by the cascade.
pub fn ApplyMatchResult(
    inputs: StyleCascadeInputs<'_>,
) -> Result<StyleCascadeOutput, Vec<CascadeFallback>> {
    ApplyMatchResultWithFilter(inputs, CascadeFilter::new())
}

/// StyleResolver's MISU branch uses the same computed style property application as
/// StyleCascade, without matching/cascading rules again. The caller has already
/// checked the source eligibility guards and owns the previous style builder.
pub fn ApplyInlineProperties(
    mut inputs: StyleCascadeInputs<'_>,
    builder: &mut ComputedStyleBuilder,
    properties: &[(CSSPropertyName, ValueRef)],
) -> Result<u32, Vec<CascadeFallback>> {
    // cpp: StyleResolver::ApplyBaseStyleNoCache MISU branch
    // (style_resolver.cc:1736-1944) applies each inline declaration through
    // StyleBuilder::ApplyProperty on the cloned style; no variable is
    // resolved or written, so the cloned style's CustomProperties is not
    // copied into this state: it starts from an empty seed.
    let mut setup_trace = browser_tracing::span("style_resolve", "StyleCascade.InlineApplySetup");
    setup_trace.set("properties", properties.len() as f64);
    // The element context owns the input's parent handle (moved, not
    // re-rooted); only the root needs a second handle for the state.
    let element = Rc::new(ElementResolveContext::new(
        inputs.subject_node,
        inputs.parent.take(),
        inputs.root_style.take(),
        inputs.pseudo_id,
    ));
    let request = StyleRequest::Pseudo(inputs.pseudo_id, None);
    let media = std::mem::take(&mut inputs.media);
    let state = StyleResolverState::new(
        &inputs,
        media,
        Some(CustomProperties::default()),
        element,
        &request,
    );
    // cpp: style_resolver.cc:1958-2095. The MISU branch applies the inline
    // declarations to the one builder cloned from the previous style; lend
    // that builder to the state instead of building a throwaway
    // CreateNewStyle(initial, parent) builder and swapping it out. The
    // placeholder left behind is a pointer copy of the initial singleton.
    state.SetStyleBuilder(std::mem::replace(
        builder,
        ComputedStyleBuilder::from_style(unsafe { &*ComputedStyle::GetInitialStyleSingleton() }),
    ));
    drop(setup_trace);
    let mut apply_trace = browser_tracing::span("style_resolve", "StyleCascade.InlineApplyLoop");
    apply_trace.set("properties", properties.len() as f64);
    for (name, value) in properties {
        if !style_model::css_registry::CSS_REGISTRY.HasCanonical(name.Id()) {
            continue;
        }
        let logical = CSSProperty::Get(name.Id());
        let property = if logical.IsSurrogate() {
            state.SurrogateFor(logical, state.StyleBuilder().GetWritingDirection())
        } else {
            *logical
        };
        state.ApplyPhysicalProperty(
            &CSSPropertyName::new(property.PropertyID()),
            &property,
            &state,
            value,
        );
    }
    let flags = state.TakeLengthConversionFlags();
    *builder = state.TakeStyleBuilder();
    drop(apply_trace);
    let fallbacks = state.take_fallbacks();
    if fallbacks.is_empty() {
        Ok(flags)
    } else {
        Err(fallbacks)
    }
}

pub fn ApplyMatchResultWithFilter(
    inputs: StyleCascadeInputs<'_>,
    filter: CascadeFilter,
) -> Result<StyleCascadeOutput, Vec<CascadeFallback>> {
    ApplyLentMatchResultWithFilter(inputs, filter).0
}

/// ApplyMatchResultWithFilter for a MatchResult lent by its owner
/// (StyleResolver's element cascade): the cascade takes `inputs.match_result`
/// by move and hands the same MatchResult back beside the outcome, so one
/// element's collected rules are never copied for its cascade passes
/// (Blink's StyleCascade owns the one MatchResult, style_resolver.cc:1398,
/// 1785,1824).
pub fn ApplyLentMatchResultWithFilter(
    mut inputs: StyleCascadeInputs<'_>,
    filter: CascadeFilter,
) -> (Result<StyleCascadeOutput, Vec<CascadeFallback>>, MatchResult) {
    let matched_property_sets = inputs.match_result.GetMatchedProperties().len();
    let registry_dependent = inputs
        .property_registry
        .is_some_and(|registry| !registry.IsEmpty())
        && inputs
            .match_result
            .GetMatchedProperties()
            .iter()
            .any(|matched| {
                matched
                    .properties
                    .AsAny()
                    .downcast_ref::<CSSPropertyValueSetRuleHandle>()
                    .is_some_and(|set| {
                        let properties = match set {
                            CSSPropertyValueSetRuleHandle::Immutable(set) => set.Properties(),
                            CSSPropertyValueSetRuleHandle::Mutable(set) => {
                                return set.borrow().Properties().iter().any(|property| {
                                    property.PropertyID() == CSSPropertyID::kVariable
                                        || property.Value().IsUnparsedDeclaration()
                                });
                            }
                        };
                        properties.iter().any(|property| {
                            property.PropertyID() == CSSPropertyID::kVariable
                                || property.Value().IsUnparsedDeclaration()
                        })
                    })
            });
    let has_animations = inputs.animations.is_some_and(|map| !map.IsEmpty())
        || inputs.transitions.is_some_and(|map| !map.IsEmpty());
    // cpp: style_resolver.cc:1796-1802. The root element has no DOM parent,
    // but cascade inheritance and relative-value resolution use the
    // InitialStyleForElement result as its parent; the caller supplies it as
    // `inputs.parent`.
    let parent = inputs.parent.clone();
    let element = Rc::new(ElementResolveContext::new(
        inputs.subject_node,
        parent.clone(),
        inputs.root_style.clone(),
        inputs.pseudo_id,
    ));
    // cpp: StyleResolverState::StyleResolverState.  A pseudo cascade is
    // identified by the StyleRequest, while `element` remains the originating
    // element.  This keeps pseudo inheritance and pseudo-sensitive cascade
    // branches on the translated state path instead of inferring them from the
    // final builder after the cascade has started.
    let request = StyleRequest {
        originating_style: inputs.originating_style.clone().or_else(|| {
            (inputs.pseudo_id != PseudoId::kPseudoIdNone)
                .then(|| parent.clone())
                .flatten()
        }),
        ..StyleRequest::Pseudo(inputs.pseudo_id, None)
    };
    // The inputs own this cascade's media values; move them into the state
    // as ApplyInlineProperties does.
    let media = std::mem::take(&mut inputs.media);
    let state = StyleResolverState::new(
        &inputs,
        media,
        inputs.custom_properties.cloned(),
        element.clone(),
        &request,
    );
    if inputs.is_document_element {
        state.SetDocumentElement(element);
    }
    let inherited_from = parent.as_ref().unwrap_or(&inputs.base);
    state.CreateNewStyle(
        StyleRef(&inputs.base),
        StyleRef(inherited_from),
        None,
    );
    // cpp: StyleResolver::ResolveStyle/ResolvePseudoElementStyle assigns the
    // request's pseudo type after CreateNewStyle. The builder's
    // initial/non-inherited copy intentionally does not carry this field.
    if inputs.pseudo_id != PseudoId::kPseudoIdNone {
        state.StyleBuilderMut().SetStyleType(inputs.pseudo_id);
    }
    let (important_set, inline_style_lost, match_result) = {
        let mut cascade = StyleCascade::WithMatchResult(&state, inputs.match_result);
        if let Some(animations) = inputs.animations.filter(|map| !map.IsEmpty()) {
            cascade.AddInterpolations(animations, CascadeOrigin::kAnimation);
        }
        if let Some(transitions) = inputs.transitions.filter(|map| !map.IsEmpty()) {
            cascade.AddInterpolations(transitions, CascadeOrigin::kTransition);
        }
        cascade.Apply(filter);
        let inline_style_lost = cascade.InlineStyleLost();
        let important_set = cascade.ReleaseImportantSet();
        (important_set, inline_style_lost, cascade.TakeMatchResult())
    };
    let fallbacks = state.take_fallbacks();
    if !fallbacks.is_empty() {
        return (Err(fallbacks), match_result);
    }
    let rejected_legacy_overlapping = state.RejectedLegacyOverlapping();
    let length_conversion_flags = state.TakeLengthConversionFlags();
    let Some(style) = state.TakeStyle() else {
        return (
            Err(vec![CascadeFallback::UnsupportedFeature(
                "cascade-produced-null-style",
            )]),
            match_result,
        );
    };
    let output = StyleCascadeOutput {
        style,
        custom_properties: state.take_custom_properties(),
        matched_property_sets,
        registry_dependent,
        has_animations,
        important_set,
        inline_style_lost,
        rejected_legacy_overlapping,
        length_conversion_flags,
        referenced_custom_properties: state.take_referenced_custom_properties(),
        local_custom_properties: state.take_local_custom_properties(),
    };
    (Ok(output), match_result)
}

fn StyleRef(handle: &ComputedStyleHandle) -> &ComputedStyle {
    unsafe { &*handle.Get() }
}
