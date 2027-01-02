// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! StyleResolver over real parsed documents and style sheets.
use super::*;
use dom::Document;
use crate::style_adjuster::engine::StyleAdjusterEngine;
use crate::style_cascade::engine::StyleCascadeEngine;
use crate::css_value::CSSValuePayload;
use crate::custom_properties::{
    AttributeResolutionState, AttributeResolver, EnvironmentVariableResolver,
};
use crate::style_cascade::{ApplyMatchResult, ParseAnimationInterpolations};
use font_contracts::description::FontSelectionValue;
use style_values::{EForcedColorAdjust, EInlineBlockBaselineEdge, EPosition};
use layout_style::css::style_color::StyleColor;
use matching::selector_checker::StyleRuleMatchingEngine;
use style_parser::css_values::CSSVariableData;
use style_parser::property_parser::{ParseCustomProperty, ParseDeclarationList};
use style_sheets::parsed_style_sheet::{ParseStyleSheet, CachedMediaQueryEvaluator};

impl<'d> StyleResolver<'d, '_> {
    /// Runs StyleResolver::MatchAllRules for one element and returns its
    /// MatchResult.
    fn MatchAllRulesForElement(
        inputs: RuleMatchingInputs<'d>,
    ) -> Result<MatchResult, Vec<StyleResolutionFailure>> {
        let document = inputs.document;
        let element = inputs.element_index;
        if element >= document.Query(document.Root()).DocumentInfo().node_count
            || document.Query(element).node.Type() != DOMNodeType::kElement
        {
            return Err(vec![StyleResolutionFailure::Unsupported(
                "non-element-match-target",
            )]);
        }
        let root_font_size = inputs.media.em_size;
        let engines = engine::StyleResolverEngine::default();
        let matcher = StyleRuleMatchingEngine::default();
        let resolver = engines.ForElement(
            &matcher, inputs, StyleResolverInputs::ordinary(root_font_size),
        );
        let state = resolver.NewStyleResolverState(element, &StyleRequest::Element());
        let recalc = StyleRecalcContext::ForElement(
            document,
            element,
            resolver
                .collaborators
                .container_runtime
                .and_then(|runtime| runtime.NearestSizeContainer(element)),
        );
        let inside_link = if resolver.IsLink(element) {
            EInsideLink::kInsideUnvisitedLink
        } else {
            EInsideLink::kNotInsideLink
        };
        let mut result = MatchResult::default();
        {
            let element_context = ElementResolveContext::ForElement(element);
            let selector_filter = resolver.selector_backend.SelectorFilterForElement(element);
            let mut collector = ElementRuleCollector::new(
                resolver.matching,
                RuleMatchPurpose::ResolveStyle,
                &resolver.selector_backend,
                resolver.collaborators.container_runtime,
                &element_context,
                &recalc,
                &*selector_filter,
                &mut result,
                inside_link,
            );
            resolver.MatchAllRules(&state, &mut collector);
        }
        let failures = resolver.take_failures();
        if failures.is_empty() {
            Ok(result)
        } else {
            Err(failures)
        }
    }

    /// Test entry returning the taken style.
    fn ResolveStyleForElement(
        inputs: BaseStyleInputs<'d>,
    ) -> Result<BaseStyleOutput, Vec<StyleResolutionFailure>> {
        inputs.Resolve(&engine::StyleResolverEngine::default(), &StyleRuleMatchingEngine::default()).map(|output| {
            let BaseStyleOutput {
                style: mut builder,
                custom_properties,
                matched_signatures,
                referenced_custom_properties,
                local_custom_properties,
                variable_dependencies_complete,
                metrics,
            } = output;
            BaseStyleOutput {
                style: Rc::new(Persistent::from_ptr(
                    builder.TakeStyle() as *mut ComputedStyle
                )),
                custom_properties,
                matched_signatures,
                referenced_custom_properties,
                local_custom_properties,
                variable_dependencies_complete,
                metrics,
            }
        })
    }

    /// StyleResolver::ResolveBaseStyle with explicit inheritance and layout
    /// parents: the unanimated value later retained by StyleBaseData.
    fn ResolveBaseStyleForElement(
        inputs: ResolveBaseStyleInputs<'d>,
    ) -> Result<BaseStyleOutput, Vec<StyleResolutionFailure>> {
        let ResolveBaseStyleInputs {
            matching: inputs,
            parent,
            layout_parent,
            mut collaborators,
        } = inputs;
        let document = inputs.document;
        let element = inputs.element_index;
        if element >= document.Query(document.Root()).DocumentInfo().node_count
            || document.Query(element).node.Type() != DOMNodeType::kElement
        {
            return Err(vec![StyleResolutionFailure::Unsupported(
                "non-element-style-target",
            )]);
        }
        if document.Query(element).node.Namespace() != DOMNamespace::kHTML {
            return Err(vec![StyleResolutionFailure::Unsupported(
                "base:non-html-element",
            )]);
        }
        collaborators.subject_node.get_or_insert(element);
        let engines = engine::StyleResolverEngine::default();
        let matcher = StyleRuleMatchingEngine::default();
        let resolver = engines.ForElement(&matcher, inputs, collaborators);
        let context = resolver.NewStyleRecalcContext();
        let style =
            resolver.ResolveBaseStyle(element, Some(&parent), Some(&layout_parent), &context);
        let failures = resolver.take_failures();
        if !failures.is_empty() {
            return Err(failures);
        }
        let custom_properties = resolver
            .cascade_custom_output
            .borrow_mut()
            .take()
            .ok_or_else(|| {
                vec![StyleResolutionFailure::Unsupported(
                    "base:missing-custom-properties-output",
                )]
            })?;
        let matched_signatures = std::mem::take(&mut *resolver.matched_signatures.borrow_mut());
        let metrics = resolver.base_style_metrics.borrow().clone();
        let variable_dependencies_complete = resolver.variable_dependencies_complete.get();
        let referenced_custom_properties =
            std::mem::take(&mut *resolver.referenced_custom_properties.borrow_mut());
        let local_custom_properties =
            std::mem::take(&mut *resolver.local_custom_properties.borrow_mut());
        Ok(BaseStyleOutput {
            style,
            custom_properties,
            matched_signatures,
            referenced_custom_properties,
            local_custom_properties,
            variable_dependencies_complete,
            metrics,
        })
    }
}

fn element_with_id(document: &Document, id: &str) -> usize {
    (0..document.NodeCount())
        .find(|&index| {
            document
                .Node(index)
                .FindAttribute("id")
                .is_some_and(|attribute| attribute.value == id)
        })
        .expect("fixture element must exist")
}

fn rule_set(css: &str, media: &MediaValuesCachedData) -> ActiveStyleSheetRuleSet {
    let parsed = ParseStyleSheet(
        &foundation::String::from(css),
        CSSParserMode::kHTMLStandardMode,
    );
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    ActiveStyleSheetRuleSet::plain(Rc::new(
        parsed.BuildRuleSet(&CachedMediaQueryEvaluator::FromCachedData(media)),
    ))
}

fn ua_rule_set(css: &str, media: &MediaValuesCachedData) -> ActiveStyleSheetRuleSet {
    let parsed = ParseStyleSheet(&foundation::String::from(css), CSSParserMode::kUASheetMode);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    ActiveStyleSheetRuleSet::plain(Rc::new(
        parsed.BuildRuleSet(&CachedMediaQueryEvaluator::FromCachedData(media)),
    ))
}

#[test]
fn production_element_and_pseudo_hosts_share_selector_state_but_not_sessions() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = MediaValuesCachedData::default();
    let owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><div id=first></div><div id=second></div>",
    );
    let document = owner.GetDocument();
    let first = element_with_id(document, "first");
    let second = element_with_id(document, "second");
    let selectors = Rc::new(RefCell::new(SelectorDocumentState::default()));
    let original = selectors.borrow_mut().BindDocument(document);
    for (subject, pseudo) in [
        (first, PseudoId::kPseudoIdNone),
        (second, PseudoId::kPseudoIdNone),
        (first, PseudoId::kPseudoIdBefore),
        (second, PseudoId::kPseudoIdSelection),
    ] {
        let mut collaborators = StyleResolverInputs::ordinary(media.em_size);
        collaborators.subject_node = Some(subject);
        collaborators.pseudo_id = pseudo;
        collaborators.selectors = Some(selectors.clone());
        let engines = engine::StyleResolverEngine::default();
        let matcher = StyleRuleMatchingEngine::default();
        let resolver = engines.ForElement(
            &matcher,
            matching_inputs(document, subject, &media, ua_rule_set("", &media), Vec::new()),
            collaborators,
        );
        assert!(Rc::ptr_eq(&selectors, &resolver.selectors));
        let current = resolver
            .selectors
            .borrow_mut()
            .BindDocument(document);
        assert!(!Rc::ptr_eq(&original, &current));
    }
    let engines = engine::StyleResolverEngine::default();
    let matcher = StyleRuleMatchingEngine::default();
    let standalone = engines.ForElement(
        &matcher,
        matching_inputs(document, first, &media, ua_rule_set("", &media), Vec::new()),
        StyleResolverInputs::ordinary(media.em_size),
    );
    assert!(!Rc::ptr_eq(&selectors, &standalone.selectors));
}

fn matching_inputs<'a>(
    document: &'a Document,
    element_index: usize,
    media: &'a MediaValuesCachedData,
    html_user_agent_rules: ActiveStyleSheetRuleSet,
    author_rule_sets: Vec<ActiveStyleSheetRuleSet>,
) -> RuleMatchingInputs<'a> {
    RuleMatchingInputs {
        document,
        element_index,
        media,
        html_user_agent_rules,
        svg_user_agent_rules: None,
        mathml_user_agent_rules: None,
        author_rule_sets: Rc::new(author_rule_sets),
    }
}

#[test]
fn translated_quirks_color_uses_document_text_color_owner() {
    let _heap = foundation::LayoutHeapScope::new();
    let declaration = foundation::String::from("color:-internal-quirk-inherit");
    for mode in [
        CSSParserMode::kHTMLStandardMode,
        CSSParserMode::kHTMLQuirksMode,
    ] {
        let parsed = ParseDeclarationList(&declaration, mode);
        assert!(parsed.properties.is_empty());
        assert!(!parsed.errors.is_empty());
    }
    let ua = ParseDeclarationList(&declaration, CSSParserMode::kUASheetMode);
    assert!(ua.errors.is_empty(), "{:?}", ua.errors);
    assert!(matches!(
        ua.properties[0].Value().Payload(),
        CSSValuePayload::kIdentifierClass(value)
            if value.0 == CSSValueID::kInternalQuirkInherit
    ));

    // No doctype selects quirks mode, so StyleResolver adds the separate
    // quirks UA RuleSet. The document text owner deliberately differs
    // from the DOM parent's color to prove this is TextLinkColors rather
    // than ordinary inheritance or a keyword approximation.
    let media = MediaValuesCachedData::default();
    let owner =
        html_parser::html_parser::ParseHTML("<body><table id=target><tr><td>x</td></tr></table>");
    let initial = InitialStyleForDocument(&media, ColorSchemeSettings::default());
    let mut parent_builder =
        ComputedStyleBuilder::from_style(StyleRef(&initial));
    parent_builder.SetColor(&StyleColor::from_color(foundation::Color::FromRGB(4, 5, 6)));
    let parent = Persistent::from_ptr(parent_builder.TakeStyle().cast_mut());
    let expected = foundation::Color::FromRGB(1, 2, 3);
    let mut collaborators = StyleResolverInputs::ordinary(media.em_size);
    collaborators.html_quirks_user_agent_rules = Some(ua_rule_set(
        "table { color: -internal-quirk-inherit }",
        &media,
    ));
    collaborators.text_link_text_color = Some(expected);

    let actual = StyleResolver::ResolveStyleForElement(BaseStyleInputs {
        matching: RuleMatchingInputs {
            document: owner.GetDocument(),
            element_index: element_with_id(owner.GetDocument(), "target"),
            media: &media,
            html_user_agent_rules: ua_rule_set("", &media),
            svg_user_agent_rules: None,
            mathml_user_agent_rules: None,
            author_rule_sets: Rc::new(Vec::new()),
        },
        parent: Some(parent),
        collaborators,
    })
    .unwrap_or_else(|failures| panic!("unexpected quirks-color failure: {failures:?}"));
    assert_eq!(
        StyleRef(actual.style.as_ref()).GetCurrentColor(None),
        expected
    );
}

#[test]
fn translated_html_ua_quirky_em_and_auto_base_use_element_owner() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = MediaValuesCachedData::default();
    let qem = ParseDeclarationList(
        &foundation::String::from("margin-top:1__qem"),
        CSSParserMode::kUASheetMode,
    );
    let CSSValuePayload::kNumericLiteralClass(qem) = qem.properties[0].Value().Payload() else {
        panic!("UA quirky em must remain a numeric literal")
    };
    assert_eq!(
        qem.GetType(),
        crate::css_primitive_value::UnitType::kQuirkyEms
    );
    let owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><p id=paragraph>x</p>\
         <select id=popup><option>x</option></select>\
         <select id=multiple-popup multiple size=1><option>x</option></select>",
    );
    let ua = ua_rule_set(
        "p { margin-block-start: 1__qem } \
         select { appearance:base-select; \
           padding-left:-internal-auto-base(6px, 8px) }",
        &media,
    );
    let initial = InitialStyleForDocument(&media, ColorSchemeSettings::default());
    let resolve = |id: &str| {
        StyleResolver::ResolveStyleForElement(BaseStyleInputs {
            matching: RuleMatchingInputs {
                document: owner.GetDocument(),
                element_index: element_with_id(owner.GetDocument(), id),
                media: &media,
                html_user_agent_rules: ua.clone(),
                svg_user_agent_rules: None,
                mathml_user_agent_rules: None,
                author_rule_sets: Rc::new(Vec::new()),
            },
            parent: Some(initial.clone()),
            collaborators: StyleResolverInputs::ordinary(media.em_size),
        })
        .expect("UA-only value semantics must stay on the translated resolver path")
        .style
    };

    let paragraph = resolve("paragraph");
    let paragraph = unsafe { &*paragraph.Get() };
    assert_eq!(paragraph.MarginTop().Pixels(), 16.0);
    assert!(paragraph.MarginTop().Quirk());

    let popup = resolve("popup");
    assert_eq!(unsafe { &*popup.Get() }.PaddingLeft().Pixels(), 8.0);

    // Chromium rejects base-select for the exceptional menu-list-backed
    // multiple select; -internal-auto-base() therefore keeps argument 1.
    let multiple_popup = resolve("multiple-popup");
    assert_eq!(
        unsafe { &*multiple_popup.Get() }.PaddingLeft().Pixels(),
        6.0
    );
}

#[test]
fn translated_html_ua_lh_math_uses_current_computed_line_height() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = MediaValuesCachedData::default();
    let owner = html_parser::html_parser::ParseHTML("<!doctype html><button id=target>x</button>");
    let ua = ua_rule_set(
        "button { line-height:32px; min-block-size:max(24px, 1lh) }",
        &media,
    );
    let initial = InitialStyleForDocument(&media, ColorSchemeSettings::default());
    let output = StyleResolver::ResolveStyleForElement(BaseStyleInputs {
        matching: RuleMatchingInputs {
            document: owner.GetDocument(),
            element_index: element_with_id(owner.GetDocument(), "target"),
            media: &media,
            html_user_agent_rules: ua,
            svg_user_agent_rules: None,
            mathml_user_agent_rules: None,
            author_rule_sets: Rc::new(Vec::new()),
        },
        parent: Some(initial),
        collaborators: StyleResolverInputs::ordinary(media.em_size),
    })
    .expect("lh math must stay on the translated resolver path");
    let style = unsafe { &*output.style.Get() };
    assert_eq!(style.MinHeight().Pixels(), 32.0);
    assert!(style.HasGlyphRelativeUnits());
    assert!(style.HasLineHeightRelativeUnits());
}

#[test]
fn calculated_line_height_applies_layout_zoom_once() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = MediaValuesCachedData {
        layout_zoom_factor: 3.0,
        ..Default::default()
    };
    let owner = html_parser::html_parser::ParseHTML("<!doctype html><div id=target>x</div>");
    let initial = InitialStyleForDocument(&media, ColorSchemeSettings::default());
    for value in ["48px", "calc(48px - 0 * 12px)", "calc(3em + 12px)", "calc(100% + 36px)"] {
        let rule = rule_set(&format!("div {{ font-size:12px; line-height:{value} }}"), &media);
        let output = StyleResolver::ResolveStyleForElement(BaseStyleInputs {
            matching: RuleMatchingInputs {
                document: owner.GetDocument(),
                element_index: element_with_id(owner.GetDocument(), "target"),
                media: &media,
                html_user_agent_rules: ua_rule_set("", &media),
                svg_user_agent_rules: None,
                mathml_user_agent_rules: None,
                author_rule_sets: Rc::new(vec![rule]),
            },
            parent: Some(initial.clone()),
            collaborators: StyleResolverInputs::ordinary(media.em_size),
        })
        .unwrap();
        let style = unsafe { &*output.style.Get() };
        assert_eq!(style.LineHeight().Pixels(), 144.0, "{value}");
    }
}

#[test]
fn translated_rlh_uses_document_root_computed_line_height() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = MediaValuesCachedData::default();
    let owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><html id=root><body><div id=target>x</div></body></html>",
    );
    let author = rule_set(
        "html { line-height:40px } \
         #target { line-height:10px; min-width:1rlh; min-height:1lh }",
        &media,
    );
    let initial = InitialStyleForDocument(&media, ColorSchemeSettings::default());
    let mut root_collaborators = StyleResolverInputs::ordinary(media.em_size);
    root_collaborators.is_document_element = true;
    let root = StyleResolver::ResolveStyleForElement(BaseStyleInputs {
        matching: RuleMatchingInputs {
            document: owner.GetDocument(),
            element_index: element_with_id(owner.GetDocument(), "root"),
            media: &media,
            html_user_agent_rules: ua_rule_set("", &media),
            svg_user_agent_rules: None,
            mathml_user_agent_rules: None,
            author_rule_sets: Rc::new(vec![author.clone()]),
        },
        parent: Some(initial),
        collaborators: root_collaborators,
    })
    .expect("root line-height owner must stay on the translated path")
    .style;

    let mut collaborators = StyleResolverInputs::ordinary(media.em_size);
    collaborators.root_style = Some((*root).clone());
    let output = StyleResolver::ResolveStyleForElement(BaseStyleInputs {
        matching: RuleMatchingInputs {
            document: owner.GetDocument(),
            element_index: element_with_id(owner.GetDocument(), "target"),
            media: &media,
            html_user_agent_rules: ua_rule_set("", &media),
            svg_user_agent_rules: None,
            mathml_user_agent_rules: None,
            author_rule_sets: Rc::new(vec![author]),
        },
        parent: Some((*root).clone()),
        collaborators,
    })
    .expect("rlh must use the retained document root style");
    let style = unsafe { &*output.style.Get() };
    assert_eq!(style.MinWidth().Pixels(), 40.0);
    assert_eq!(style.MinHeight().Pixels(), 10.0);
    assert!(style.HasGlyphRelativeUnits());
    assert!(style.HasLineHeightRelativeUnits());
    assert!(style.HasRootRelativeUnits());
}

#[test]
fn translated_html_ua_textarea_resize_uses_document_setting_owner() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = MediaValuesCachedData::default();
    assert!(ParseDeclarationList(
        &foundation::String::from("resize:-internal-textarea-auto"),
        CSSParserMode::kHTMLStandardMode,
    )
    .properties
    .is_empty());
    let ua_declaration = ParseDeclarationList(
        &foundation::String::from("resize:-internal-textarea-auto"),
        CSSParserMode::kUASheetMode,
    );
    let CSSValuePayload::kIdentifierClass(value) =
        ua_declaration.properties[0].Value().Payload()
    else {
        panic!("UA textarea resize must remain an identifier")
    };
    assert_eq!(value.0, CSSValueID::kInternalTextareaAuto);

    let resolve = |text_areas_are_resizable| {
        let mut owner =
            html_parser::html_parser::ParseHTML("<!doctype html><textarea id=target></textarea>");
        owner
            .GetDocumentMut()
            .SetTextAreasAreResizable(text_areas_are_resizable);
        let ua = ua_rule_set("textarea { resize:-internal-textarea-auto }", &media);
        let initial = InitialStyleForDocument(&media, ColorSchemeSettings::default());
        let output = StyleResolver::ResolveStyleForElement(BaseStyleInputs {
            matching: RuleMatchingInputs {
                document: owner.GetDocument(),
                element_index: element_with_id(owner.GetDocument(), "target"),
                media: &media,
                html_user_agent_rules: ua,
                svg_user_agent_rules: None,
                mathml_user_agent_rules: None,
                author_rule_sets: Rc::new(Vec::new()),
            },
            parent: Some(initial),
            collaborators: StyleResolverInputs::ordinary(media.em_size),
        })
        .expect("UA textarea resize must stay on the translated resolver path");
        unsafe { &*output.style.Get() }.Resize()
    };

    assert_eq!(resolve(true), style_values::EResize::kBoth);
    assert_eq!(resolve(false), style_values::EResize::kNone);
}

#[test]
fn translated_html_ua_small_control_system_font_uses_document_setting_owner() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = MediaValuesCachedData::default();
    let declaration = ParseDeclarationList(
        &foundation::String::from("font:-webkit-small-control"),
        CSSParserMode::kUASheetMode,
    );
    assert_eq!(
        declaration.properties.len(),
        crate::parser::property_parser_metadata::ShorthandFor(CSSPropertyID::kFont).len()
    );
    assert!(declaration.properties.iter().all(|property| matches!(
        property.Value().Payload(),
        CSSValuePayload::kPendingSystemFontValueClass(value)
            if value.system_font_id == CSSValueID::kWebkitSmallControl
    )));

    let mut owner =
        html_parser::html_parser::ParseHTML("<!doctype html><button id=target>control</button>");
    owner.GetDocumentMut().SetDefaultFontSize(18.0);
    let ua = ua_rule_set("button { font:-webkit-small-control }", &media);
    let initial = InitialStyleForDocument(&media, ColorSchemeSettings::default());
    let output = StyleResolver::ResolveStyleForElement(BaseStyleInputs {
        matching: RuleMatchingInputs {
            document: owner.GetDocument(),
            element_index: element_with_id(owner.GetDocument(), "target"),
            media: &media,
            html_user_agent_rules: ua,
            svg_user_agent_rules: None,
            mathml_user_agent_rules: None,
            author_rule_sets: Rc::new(Vec::new()),
        },
        parent: Some(initial),
        collaborators: StyleResolverInputs::ordinary(media.em_size),
    })
    .expect("pending system font must stay on the translated resolver path");
    let font = unsafe { &*output.style.Get() }.GetFontDescription();
    assert_eq!(font.Family().FamilyName().Utf8(), "Arial");
    assert!((font.SpecifiedSize() - (18.0 - 2.0 / 72.0 * 96.0)).abs() < 0.001);
    assert_eq!(font.Weight().ToFloat(), 400.0);
}

#[test]
fn translated_html_ua_auto_appearance_uses_form_control_and_theme_owner() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = MediaValuesCachedData::default();
    let owner = html_parser::html_parser::ParseHTML(
        "<!doctype html>\
         <button id=button>x</button>\
         <input id=submit type=submit>\
         <input id=checkbox type=checkbox>\
         <input id=search type=search>\
         <input id=text type=text>\
         <input id=styled type=text>\
         <textarea id=textarea></textarea>\
         <select id=menu><option>x</option></select>\
         <select id=list multiple><option>x</option></select>\
         <meter id=meter></meter><progress id=progress></progress>",
    );
    let ua = ua_rule_set(
        "button,input,textarea,select,meter,progress { appearance:auto }\
         input[type=checkbox] { padding:9px }",
        &media,
    );
    let author = rule_set("#styled { border-style:solid; border-width:1px }", &media);
    let initial = InitialStyleForDocument(&media, ColorSchemeSettings::default());
    let inputs = |id: &str| {
        BaseStyleInputs {
            matching: RuleMatchingInputs {
                document: owner.GetDocument(),
                element_index: element_with_id(owner.GetDocument(), id),
                media: &media,
                html_user_agent_rules: ua.clone(),
                svg_user_agent_rules: None,
                mathml_user_agent_rules: None,
                author_rule_sets: Rc::new(vec![author.clone()]),
            },
            parent: Some(initial.clone()),
            collaborators: StyleResolverInputs::ordinary(media.em_size),
        }
    };
    let resolve = |id: &str| {
        StyleResolver::ResolveStyleForElement(inputs(id))
            .expect("ordinary form theme adjustment must stay on the translated path")
            .style
    };
    for (id, expected) in [
        ("button", AppearanceValue::kButton),
        ("submit", AppearanceValue::kPushButton),
        ("checkbox", AppearanceValue::kCheckbox),
        ("search", AppearanceValue::kSearchField),
        ("text", AppearanceValue::kTextField),
        ("textarea", AppearanceValue::kTextArea),
        ("menu", AppearanceValue::kMenulist),
        ("list", AppearanceValue::kListbox),
        ("meter", AppearanceValue::kMeter),
        ("progress", AppearanceValue::kProgressBar),
    ] {
        let style = resolve(id);
        let style = unsafe { &*style.Get() };
        assert_eq!(style.EffectiveAppearance(), expected, "{id}");
        assert_eq!(style.Display(), EDisplay::kInlineBlock, "{id}");
    }
    let checkbox = resolve("checkbox");
    let checkbox = unsafe { &*checkbox.Get() };
    assert_eq!(checkbox.PaddingTop().Pixels(), 0.0);
    assert!(checkbox.ShouldIgnoreOverflowPropertyForInlineBlockBaseline());
    assert_eq!(
        checkbox.InlineBlockBaselineEdge(),
        EInlineBlockBaselineEdge::kBorderBox
    );
    assert_eq!(
        unsafe { &*resolve("styled").Get() }.EffectiveAppearance(),
        AppearanceValue::kNone
    );

    // A rejected native adjustment must reach the caller. Reuse the same
    // instance to retry, with no implicit default on the failed attempt.
    use crate::style_adjuster::appearance::{
        ControlAppearanceContext, ControlAppearanceEngine, IControlAppearanceEngine,
    };
    struct RetryAppearance(Cell<bool>);
    impl IControlAppearanceEngine for RetryAppearance {
        fn AdjustStyle(&self, context: &mut ControlAppearanceContext<'_>) -> Result<(), &'static str> {
            if self.0.replace(false) {
                return Err("control unavailable");
            }
            ControlAppearanceEngine.AdjustStyle(context)
        }
    }
    let selected = engine::StyleResolverEngine::new(
        Box::new(StyleCascadeEngine::default()),
        Box::new(StyleAdjusterEngine::new(Box::new(RetryAppearance(Cell::new(true))))),
    );
    let retry = || inputs("checkbox").Resolve(&selected, &StyleRuleMatchingEngine::default());
    assert!(matches!(
        retry(),
        Err(errors) if errors == [StyleResolutionFailure::Unsupported("control unavailable")]
    ));
    assert_eq!(retry().unwrap().style.EffectiveAppearance(), AppearanceValue::kCheckbox);
}

#[test]
fn translated_html_ua_textfield_decoration_container_uses_retained_shadow_owner() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = MediaValuesCachedData::default();
    let owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><input id=target type=search value=fixture>",
    );
    let document = owner.GetDocument();
    let host = element_with_id(document, "target");
    let container = document
        .TextControlContainerElement(host)
        .expect("search input must retain its text-field decoration container");
    assert_eq!(
        document.ShadowPseudoId(container),
        Some("-webkit-textfield-decoration-container")
    );

    // cpp: html.css input::-webkit-textfield-decoration-container. This
    // is a real UA-shadow implementation element, so the source selector
    // crosses kUAShadow to the input host and applies its retained typed
    // declaration set to the container itself.
    let ua = ua_rule_set(
        "input::-webkit-textfield-decoration-container { \
            display:flex !important; align-items:center; \
            -webkit-user-modify:read-only !important; content:none !important; \
            writing-mode:inherit !important \
        }",
        &media,
    );
    let initial = InitialStyleForDocument(&media, ColorSchemeSettings::default());
    let output = StyleResolver::ResolveStyleForElement(BaseStyleInputs {
        matching: RuleMatchingInputs {
            document,
            element_index: container,
            media: &media,
            html_user_agent_rules: ua,
            svg_user_agent_rules: None,
            mathml_user_agent_rules: None,
            author_rule_sets: Rc::new(Vec::new()),
        },
        parent: Some(initial),
        collaborators: StyleResolverInputs::ordinary(media.em_size),
    })
    .unwrap_or_else(|failures| {
        panic!("retained text-field decoration container must stay translated: {failures:?}")
    });
    let actual = unsafe { &*output.style.Get() };
    assert_eq!(actual.Display(), EDisplay::kFlex);
    assert_eq!(
        actual.AlignItems().GetPosition(),
        layout_style::style::computed_style_constants::ItemPosition::kCenter
    );
    assert_eq!(actual.UserModify(), EUserModify::kReadOnly);
    assert!(unsafe {
        (&*actual
            .GetContentData()
            .expect("content:none must retain computed_style NoneContentData"))
            .IsNone()
    });
}

#[test]
fn translated_mathml_custom_length_properties_reach_computed_style() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = MediaValuesCachedData::default();
    let owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><math>\
         <mspace id=space width=4px height=2em depth=3px></mspace>\
         <mspace id=invalid width=50% height=calc(2px) depth=-1px></mspace>\
         <mpadded id=padded width=6px height=3px depth=4px lspace=5px voffset=-6px></mpadded>\
         <mfrac id=fraction linethickness=25%><mi>x</mi><mi>y</mi></mfrac>\
         <mo id=operator lspace=1px rspace=2% minsize=3px maxsize=4px>+</mo>\
         </math>",
    );
    let initial = InitialStyleForDocument(&media, ColorSchemeSettings::default());
    let empty = rule_set("", &media);
    let resolve = |id: &str| {
        StyleResolver::ResolveStyleForElement(BaseStyleInputs {
            matching: RuleMatchingInputs {
                document: owner.GetDocument(),
                element_index: element_with_id(owner.GetDocument(), id),
                media: &media,
                html_user_agent_rules: empty.clone(),
                svg_user_agent_rules: None,
                mathml_user_agent_rules: Some(empty.clone()),
                author_rule_sets: Rc::new(Vec::new()),
            },
            parent: Some(initial.clone()),
            collaborators: StyleResolverInputs::ordinary(media.em_size),
        })
        .expect("supported MathML custom properties stay on the translated resolver path")
        .style
    };

    let space = resolve("space");
    let space = unsafe { &*space.Get() };
    assert_eq!(space.GetMathBaseline().Pixels(), 32.0);
    assert_eq!(space.Width().Pixels(), 4.0);
    assert_eq!(space.Height().Pixels(), 35.0);

    let invalid = resolve("invalid");
    let invalid = unsafe { &*invalid.Get() };
    assert!(invalid.Width().IsAuto());
    assert!(invalid.Height().IsAuto());

    let padded = resolve("padded");
    let padded = unsafe { &*padded.Get() };
    assert_eq!(padded.Width().Pixels(), 6.0);
    assert_eq!(padded.GetMathBaseline().Pixels(), 3.0);
    assert_eq!(padded.GetMathPaddedDepth().Pixels(), 4.0);
    assert_eq!(padded.GetMathLSpace().Pixels(), 5.0);
    assert_eq!(padded.GetMathPaddedVOffset().Pixels(), -6.0);

    let fraction = resolve("fraction");
    let fraction = unsafe { &*fraction.Get() };
    assert_eq!(fraction.GetMathFractionBarThickness().PercentValue(), 25.0);

    let operator = resolve("operator");
    let operator = unsafe { &*operator.Get() };
    assert_eq!(operator.GetMathLSpace().Pixels(), 1.0);
    assert_eq!(operator.GetMathRSpace().PercentValue(), 2.0);
    assert_eq!(operator.GetMathMinSize().Pixels(), 3.0);
    assert_eq!(operator.GetMathMaxSize().Pixels(), 4.0);
}

#[test]
fn translated_nested_ua_declarations_preserve_button_alignment() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = MediaValuesCachedData::default();
    let owner = html_parser::html_parser::ParseHTML("<!doctype html><button id=target>x</button>");
    let initial = InitialStyleForDocument(&media, ColorSchemeSettings::default());
    for css in [
        "button {text-align:center;color:red}",
        "button {color:red; @supports (display:block) {text-align:center}}",
        "button {color:red; @supports not blink-feature(AppearanceBase) {text-align:center}}",
    ] {
        let output = StyleResolver::ResolveStyleForElement(BaseStyleInputs {
            matching: RuleMatchingInputs {
                document: owner.GetDocument(),
                element_index: element_with_id(owner.GetDocument(), "target"),
                media: &media,
                html_user_agent_rules: ua_rule_set(css, &media),
                svg_user_agent_rules: None,
                mathml_user_agent_rules: None,
                author_rule_sets: Rc::new(Vec::new()),
            },
            parent: Some(initial.clone()),
            collaborators: StyleResolverInputs::ordinary(media.em_size),
        })
        .unwrap();
        assert_eq!(
            unsafe { &*output.style.Get() }.GetTextAlign(),
            style_values::ETextAlign::kCenter,
            "{css}"
        );
    }
}

#[test]
fn translated_svg_presentation_attributes_reach_computed_style_style() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = MediaValuesCachedData::default();
    let owner = html_parser::html_parser::ParseHTML(
        r##"<!doctype html><svg><path id="shape" fill="none" stroke="#123456"
            stroke-width="2" stroke-linecap="round" fill-rule="evenodd"
            transform="translate(3 4)" d="M0 0L10 10"/></svg>"##,
    );
    let initial = InitialStyleForDocument(&media, ColorSchemeSettings::default());
    let empty = rule_set("", &media);
    let allocator = memory_allocator::MemoryAllocator::new("PresentationAttributes");
    let declarations = Rc::new(StyleResolverDeclarationCache::new_in(
        Default::default(), allocator.clone(),
    ));
    let mut collaborators = StyleResolverInputs::ordinary(media.em_size);
    collaborators.declarations = Some(declarations.clone());
    let output = StyleResolver::ResolveStyleForElement(BaseStyleInputs {
        matching: RuleMatchingInputs {
            document: owner.GetDocument(),
            element_index: element_with_id(owner.GetDocument(), "shape"),
            media: &media,
            html_user_agent_rules: empty.clone(),
            svg_user_agent_rules: Some(empty),
            mathml_user_agent_rules: None,
            author_rule_sets: Rc::new(Vec::new()),
        },
        parent: Some(initial),
        collaborators,
    })
    .expect("SVG hints must stay on the translated resolver path");
    let style = unsafe { &*output.style.Get() };
    assert!(
        !style.FillPaint().IsColor(),
        "fill=none must suppress the initial black fill"
    );
    assert!(style.StrokePaint().IsColor());
    assert_eq!(
        style.StrokePaint().GetColor().GetColor().Param0(),
        0x12 as f32
    );
    assert_eq!(style.StrokeWidth().length().Pixels(), 2.0);
    assert_eq!(style.CapStyle(), foundation::LineCap::kRoundCap);
    assert_eq!(style.Transform().size(), 1);
    drop(output);
    assert!(allocator.stats().unwrap().live_bytes > 0);
    drop(declarations);
    assert_eq!(allocator.stats().unwrap().live_bytes, 0);
}

#[test]
fn translated_mathml_presentation_attributes_reach_cascade_and_computed_style() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = MediaValuesCachedData::default();
    let owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><math>\
         <mstyle id=attributes mathsize=20px mathcolor=#123456 \
           mathbackground=#abcdef scriptlevel=3 displaystyle=false dir=rtl></mstyle>\
         <mi id=variant mathvariant=normal>x</mi>\
         <mi id=relative scriptlevel=+2>y</mi>\
         </math>",
    );
    let initial = InitialStyleForDocument(&media, ColorSchemeSettings::default());
    let html_ua = rule_set("", &media);
    let mathml_ua = rule_set(
        "mstyle { font-size:7px; color:red; background-color:black; \
           math-depth:1; math-style:normal; direction:ltr } \
         mi { text-transform:math-auto }",
        &media,
    );
    let resolve = |id: &str| {
        StyleResolver::ResolveStyleForElement(BaseStyleInputs {
            matching: RuleMatchingInputs {
                document: owner.GetDocument(),
                element_index: element_with_id(owner.GetDocument(), id),
                media: &media,
                html_user_agent_rules: html_ua.clone(),
                svg_user_agent_rules: None,
                mathml_user_agent_rules: Some(mathml_ua.clone()),
                author_rule_sets: Rc::new(Vec::new()),
            },
            parent: Some(initial.clone()),
            collaborators: StyleResolverInputs::ordinary(media.em_size),
        })
        .expect("MathML presentation hints stay on the translated resolver path")
        .style
    };

    let attributes = resolve("attributes");
    let attributes = unsafe { &*attributes.Get() };
    assert_eq!(attributes.GetFontDescription().ComputedSize(), 20.0);
    assert_eq!(
        attributes.GetCurrentColor(None),
        foundation::Color::FromRGB(0x12, 0x34, 0x56)
    );
    assert_eq!(
        attributes.BackgroundColor().GetColor(),
        foundation::Color::FromRGB(0xab, 0xcd, 0xef)
    );
    assert_eq!(attributes.MathDepth(), 3);
    assert_eq!(attributes.MathStyle(), style_values::EMathStyle::kCompact);
    assert_eq!(attributes.Direction(), TextDirection::kRtl);

    let variant = resolve("variant");
    let variant = unsafe { &*variant.Get() };
    assert_eq!(variant.TextTransform(), style_values::ETextTransform::kNone);

    let relative = resolve("relative");
    let relative = unsafe { &*relative.Get() };
    assert_eq!(relative.MathDepth(), 2);
}

fn variable_data(text: &str) -> Rc<CSSVariableData> {
    let property = ParseCustomProperty(
        "--fixture",
        &foundation::String::from(text),
        false,
        CSSParserMode::kHTMLStandardMode,
    )
    .expect("fixture custom property must parse");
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
fn translated_initial_style_keeps_device_scale_out_of_layout_zoom() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = MediaValuesCachedData {
        device_pixel_ratio: 2.0,
        em_size: 19.0,
        forced_colors: ForcedColors::kActive,
        ..Default::default()
    };
    let style = InitialStyleForDocument(&media, ColorSchemeSettings::default());
    let style = unsafe { &*style.Get() };
    assert_eq!(style.Zoom(), 1.0);
    assert_eq!(style.EffectiveZoom(), 1.0);
    assert!(style.InForcedColorsMode());
    assert_eq!(style.GetFontDescription().SpecifiedSize(), 19.0);
    assert_eq!(style.GetFontDescription().ComputedSize(), 19.0);
    assert_eq!(
        style.GetFontDescription().Family().FamilyName().Utf8(),
        "serif"
    );
    assert!(style.GetFontDescription().Family().FamilyIsGeneric());
}

#[test]
fn translated_state_records_author_flags() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = MediaValuesCachedData::default();
    let owner = html_parser::html_parser::ParseHTML("<!doctype html><div id=target></div>");
    let target = element_with_id(owner.GetDocument(), "target");
    let engines = engine::StyleResolverEngine::default();
    let matcher = StyleRuleMatchingEngine::default();
    let resolver = engines.ForElement(
        &matcher,
        matching_inputs(owner.GetDocument(), target, &media, rule_set("", &media), Vec::new()),
        StyleResolverInputs::ordinary(media.em_size),
    );
    let request = resolver.NewStyleRequest();
    let mut state = resolver.NewStyleResolverState(target, &request);

    resolver.SetComputedStyleFlagsFromAuthorFlags(
        &mut state,
        CSSProperty::kBackground
            | CSSProperty::kBorder
            | CSSProperty::kBorderRadius
            | CSSProperty::kHighlightColors,
    );
    assert!(state.builder.HasAuthorBackground());
    assert!(state.builder.HasAuthorBorder());
    assert!(state.builder.HasAuthorBorderRadius());
    assert!(state.builder.HasAuthorHighlightColors());
    assert!(resolver.take_failures().is_empty());
}

#[test]
fn translated_matched_properties_cache_hits_and_rejects_stateful_results() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = MediaValuesCachedData::default();
    let owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><main><div id=first class=hit></div><div id=second class=hit></div></main>",
    );
    let first = element_with_id(owner.GetDocument(), "first");
    let second = element_with_id(owner.GetDocument(), "second");
    let parent = InitialStyleForDocument(&media, ColorSchemeSettings::default());
    let author = rule_set(".hit { width:37px; color:rgb(1 2 3) }", &media);
    let cache = SharedMatchedPropertiesCache::default();
    // The cache entry precedes adjustment. Even a hit must observe the
    // second element's identity and run the two passes in order.
    struct AdjustByElement(dom::Element);
    impl IStyleAdjusterEngine for AdjustByElement {
        fn AdjustComputedStyle(
            &self,
            context: &mut StyleAdjustmentContext<'_>,
        ) -> Result<(), &'static str> {
            assert_eq!(context.builder.Opacity(), 1.0);
            let opacity = if context.GetElement() == Some(self.0) { 0.25 } else { 0.5 };
            context.builder.SetOpacity(opacity);
            Ok(())
        }

        fn RunUncacheableStyleAdjustment(
            &self,
            context: &mut UncacheableStyleContext<'_>,
        ) -> Result<(), &'static str> {
            let opacity = context.builder.Opacity();
            context.builder.SetOpacity(opacity + 0.125);
            Ok(())
        }
    }
    let selected = engine::StyleResolverEngine::new(
        Box::new(StyleCascadeEngine::default()),
        Box::new(AdjustByElement(owner.GetDocument().ElementHandle(first).unwrap())),
    );
    let resolve = |target, animations: Option<&ActiveInterpolationsMap>| {
        let mut collaborators = StyleResolverInputs::ordinary(media.em_size);
        collaborators.matched_properties_cache = Some(cache.clone());
        collaborators.animations = animations;
        BaseStyleInputs {
            matching: RuleMatchingInputs {
                document: owner.GetDocument(),
                element_index: target,
                media: &media,
                html_user_agent_rules: rule_set("", &media),
                svg_user_agent_rules: None,
                mathml_user_agent_rules: None,
                author_rule_sets: Rc::new(vec![author.clone()]),
            },
            parent: Some(parent.clone()),
            collaborators,
        }
        .Resolve(&selected, &StyleRuleMatchingEngine::default())
        .unwrap_or_else(|failures| panic!("unexpected cache failure: {failures:?}"))
    };

    let first_output = resolve(first, None);
    assert_eq!(first_output.metrics.matched_property_cache_adds, 1);
    assert_eq!(first_output.metrics.matched_property_cache_hits, 0);
    let second_output = resolve(second, None);
    assert_eq!(second_output.metrics.matched_property_cache_hits, 1);
    assert_eq!(second_output.style.Width(), first_output.style.Width());
    assert_eq!(first_output.style.Opacity(), 0.375);
    assert_eq!(second_output.style.Opacity(), 0.625);

    // The same computed style parent can carry a different typed variable owner.
    // Cache hits must restore computed output, and a variable mutation
    // must miss without relying on computed style pointer identity or hash alone.
    let variable_author = rule_set(
        ".hit { width:var(--width); --derived:var(--width) }",
        &media,
    );
    let mut variables = CustomProperties::default();
    variables.SetData("--width".into(), crate::custom_properties::ComputedVariableValue::Data(variable_data("37px")));
    let resolve_variables = |target, variables: &CustomProperties| {
        let mut collaborators = StyleResolverInputs::ordinary(media.em_size);
        collaborators.matched_properties_cache = Some(cache.clone());
        collaborators.parent_custom_properties = Some(variables);
        StyleResolver::ResolveStyleForElement(BaseStyleInputs {
            matching: RuleMatchingInputs {
                document: owner.GetDocument(),
                element_index: target,
                media: &media,
                html_user_agent_rules: rule_set("", &media),
                svg_user_agent_rules: None,
                mathml_user_agent_rules: None,
                author_rule_sets: Rc::new(vec![variable_author.clone()]),
            },
            parent: Some(parent.clone()),
            collaborators,
        })
        .expect("variables retain the typed resolver and MPC")
    };
    let first_variable = resolve_variables(first, &variables);
    assert_eq!(first_variable.metrics.matched_property_cache_adds, 1);
    let second_variable = resolve_variables(second, &variables);
    assert_eq!(second_variable.metrics.matched_property_cache_hits, 1);
    assert_eq!(
        unsafe { &*second_variable.style.Get() }.Width().Pixels(),
        37.0
    );
    assert_eq!(
        second_variable
            .custom_properties
            .Get("--derived")
            .unwrap()
            .Serialize()
            .Utf8(),
        "37px"
    );
    let old_hash = variables.CacheHash();
    variables.SetData("--width".into(), crate::custom_properties::ComputedVariableValue::Data(variable_data("41px")));
    assert_ne!(variables.CacheHash(), old_hash);
    let changed_variable = resolve_variables(second, &variables);
    assert_eq!(changed_variable.metrics.matched_property_cache_hits, 0);
    assert_eq!(
        unsafe { &*changed_variable.style.Get() }.Width().Pixels(),
        41.0
    );
    assert_eq!(
        changed_variable
            .custom_properties
            .Get("--derived")
            .unwrap()
            .Serialize()
            .Utf8(),
        "41px"
    );

    let animations = ActiveInterpolationsMap::default();
    let animated = resolve(second, Some(&animations));
    assert_eq!(animated.metrics.matched_property_cache_hits, 0);
    assert_eq!(animated.metrics.matched_property_cache_adds, 0);

    let mut collaborators = StyleResolverInputs::ordinary(media.em_size);
    collaborators.matched_properties_cache = Some(cache.clone());
    let engines = engine::StyleResolverEngine::default();
    let matcher = StyleRuleMatchingEngine::default();
    let resolver = engines.ForElement(
        &matcher,
        matching_inputs(owner.GetDocument(), first, &media, rule_set("", &media), vec![author]),
        collaborators,
    );
    let request = resolver.NewStyleRequest();
    let mut state = resolver.NewStyleResolverState(first, &request);
    state.parent = Some(Rc::new(parent.clone()));
    state.layout_parent = state.parent.clone();
    *resolver.cascade_custom_output.borrow_mut() = Some(Rc::new(CustomProperties::default()));
    // cpp: StyleResolverState::SetHasTreeScopedReference.
    state.has_tree_scoped_reference = true;
    assert!(!resolver.MatchedPropertiesIsCacheable(&state));
}

#[test]
fn overridable_list_counter_styles_stay_out_of_the_matched_properties_cache() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = MediaValuesCachedData::default();
    let owner = html_parser::html_parser::ParseHTML("<!doctype html><li id=target>Item</li>");
    let target = element_with_id(owner.GetDocument(), "target");
    let parent = InitialStyleForDocument(&media, ColorSchemeSettings::default());
    for (name, additions) in [("decimal", 1), ("circle", 1), ("upper-roman", 0), ("hiragana", 0)] {
        let mut collaborators = StyleResolverInputs::ordinary(media.em_size);
        collaborators.matched_properties_cache = Some(SharedMatchedPropertiesCache::default());
        let author = rule_set(&format!("#target {{ list-style-type:{name} }}"), &media);
        let output = StyleResolver::ResolveStyleForElement(BaseStyleInputs {
            matching: matching_inputs(
                owner.GetDocument(),
                target,
                &media,
                rule_set("", &media),
                vec![author],
            ),
            parent: Some(parent.clone()),
            collaborators,
        })
        .expect("the predefined list style must reach computed style");
        let style = unsafe { &*output.style.Get() };
        let kind = unsafe { style.ListStyleType().Get().as_ref() }.unwrap();
        assert_eq!(kind.GetCounterStyleName().Utf8(), name);
        assert_eq!(output.metrics.matched_property_cache_adds, additions, "{name}");
    }
}

#[test]
fn list_marker_uses_the_active_counter_style_and_retains_its_affixes_on_fallback() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = MediaValuesCachedData::default();
    let owner = html_parser::html_parser::ParseHTML("<!doctype html><li id=target>Item</li>");
    let target = element_with_id(owner.GetDocument(), "target");
    let author = rule_set(r#"
        @layer early, late;
        @layer late {
            @counter-style Steps {
                system: numeric; symbols: "O" "II"; negative: "(" ")";
                range: -3 3; pad: 4 "_"; prefix: "["; suffix: "] ";
            }
        }
        @layer early { @counter-style Steps { system: cyclic; symbols: "early" } }
        @counter-style Steps { system: alphabetic; symbols: "invalid" }
        @counter-style steps { system: cyclic; symbols: "lowercase" }
        #target { list-style-type: Steps }
    "#, &media);
    let output = StyleResolver::ResolveStyleForElement(BaseStyleInputs {
        matching: matching_inputs(owner.GetDocument(), target, &media, rule_set("", &media), vec![author]),
        parent: Some(InitialStyleForDocument(&media, ColorSchemeSettings::default())),
        collaborators: StyleResolverInputs::ordinary(media.em_size),
    }).unwrap();
    let style = unsafe { &*output.style.Get() };
    let kind = unsafe { style.ListStyleType().Get().as_ref() }.unwrap();
    let counter = unsafe { kind.CounterStyleReference().as_ref() }.unwrap();
    assert_eq!(counter.GenerateRepresentationWithPrefixAndSuffix(2, icu_break::count_graphemes), "[_IIO] ");
    assert_eq!(counter.GenerateRepresentation(-1, icu_break::count_graphemes), "(II)");
    assert_eq!(counter.GenerateRepresentationWithPrefixAndSuffix(4, icu_break::count_graphemes), "[4] ");
}

#[test]
fn list_marker_counter_references_survive_collection_and_stop_at_cycles() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = MediaValuesCachedData::default();
    let owner = html_parser::html_parser::ParseHTML("<!doctype html><li id=target>Item</li>");
    let target = element_with_id(owner.GetDocument(), "target");
    let author = rule_set(r#"
        @counter-style Label { system: extends Start; suffix: "] " }
        @counter-style Start { system: extends Loop; prefix: "["; range: 1 1; fallback: Pair }
        @counter-style Loop { system: extends Start; pad: 5 "X" }
        @counter-style Pair { system: fixed 2; symbols: "II"; fallback: Three }
        @counter-style Three { system: fixed 3; symbols: "III"; fallback: Pair }
        #target { list-style-type: Label }
    "#, &media);
    let output = StyleResolver::ResolveStyleForElement(BaseStyleInputs {
        matching: matching_inputs(owner.GetDocument(), target, &media, rule_set("", &media), vec![author]),
        parent: Some(InitialStyleForDocument(&media, ColorSchemeSettings::default())),
        collaborators: StyleResolverInputs::ordinary(media.em_size),
    }).unwrap();
    drop(_heap);
    foundation::CollectLayoutHeapForTesting();
    let style = unsafe { &*output.style.Get() };
    let kind = unsafe { style.ListStyleType().Get().as_ref() }.unwrap();
    let counter = unsafe { kind.CounterStyleReference().as_ref() }.unwrap();
    for (ordinal, marker) in [(1, "[1] "), (2, "[II] "), (3, "[III] "), (4, "[4] ")] {
        assert_eq!(counter.GenerateRepresentationWithPrefixAndSuffix(ordinal, icu_break::count_graphemes), marker);
    }
}

#[test]
fn translated_match_all_rules_applies_ordinary_author_rules() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = MediaValuesCachedData {
        viewport_width: 800.0,
        viewport_height: 600.0,
        ..Default::default()
    };
    let css = "#target.hit { display:block; position:absolute; width:25px; opacity:.5 } \
               #target.miss { width:99px }";
    let owner = html_parser::html_parser::ParseHTML("<!doctype html><div id=target class=hit></div>");
    let target = element_with_id(owner.GetDocument(), "target");
    let expected_values = (
        EDisplay::kBlock,
        EPosition::kAbsolute,
        25.0,
        0.5,
    );

    let matched = StyleResolver::MatchAllRulesForElement(RuleMatchingInputs {
        document: owner.GetDocument(),
        element_index: target,
        media: &media,
        html_user_agent_rules: rule_set("", &media),
        svg_user_agent_rules: None,
        mathml_user_agent_rules: None,
        author_rule_sets: Rc::new(vec![rule_set(css, &media)]),
    })
    .expect("ordinary document matching must not use a compatibility failure");
    assert_eq!(matched.GetMatchedProperties().len(), 1);

    let base = InitialStyleForDocument(&media, ColorSchemeSettings::default());
    let actual = ApplyMatchResult(StyleCascadeInputs {
        document: None,
        media: media.clone(),
        base,
        parent: None,
        root_style: None,
        match_result: matched,
        root_font_size: 16.0,
        color_scheme_settings: ColorSchemeSettings::default(),
        system_colors: SystemColorContext::default(),
        text_link_text_color: None,
        link_color: None,
        visited_link_color: None,
        active_link_color: None,
        is_document_element: false,
        pseudo_id: layout_style::style::computed_style_constants::PseudoId::kPseudoIdNone,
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
    })
    .expect("ordinary declarations must apply through translated StyleCascade");
    let actual = unsafe { &*actual.Get() };
    assert_eq!(actual.Display(), expected_values.0);
    assert_eq!(actual.GetPosition(), expected_values.1);
    assert_eq!(actual.Width().Pixels(), expected_values.2);
    assert_eq!(actual.Opacity(), expected_values.3);
}

#[test]
fn translated_match_all_rules_retains_parser_owned_inline_style() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = MediaValuesCachedData::default();
    let mut owner =
        html_parser::html_parser::ParseHTML("<!doctype html><div id=target style='width:17px'></div>");
    let target = element_with_id(owner.GetDocument(), "target");
    let result = StyleResolver::MatchAllRulesForElement(RuleMatchingInputs {
        document: owner.GetDocument(),
        element_index: target,
        media: &media,
        html_user_agent_rules: rule_set("", &media),
        svg_user_agent_rules: None,
        mathml_user_agent_rules: None,
        author_rule_sets: Rc::new(Vec::new()),
    })
    .expect("translated MatchAllRules must own inline declarations");
    assert_eq!(result.GetMatchedProperties().len(), 1);
    assert!(result.GetMatchedProperties()[0].data_.is_inline_style());
    let properties = result.GetMatchedProperties()[0]
        .properties
        .AsAny()
        .downcast_ref::<CSSPropertyValueSetRuleHandle>()
        .expect("inline declaration retains translated property-set owner");
    let properties = match properties {
        CSSPropertyValueSetRuleHandle::Immutable(properties) => properties.Properties(),
        CSSPropertyValueSetRuleHandle::Mutable(properties) => {
            panic!("inline parser unexpectedly returned mutable set: {properties:p}")
        }
    };
    assert_eq!(properties.len(), 1);
    assert_eq!(properties[0].PropertyID(), CSSPropertyID::kWidth);

    // Each element resolution binds a fresh StyleResolver. The document's
    // declaration owner must retain declaration identity across those
    // requests, without reusing it after an attribute, parser-mode or
    // document change.
    let declarations = Rc::new(StyleResolverDeclarationCache::default());
    let inline = |document: &Document| {
        let mut collaborators = StyleResolverInputs::ordinary(media.em_size);
        collaborators.declarations = Some(declarations.clone());
        let engines = engine::StyleResolverEngine::default();
        let matcher = StyleRuleMatchingEngine::default();
        let resolver = engines.ForElement(
            &matcher,
            matching_inputs(document, target, &media, rule_set("", &media), Vec::new()),
            collaborators,
        );
        resolver
            .InlineStyle(target)
            .expect("inline declaration must exist")
    };
    let first = inline(owner.GetDocument());
    assert!(Rc::ptr_eq(&first, &inline(owner.GetDocument())));
    let mut attribute = owner
        .GetDocument()
        .Node(target)
        .FindAttribute("style")
        .unwrap()
        .clone();
    attribute.value = "width:23px".into();
    owner.GetDocumentMut().SetAttribute(target, attribute);
    let changed = inline(owner.GetDocument());
    assert!(!Rc::ptr_eq(&first, &changed));
    assert!(Rc::ptr_eq(&changed, &inline(owner.GetDocument())));
    // A CSSOM write transfers its parsed property-set owner in the same
    // mutation as the attribute, before any reentrant style request.
    let current = owner.GetDocument().Node(target).InlineStyle();
    let edited = match style_sheets::style_sheet_projection::SetInlineCSSDeclaration(
        &current, "width", "24px", "", true,
    ).unwrap() {
        style_sheets::style_sheet_projection::CSSInlineDeclarationMutation::Changed(value)
        | style_sheets::style_sheet_projection::CSSInlineDeclarationMutation::ChangedIndependent(value) => value,
        _ => panic!("the inline width must change"),
    };
    let parsed = edited
        .ParsedBacking::<style_sheets::style_sheet_projection::ParsedInlineStyle>()
        .unwrap();
    let mut mutation = dom::dom_mutation::DOMMutation {
        mutation_type: dom::dom_mutation::DOMMutationType::kSetAttribute,
        target_node_id: owner.GetDocument().Node(target).Id(),
        name: "style".into(),
        value: edited.SourceText().into(),
        inline_style: Some(edited),
        ..Default::default()
    };
    owner.ApplyMutation(&mutation).unwrap();
    assert!(
        Rc::ptr_eq(&parsed.Declarations(), &inline(owner.GetDocument())),
        "the resolver must use the exact CSSOM property-set owner"
    );
    mutation.value = "width:23px".into();
    mutation.inline_style = None;
    owner.ApplyMutation(&mutation).unwrap();
    let changed = inline(owner.GetDocument());
    let quirks =
        declarations.Resolve(owner.GetDocument(), target, CSSParserMode::kHTMLQuirksMode);
    assert!(!Rc::ptr_eq(&changed, &quirks));
    owner
        .GetDocumentMut()
        .RemoveAttributeDefault(target, "style");
    assert_eq!(
        owner.GetDocument().Node(target).InlineStyle().SourceText(),
        ""
    );
    assert!(!Rc::ptr_eq(
        &changed,
        &declarations.Resolve(
            owner.GetDocument(),
            target,
            CSSParserMode::kHTMLStandardMode,
        )
    ));
    let other = html_parser::html_parser::ParseHTML("<!doctype html><div style='width:23px'></div>");
    let replacement = declarations.Resolve(
        other.GetDocument(),
        target,
        CSSParserMode::kHTMLStandardMode,
    );
    assert!(!Rc::ptr_eq(&changed, &replacement));
}

#[test]
fn translated_match_all_rules_uses_document_old_style_for_starting_style() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = MediaValuesCachedData::default();
    let mut owner =
        html_parser::html_parser::ParseHTML("<!doctype html><div id=target class=hit></div>");
    let target = element_with_id(owner.GetDocument(), "target");
    let css = "@starting-style{.hit{font-size:31px}}.hit{width:7px}";

    let initial = StyleResolver::MatchAllRulesForElement(RuleMatchingInputs {
        document: owner.GetDocument(),
        element_index: target,
        media: &media,
        html_user_agent_rules: rule_set("", &media),
        svg_user_agent_rules: None,
        mathml_user_agent_rules: None,
        author_rule_sets: Rc::new(vec![rule_set(css, &media)]),
    })
    .expect("initial resolver pass must own @starting-style");
    assert_eq!(initial.GetMatchedProperties().len(), 2);
    assert!(initial.HasFlag(MatchFlag::kAffectedByStartingStyle));

    owner
        .GetDocumentMut()
        .SetResolvedStyle(target, Default::default());
    let subsequent = StyleResolver::MatchAllRulesForElement(RuleMatchingInputs {
        document: owner.GetDocument(),
        element_index: target,
        media: &media,
        html_user_agent_rules: rule_set("", &media),
        svg_user_agent_rules: None,
        mathml_user_agent_rules: None,
        author_rule_sets: Rc::new(vec![rule_set(css, &media)]),
    })
    .expect("subsequent resolver pass must reject @starting-style");
    assert_eq!(subsequent.GetMatchedProperties().len(), 1);
    assert!(
        !subsequent.HasFlag(MatchFlag::kAffectedByStartingStyle)
    );
}

#[test]
fn translated_apply_base_style_no_cache_applies_author_and_inline_declarations() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = MediaValuesCachedData {
        viewport_width: 800.0,
        viewport_height: 600.0,
        ..Default::default()
    };
    let css = "#target.hit { display:block; position:absolute; width:25px; opacity:.5 }";
    let owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><div id=target class=hit style='width:33px'></div>",
    );
    let target = element_with_id(owner.GetDocument(), "target");
    // The inline declaration wins over the author rule's width.
    let expected_values = (EDisplay::kBlock, EPosition::kAbsolute, 33.0, 0.5);
    let parent = Some(InitialStyleForDocument(&media, ColorSchemeSettings::default()));
    let actual = StyleResolver::ResolveStyleForElement(BaseStyleInputs {
        matching: RuleMatchingInputs {
            document: owner.GetDocument(),
            element_index: target,
            media: &media,
            html_user_agent_rules: rule_set("", &media),
            svg_user_agent_rules: None,
            mathml_user_agent_rules: None,
            author_rule_sets: Rc::new(vec![rule_set(css, &media)]),
        },
        parent,
        collaborators: StyleResolverInputs::ordinary(media.em_size),
    })
    .unwrap_or_else(|failures| panic!("unexpected base-style failures: {failures:?}"));
    let actual = StyleRef(actual.as_ref());
    assert_eq!(actual.Display(), expected_values.0);
    assert_eq!(actual.GetPosition(), expected_values.1);
    assert_eq!(actual.Width().Pixels(), expected_values.2);
    assert_eq!(actual.Opacity(), expected_values.3);
}

#[test]
fn translated_apply_base_style_routes_supported_pseudo_requests_through_collector() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = MediaValuesCachedData {
        viewport_width: 800.0,
        viewport_height: 600.0,
        em_size: 16.0,
        ..Default::default()
    };
    let css = ".host { font-size:99px } \
               .host::before { font-size:21px } \
               .host::after { font-size:22px } \
               .host::first-letter { font-size:23px }";

    for (pseudo_id, expected_size) in [
        (PseudoId::kPseudoIdBefore, 21.0),
        (PseudoId::kPseudoIdAfter, 22.0),
        (PseudoId::kPseudoIdFirstLetter, 23.0),
    ] {
        let owner = html_parser::html_parser::ParseHTML(
            "<!doctype html><div id=target class=host>fixture</div>",
        );
        let target = element_with_id(owner.GetDocument(), "target");
        let originating = InitialStyleForDocument(&media, ColorSchemeSettings::default());
        let mut collaborators = StyleResolverInputs::ordinary(media.em_size);
        collaborators.root_style = Some(originating.clone());
        collaborators.pseudo_id = pseudo_id;
        collaborators.originating_style = Some(originating.clone());
        let actual = StyleResolver::ResolveStyleForElement(BaseStyleInputs {
            matching: RuleMatchingInputs {
                document: owner.GetDocument(),
                element_index: target,
                media: &media,
                html_user_agent_rules: rule_set("", &media),
                svg_user_agent_rules: None,
                mathml_user_agent_rules: None,
                author_rule_sets: Rc::new(vec![rule_set(css, &media)]),
            },
            parent: Some(originating.clone()),
            collaborators,
        })
        .unwrap_or_else(|failures| {
            panic!("unexpected {pseudo_id:?} base-style failures: {failures:?}")
        });
        let actual = StyleRef(actual.as_ref());
        assert_eq!(actual.StyleType(), pseudo_id);
        assert_eq!(actual.GetFontDescription().ComputedSize(), expected_size);
    }
}

#[test]
fn translated_pseudo_starting_style_uses_the_pseudo_old_style_owner() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = MediaValuesCachedData {
        em_size: 16.0,
        ..Default::default()
    };
    let css = "@starting-style{.host::first-letter{font-size:31px}}\
               .host::first-letter{opacity:.5}";
    let mut owner =
        html_parser::html_parser::ParseHTML("<!doctype html><div id=target class=host>fixture</div>");
    let target = element_with_id(owner.GetDocument(), "target");
    // The originating element already has an old style, but its newly
    // generated ::first-letter does not. Chromium keys the starting-style
    // gate to the request's old style, so the starting declaration applies.
    owner
        .GetDocumentMut()
        .SetResolvedStyle(target, Default::default());
    let originating = InitialStyleForDocument(&media, ColorSchemeSettings::default());
    let resolve = |document: &Document| {
        let mut collaborators = StyleResolverInputs::ordinary(media.em_size);
        collaborators.pseudo_id = PseudoId::kPseudoIdFirstLetter;
        collaborators.originating_style = Some(originating.clone());
        StyleResolver::ResolveStyleForElement(BaseStyleInputs {
            matching: RuleMatchingInputs {
                document,
                element_index: target,
                media: &media,
                html_user_agent_rules: rule_set("", &media),
                svg_user_agent_rules: None,
                mathml_user_agent_rules: None,
                author_rule_sets: Rc::new(vec![rule_set(css, &media)]),
            },
            parent: Some(originating.clone()),
            collaborators,
        })
        .unwrap_or_else(|failures| panic!("unexpected pseudo failures: {failures:?}"))
    };
    let initial = resolve(owner.GetDocument());
    let initial = StyleRef(initial.as_ref());
    assert_eq!(initial.GetFontDescription().ComputedSize(), 31.0);
    assert_eq!(initial.Opacity(), 0.5);

    let mut old = dom::persistent_document::ResolvedNodeStyle::default();
    old.first_letter = Some(Default::default());
    owner.GetDocumentMut().SetResolvedStyle(target, old);
    let subsequent = resolve(owner.GetDocument());
    let subsequent = StyleRef(subsequent.as_ref());
    assert_eq!(subsequent.GetFontDescription().ComputedSize(), 16.0);
    assert_eq!(subsequent.Opacity(), 0.5);
}

#[test]
fn translated_apply_base_style_matches_retained_ua_shadow_placeholder() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = MediaValuesCachedData::default();
    let owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><input id=target class=host placeholder=fixture>",
    );
    let target = element_with_id(owner.GetDocument(), "target");
    let originating = InitialStyleForDocument(&media, ColorSchemeSettings::default());
    let mut collaborators = StyleResolverInputs::ordinary(media.em_size);
    collaborators.pseudo_id = PseudoId::kPseudoIdPlaceholder;
    collaborators.originating_style = Some(originating.clone());
    let actual = StyleResolver::ResolveStyleForElement(BaseStyleInputs {
        matching: RuleMatchingInputs {
            document: owner.GetDocument(),
            element_index: target,
            media: &media,
            html_user_agent_rules: rule_set("", &media),
            svg_user_agent_rules: None,
            mathml_user_agent_rules: None,
            author_rule_sets: Rc::new(vec![rule_set(
                ".other::placeholder{font-size:44px}\
                 .host::first-letter{font-size:43px}\
                 .host::placeholder{font-size:30px;font-style:italic}",
                &media,
            )]),
        },
        parent: Some(originating.clone()),
        collaborators,
    })
    .unwrap_or_else(|failures| panic!("unexpected placeholder failures: {failures:?}"));
    let actual = StyleRef(actual.as_ref());
    assert_eq!(actual.StyleType(), PseudoId::kPseudoIdPlaceholder);
    assert_eq!(actual.GetFontDescription().ComputedSize(), 30.0);
    assert_eq!(
        actual.GetFontDescription().Style(),
        FontSelectionValue::from_int(14)
    );
}

#[test]
fn retained_ua_shadow_names_and_media_host_reach_source_callbacks() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = MediaValuesCachedData::default();
    let owner =
        html_parser::html_parser::ParseHTML("<!doctype html><input id=target placeholder=fixture>");
    let target = element_with_id(owner.GetDocument(), "target");
    let placeholder = owner
        .GetDocument()
        .UAShadowPseudoElement(target, "-webkit-input-placeholder")
        .expect("placeholder must retain its UA-shadow implementation element");
    let engines = engine::StyleResolverEngine::default();
    let matcher = StyleRuleMatchingEngine::default();
    let resolver = engines.ForElement(
        &matcher,
        matching_inputs(owner.GetDocument(), placeholder, &media, rule_set("", &media), Vec::new()),
        StyleResolverInputs::ordinary(media.em_size),
    );
    assert_eq!(
        match_rules::PseudoIdForShadowElementName(resolver.ShadowPseudoId(placeholder)),
        PseudoId::kPseudoIdPlaceholder
    );
    for (name, expected) in [
        (
            "-webkit-file-upload-button",
            PseudoId::kPseudoIdFileSelectorButton,
        ),
        ("details-content", PseudoId::kPseudoIdDetailsContent),
        ("permission-icon", PseudoId::kPseudoIdPermissionIcon),
        ("picker(select)", PseudoId::kPseudoIdPickerSelect),
        ("select-listbox", PseudoId::kPseudoIdSelectListbox),
    ] {
        assert_eq!(match_rules::PseudoIdForShadowElementName(name), expected);
    }
    assert_eq!(
        match_rules::PseudoIdForShadowElementName("-webkit-media-controls-play-button"),
        PseudoId::kPseudoIdNone
    );

    let mut media_owner =
        html_parser::html_parser::ParseHTML("<!doctype html><video id=media></video>");
    let media_host = element_with_id(media_owner.GetDocument(), "media");
    let control = {
        let document = media_owner.GetDocumentMut();
        let root = document.AttachShadowRoot(media_host, DOMShadowRootMode::kUserAgent);
        let control = document.CreateElementDefault(DOMNamespace::kHTML, "div".into());
        document.AppendChild(root, control);
        control
    };
    assert!(media_owner.GetDocument().IsMediaElement(media_host));
    for forced_colors in [ForcedColors::kNone, ForcedColors::kActive] {
        let media = MediaValuesCachedData {
            forced_colors,
            ..media.clone()
        };
        StyleResolver::MatchAllRulesForElement(RuleMatchingInputs {
            document: media_owner.GetDocument(),
            element_index: control,
            media: &media,
            html_user_agent_rules: rule_set("", &media),
            svg_user_agent_rules: None,
            mathml_user_agent_rules: None,
            author_rule_sets: Rc::new(Vec::new()),
        })
        .unwrap_or_else(|failures| {
            panic!("media UA-shadow rule-set selection fell back: {failures:?}")
        });
    }
}

#[test]
fn non_html_base_style_accepts_absent_optional_ua_resources() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = MediaValuesCachedData::default();
    let owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><svg id=svg></svg><math id=math><mi>x</mi></math>",
    );
    let parent = InitialStyleForDocument(&media, ColorSchemeSettings::default());
    for id in ["svg", "math"] {
        let target = element_with_id(owner.GetDocument(), id);
        let result = StyleResolver::ResolveStyleForElement(BaseStyleInputs {
            matching: RuleMatchingInputs {
                document: owner.GetDocument(),
                element_index: target,
                media: &media,
                html_user_agent_rules: rule_set("", &media),
                svg_user_agent_rules: None,
                mathml_user_agent_rules: None,
                author_rule_sets: Rc::new(Vec::new()),
            },
            parent: Some(parent.clone()),
            collaborators: StyleResolverInputs::ordinary(media.em_size),
        });
        result.unwrap_or_else(|failures| {
            panic!("absent optional {id} UA resources rejected typed cascade: {failures:?}")
        });
    }
}

#[test]
fn translated_apply_base_style_reuses_custom_env_and_attr_collaborators() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = MediaValuesCachedData {
        viewport_width: 800.0,
        viewport_height: 600.0,
        em_size: 16.0,
        ..Default::default()
    };
    let css = "#target { --fixture-width:37px; width:var(--fixture-width); \
               height:env(fixture-size); min-width:attr(data-size px) }";
    let owner =
        html_parser::html_parser::ParseHTML("<!doctype html><div id=target data-size=43></div>");
    let target = element_with_id(owner.GetDocument(), "target");
    let environment = TestEnvironment(variable_data("41px"));
    let attribute_source =
        crate::attribute_source::PersistentAttributeSource::new(
            owner.GetDocument(),
            target,
            true,
        );
    let attribute_state = AttributeResolutionState::new();
    let attributes = AttributeResolver::new(&attribute_source, &attribute_state, false);
    let parent = InitialStyleForDocument(&media, ColorSchemeSettings::default());
    let mut collaborators = StyleResolverInputs::ordinary(media.em_size);
    collaborators.root_style = Some(parent.clone());
    collaborators.substitution_context = SubstitutionContext {
        environment: Some(&environment),
        attributes: Some(&attributes),
    };

    let output = StyleResolver::ResolveStyleForElement(BaseStyleInputs {
        matching: RuleMatchingInputs {
            document: owner.GetDocument(),
            element_index: target,
            media: &media,
            html_user_agent_rules: rule_set("", &media),
            svg_user_agent_rules: None,
            mathml_user_agent_rules: None,
            author_rule_sets: Rc::new(vec![rule_set(css, &media)]),
        },
        parent: Some(parent),
        collaborators,
    })
    .unwrap_or_else(|failures| panic!("unexpected collaborator failure: {failures:?}"));
    assert_eq!(
        output
            .custom_properties
            .Get("--fixture-width")
            .expect("base style must return the custom map from its own cascade")
            .Serialize()
            .Utf8(),
        "37px"
    );
    let actual = StyleRef(output.as_ref());
    assert_eq!(actual.Width().Pixels(), 37.0);
    assert_eq!(actual.Height().Pixels(), 41.0);
    assert_eq!(actual.MinWidth().Pixels(), 43.0);
    assert!(actual.HasVariableReference());
    assert!(actual.HasEnv());
    assert!(actual.HasAttrFunction());
}

#[test]
fn translated_apply_base_style_reuses_animation_interpolation_owner() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = MediaValuesCachedData {
        viewport_width: 800.0,
        viewport_height: 600.0,
        em_size: 16.0,
        ..Default::default()
    };
    let css = "#target { width:10px; opacity:.2!important }";
    let mut owner = html_parser::html_parser::ParseHTML("<!doctype html><div id=target></div>");
    let target = element_with_id(owner.GetDocument(), "target");
    let target_id = owner.GetDocument().Node(target).Id();
    owner.GetDocumentMut().SetAnimationStyle(
        target_id,
        1,
        style_sheets::style_sheet_projection::ParseCSSDeclarationList("width:40px;opacity:.4"),
    );
    owner.GetDocumentMut().SetAnimationStyle(
        target_id,
        2,
        style_sheets::style_sheet_projection::ParseCSSDeclarationList("width:80px;opacity:.8"),
    );
    let animations = ParseAnimationInterpolations(
        owner.GetDocument().AnimationStyles(target_id),
        CSSParserMode::kHTMLStandardMode,
    )
    .expect("fixture animation samples must retain typed values");
    let parent = InitialStyleForDocument(&media, ColorSchemeSettings::default());
    let mut collaborators = StyleResolverInputs::ordinary(media.em_size);
    collaborators.root_style = Some(parent.clone());
    collaborators.animations = Some(&animations);

    let actual = StyleResolver::ResolveStyleForElement(BaseStyleInputs {
        matching: RuleMatchingInputs {
            document: owner.GetDocument(),
            element_index: target,
            media: &media,
            html_user_agent_rules: rule_set("", &media),
            svg_user_agent_rules: None,
            mathml_user_agent_rules: None,
            author_rule_sets: Rc::new(vec![rule_set(css, &media)]),
        },
        parent: Some(parent),
        collaborators,
    })
    .unwrap_or_else(|failures| panic!("unexpected interpolation failure: {failures:?}"));
    let actual = StyleRef(actual.as_ref());
    assert_eq!(actual.Width().Pixels(), 80.0);
    assert_eq!(actual.Opacity(), 0.2, "author !important beats animation");
    let base_data = actual.BaseData();
    assert!(!base_data.is_null(), "animated style retains StyleBaseData");
    let base_data = unsafe { &*base_data };
    let base_style = unsafe { &*base_data.GetBaseComputedStyle() };
    assert_eq!(base_style.Width().Pixels(), 10.0);
    assert_eq!(base_style.Opacity(), 0.2);
    let important = base_data.GetBaseImportantSet();
    assert!(!important.is_null());
    assert!(unsafe { &*important }.Has(CSSPropertyID::kOpacity));
}

#[test]
fn animated_z_index_auto_recomputes_context_and_retains_unanimated_base() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = MediaValuesCachedData {
        viewport_width: 800.0,
        viewport_height: 600.0,
        em_size: 16.0,
        ..Default::default()
    };
    let css = "#target { position:relative; z-index:1 }";
    let mut owner = html_parser::html_parser::ParseHTML("<!doctype html><div id=target></div>");
    let target = element_with_id(owner.GetDocument(), "target");
    let target_id = owner.GetDocument().Node(target).Id();
    owner.GetDocumentMut().SetAnimationStyle(
        target_id,
        1,
        style_sheets::style_sheet_projection::ParseCSSDeclarationList("z-index:2"),
    );
    owner.GetDocumentMut().SetAnimationStyle(
        target_id,
        2,
        style_sheets::style_sheet_projection::ParseCSSDeclarationList("z-index:auto"),
    );
    let animations = ParseAnimationInterpolations(
        owner.GetDocument().AnimationStyles(target_id),
        CSSParserMode::kHTMLStandardMode,
    )
    .expect("fixture animation samples must retain typed values");
    let parent = InitialStyleForDocument(&media, ColorSchemeSettings::default());
    let mut collaborators = StyleResolverInputs::ordinary(media.em_size);
    collaborators.root_style = Some(parent.clone());
    collaborators.animations = Some(&animations);

    let actual = StyleResolver::ResolveStyleForElement(BaseStyleInputs {
        matching: RuleMatchingInputs {
            document: owner.GetDocument(),
            element_index: target,
            media: &media,
            html_user_agent_rules: rule_set("", &media),
            svg_user_agent_rules: None,
            mathml_user_agent_rules: None,
            author_rule_sets: Rc::new(vec![rule_set(css, &media)]),
        },
        parent: Some(parent),
        collaborators,
    })
    .unwrap_or_else(|failures| panic!("unexpected interpolation failure: {failures:?}"));
    let actual = StyleRef(actual.as_ref());
    assert!(actual.AllowsZIndex());
    assert!(actual.HasAutoZIndex());
    assert!(!actual.ForcesStackingContext());
    let base_data = unsafe { &*actual.BaseData() };
    let base_style = unsafe { &*base_data.GetBaseComputedStyle() };
    assert_eq!(base_style.ZIndex(), 1);
    assert!(base_style.AllowsZIndex());
    assert!(base_style.ForcesStackingContext());
}

#[test]
fn translated_resolve_base_style_uses_typed_parent_overrides() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = MediaValuesCachedData::default();
    let owner =
        html_parser::html_parser::ParseHTML("<!doctype html><main><div id=target></div></main>");
    let target = element_with_id(owner.GetDocument(), "target");
    let initial = InitialStyleForDocument(&media, ColorSchemeSettings::default());

    let mut parent_builder =
        ComputedStyleBuilder::from_style(StyleRef(&initial));
    parent_builder.SetColor(&StyleColor::from_color(foundation::Color::FromRGB(1, 2, 3)));
    let parent = Persistent::from_ptr(parent_builder.TakeStyle().cast_mut());

    let mut layout_parent_builder =
        ComputedStyleBuilder::from_style(StyleRef(&initial));
    layout_parent_builder.SetDisplay(EDisplay::kFlex);
    let layout_parent = Persistent::from_ptr(layout_parent_builder.TakeStyle().cast_mut());

    let output = StyleResolver::ResolveBaseStyleForElement(ResolveBaseStyleInputs {
        matching: RuleMatchingInputs {
            document: owner.GetDocument(),
            element_index: target,
            media: &media,
            html_user_agent_rules: rule_set("", &media),
            svg_user_agent_rules: None,
            mathml_user_agent_rules: None,
            author_rule_sets: Rc::new(vec![rule_set("#target { display:inline }", &media)]),
        },
        parent,
        layout_parent,
        collaborators: StyleResolverInputs::ordinary(media.em_size),
    })
    .unwrap_or_else(|failures| panic!("unexpected ResolveBaseStyle failure: {failures:?}"));

    let actual = StyleRef(output.as_ref());
    assert_eq!(
        actual.GetCurrentColor(None),
        foundation::Color::FromRGB(1, 2, 3)
    );
    assert_eq!(actual.Display(), EDisplay::kBlock);
    assert!(actual.BaseData().is_null());
    assert_eq!(output.metrics.matched_property_cache_hits, 0);
    assert_eq!(output.metrics.matched_property_cache_adds, 1);
}

#[test]
fn production_resolver_applies_chromium_forced_colors_adjustment() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = MediaValuesCachedData {
        forced_colors: ForcedColors::kActive,
        preferred_color_scheme: PreferredColorScheme::kDark,
        em_size: 16.0,
        ..Default::default()
    };
    let owner = html_parser::html_parser::ParseHTML("<!doctype html><div id=target></div>");
    let target = element_with_id(owner.GetDocument(), "target");
    let parent = InitialStyleForDocument(&media, ColorSchemeSettings::default());
    let mut collaborators = StyleResolverInputs::ordinary(media.em_size);
    collaborators.forced_colors_user_agent_rules = Some(rule_set("", &media));
    let output = StyleResolver::ResolveBaseStyleForElement(ResolveBaseStyleInputs {
        matching: RuleMatchingInputs {
            document: owner.GetDocument(),
            element_index: target,
            media: &media,
            html_user_agent_rules: rule_set("", &media),
            svg_user_agent_rules: None,
            mathml_user_agent_rules: None,
            author_rule_sets: Rc::new(vec![rule_set(
                "#target { box-shadow:1px 2px 3px red; \
                 text-shadow:1px 2px blue; accent-color:red; \
                 color-scheme:dark; background-image:linear-gradient(red, blue) }",
                &media,
            )]),
        },
        parent: parent.clone(),
        layout_parent: parent,
        collaborators,
    })
    .unwrap_or_else(|failures| panic!("unexpected forced-colors failure: {failures:?}"));
    let style = StyleRef(output.as_ref());

    assert!(style.InForcedColorsMode());
    assert_eq!(style.ForcedColorAdjust(), EForcedColorAdjust::kAuto);
    assert!(style.BoxShadow().is_null());
    assert!(style.TextShadow().is_null());
    assert!(style.ScrollbarColor().is_null());
    assert!(style.AccentColor().IsAutoColor());
    assert!(!style.HasBackgroundImage());
    assert_eq!(
        style
            .ColorScheme()
            .iter()
            .map(|scheme| scheme.Utf8())
            .collect::<Vec<_>>(),
        vec!["light", "dark"]
    );
    assert_eq!(
        style.InternalForcedBackgroundColor().GetColor(),
        foundation::Color::FromRGBA32(0xFF121212)
    );
    assert_eq!(
        style.InternalForcedColor().GetColor(),
        foundation::Color::FromRGBA32(0xFFFFFFFF)
    );
    assert_eq!(
        style.InternalForcedVisitedColor().GetColor(),
        foundation::Color::FromRGBA32(0xFFFFFFFF)
    );
}

#[test]
fn translated_apply_base_style_accepts_document_element_collaborators() {
    let _heap = foundation::LayoutHeapScope::new();
    let media = MediaValuesCachedData {
        viewport_width: 800.0,
        viewport_height: 600.0,
        em_size: 16.0,
        ..Default::default()
    };
    let owner = html_parser::html_parser::ParseHTML("<!doctype html><body></body>");
    let root = owner
        .GetDocument()
        .Node(owner.GetDocument().Root())
        .Children()
        .iter()
        .copied()
        .find(|&index| owner.GetDocument().Node(index).Type() == DOMNodeType::kElement)
        .expect("fixture document element must exist");
    let css = "html { display:block; font-size:20px; width:2rem }";
    let mut collaborators = StyleResolverInputs::ordinary(16.0);
    collaborators.is_document_element = true;

    let actual = StyleResolver::ResolveStyleForElement(BaseStyleInputs {
        matching: RuleMatchingInputs {
            document: owner.GetDocument(),
            element_index: root,
            media: &media,
            html_user_agent_rules: rule_set("", &media),
            svg_user_agent_rules: None,
            mathml_user_agent_rules: None,
            author_rule_sets: Rc::new(vec![rule_set(css, &media)]),
        },
        parent: None,
        collaborators,
    })
    .unwrap_or_else(|failures| panic!("unexpected document-element failure: {failures:?}"));
    let actual = StyleRef(actual.as_ref());
    assert_eq!(actual.GetFontDescription().ComputedSize(), 20.0);
    assert_eq!(actual.Width().Pixels(), 32.0);
}
