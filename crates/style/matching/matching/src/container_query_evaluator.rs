// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! MatchResult stays in matching. Only dependency flags are transferred here.
use crate::match_result::MatchResult;
pub use container_query::{
    ContainerQuery, ContainerQueryChange, ContainerQueryEngine, ContainerQueryEvaluator,
    ContainerSelector, NodeComputedStyleMap, NodeCustomPropertiesMap,
};
use style_sheets::media_queries::media_query_exp::MediaQueryExpValue;

pub fn ApplyContainerDependencies(selector: &ContainerSelector, result: &mut MatchResult) {
    if selector.SelectsSizeContainers() {
        result.SetDependsOnSizeContainerQueries();
    }
    if selector.SelectsStyleOrNameOnlyContainers() {
        result.SetDependsOnStyleContainerQueries();
    }
    if selector.SelectsScrollStateContainers() {
        result.SetDependsOnScrollStateContainerQueries();
    }
    if selector.SelectsAnchoredContainers() {
        result.SetDependsOnAnchoredContainerQueries();
    }
}

pub fn ApplyContainerUnitDependencies(unit_flags: u32, result: &mut MatchResult) {
    if unit_flags & MediaQueryExpValue::<()>::kDynamicViewport != 0 {
        result.SetDependsOnDynamicViewportUnits();
    }
    if unit_flags
        & (MediaQueryExpValue::<()>::kStaticViewport | MediaQueryExpValue::<()>::kContainer)
        != 0
    {
        result.SetDependsOnStaticViewportUnits();
    }
    if unit_flags & MediaQueryExpValue::<()>::kRootRelative != 0 {
        result.SetDependsOnRootUnitContainerQueries();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::style_request::ComputedStyleHandle;
    use dom::persistent_document::{DOMNamespace, DOMNodeType};
    use foundation::{Persistent, String};
    use layout_style::style::computed_style::{ComputedStyle, ComputedStyleBuilder};
    use layout_style::style::computed_style_constants::PseudoId;
    use std::{collections::HashMap, rc::Rc};
    use style_model::kleene_value::KleeneValue;
    use style_sheets::media_queries::{
        media_values_dynamic::ContainerState, MediaValuesCachedData,
    };
    use style_sheets::parser::{
        container_query_parser::ContainerQueryParser,
        css_parser_context::{SecureContextMode, StrictCSSParserContext},
    };

    fn node_with_id(document: &dom::Document, id: &str) -> usize {
        (0..document.NodeCount())
            .find(|&node| {
                document
                    .Node(node)
                    .FindAttribute("id")
                    .is_some_and(|attribute| attribute.value == id)
            })
            .unwrap()
    }

    fn size_container_style() -> ComputedStyleHandle {
        let initial = unsafe { &*ComputedStyle::GetInitialStyleSingleton() };
        let mut builder = ComputedStyleBuilder::from_style(initial);
        builder.SetContainerType(1);
        Persistent::from_ptr(builder.TakeStyle() as *mut ComputedStyle)
    }

    fn width_query() -> Rc<ContainerQuery> {
        let context = StrictCSSParserContext(SecureContextMode::kInsecureContext);
        let set = ContainerQueryParser::new(&context)
            .ParseContainerQuerySetString(&String::from("(width > 400px)"))
            .expect("typed container query");
        set.Queries()[0].clone()
    }

    fn evaluate_width(width: Option<f64>) -> KleeneValue {
        let owner =
            html_parser::html_parser::ParseHTML("<div id=container><span id=subject></span></div>");
        let document = owner.GetDocument();
        let container = node_with_id(document, "container");
        let subject = node_with_id(document, "subject");
        let query = width_query();
        let selector = ContainerSelector::FromQuery(&query);
        let mut styles = NodeComputedStyleMap::default();
        styles.insert(container, size_container_style());
        let mut root = container;
        while let Some(parent) = document.Node(root).Parent() {
            if document.Node(parent).Type() == DOMNodeType::kElement {
                root = parent;
            } else {
                break;
            }
        }
        styles.entry(root).or_insert_with(|| {
            let initial = unsafe { &*ComputedStyle::GetInitialStyleSingleton() };
            let mut builder = ComputedStyleBuilder::from_style(initial);
            Persistent::from_ptr(builder.TakeStyle() as *mut ComputedStyle)
        });
        let mut state = ContainerState::SizeOnly(
            width.unwrap_or_default(),
            200.0,
            unsafe { &*styles[&container].Get() }.GetWritingDirection(),
        );
        state.width = width;
        let states = HashMap::from([(container, state)]);
        let custom = NodeCustomPropertiesMap::default();
        let media = MediaValuesCachedData {
            media_type: String::from("screen"),
            viewport_width: 800.0,
            viewport_height: 600.0,
            em_size: 16.0,
            ..Default::default()
        };
        let runtime = ContainerQueryEvaluator {
            engine: &ContainerQueryEngine::default(),
            document,
            media: &media,
            states: &states,
            snapped_dependencies: None,
            stored_custom: &custom,
            current_styles: Some(&styles),
            current_custom: None,
            environment: None,
            registered: None,
        };
        assert_eq!(
            runtime.DetermineStartingElement(subject, PseudoId::kPseudoIdNone, &selector, None,),
            None,
            "a size query must consume StyleRecalcContext::size_container"
        );
        let nearest = runtime.NearestSizeContainer(subject);
        assert_eq!(nearest, Some(container));
        let starting =
            runtime.DetermineStartingElement(subject, PseudoId::kPseudoIdNone, &selector, nearest);
        assert_eq!(runtime.FindContainer(starting, &selector), Some(container));
        runtime.Evaluate(container, &query).unwrap().value
    }

    #[test]
    fn functional_container_uses_translated_evaluator_for_true_false_and_unknown() {
        let _heap = foundation::LayoutHeapScope::new();
        assert_eq!(evaluate_width(Some(500.0)), KleeneValue::kTrue);
        assert_eq!(evaluate_width(Some(300.0)), KleeneValue::kFalse);
        assert_eq!(evaluate_width(None), KleeneValue::kUnknown);
    }

    #[test]
    fn typed_selector_marks_size_dependency_before_evaluation() {
        let query = width_query();
        let selector = ContainerSelector::FromQuery(&query);
        let mut result = MatchResult::default();
        ApplyContainerDependencies(&selector, &mut result);
        assert!(selector.SelectsAnyContainer());
        assert!(selector.SelectsSizeContainers());
        assert!(result.DependsOnSizeContainerQueries());
        assert!(!result.DependsOnStyleContainerQueries());
    }

    #[test]
    fn nearest_size_container_walks_slots_and_shadow_hosts_in_the_flat_tree() {
        let _heap = foundation::LayoutHeapScope::new();
        let mut owner = html_parser::html_parser::ParseHTML(
            "<!doctype html><x-host id=host><span id=light slot=named></span><span id=unslotted slot=missing></span></x-host>",
        );
        let document = owner.GetDocumentMut();
        let host = node_with_id(document, "host");
        let light = node_with_id(document, "light");
        let unslotted = node_with_id(document, "unslotted");
        let shadow =
            document.AttachShadowRoot(host, dom::persistent_document::DOMShadowRootMode::kOpen);
        let container = document.CreateElementDefault(DOMNamespace::kHTML, "section".into());
        let slot = document.CreateElement(
            DOMNamespace::kHTML,
            "slot".into(),
            vec![dom::persistent_document::DOMAttribute {
                local_name: "name".into(),
                value: "named".into(),
                ..Default::default()
            }],
        );
        let fallback = document.CreateElementDefault(DOMNamespace::kHTML, "i".into());
        let shadow_child = document.CreateElementDefault(DOMNamespace::kHTML, "aside".into());
        document.AppendChild(shadow, container);
        document.AppendChild(container, slot);
        document.AppendChild(slot, fallback);
        document.AppendChild(shadow, shadow_child);

        let mut styles = NodeComputedStyleMap::from_iter([
            (container, size_container_style()),
            (host, size_container_style()),
        ]);
        let mut ancestor = host;
        while let Some(parent) = document.Node(ancestor).Parent() {
            ancestor = parent;
            if document.Node(ancestor).Type() == DOMNodeType::kElement {
                styles.entry(ancestor).or_insert_with(|| {
                    let initial = unsafe { &*ComputedStyle::GetInitialStyleSingleton() };
                    let mut builder = ComputedStyleBuilder::from_style(initial);
                    Persistent::from_ptr(builder.TakeStyle() as *mut ComputedStyle)
                });
            }
        }
        let states = HashMap::from([(
            container,
            ContainerState::SizeOnly(
                500.0,
                200.0,
                unsafe { &*styles[&container].Get() }.GetWritingDirection(),
            ),
        )]);
        let custom = NodeCustomPropertiesMap::default();
        let media = MediaValuesCachedData::default();
        let runtime = ContainerQueryEvaluator {
            engine: &ContainerQueryEngine::default(),
            document,
            media: &media,
            states: &states,
            snapped_dependencies: None,
            stored_custom: &custom,
            current_styles: Some(&styles),
            current_custom: None,
            environment: None,
            registered: None,
        };

        assert_eq!(document.AssignedSlot(light), Some(slot));
        assert_eq!(runtime.FlatTreeParentElement(light), Some(slot));
        assert_eq!(runtime.FlatTreeParentElement(slot), Some(container));
        assert_eq!(runtime.NearestSizeContainer(light), Some(container));
        let query = width_query();
        let selector = ContainerSelector::FromQuery(&query);
        let starting = runtime.DetermineStartingElement(
            light,
            PseudoId::kPseudoIdNone,
            &selector,
            runtime.NearestSizeContainer(light),
        );
        let selected = runtime.FindContainer(starting, &selector);
        assert_eq!(selected, Some(container));
        assert_eq!(
            runtime.Evaluate(selected.unwrap(), &query).unwrap().value,
            KleeneValue::kTrue
        );
        assert_eq!(runtime.FlatTreeParentElement(shadow_child), Some(host));
        assert_eq!(runtime.NearestSizeContainer(shadow_child), Some(host));

        assert_eq!(document.AssignedSlot(unslotted), None);
        assert_eq!(runtime.FlatTreeParentElement(unslotted), None);
        assert_eq!(runtime.NearestSizeContainer(unslotted), None);
        assert_eq!(runtime.FlatTreeParentElement(fallback), None);
    }
}
