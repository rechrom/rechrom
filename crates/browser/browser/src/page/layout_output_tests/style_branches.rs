// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Swap one Style branch or leaf at a time through the public assembly.
//! Assert the committed values and the original instance's detach notifications.
use super::*;
use crate::{
    ContainerConditionValue, ContainerEvaluationContext, ContainerEvaluationEngine,
    ContainerQueryEngine, ContainerQueryResult, ContainerSearch, ContainerSelectionContext,
    ContainerSelectionEngine, EasySelectorContext, EasySelectorEngine, IContainerEvaluationEngine,
    IContainerQueryEngine, IContainerSelectionEngine, IEasySelectorEngine,
    IInterpolationApplicationEngine, ISelectorCheckingEngine, IVariableSubstitutionEngine,
    InterpolationApplicationEngine, InterpolationContext, SelectorCheckContext,
    SelectorCheckingEngine, StyleAdjusterEngine, StyleCascadeEngine, StyleComponents,
    StyleResolverEngine, StyleRuleMatchingEngine, VariableSubstitution,
    VariableSubstitutionContext, VariableSubstitutionEngine,
};

#[derive(Clone, Default)]
struct Probe(Rc<RefCell<Vec<dom::Node>>>);

impl IContainerQueryEngine for Probe {
    fn FindContainer<'a>(&self, _: ContainerSearch<'a>) -> Option<crate::ContainerCandidate<'a>> {
        None
    }
    fn Evaluate(
        &self,
        _: &ContainerEvaluationContext<'_>,
    ) -> Result<ContainerQueryResult, &'static str> {
        panic!("a rejected search must skip evaluation")
    }
    fn DidDetach(&self, document: dom::Node) {
        self.0.borrow_mut().push(document);
    }
}
impl IContainerSelectionEngine for Probe {
    fn Matches(&self, candidate: &ContainerSelectionContext<'_>) -> bool {
        candidate.selector.is_none() && ContainerSelectionEngine.Matches(candidate)
    }
    fn DidDetach(&self, document: dom::Node) {
        self.0.borrow_mut().push(document);
    }
}
impl IContainerEvaluationEngine for Probe {
    fn Evaluate(
        &self,
        request: &ContainerEvaluationContext<'_>,
    ) -> Result<ContainerQueryResult, &'static str> {
        let mut result = ContainerEvaluationEngine.Evaluate(request)?;
        result.value = ContainerConditionValue::kTrue;
        Ok(result)
    }
    fn DidDetach(&self, document: dom::Node) {
        self.0.borrow_mut().push(document);
    }
}
impl IEasySelectorEngine for Probe {
    fn Match(&self, context: EasySelectorContext<'_, '_>) -> bool {
        !context.Selector().SelectorText().Utf8().contains(".easy")
            && EasySelectorEngine.Match(context)
    }
    fn DidDetach(&self, document: dom::Node) {
        self.0.borrow_mut().push(document);
    }
}
impl ISelectorCheckingEngine for Probe {
    fn Match(&self, context: SelectorCheckContext<'_, '_>) -> bool {
        !context.Selector().SelectorText().Utf8().contains(".full")
            && SelectorCheckingEngine.Match(context)
    }
    fn DidDetach(&self, document: dom::Node) {
        self.0.borrow_mut().push(document);
    }
}
impl IVariableSubstitutionEngine for Probe {
    fn Substitute(&self, request: VariableSubstitutionContext<'_>) -> VariableSubstitution {
        if request.name.Utf8() == "--size" {
            VariableSubstitution::Fallback
        } else {
            VariableSubstitutionEngine.Substitute(request)
        }
    }
    fn DidDetach(&self, document: dom::Node) {
        self.0.borrow_mut().push(document);
    }
}
impl IInterpolationApplicationEngine for Probe {
    fn Apply(
        &self,
        request: &InterpolationContext<'_>,
    ) -> Result<crate::CSSValueRef, &'static str> {
        if request.property.Id() == style_values::CSSPropertyID::kWidth && request.values.len() == 2
        {
            Ok(request.values[0].clone())
        } else {
            InterpolationApplicationEngine.Apply(request)
        }
    }
    fn DidDetach(&self, document: dom::Node) {
        self.0.borrow_mut().push(document);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Branch {
    Query,
    Selection,
    Evaluation,
    Easy,
    Full,
    Substitution,
    Interpolation,
}

fn components(branch: Branch, probe: Probe) -> StyleComponents {
    use Branch::*;
    let mut components = StyleComponents::default();
    match branch {
        Query => components.container_query = Rc::new(probe),
        Selection => {
            components.container_query = Rc::new(ContainerQueryEngine::new(
                Box::new(probe),
                Box::new(ContainerEvaluationEngine),
            ))
        }
        Evaluation => {
            components.container_query = Rc::new(ContainerQueryEngine::new(
                Box::new(ContainerSelectionEngine),
                Box::new(probe),
            ))
        }
        Easy => {
            components.matching = Rc::new(StyleRuleMatchingEngine::new(
                Box::new(probe),
                Box::new(SelectorCheckingEngine),
            ))
        }
        Full => {
            components.matching = Rc::new(StyleRuleMatchingEngine::new(
                Box::new(EasySelectorEngine),
                Box::new(probe),
            ))
        }
        Substitution | Interpolation => {
            let cascade = if branch == Substitution {
                StyleCascadeEngine::new(Box::new(probe), Box::new(InterpolationApplicationEngine))
            } else {
                StyleCascadeEngine::new(Box::new(VariableSubstitutionEngine), Box::new(probe))
            };
            components.resolver = Rc::new(StyleResolverEngine::new(
                Box::new(cascade),
                Box::new(StyleAdjusterEngine::default()),
            ));
        }
    }
    components
}

fn width(page: &Page, name: &str) -> f32 {
    let node = id(&page.state, name);
    let document = page.Document();
    let tree = document.GetDocument();
    tree.ResolvedStyleFor(tree.FindNodeById(node).unwrap())
        .unwrap()
        .ComputedStyle()
        .unwrap()
        .Width()
        .Pixels()
}

#[test]
fn style_children_independently_change_committed_results_across_navigation() {
    use Branch::*;
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        for branch in [
            Query,
            Selection,
            Evaluation,
            Easy,
            Full,
            Substitution,
            Interpolation,
        ] {
            let probe = Probe::default();
            let mut rendering = navigation_engines();
            let style = crate::StyleEngine::new(
                &rendering.initial.document.borrow(),
                components(branch, probe.clone()),
            );
            rendering.initial.style = Some(Rc::new(RefCell::new(style)));
            rendering.initial.layout = Some(Rc::new(RefCell::new(layout::LayoutEngine::new(
                &crate::CreateLayoutRegistry(),
            ))));
            let mut page = context
                .assemble_page(constraints(), None, None, rendering)
                .unwrap();
            let mut previous = Vec::new();
            for size in [160, 180] {
                previous.push(page.Document().GetDocument().RootHandle());
                page.ParseDocumentSource(&format!(
                    r#"<!doctype html><style>
                    section {{ container-type:inline-size; width:{size}px }}
                    div {{ width:10px }}
                    section > .easy {{ width:21px }}
                    .full:first-child {{ width:22px }}
                    #variable {{ --size:23px; width:var(--size,24px) }}
                    @container (width > 100px) {{ #query {{ width:25px }} }}
                    @container (width > 400px) {{ #query {{ width:26px }} }}
                    </style><section><div id=full class=full></div><div id=easy class=easy></div>
                    <div id=variable></div><div id=query></div><div id=animated></div></section>"#
                ))
                .unwrap();
                assert_eq!(*probe.0.borrow(), previous, "{branch:?}");
                page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
                assert_eq!(
                    width(&page, "easy"),
                    if branch == Easy { 10. } else { 21. },
                    "{branch:?}"
                );
                assert_eq!(
                    width(&page, "full"),
                    if branch == Full { 10. } else { 22. },
                    "{branch:?}"
                );
                assert_eq!(
                    width(&page, "variable"),
                    if branch == Substitution { 24. } else { 23. },
                    "{branch:?}"
                );
                let expected = match branch {
                    Query | Selection => 10.,
                    Evaluation => 26.,
                    _ => 25.,
                };
                assert_eq!(width(&page, "query"), expected, "{branch:?}");
                let node_id = id(&page.state, "animated");
                page.state.MainFrame().ApplyAnimationTick(AnimationTick {
                    monotonic_time: 1.,
                    samples: [(1, "width:31px"), (2, "width:32px")]
                        .into_iter()
                        .map(|(effect_id, css)| AnimationStyleSample {
                            node_id,
                            effect_id,
                            declarations: style::ParseCSSDeclarationList(css),
                            ..Default::default()
                        })
                        .collect(),
                    ..Default::default()
                });
                update_style_and_layout(&page.state);
                assert_eq!(
                    width(&page, "animated"),
                    if branch == Interpolation { 31. } else { 32. },
                    "{branch:?}"
                );
            }
        }
    });
}
