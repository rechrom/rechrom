// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! StyleCascade::Apply through the facade entry points.
use super::*;
use crate::{
    css_syntax_component::{CSSSyntaxComponent, CSSSyntaxRepeat, CSSSyntaxType},
    media_queries::MediaValuesCachedData,
    parser::{
        css_parser_mode::CSSParserMode,
        production_property_parser::{ParseCustomProperty, ParseDeclarationList},
    },
    production_css_value::{CSSVariableData, PropertyValue},
    production_style_sheet::{self, Backend as ProductionSheetBackend},
    property_registry::PropertyRegistry,
    resolver::{
        match_result::MatchResult,
        production_style_builder::{
            self,
            custom_properties::{
                AttributeResolutionState, AttributeResolver, CustomProperties,
                EnvironmentVariableResolver, SubstitutionContext,
            },
        },
    },
};
use foundation::{AtomicString, CSSPropertyID, String};
use layout_style::style::computed_style_constants::PseudoId;
use style_resolve::style_cascade::InterpolationKind;
use foundation::{EDisplay, EPosition};


fn media() -> MediaValuesCachedData {
    MediaValuesCachedData {
        media_type: String::from("screen"),
        viewport_width: 800.0,
        viewport_height: 600.0,
        large_viewport_width: 800.0,
        large_viewport_height: 600.0,
        em_size: 16.0,
        ..Default::default()
    }
}

fn ordinary_author_result(source: &str) -> MatchResult {
    let sheet = production_style_sheet::ParseStyleSheet(
        &String::from(source),
        CSSParserMode::kHTMLStandardMode,
    );
    assert!(sheet.diagnostics.is_empty(), "{:?}", sheet.diagnostics);
    let declarations = sheet
        .RetainedDeclarationsForProjectedRule(0)
        .expect("first rule retains typed declarations");
    let mut result = MatchResult::default();
    result.BeginAddingAuthorRulesForTreeScope(Rc::new(DocumentScope));
    let mut data = MatchedPropertiesData::default();
    data.origin = CascadeOrigin::kAuthor;
    result.AddMatchedProperties(declarations, None, data);
    result
}

fn parsed_properties(source: &str) -> Vec<PropertyValue> {
    let parsed = ParseDeclarationList(&String::from(source), CSSParserMode::kHTMLStandardMode);
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
    assert!(!parsed.properties.is_empty());
    parsed.properties
}

fn inputs<'a>(
    media: MediaValuesCachedData,
    base: ComputedStyleHandle,
    match_result: MatchResult,
) -> StyleCascadeInputs<'a> {
    StyleCascadeInputs {
        document: None,
        media,
        base,
        parent: None,
        root_style: None,
        match_result,
        root_font_size: 16.0,
        color_scheme_settings: production_style_builder::ColorSchemeSettings::default(),
        system_colors:
            super::super::production_style_resolver::ProductionSystemColorContext::default(),
        text_link_text_color: None,
        link_color: None,
        visited_link_color: None,
        active_link_color: None,
        is_document_element: false,
        pseudo_id: PseudoId::kPseudoIdNone,
        originating_style: None,
        subject_node: None,
        container_runtime: None,
        custom_properties: None,
        parent_custom_properties: None,
        substitution_context: SubstitutionContext::default(),
        image_resolver: None,
        property_registry: None,
        function_registry: None,
        animations: None,
        transitions: None,
        font_metrics: None,
    }
}

fn variable_data(text: &str) -> Rc<CSSVariableData> {
    let property = ParseCustomProperty(
        "--fixture",
        &String::from(text),
        false,
        CSSParserMode::kHTMLStandardMode,
    )
    .unwrap();
    let CSSValuePayload::kUnparsedDeclarationClass(value) = property.Value().Payload() else {
        panic!("fixture custom property must retain tokens")
    };
    value.data.clone()
}

struct TestEnvironment(Rc<CSSVariableData>);
impl EnvironmentVariableResolver for TestEnvironment {
    fn ViewportSegmentsEnabled(&self) -> bool {
        false
    }
    fn ResolveEnvironmentVariable(
        &self,
        name: &AtomicString,
        indices: &[u32],
    ) -> Option<Rc<CSSVariableData>> {
        (name == &AtomicString::from_str("fixture-size") && indices.is_empty())
            .then(|| self.0.clone())
    }
}

#[test]
fn translated_apply_writes_ordinary_properties_to_computed_style_style() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = media();
    let initial = super::super::production_style_resolver::InitialStyleForDocument(
        &media,
        production_style_builder::ColorSchemeSettings::default(),
    );
    let style = ApplyMatchResult(inputs(
        media,
        initial,
        ordinary_author_result(
            "div { display:block; position:absolute; width:25px; opacity:.5 }",
        ),
    ))
    .expect("ordinary declarations require no compatibility fallback");
    let style = StyleRef(&style);
    assert_eq!(style.Display(), EDisplay::kBlock);
    assert_eq!(style.GetPosition(), EPosition::kAbsolute);
    assert_eq!(style.Width().Pixels(), 25.0);
    assert_eq!(style.Opacity(), 0.5);
}

#[test]
fn invalidatable_interpolation_stack_uses_animation_origin_and_effect_order() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = media();
    let initial = super::super::production_style_resolver::InitialStyleForDocument(
        &media,
        production_style_builder::ColorSchemeSettings::default(),
    );
    let animations = ActiveInterpolationsMap::FromEffectValues(
        [
            parsed_properties("width:40px;opacity:.4"),
            parsed_properties("width:80px;opacity:.8"),
        ],
        InterpolationKind::Invalidatable,
    );
    let mut request = inputs(
        media,
        initial,
        ordinary_author_result("div { width:10px; opacity:.2!important }"),
    );
    request.animations = Some(&animations);
    let style = ApplyMatchResult(request)
        .expect("replace animation samples are a complete typed interpolation stack");
    let style = StyleRef(&style);
    assert_eq!(style.Width().Pixels(), 80.0);
    assert_eq!(style.Opacity(), 0.2, "author !important beats animation");
}

#[test]
fn transition_interpolation_callback_beats_important_author_declaration() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = media();
    let initial = super::super::production_style_resolver::InitialStyleForDocument(
        &media,
        production_style_builder::ColorSchemeSettings::default(),
    );
    let transitions = ActiveInterpolationsMap::FromParsedProperties(
        parsed_properties("width:70px"),
        InterpolationKind::Transition,
    );
    let mut request = inputs(
        media,
        initial,
        ordinary_author_result("div { width:10px!important }"),
    );
    request.transitions = Some(&transitions);
    let style = ApplyMatchResult(request)
        .expect("single typed transition interpolation should apply without fallback");
    assert_eq!(
        StyleRef(&style)
            .Width()
            .Pixels(),
        70.0
    );
}

#[test]
fn animated_custom_property_is_visible_to_dependent_longhand_in_same_cascade() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = media();
    let initial = super::super::production_style_resolver::InitialStyleForDocument(
        &media,
        production_style_builder::ColorSchemeSettings::default(),
    );
    let animations = ActiveInterpolationsMap::FromParsedProperties(
        parsed_properties("--size:37px"),
        InterpolationKind::Invalidatable,
    );
    let mut request = inputs(
        media.clone(),
        initial.clone(),
        ordinary_author_result("div { --size:11px; width:var(--size) }"),
    );
    request.animations = Some(&animations);
    let output = ApplyMatchResult(request)
        .expect("sampled custom property stays in the translated cascade");
    assert_eq!(
        StyleRef(&output)
            .Width()
            .Pixels(),
        37.0
    );
    let animated = output
        .custom_properties
        .Get("--size")
        .expect("sampled custom property is retained");
    assert_eq!(animated.Serialize().Utf8(), "37px");
    assert!(animated.is_animation_tainted);

    let transitions = ActiveInterpolationsMap::FromParsedProperties(
        parsed_properties("--size:59px"),
        InterpolationKind::Transition,
    );
    let mut request = inputs(
        media,
        initial,
        ordinary_author_result("div { --size:11px; width:var(--size) }"),
    );
    request.animations = Some(&animations);
    request.transitions = Some(&transitions);
    let output = ApplyMatchResult(request)
        .expect("transition custom property stays in the translated cascade");
    assert_eq!(
        StyleRef(&output)
            .Width()
            .Pixels(),
        59.0,
        "transition priority wins before var() substitution"
    );
    let transitioned = output
        .custom_properties
        .Get("--size")
        .expect("transitioned custom property is retained");
    assert_eq!(transitioned.Serialize().Utf8(), "59px");
    assert!(transitioned.is_animation_tainted);
}

#[test]
fn translated_apply_reuses_typed_custom_env_and_attr_owners() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = media();
    let initial = super::super::production_style_resolver::InitialStyleForDocument(
        &media,
        production_style_builder::ColorSchemeSettings::default(),
    );
    let environment = TestEnvironment(variable_data("41px"));
    let owner = html::html_parser::ParseHTML("<!doctype html><div data-size=43></div>");
    let element = (0..owner.GetDocument().NodeCount())
        .find(|&node| owner.GetDocument().Node(node).FindAttribute("data-size").is_some())
        .expect("fixture element");
    let source = crate::production_attribute_source::PersistentAttributeSource::new(
        owner.GetDocument(),
        element,
        true,
    );
    let attribute_state = AttributeResolutionState::new();
    let attributes = AttributeResolver::new(&source, &attribute_state, false);
    let mut request = inputs(
        media,
        initial,
        ordinary_author_result(
            "div { --fixture-width:37px; width:var(--fixture-width); \
             height:env(fixture-size); min-width:attr(data-size px) }",
        ),
    );
    request.substitution_context = SubstitutionContext {
        environment: Some(&environment),
        attributes: Some(&attributes),
    };
    let output = ApplyMatchResult(request)
        .expect("typed substitution owners should avoid compatibility fallback");
    let computed = output
        .custom_properties
        .Get("--fixture-width")
        .expect("the same translated cascade must publish its custom-property map");
    assert_eq!(computed.Serialize().Utf8(), "37px");
    let style = StyleRef(&output);
    assert_eq!(style.Width().Pixels(), 37.0);
    assert_eq!(style.Height().Pixels(), 41.0);
    assert_eq!(style.MinWidth().Pixels(), 43.0);
    assert!(style.HasVariableReference());
    assert!(style.HasEnv());
    assert!(style.HasAttrFunction());
}

fn length_registry(name: &str, inherits: bool, initial: &str) -> PropertyRegistry {
    let syntax = CSSSyntaxDefinition::new(vec![CSSSyntaxComponent::new(
        CSSSyntaxType::kLength,
        &String::default(),
        CSSSyntaxRepeat::kNone,
    )]);
    let registration = crate::property_registry::PropertyRegistration::new(
        syntax,
        inherits,
        Some(variable_data(initial)),
    )
    .expect("fixture registration must be valid");
    let mut registry = PropertyRegistry::default();
    registry
        .RegisterProperty(AtomicString::from_str(name), registration)
        .expect("fixture name is registered once");
    registry
}

#[test]
fn translated_cascade_computes_registered_custom_after_font_size() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = media();
    let initial = super::super::production_style_resolver::InitialStyleForDocument(
        &media,
        production_style_builder::ColorSchemeSettings::default(),
    );
    let registry = length_registry("--size", false, "5px");
    let mut request = inputs(
        media,
        initial,
        ordinary_author_result("div { font-size:10px; --size:2em; width:var(--size) }"),
    );
    request.property_registry = Some(&registry);
    let output = ApplyMatchResult(request)
        .expect("registered custom property must stay on the translated cascade");
    let style = StyleRef(&output);
    assert_eq!(style.GetFontDescription().ComputedSize(), 10.0);
    assert_eq!(style.Width().Pixels(), 20.0);
    assert_eq!(
        output
            .custom_properties
            .Get("--size")
            .expect("registered value is retained")
            .Serialize()
            .Utf8(),
        "20px"
    );
}

#[test]
fn translated_cascade_keeps_registered_noninherit_initial_and_wide_keywords() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = media();
    let registry = length_registry("--size", false, "5px");
    let parent_declarations = ParseDeclarationList(
        &String::from("--size:33px;--shared:7px"),
        CSSParserMode::kHTMLStandardMode,
    );
    assert!(parent_declarations.errors.is_empty());
    let parent = CustomProperties::ComputeWithRegistry(
        None,
        parent_declarations.properties.iter(),
        SubstitutionContext::default(),
        Some(&registry),
        &|number, unit| {
            production_style_builder::Pixels(
                CSSPropertyID::kVariable,
                number,
                unit,
                16.0,
                16.0,
                &media,
            )
            .map_err(|_| VariableResolutionError::Invalid)
        },
    );
    let inherited_shared = parent.Get("--shared").unwrap().clone();
    for (declaration, expected) in [
        ("", "5px"),
        ("--size:initial", "5px"),
        ("--size:unset", "5px"),
        ("--size:inherit", "33px"),
    ] {
        let initial = super::super::production_style_resolver::InitialStyleForDocument(
            &media,
            production_style_builder::ColorSchemeSettings::default(),
        );
        let source = format!("div {{ {declaration}; width:var(--size) }}");
        let mut request = inputs(media.clone(), initial, ordinary_author_result(&source));
        request.parent_custom_properties = Some(&parent);
        request.property_registry = Some(&registry);
        let output = ApplyMatchResult(request)
            .unwrap_or_else(|fallbacks| panic!("unexpected fallback: {fallbacks:?}"));
        assert_eq!(
            output
                .custom_properties
                .Get("--size")
                .unwrap()
                .Serialize()
                .Utf8(),
            expected
        );
        assert!(Rc::ptr_eq(
            output.custom_properties.Get("--shared").unwrap(),
            &inherited_shared
        ));
    }
}

#[test]
fn translated_cascade_returns_cyclic_custom_map_atomically() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = media();
    let initial = super::super::production_style_resolver::InitialStyleForDocument(
        &media,
        production_style_builder::ColorSchemeSettings::default(),
    );
    let output = ApplyMatchResult(inputs(
        media,
        initial,
        ordinary_author_result("div { --a:var(--b); --b:var(--a); width:var(--a,19px) }"),
    ))
    .expect("custom-property cycles are a computed result, not a partial fallback");
    assert_eq!(
        StyleRef(&output)
            .Width()
            .Pixels(),
        19.0
    );
    assert!(output.custom_properties.Get("--a").is_none());
    assert!(["--a", "--b"].into_iter().all(|name| {
        !matches!(
            output.custom_properties.values.get(name),
            Some(production_style_builder::custom_properties::ComputedVariableValue::Data(_))
        )
    }));
}

#[test]
fn translated_apply_resolves_if_supports_media_and_style_conditions() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = media();
    let initial = super::super::production_style_resolver::InitialStyleForDocument(
        &media,
        production_style_builder::ColorSchemeSettings::default(),
    );
    let custom_declarations = ParseDeclarationList(
        &String::from("--theme:dark"),
        CSSParserMode::kHTMLStandardMode,
    );
    assert!(custom_declarations.errors.is_empty());
    let custom = CustomProperties::Compute(None, custom_declarations.properties.iter());
    let mut request = inputs(
        media,
        initial,
        ordinary_author_result(
            "div { width:if(media(width > 500px):31px;else:7px); \
             height:if(supports(display:block):41px;else:9px); \
             min-width:if(style(--theme:dark):43px;else:11px) }",
        ),
    );
    request.custom_properties = Some(&custom);
    let style = ApplyMatchResult(request)
        .expect("typed if() condition owners should avoid compatibility fallback");
    let style = StyleRef(&style);
    assert_eq!(style.Width().Pixels(), 31.0);
    assert_eq!(style.Height().Pixels(), 41.0);
    assert_eq!(style.MinWidth().Pixels(), 43.0);
    assert!(style.AffectedByFunctionalMedia());
}

#[test]
fn document_function_registry_resolves_through_translated_style_cascade() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = media();
    let sheet = production_style_sheet::ParseStyleSheet(
        &String::from(
            "@function --size(--base type(<length>): 4px) returns type(<length>) {\
                 result: var(--base);\
             }\
             .target { width: --size(23px); }",
        ),
        CSSParserMode::kHTMLStandardMode,
    );
    assert!(sheet.diagnostics.is_empty(), "{:?}", sheet.diagnostics);
    let registry = production_style_sheet::ProductionFunctionRegistry::FromStyleSheets(
        &[&sheet],
        &production_style_sheet::ProductionMediaQueryEvaluator::FromCachedData(&media),
    );
    let declarations = sheet
        .RetainedDeclarationsForProjectedRule(0)
        .expect("style rule retains typed declarations");
    let mut result = MatchResult::default();
    result.BeginAddingAuthorRulesForTreeScope(Rc::new(DocumentScope));
    let mut data = MatchedPropertiesData::default();
    data.origin = CascadeOrigin::kAuthor;
    result.AddMatchedProperties(declarations, None, data);
    let base = super::super::production_style_resolver::InitialStyleForDocument(
        &media,
        production_style_builder::ColorSchemeSettings::default(),
    );
    let mut cascade_inputs = inputs(media, base, result);
    cascade_inputs.function_registry = Some(&registry);
    let style = ApplyMatchResult(cascade_inputs)
        .expect("registered CSS function should resolve without compatibility fallback");
    let style = StyleRef(&style);
    assert!(style.Width().IsFixed(), "width={:?}", style.Width());
    assert_eq!(style.Width().Pixels(), 23.0);
    assert!(style.AffectedByCSSFunction());
}

#[test]
fn translated_mixin_bindings_resolve_arguments_through_style_cascade() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = media();
    let sheet = production_style_sheet::ParseStyleSheet(
        &String::from(
            "@mixin --box(--edge type(<length>): 3px) {\
                 @result { width: var(--edge); }\
             }\
             .target { @apply --box(31px); }",
        ),
        CSSParserMode::kHTMLStandardMode,
    );
    assert!(sheet.diagnostics.is_empty(), "{:?}", sheet.diagnostics);
    let rule_set = sheet.BuildRuleSet(
        &production_style_sheet::ProductionMediaQueryEvaluator::FromCachedData(&media),
    );
    let expanded = rule_set
        .AllRuleData()
        .iter()
        .find_map(|data| {
            data.Rule()
                .GetMixinParameterBindings()
                .map(|bindings| (data.Rule().Properties(), bindings.clone()))
        })
        .expect("@apply expansion retains its parser-owned mixin bindings");
    let mut result = MatchResult::default();
    result.BeginAddingAuthorRulesForTreeScope(Rc::new(DocumentScope));
    let mut data = MatchedPropertiesData::default();
    data.origin = CascadeOrigin::kAuthor;
    result.AddMatchedProperties(
        expanded.0,
        Some(expanded.1),
        data,
    );
    let base = super::super::production_style_resolver::InitialStyleForDocument(
        &media,
        production_style_builder::ColorSchemeSettings::default(),
    );
    let style = ApplyMatchResult(inputs(media, base, result))
        .expect("mixin argument substitution should stay on translated StyleCascade");
    let style = StyleRef(&style);
    assert!(style.Width().IsFixed(), "width={:?}", style.Width());
    assert_eq!(style.Width().Pixels(), 31.0);
}

#[test]
fn translated_apply_matches_document_style_engine_for_ordinary_properties() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = media();
    let source = "#target { display:block; position:absolute; width:25px; opacity:.5 }";
    let mut owner = html::html_parser::ParseHTML("<div id=target></div>");
    owner
        .GetDocumentMut()
        .AppendStyleSheet(crate::ParseCSS(source));
    let mut engine = crate::StyleEngine::new(&owner);
    engine.UpdateWith(&mut owner, &media, &[]).unwrap();
    let target = (0..owner.GetDocument().NodeCount())
        .find(|&index| {
            owner
                .GetDocument()
                .Node(index)
                .FindAttribute("id")
                .is_some_and(|a| a.value == "target")
        })
        .unwrap();
    let expected = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(target)
            .unwrap()
            .computed_style_owner
            .Get()
    };

    let initial = super::super::production_style_resolver::InitialStyleForDocument(
        &media,
        production_style_builder::ColorSchemeSettings::default(),
    );
    let actual = ApplyMatchResult(inputs(media, initial, ordinary_author_result(source)))
        .expect("ordinary declarations require no compatibility fallback");
    let actual = StyleRef(&actual);
    assert_eq!(actual.Display(), expected.Display());
    assert_eq!(actual.GetPosition(), expected.GetPosition());
    assert_eq!(actual.Width(), expected.Width());
    assert_eq!(actual.Opacity(), expected.Opacity());
}

