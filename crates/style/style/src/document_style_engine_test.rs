use crate::testing::StyleEngineTesting as _;
use dom::style_document::IStyleDocument as _;
use crate::{
    embedder::{IInvalidationTraversalEngine, IRuleSetInvalidationEngine},
    media_queries::MediaValuesCachedData,
    StyleEngine,
};
use foundation::{Color};
use style_values::{EDisplay, EOverflow, EPosition};
fn media() -> MediaValuesCachedData {
    MediaValuesCachedData {
        media_type: foundation::String::from("screen"),
        viewport_width: 800.0,
        viewport_height: 600.0,
        large_viewport_width: 800.0,
        large_viewport_height: 600.0,
        ..Default::default()
    }
}
fn node(owner: &dom::DOM, id: &str) -> usize {
    let d = owner.GetDocument();
    (0..d.NodeCount())
        .find(|&n| d.Node(n).FindAttribute("id").is_some_and(|a| a.value == id))
        .unwrap()
}

#[test]
fn viewport_media_non_inherited_change_skips_unchanged_descendants() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut markup = String::from(
        "<!doctype html><div class=shell><aside class=side><h1>Cards</h1><p>Static</p></aside><main class=grid>",
    );
    for card in 0..360 {
        markup.push_str(&format!(
            "<article class='card c{}'><h2>Title</h2><p>Copy</p><code>{card:03}</code></article>",
            card % 7
        ));
    }
    markup.push_str("</main></div>");
    let mut owner = html_parser::html_parser::ParseHTML(&markup);
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        "body{margin:0;background:#eef2f7;font:14px/1.4 system-ui;color:#182230}\
         .shell{display:grid;grid-template-columns:220px 1fr;min-height:100vh}\
         .side{padding:24px;background:#183b5b;color:white}\
         .grid{padding:24px;display:grid;grid-template-columns:repeat(4,minmax(0,1fr));gap:12px}\
         .card{background:white;border:2px solid #9db4c8;border-radius:8px;padding:12px;min-height:120px}\
         .card h2{margin:0 0 6px;font-size:16px}.card p{margin:0 0 8px}\
         .c1{border-color:#da7869}.c2{border-color:#70a98f}.c3{border-color:#ac88c7}\
         @media(max-width:1050px){.shell{grid-template-columns:170px 1fr}.grid{grid-template-columns:repeat(3,minmax(0,1fr));padding:18px}}",
    ));
    let mut wide = media();
    wide.viewport_width = 1180.0;
    wide.large_viewport_width = 1180.0;
    let mut narrow = wide.clone();
    narrow.viewport_width = 920.0;
    narrow.large_viewport_width = 920.0;
    let ua = crate::ParseUserAgentCSSWithRole(
        "@media screen {h2{display:block}p{display:block}code{font-family:monospace}}",
        cssom::CSSUserAgentStyleSheetRole::kHTML,
    );
    let batches = InvalidationBatches::default();
    let mut engine = batches.engine(&owner);
    engine
        .UpdateWith(&mut owner, &wide, std::slice::from_ref(&ua))
        .unwrap();
    owner.GetDocumentMut().InvalidateAllStyles();
    engine
        .UpdateWith(&mut owner, &wide, std::slice::from_ref(&ua))
        .unwrap();
    let viewport_styles = (0..owner.GetDocument().NodeCount())
        .filter_map(|index| owner.GetDocument().ResolvedStyleFor(index))
        .filter(|style| unsafe { &*style.computed_style_owner.Get() }.HasViewportUnits())
        .count();
    assert_eq!(viewport_styles, 1);
    assert!(batches.rules.borrow().is_empty(), "full recalc skips rule matching");
    engine
        .UpdateWith(&mut owner, &narrow, std::slice::from_ref(&ua))
        .unwrap();
    let changes = batches.rules.take();
    assert_eq!(changes.len(), 1);
    assert!(changes[0].document && changes[0].media);
    let stats = engine.Query().StyleStats();
    assert!(
        stats.resolved_nodes <= 2,
        "nested UA rule positions must survive a viewport-only media change: {stats:?}"
    );

    owner
        .GetDocumentMut()
        .AppendStyleSheet(crate::ParseCSS(std::rc::Rc::new(weborigin::URLProvider), ".new-rule-that-matches-nothing{color:red}"));
    engine
        .UpdateWith(&mut owner, &narrow, std::slice::from_ref(&ua))
        .unwrap();
    let stats = engine.Query().StyleStats();
    assert!(
        stats.resolved_nodes <= 2,
        "stable rule identities must survive a sheet insertion after the media change: {stats:?}"
    );
}
fn font_size(owner: &dom::DOM, index: usize) -> f32 {
    unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(index)
            .expect("element must have resolved style")
            .computed_style_owner
            .Get()
    }
    .GetFontDescription()
    .SpecifiedSize()
}

#[test]
fn document_transition_samples_reach_translated_cascade_with_transition_priority() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><div id=target style='--size:11px;width:var(--size)'></div>",
    );
    let target = node(&owner, "target");
    let target_id = owner.GetDocument().Node(target).Id();
    owner.GetDocumentMut().SetAnimationStyle(
        target_id,
        1,
        crate::ParseCSSDeclarationList("--size:37px"),
    );
    owner.GetDocumentMut().SetTransitionStyle(
        target_id,
        2,
        crate::ParseCSSDeclarationList("--size:59px"),
    );

    let cascade = std::rc::Rc::new(CascadeCalls::default());
    let mut engine = ResolverCalls::with_cascade(&cascade).engine(&owner);
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let transitioned = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(target)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    assert_eq!(transitioned.Width().Pixels(), 59.0);
    use matching::cascade_origin::CascadeOrigin::{kAnimation, kTransition};
    assert_eq!(cascade.samples.take(), [kAnimation, kTransition]);
    let subject = owner.GetDocument().ElementHandle(target).unwrap();
    let phases = cascade.adjustments.take().into_iter()
        .filter_map(|(element, phase)| (element == subject).then_some(phase))
        .collect::<Vec<_>>();
    use Adjustment::{Computed, Uncacheable};
    assert_eq!(phases, [Computed, Uncacheable, Computed, Uncacheable]);
    assert_eq!(
        engine
            .TranslatedRuleShadowStats()
            .translated_style_resolver_failures,
        0
    );

    owner
        .GetDocumentMut()
        .SetTransitionStyle(target_id, 2, Vec::new());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let animated = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(target)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    assert_eq!(animated.Width().Pixels(), 37.0);
    assert_eq!(cascade.samples.take(), [kAnimation]);
}

#[test]
fn html_quirks_ua_owner_is_selected_only_in_quirks_mode() {
    let _heap = foundation::LayoutHeapScope::new();
    let html = crate::ParseUserAgentCSSWithRole("", cssom::CSSUserAgentStyleSheetRole::kHTML);
    let quirks = crate::ParseUserAgentCSSWithRole(
        "input:not([type=image i]), textarea { box-sizing: border-box; }",
        cssom::CSSUserAgentStyleSheetRole::kHTMLQuirks,
    );
    let sheets = [html, quirks];

    let mut quirks_owner = html_parser::html_parser::ParseHTML("<input id=target>");
    assert_eq!(
        quirks_owner.GetDocument().GetCompatibilityMode(),
        dom::persistent_document::CompatibilityMode::kQuirks
    );
    let quirks_target = node(&quirks_owner, "target");
    let mut quirks_engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &quirks_owner, Default::default(), Default::default());
    quirks_engine
        .UpdateWith(&mut quirks_owner, &media(), &sheets)
        .unwrap();
    let quirks_style = unsafe {
        &*quirks_owner
            .GetDocument()
            .ResolvedStyleFor(quirks_target)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    assert_eq!(quirks_style.BoxSizing(), style_values::EBoxSizing::kBorderBox);
    assert_eq!(
        quirks_engine
            .TranslatedRuleShadowStats()
            .translated_style_resolver_failures,
        0
    );

    let mut standards_owner = html_parser::html_parser::ParseHTML("<!doctype html><input id=target>");
    let standards_target = node(&standards_owner, "target");
    let mut standards_engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &standards_owner, Default::default(), Default::default());
    standards_engine
        .UpdateWith(&mut standards_owner, &media(), &sheets)
        .unwrap();
    let standards_style = unsafe {
        &*standards_owner
            .GetDocument()
            .ResolvedStyleFor(standards_target)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    assert_eq!(
        standards_style.BoxSizing(),
        style_values::EBoxSizing::kContentBox
    );
}

#[test]
fn forced_colors_ua_owner_uses_dedicated_medium_and_active_environment() {
    let _heap = foundation::LayoutHeapScope::new();
    let sheets = [
        crate::ParseUserAgentCSSWithRole("", cssom::CSSUserAgentStyleSheetRole::kHTML),
        crate::ParseUserAgentCSSWithRole(
            "@media ua-forced-colors { input { display: none; } }",
            cssom::CSSUserAgentStyleSheetRole::kForcedColors,
        ),
    ];
    let mut owner = html_parser::html_parser::ParseHTML("<!doctype html><input id=target>");
    let target = node(&owner, "target");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());

    let ordinary_media = media();
    engine.UpdateWith(&mut owner, &ordinary_media, &sheets).unwrap();
    let ordinary = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(target)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    assert_ne!(ordinary.Display(), EDisplay::kNone);

    let mut forced_media = ordinary_media;
    forced_media.forced_colors = crate::media_queries::forced_colors::ForcedColors::kActive;
    owner.GetDocumentMut().InvalidateAllStyles();
    engine.UpdateWith(&mut owner, &forced_media, &sheets).unwrap();
    assert!(owner.GetDocument().ResolvedStyleFor(target).is_none());
    engine
        .EnsureComputedStyle(owner.GetDocumentMut(), &forced_media, &sheets, target)
        .unwrap();
    let forced = unsafe { &*pointer(&owner, target) };
    assert_eq!(forced.Display(), EDisplay::kNone);
    assert_eq!(
        engine
            .TranslatedRuleShadowStats()
            .translated_style_resolver_failures,
        0
    );
}

#[test]
fn unvisited_link_keeps_visited_color_in_its_private_slot() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><a id=target href='https://example.test/'>target</a>",
    );
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        "a { color:#005599 } :visited { color:#660099 }",
    ));
    let target = node(&owner, "target");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let stats = engine.TranslatedRuleShadowStats();
    assert_eq!(stats.translated_style_resolver_failures, 0, "{stats:?}");
    let style = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(target)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    assert_eq!(
        style.InsideLink(),
        style_values::EInsideLink::kInsideUnvisitedLink
    );
    assert_eq!(
        style.GetCurrentColor(None),
        Color::FromRGB(0x00, 0x55, 0x99)
    );
    assert_eq!(
        style.GetInternalVisitedCurrentColor(None),
        Color::FromRGB(0x66, 0x00, 0x99)
    );
}

#[derive(Default)]
struct CascadeCalls {
    substitutions: std::cell::Cell<usize>,
    replacement: std::cell::RefCell<Option<crate::embedder::CSSValueRef>>,
    full: std::cell::Cell<usize>,
    adjustments: std::cell::RefCell<Vec<(dom::Element, Adjustment)>>,
    samples: std::cell::RefCell<Vec<matching::cascade_origin::CascadeOrigin>>,
    inline: std::cell::RefCell<Vec<dom::Element>>,
    reject: std::cell::Cell<bool>,
}

#[derive(Debug, Eq, PartialEq)]
enum Adjustment {
    Computed,
    Uncacheable,
}

struct ObservedAdjuster {
    calls: std::rc::Rc<CascadeCalls>,
    inner: crate::embedder::StyleAdjusterEngine,
}

impl crate::embedder::IStyleAdjusterEngine for ObservedAdjuster {
    fn AdjustComputedStyle(
        &self,
        context: &mut crate::embedder::StyleAdjustmentContext<'_>,
    ) -> Result<(), &'static str> {
        if let Some(element) = context.GetElement() {
            self.calls.adjustments.borrow_mut().push((element, Adjustment::Computed));
        }
        self.inner.AdjustComputedStyle(context)
    }

    fn RunUncacheableStyleAdjustment(
        &self,
        context: &mut crate::embedder::UncacheableStyleContext<'_>,
    ) -> Result<(), &'static str> {
        if let Some(element) = context.ElementOrPseudoElement() {
            self.calls.adjustments.borrow_mut().push((element, Adjustment::Uncacheable));
        }
        self.inner.RunUncacheableStyleAdjustment(context)
    }

    fn DidDetach(&self, document: dom::Node) {
        self.inner.DidDetach(document);
    }
}

struct ObservedCascade(std::rc::Rc<CascadeCalls>, crate::embedder::StyleCascadeEngine);

impl crate::embedder::IStyleCascadeEngine for ObservedCascade {
    fn ResolveSubstitutions(
        &self,
        request: &crate::embedder::StyleValueRequest<'_, '_>,
    ) -> Option<crate::embedder::CSSValueRef> {
        self.0.substitutions.set(self.0.substitutions.get() + 1);
        self.0.replacement.take().or_else(|| {
            self.1.ResolveSubstitutions(request)
        })
    }

    fn Apply(
        &self,
        context: &mut crate::embedder::StyleCascadeContext<'_, '_>,
    ) -> Result<crate::embedder::CascadeEffects, crate::embedder::CascadeFallback> {
        self.0.full.set(self.0.full.get() + 1);
        if self.0.reject.replace(false) {
            return Err(crate::embedder::CascadeFallback::UnsupportedFeature("reject cascade"));
        }
        context.ForEachInterpolation(|origin, _, stack| {
            assert!(!stack.is_empty());
            self.0.samples.borrow_mut().push(origin);
        });
        self.1.Apply(context)
    }

    fn ApplyInline(
        &self,
        context: &crate::embedder::InlineStyleContext<'_, '_>,
    ) -> Result<(), crate::embedder::CascadeFallback> {
        self.0.inline.borrow_mut().push(context.target.Element().unwrap().1);
        for (name, value) in context.properties {
            context.ApplyProperty(name, value);
        }
        Ok(())
    }
}

#[derive(Default)]
struct ResolverCalls {
    matching_engine: crate::embedder::StyleRuleMatchingEngine,
    inner: crate::embedder::StyleResolverEngine,
    matching: std::cell::RefCell<Vec<(dom::Element, crate::embedder::RuleMatchPurpose)>>,
    pseudos: std::cell::RefCell<Vec<(dom::Element, layout_style::style::computed_style_constants::PseudoId)>>,
    ensured: std::cell::RefCell<Vec<dom::Element>>,
    reject_corner: std::cell::Cell<bool>,
}

impl crate::embedder::IStyleRuleMatchingEngine for ResolverCalls {
    fn Match(&self, context: crate::embedder::RuleMatchingContext<'_, '_>) -> bool {
        if !context.IsUserAgent() {
            self.matching.borrow_mut().push((context.GetElement(), context.Purpose()));
        }
        self.matching_engine.Match(context)
    }
}

impl crate::embedder::IStyleResolverEngine for ResolverCalls {
    fn ResolveSVGLengths(&self, request: crate::embedder::SVGLengthRequest<'_>) -> crate::embedder::SVGLengthResult {
        self.inner.ResolveSVGLengths(request)
    }

    fn ParseInterpolations(&self, request: crate::embedder::SampledStyle<'_>) -> crate::embedder::InterpolationResult {
        self.inner.ParseInterpolations(request)
    }

    fn ParseLegacyHTMLColor(&self, value: &str) -> Option<foundation::Color> {
        self.inner.ParseLegacyHTMLColor(value)
    }

    fn ResolvePageStyle(
        &self,
        request: crate::embedder::PageStyleRequest<'_>,
    ) -> Result<crate::embedder::ComputedStyleHandle, Vec<crate::embedder::CascadeFallback>> {
        self.inner.ResolvePageStyle(request)
    }

    fn ResolveViewportStyle(
        &self,
        request: crate::embedder::ViewportStyleRequest<'_>,
    ) -> crate::embedder::ComputedStyleHandle {
        self.inner.ResolveViewportStyle(request)
    }

    fn ResolveStyle(
        &self,
        request: crate::embedder::StyleResolveRequest<'_>,
    ) -> crate::embedder::StyleResolutionResult {
        use crate::embedder::StyleResolutionFailure;
        use layout_style::style::computed_style_constants::PseudoId;
        let pseudo = request.PseudoId();
        if pseudo != PseudoId::kPseudoIdNone {
            self.pseudos.borrow_mut().push((request.GetElement(), pseudo));
        } else if request.IsEnsuringStyle() {
            self.ensured.borrow_mut().push(request.GetElement());
        }
        if pseudo == PseudoId::kPseudoIdScrollbarCorner && self.reject_corner.replace(false) {
            return Err(vec![StyleResolutionFailure::Unsupported("reject corner")]);
        }
        self.inner.ResolveStyle(request)
    }

    fn ComputeValue(
        &self,
        request: crate::embedder::StyleValueRequest<'_, '_>,
    ) -> Result<(), crate::embedder::CascadeFallback> {
        self.inner.ComputeValue(request)
    }

    fn DidDetach(&self, document: dom::Node) {
        self.inner.DidDetach(document);
    }
}

impl ResolverCalls {
    fn with_cascade(calls: &std::rc::Rc<CascadeCalls>) -> std::rc::Rc<Self> {
        std::rc::Rc::new(Self {
            inner: crate::embedder::StyleResolverEngine::new(
                Box::new(ObservedCascade(calls.clone(), Default::default())),
                Box::new(ObservedAdjuster {
                    calls: calls.clone(),
                    inner: crate::embedder::StyleAdjusterEngine::default(),
                }),
            ),
            ..Default::default()
        })
    }

    fn engine(self: &std::rc::Rc<Self>, owner: &dom::DOM) -> StyleEngine {
        self.engine_in(owner, Default::default())
    }

    fn engine_in(self: &std::rc::Rc<Self>, owner: &dom::DOM, inputs: std::rc::Rc<crate::embedder::StyleEnvironment>) -> StyleEngine {
        use crate::embedder::{
            StyleComponents, StyleInvalidationEngine, StyleRecalcEngine, StyleSheetEngine,
        };
        use std::rc::Rc;
        StyleEngine::for_document(
            std::rc::Rc::new(icu_text::UnicodeProvider),
            owner,
            inputs,
            StyleComponents {
                style_sheets: Rc::new(StyleSheetEngine::default()),
                invalidation: Rc::new(StyleInvalidationEngine::default()),
                recalc: Rc::new(StyleRecalcEngine),
                resolver: self.clone(),
                container_query: Rc::new(crate::embedder::ContainerQueryEngine::default()),
                matching: self.clone(),
            },
        )
    }
}

// Element::UpdatePseudoElement (element.cc:5438-5441, 11468-11472).
// The resolver used to reject this UA pseudo before reaching its rule set.
#[test]
fn overscroll_area_parent_reaches_the_selected_style_resolver() {
    use layout_style::style::computed_style_constants::PseudoId;
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><button command=toggle-overscroll commandfor=area></button>\
         <div overscrollcontainer style='overscroll-container-type:overlay'>\
         <div overscrollarea id=area>area</div></div>",
    );
    let area = node(&owner, "area");
    let document = owner.GetDocumentMut();
    let id = document.Node(area).Id();
    document.AdmitOverscrollGesturesFeature(true);
    assert!(document.UpdateOverscrollCommandTargets([id]));
    let calls = std::rc::Rc::new(ResolverCalls::default());
    let mut engine = calls.engine(&owner);
    engine.RecalcStyleForDocument(&mut owner).unwrap();
    let document = owner.GetDocument();
    let kind = PseudoId::kPseudoIdOverscrollAreaParent;
    let parent = document.GeneratedPseudoElement(area, kind).unwrap();
    assert!(calls.pseudos.borrow().contains(&(document.ElementHandle(parent).unwrap(), kind)));
    let style = document.ResolvedStyleFor(parent).unwrap().ComputedStyle().unwrap();
    assert_eq!(style.StyleType(), kind);
    assert_eq!(style.Display(), EDisplay::kBlock);

    // Membership alone can change while the area's CSS stays the same.
    // The generated parent must leave and re-enter the tree on those passes.
    let document = owner.GetDocumentMut();
    document.MarkOverscrollCommandTargetsDirty();
    assert!(document.UpdateOverscrollCommandTargets([]));
    engine.RecalcStyleForDocument(&mut owner).unwrap();
    let document = owner.GetDocumentMut();
    assert!(document.GetOverscrollContainer(area).is_none());
    assert!(document.GeneratedPseudoElement(area, kind).is_none());
    document.MarkOverscrollCommandTargetsDirty();
    assert!(document.UpdateOverscrollCommandTargets([id]));
    engine.RecalcStyleForDocument(&mut owner).unwrap();
    let document = owner.GetDocument();
    let restored = document.GeneratedPseudoElement(area, kind).unwrap();
    assert_eq!(document.ResolvedStyleFor(restored).unwrap().ComputedStyle().unwrap().StyleType(), kind);
}

#[test]
fn named_custom_highlight_metadata_survives_translated_update() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><section id=parent><p id=target>target<span id=leaf>leaf</span></p></section>",
    );
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        "#parent::highlight(mark) { color: red } \
         #target::highlight(mark) { background-color: blue }",
    ));
    let target = node(&owner, "target");
    let calls = std::rc::Rc::new(ResolverCalls::default());
    let mut engine = calls.engine(&owner);
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(calls.pseudos.borrow().contains(&(
        owner.GetDocument().ElementHandle(target).unwrap(),
        layout_style::style::computed_style_constants::PseudoId::kPseudoIdHighlight,
    )));

    let stats = engine.TranslatedRuleShadowStats();
    assert_eq!(stats.translated_style_resolver_failures, 0, "{stats:?}");
    let style = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(target)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    let names = style.CustomHighlightNames();
    assert!(!names.is_null());
    let mark = foundation::AtomicString::from_str("mark");
    assert!(unsafe { &*names }.contains(&mark));
    let highlight = style.HighlightData().CustomHighlight(&mark);
    assert!(!highlight.is_null());
    let highlight = unsafe { &*highlight };
    assert_eq!(
        highlight.StyleType(),
        layout_style::style::computed_style_constants::PseudoId::kPseudoIdHighlight
    );
    assert_eq!(highlight.GetCurrentColor(None), Color::FromRGB(0xff, 0, 0));
    // Element::RecalcHighlightStyles leaves unmatched descendants on the
    // inherited highlight data, rather than resolving every document-wide name.
    let leaf = node(&owner, "leaf");
    let leaf_style = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(leaf)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    assert_eq!(
        leaf_style.HighlightData().CustomHighlight(&mark),
        highlight as *const _
    );

    // Highlight matches live in computed style metadata rather than ordinary match
    // signatures. Removing the rule and its ancestor condition together must
    // clear the old highlight even though the current selector no longer matches.
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><style id=sheet>.on p::highlight(mark){color:red}</style><section id=parent class=on><p id=target>target</p></section>",
    );
    let target = node(&owner, "target");
    let parent = node(&owner, "parent");
    let sheet = node(&owner, "sheet");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(!unsafe { &*pointer(&owner, target) }
        .HighlightData()
        .CustomHighlight(&mark)
        .is_null());
    owner.GetDocumentMut().Remove(sheet);
    set_attribute(&mut owner, parent, "class", "off");
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let final_style = unsafe { &*pointer(&owner, target) };
    assert!(final_style.HighlightData().CustomHighlight(&mark).is_null());
    assert!(!final_style.HasPseudoElementStyle(
        layout_style::style::computed_style_constants::PseudoId::kPseudoIdHighlight
    ));
}

#[test]
fn highlight_cache_survives_supported_defined_selector_resolution() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML("<!doctype html><p id=target>target</p>");
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        "#target:defined { color: blue } \
         #target::highlight(mark) { color: red }",
    ));
    let target = node(&owner, "target");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();

    let stats = engine.TranslatedRuleShadowStats();
    assert_eq!(stats.translated_style_resolver_failures, 0, "{stats:?}");
    let style = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(target)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    let mark = foundation::AtomicString::from_str("mark");
    assert!(style.HasPseudoElementStyle(
        layout_style::style::computed_style_constants::PseudoId::kPseudoIdHighlight
    ));
    let highlight = style.HighlightData().CustomHighlight(&mark);
    assert!(!highlight.is_null());
    assert_eq!(
        unsafe { &*highlight }.GetCurrentColor(None),
        Color::FromRGB(0xff, 0, 0)
    );
}

#[test]
fn webkit_any_selector_stays_on_the_authoritative_translated_path() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><p id=target class=hit>target</p><a id=link href=#>link</a>",
    );
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        "#target:-webkit-any(.hit, .miss) { width: 41px } \
         #link:is(:-webkit-any-link, .miss) { height: 43px }",
    ));
    let target = node(&owner, "target");
    let link = node(&owner, "link");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();

    let stats = engine.TranslatedRuleShadowStats();
    assert_eq!(stats.translated_style_resolver_failures, 0, "{stats:?}");
    let style = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(target)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    assert_eq!(style.Width().Pixels(), 41.0);
    let link_style = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(link)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    assert_eq!(link_style.Height().Pixels(), 43.0);
}

#[test]
fn internal_text_field_uses_typed_input_type_and_invalidates_on_type_change() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML("<!doctype html><input id=target type=EMAIL>");
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        "#target:-internal-text-field { opacity: .4 }",
    ));
    let target = node(&owner, "target");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();

    let first = engine.TranslatedRuleShadowStats();
    assert_eq!(first.translated_style_resolver_failures, 0, "{first:?}");
    let style = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(target)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    assert_eq!(style.Opacity(), 0.4);

    // HTML input types are ASCII-case-insensitive enumerated values. Changing
    // the typed owner also invalidates pseudo-class matching for this node.
    set_attribute(&mut owner, target, "type", "checkbox");
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let style = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(target)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    assert_eq!(style.Opacity(), 1.0);
}

#[test]
fn form_state_pseudos_consume_typed_capabilities_and_live_value_state() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><input id=hidden type=HIDDEN required>\
         <input id=date type=DATE><input id=placeholder placeholder=''>\
         <textarea id=plain></textarea><fieldset id=fieldset></fieldset>",
    );
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        "#hidden:optional { opacity:.2 } #hidden:required { opacity:.8 } \
         #date:read-write { opacity:.3 } #date:read-only { opacity:.6 } \
         #placeholder:placeholder-shown { opacity:.4 } \
         #fieldset:optional { opacity:.7 }",
    ));
    let hidden = node(&owner, "hidden");
    let date = node(&owner, "date");
    let placeholder = node(&owner, "placeholder");
    let fieldset = node(&owner, "fieldset");
    let plain = node(&owner, "plain");
    let opacity = |owner: &dom::DOM, element| unsafe {
        (&*owner
            .GetDocument()
            .ResolvedStyleFor(element)
            .unwrap()
            .computed_style_owner
            .Get())
            .Opacity()
    };
    // This selector fixture has no Page font cache for the date editor.
    // Page tests exercise native text measurement with its cache attached.
    let mut engine = StyleEngine::for_document(
        std::rc::Rc::new(icu_text::UnicodeProvider),
        &owner,
        Default::default(),
        Default::default(),
    );
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();

    let first = engine.TranslatedRuleShadowStats();
    assert_eq!(first.translated_style_resolver_failures, 0, "{first:?}");
    assert_eq!(opacity(&owner, hidden), 0.2);
    assert_eq!(opacity(&owner, date), 0.3);
    assert_eq!(opacity(&owner, placeholder), 0.4);
    assert_eq!(opacity(&owner, fieldset), 1.0);

    // A control without a placeholder edits layout without changing the
    // :placeholder-shown selector state or invalidating unrelated elements.
    owner.GetDocumentMut().SetControlValue(plain, "c".into());
    assert!(!owner.GetDocument().GetDirtyTraverser().Notifications().any(|change| matches!(change,
        dom::style_state::StyleChange::Node(index) | dom::style_state::StyleChange::PlaceholderShown(index) if *index == plain)));
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(opacity(&owner, placeholder), 0.4);

    set_attribute(&mut owner, hidden, "type", "text");
    set_attribute(&mut owner, date, "readonly", "");
    owner
        .GetDocumentMut()
        .SetControlValue(placeholder, "entered".into());
    assert!(owner.GetDocument().GetDirtyTraverser().Notifications().any(
        |change| *change == dom::style_state::StyleChange::PlaceholderShown(placeholder)
    ));
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(opacity(&owner, hidden), 0.8);
    assert_eq!(opacity(&owner, date), 0.6);
    assert_eq!(opacity(&owner, placeholder), 1.0);
}

fn select_engine(owner: &dom::DOM) -> StyleEngine {
    let inputs = std::rc::Rc::new(crate::embedder::StyleEnvironment::default());
    // The size=1 select creates a native menu-list inner during recalc.
    // This test document has no platform arrow image and uses unit scale.
    inputs.SetTheme(layout_style::style::menu_list_inner_style::MenuListNativeThemeMetrics {
        scrollbar_up_arrow_width_dip: 0,
        window_to_viewport_scale: 1.0,
    });
    StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), owner, inputs, Default::default())
}

#[test]
fn disabled_form_owner_propagates_through_fieldset_legend_and_select_groups() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><fieldset id=fieldset disabled>\
           <legend><input id=legend-exempt></legend>\
           <legend><input id=second-legend></legend>\
           <input id=blocked>\
           <select id=nested-select><optgroup id=group><option id=option>one</option></optgroup></select>\
         </fieldset>\
         <select id=outer-select disabled><optgroup><option id=outer-option>two</option></optgroup></select>",
    );
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        "#fieldset:disabled{opacity:.11} #legend-exempt:enabled{opacity:.22} \
         #second-legend:disabled{opacity:.33} #blocked:disabled{opacity:.44} \
         #group:disabled{opacity:.55} #option:disabled{opacity:.66} \
         #outer-option:disabled{opacity:.77} #blocked:enabled{opacity:.84} \
         #group:enabled{opacity:.85} #option:enabled{opacity:.86} \
         #outer-option:enabled{opacity:.87}",
    ));
    let fieldset = node(&owner, "fieldset");
    let exempt = node(&owner, "legend-exempt");
    let second = node(&owner, "second-legend");
    let blocked = node(&owner, "blocked");
    let group = node(&owner, "group");
    let option = node(&owner, "option");
    let outer_select = node(&owner, "outer-select");
    let outer_option = node(&owner, "outer-option");
    let opacity = |owner: &dom::DOM, element| unsafe {
        (&*owner
            .GetDocument()
            .ResolvedStyleFor(element)
            .unwrap()
            .computed_style_owner
            .Get())
            .Opacity()
    };
    let mut engine = select_engine(&owner);
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();

    assert_eq!(opacity(&owner, fieldset), 0.11);
    assert_eq!(opacity(&owner, exempt), 0.22);
    assert_eq!(opacity(&owner, second), 0.33);
    assert_eq!(opacity(&owner, blocked), 0.44);
    assert_eq!(opacity(&owner, group), 0.55);
    assert_eq!(opacity(&owner, option), 0.66);
    assert_eq!(opacity(&owner, outer_option), 0.77);

    owner
        .GetDocumentMut()
        .RemoveAttributeDefault(fieldset, "disabled");
    owner
        .GetDocumentMut()
        .RemoveAttributeDefault(outer_select, "disabled");
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(opacity(&owner, blocked), 0.84);
    assert_eq!(opacity(&owner, group), 0.85);
    assert_eq!(opacity(&owner, option), 0.86);
    assert_eq!(opacity(&owner, outer_option), 0.87);

    set_attribute(&mut owner, group, "disabled", "");
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(opacity(&owner, group), 0.55);
    assert_eq!(opacity(&owner, option), 0.66);
}

#[test]
fn ua_list_box_and_datalist_pseudos_use_dom_owned_state_and_invalidation() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html>\
         <select id=list multiple><option>one</option></select>\
         <select id=menu multiple size=1><option>two</option></select>\
         <input id=range type=range list=choices>\
         <input id=password type=password list=choices>\
         <datalist id=choices><option value=one></datalist>",
    );
    let ua = crate::ParseUserAgentCSS(
        "select:-internal-list-box { opacity:.21 } \
         input:-internal-has-datalist { opacity:.31 }",
    );
    let list = node(&owner, "list");
    let menu = node(&owner, "menu");
    let range = node(&owner, "range");
    let password = node(&owner, "password");
    let datalist = node(&owner, "choices");
    let opacity = |owner: &dom::DOM, element| unsafe {
        (&*owner
            .GetDocument()
            .ResolvedStyleFor(element)
            .unwrap()
            .computed_style_owner
            .Get())
            .Opacity()
    };
    let mut engine = select_engine(&owner);
    engine.UpdateWith(&mut owner, &media(), &[ua.clone()]).unwrap();

    let first = engine.TranslatedRuleShadowStats();
    assert_eq!(first.translated_style_resolver_failures, 0, "{first:?}");
    assert_eq!(opacity(&owner, list), 0.21);
    assert_eq!(opacity(&owner, menu), 1.0);
    assert_eq!(opacity(&owner, range), 0.31);
    assert_eq!(opacity(&owner, password), 1.0);

    owner
        .GetDocumentMut()
        .RemoveAttributeDefault(list, "multiple");
    set_attribute(&mut owner, menu, "size", "2");
    set_attribute(&mut owner, datalist, "id", "renamed");
    engine.UpdateWith(&mut owner, &media(), &[ua.clone()]).unwrap();
    assert_eq!(opacity(&owner, list), 1.0);
    assert_eq!(opacity(&owner, menu), 0.21);
    assert_eq!(opacity(&owner, range), 1.0);

    set_attribute(&mut owner, range, "list", "renamed");
    engine.UpdateWith(&mut owner, &media(), &[ua]).unwrap();
    assert_eq!(opacity(&owner, range), 0.31);
}

#[test]
fn autofill_pseudos_use_live_form_control_state_and_suggested_value_producer() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML("<!doctype html><input id=field>");
    let ua = crate::ParseUserAgentCSS(
        "#field:autofill { opacity:.11 } \
         #field:-webkit-autofill { height:12px } \
         #field:-internal-autofill-previewed { width:21px } \
         #field:-internal-autofill-selected { width:31px }",
    );
    let field = node(&owner, "field");
    let opacity = |owner: &dom::DOM| unsafe { &*pointer(owner, field) }.Opacity();
    let width = |owner: &dom::DOM| unsafe { &*pointer(owner, field) }.Width();
    let height = |owner: &dom::DOM| unsafe { &*pointer(owner, field) }.Height();
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[ua.clone()]).unwrap();
    assert_eq!(opacity(&owner), 1.0);
    assert!(width(&owner).IsAuto());

    // HTMLInputElement::SetSuggestedValue is the source producer of
    // WebAutofillState::kPreviewed at the fixed Chromium revision.
    owner
        .GetDocumentMut()
        .SetSuggestedValue(field, Some("preview".into()));
    engine.UpdateWith(&mut owner, &media(), &[ua.clone()]).unwrap();
    let previewed = engine.TranslatedRuleShadowStats();
    assert_eq!(
        previewed.translated_style_resolver_failures, 0,
        "{previewed:?}"
    );
    assert_eq!(opacity(&owner), 0.11);
    assert_eq!(width(&owner).Pixels(), 21.0);
    assert_eq!(height(&owner).Pixels(), 12.0);

    owner.GetDocumentMut().SetAutofillValue(
        field,
        "filled".into(),
        dom::DOMAutofillState::kAutofilled,
    );
    engine.UpdateWith(&mut owner, &media(), &[ua.clone()]).unwrap();
    assert_eq!(opacity(&owner), 0.11);
    assert_eq!(width(&owner).Pixels(), 31.0);
    assert_eq!(height(&owner).Pixels(), 12.0);

    // Ordinary value assignment uses the source default kNotFilled state and
    // invalidates all four pseudo classes through the one state owner.
    owner
        .GetDocumentMut()
        .SetControlValue(field, "script-value".into());
    engine.UpdateWith(&mut owner, &media(), &[ua]).unwrap();
    assert_eq!(opacity(&owner), 1.0);
    assert!(width(&owner).IsAuto());
    assert!(height(&owner).IsAuto());
}

#[test]
fn select_suggested_option_retains_identity_and_clears_on_option_lifecycle() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><select id=field><option id=one value=one>One</option>\
         <option id=two value=two>Two</option></select>",
    );
    let ua = crate::ParseUserAgentCSS(
        "#field:autofill { height:11px } \
         #field:-webkit-autofill { min-width:12px } \
         #field:-internal-autofill-previewed { opacity:.21 } \
         #field:-internal-autofill-selected { opacity:.31 }",
    );
    let field = node(&owner, "field");
    let one = node(&owner, "one");
    let two = node(&owner, "two");
    let opacity = |owner: &dom::DOM| unsafe { &*pointer(owner, field) }.Opacity();
    let mut engine = select_engine(&owner);

    owner
        .GetDocumentMut()
        .SetSuggestedValue(field, Some("two".into()));
    engine.UpdateWith(&mut owner, &media(), &[ua.clone()]).unwrap();
    let previewed = engine.TranslatedRuleShadowStats();
    assert_eq!(
        previewed.translated_style_resolver_failures, 0,
        "{previewed:?}"
    );
    assert_eq!(owner.GetDocument().SelectSuggestedOption(field), Some(two));
    assert_eq!(owner.GetDocument().SuggestedValue(field), Some("two"));
    assert_eq!(opacity(&owner), 0.21);

    // The owner is the option, so changing its value updates SuggestedValue
    // without losing preview state.
    set_attribute(&mut owner, two, "value", "renamed");
    assert_eq!(owner.GetDocument().SelectSuggestedOption(field), Some(two));
    assert_eq!(owner.GetDocument().SuggestedValue(field), Some("renamed"));
    engine.UpdateWith(&mut owner, &media(), &[ua.clone()]).unwrap();
    assert_eq!(opacity(&owner), 0.21);

    // OptionRemoved compares the retained pointer, clears kPreviewed, and
    // publishes a style invalidation on the owning select.
    owner.GetDocumentMut().Remove(two);
    engine.UpdateWith(&mut owner, &media(), &[ua.clone()]).unwrap();
    assert_eq!(owner.GetDocument().SelectSuggestedOption(field), None);
    assert_eq!(opacity(&owner), 1.0);

    owner
        .GetDocumentMut()
        .SetSuggestedValue(field, Some("one".into()));
    owner.GetDocumentMut().SetControlValue(field, "one".into());
    engine.UpdateWith(&mut owner, &media(), &[ua.clone()]).unwrap();
    assert_eq!(owner.GetDocument().SelectSuggestedOption(field), None);
    assert_eq!(opacity(&owner), 1.0);

    owner.GetDocumentMut().SetAutofillValue(
        field,
        "one".into(),
        dom::DOMAutofillState::kAutofilled,
    );
    engine.UpdateWith(&mut owner, &media(), &[ua.clone()]).unwrap();
    assert_eq!(opacity(&owner), 0.31);

    // The option is already dirty from the earlier value/autofill selection,
    // so changing defaultSelected does not change live selectedness or clear
    // the select's autofill state.
    set_attribute(&mut owner, one, "selected", "");
    engine.UpdateWith(&mut owner, &media(), &[ua]).unwrap();
    assert_eq!(opacity(&owner), 0.31);
}

#[test]
fn default_pseudo_uses_content_defaults_and_tree_order_default_button_owner() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><form id=form><input id=check type=checkbox checked>\
         <select><option id=option selected>one</option></select>\
         <input id=first type=submit><button id=second>submit</button></form>",
    );
    let ua = crate::ParseUserAgentCSS(
        "#check:default { opacity:.17 } #option:default { width:13px } \
         #first:default { height:19px } #second:default { height:23px }",
    );
    let check = node(&owner, "check");
    let option = node(&owner, "option");
    let first = node(&owner, "first");
    let second = node(&owner, "second");
    // :default for checkables observes the content attribute rather than the
    // live checkedness owner consumed by :checked.
    owner.GetDocumentMut().SetControlChecked(check, false);
    let mut engine = select_engine(&owner);
    engine.UpdateWith(&mut owner, &media(), &[ua.clone()]).unwrap();
    let first_update = engine.TranslatedRuleShadowStats();
    assert_eq!(
        first_update.translated_style_resolver_failures, 0,
        "{first_update:?}"
    );
    assert_eq!(unsafe { &*pointer(&owner, check) }.Opacity(), 0.17);
    assert_eq!(unsafe { &*pointer(&owner, option) }.Width().Pixels(), 13.0);
    assert_eq!(unsafe { &*pointer(&owner, first) }.Height().Pixels(), 19.0);
    assert!(unsafe { &*pointer(&owner, second) }.Height().IsAuto());

    // Changing the first submit control's type moves :default to the next
    // successful submit button without mutating that button itself.
    set_attribute(&mut owner, first, "type", "button");
    engine.UpdateWith(&mut owner, &media(), &[ua]).unwrap();
    assert!(unsafe { &*pointer(&owner, first) }.Height().IsAuto());
    assert_eq!(unsafe { &*pointer(&owner, second) }.Height().Pixels(), 23.0);
}

#[test]
fn checked_option_sees_first_insert_after_reading_empty_collection() {
    use dom::style_document::{IStyleDocument, StyleNodeState};

    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML("<!doctype html><select id=select></select>");
    let select = node(&owner, "select");
    let option = owner
        .GetDocumentMut()
        .CreateElementDefault(dom::DOMNamespace::kHTML, "option".into());
    let document = owner.GetDocumentMut();
    assert!(document.SelectOptionNodeIds(select).is_empty());
    document.AppendChild(select, option);
    assert!(document.OptionSelected(option));
    assert!(IStyleDocument::Query(document, option).Has(StyleNodeState::Selected));

    let mut engine = select_engine(&owner);
    let ua = crate::ParseUserAgentCSS("option:checked { opacity:.37 }");
    engine.UpdateWith(&mut owner, &media(), &[ua]).unwrap();
    assert_eq!(unsafe { &*pointer(&owner, option) }.Opacity(), 0.37);
}

#[test]
fn checked_option_uses_live_selectedness_dirty_state_and_select_lifecycle() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><select id=select multiple>\
         <option id=one value=one selected>one</option>\
         <option id=two value=two selected>two</option>\
         <option id=three value=three>three</option></select>",
    );
    let ua = crate::ParseUserAgentCSS(
        "#one:checked { opacity:.11 } #two:checked { opacity:.22 } \
         #three:checked { opacity:.33 }",
    );
    let select = node(&owner, "select");
    let one = node(&owner, "one");
    let two = node(&owner, "two");
    let three = node(&owner, "three");
    let opacity = |owner: &dom::DOM, option| unsafe { (&*pointer(owner, option)).Opacity() };
    let mut engine = select_engine(&owner);
    engine.UpdateWith(&mut owner, &media(), &[ua.clone()]).unwrap();
    let initial = engine.TranslatedRuleShadowStats();
    assert_eq!(initial.translated_style_resolver_failures, 0, "{initial:?}");
    assert_eq!(opacity(&owner, one), 0.11);
    assert_eq!(opacity(&owner, two), 0.22);
    assert_eq!(opacity(&owner, three), 1.0);

    // IDL selectedness becomes dirty. Removing defaultSelected must not
    // overwrite the live false state.
    owner.GetDocumentMut().SetOptionSelected(one, false);
    owner
        .GetDocumentMut()
        .RemoveAttributeDefault(one, "selected");
    owner.GetDocumentMut().SetOptionSelected(three, true);
    engine.UpdateWith(&mut owner, &media(), &[ua.clone()]).unwrap();
    assert!(owner.GetDocument().OptionSelectionIsDirty(one));
    assert_eq!(opacity(&owner, one), 1.0);
    assert_eq!(opacity(&owner, two), 0.22);
    assert_eq!(opacity(&owner, three), 0.33);

    // Switching to single select preserves the first selected option and
    // clears later live selectedness without clearing its dirty bit.
    owner
        .GetDocumentMut()
        .RemoveAttributeDefault(select, "multiple");
    engine.UpdateWith(&mut owner, &media(), &[ua.clone()]).unwrap();
    assert_eq!(opacity(&owner, two), 0.22);
    assert_eq!(opacity(&owner, three), 1.0);
    assert!(owner.GetDocument().OptionSelectionIsDirty(three));

    // Removing the selected option runs the single-select reset algorithm;
    // the first enabled option becomes selected even though it is dirty.
    owner.GetDocumentMut().Remove(two);
    assert!(owner.GetDocument().OptionSelected(one));
    engine.UpdateWith(&mut owner, &media(), &[ua.clone()]).unwrap();
    assert_eq!(opacity(&owner, one), 0.11);
    assert_eq!(opacity(&owner, three), 1.0);

    // Setting select.value uses SelectOptionByValue: it selects the matching
    // option, makes it dirty, and deselects the previous option.
    owner
        .GetDocumentMut()
        .SetControlValue(select, "three".into());
    engine.UpdateWith(&mut owner, &media(), &[ua]).unwrap();
    assert_eq!(opacity(&owner, one), 1.0);
    assert_eq!(opacity(&owner, three), 0.33);
    assert_eq!(owner.GetDocument().ControlValue(select), "three");
}

#[test]
fn internal_multi_select_focus_uses_canonical_option_owner() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><select id=list multiple size=4>\
         <option id=first selected>one</option><option id=second>two</option></select>",
    );
    let ua = crate::ParseUserAgentCSS(
        "select:-internal-list-box:focus-visible option:-internal-multi-select-focus { opacity:.41 }",
    );
    let list = node(&owner, "list");
    let first = node(&owner, "first");
    let second = node(&owner, "second");
    let list_id = owner.GetDocument().ElementHandle(list).unwrap();
    let opacity = |owner: &dom::DOM, element| unsafe { (&*pointer(owner, element)).Opacity() };
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    let second_active = dom::UserInteractionState {
        focused_element: Some(list_id),
        focus_visible_element: Some(list_id),
        ..Default::default()
    };
    // This fixture has no FocusController. Element::SetFocused stores
    // the select's DOM focus separately from the active option (element.cc:8615).
    owner.GetDocumentMut().StoreElementFocused(list, true);
    owner
        .GetDocumentMut()
        .SetOptionMultiSelectFocused(second, true);
    let document = owner.GetDocument();
    assert!(document.IsElementFocused(list));
    assert!(document.OptionMultiSelectFocused(second));
    assert!(!document.OptionMultiSelectFocused(first));
    engine
        .SetUserInteractionState(owner.GetDocumentMut(), second_active)
        .unwrap();
    engine.UpdateWith(&mut owner, &media(), &[ua.clone()]).unwrap();

    let active = engine.TranslatedRuleShadowStats();
    assert_eq!(active.translated_style_resolver_failures, 0, "{active:?}");
    assert!(active.translated_style_resolver_applied >= 1, "{active:?}");
    assert_eq!(opacity(&owner, first), 1.0);
    assert_eq!(opacity(&owner, second), 0.41);

    owner
        .GetDocumentMut()
        .SetOptionMultiSelectFocused(second, false);
    owner
        .GetDocumentMut()
        .SetOptionMultiSelectFocused(first, true);
    engine
        .SetUserInteractionState(
            owner.GetDocumentMut(),
            dom::UserInteractionState {
                focused_element: Some(list_id),
                focus_visible_element: Some(list_id),
                ..Default::default()
            },
        )
        .unwrap();
    engine.UpdateWith(&mut owner, &media(), &[ua]).unwrap();
    assert_eq!(opacity(&owner, first), 0.41);
    assert_eq!(opacity(&owner, second), 1.0);
}

#[test]
fn internal_spatial_navigation_focus_is_disabled_for_ordinary_selects() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><select id=menu><option id=menu-option>one</option></select>\
         <select id=list size=4><option id=list-option>two</option></select>\
         <select id=multiple multiple><optgroup label=group>\
         <option id=multiple-option>three</option></optgroup></select>\
         <option id=unowned>four</option>",
    );
    let ua = crate::ParseUserAgentCSS("option:-internal-spatial-navigation-focus { opacity:.41 }");
    let mut engine = select_engine(&owner);
    for focus in [None, Some("menu"), Some("list"), Some("multiple")] {
        let focused_element = focus.and_then(|id| owner.GetDocument().ElementHandle(node(&owner, id)));
        engine
            .SetUserInteractionState(
                owner.GetDocumentMut(),
                dom::UserInteractionState {
                    focused_element,
                    focus_visible_element: focused_element,
                    ..Default::default()
                },
            )
            .unwrap();
        engine.UpdateWith(&mut owner, &media(), &[ua.clone()]).unwrap();
        for id in ["menu-option", "list-option", "multiple-option", "unowned"] {
            assert_eq!(
                unsafe { (&*pointer(&owner, node(&owner, id))).Opacity() },
                1.0,
                "{id}, focus={focus:?}"
            );
        }
        let stats = engine.TranslatedRuleShadowStats();
        assert_eq!(stats.translated_style_resolver_failures, 0, "{stats:?}");
    }
}

#[test]
fn spatial_navigation_policy_rejects_unimplemented_enabled_mode() {
    use crate::selector_document::{SelectorQueryError, SpatialNavigationPolicy};
    assert_eq!(
        SpatialNavigationPolicy::try_from(false).unwrap(),
        SpatialNavigationPolicy::Disabled
    );
    assert!(matches!(
        SpatialNavigationPolicy::try_from(true),
        Err(SelectorQueryError::Unsupported(_))
    ));
}

/// Record the inputs that each selected implementation receives, then
/// exercise the production algorithms on the very same batch.
#[derive(Clone, Default)]
struct InvalidationBatches {
    traversal: std::rc::Rc<std::cell::RefCell<Vec<Vec<dom::Node>>>>,
    rules: std::rc::Rc<std::cell::RefCell<Vec<RuleSetBatch>>>,
}

struct RuleSetBatch {
    document: bool,
    media: bool,
    scopes: Vec<dom::Node>,
    new_owners: Vec<u64>,
}

impl IInvalidationTraversalEngine for InvalidationBatches {
    fn Invalidate(&self, context: &mut crate::embedder::InvalidationTraversalContext<'_>) {
        self.traversal.borrow_mut().push(context.PendingNodes().collect());
        crate::embedder::InvalidationTraversalEngine.Invalidate(context);
    }
}

impl IRuleSetInvalidationEngine for InvalidationBatches {
    fn InvalidateForRuleSetChanges(&self, context: &mut crate::embedder::RuleSetInvalidationContext<'_>) {
        self.rules.borrow_mut().push(RuleSetBatch {
            document: context.DocumentRulesChanged(),
            media: context.MediaRulesChanged(),
            scopes: context.ChangedTreeScopes().collect(),
            new_owners: context.ChangedSheetSlots()
                .filter_map(|(_, sheet)| sheet.map(|s| s.Identity()))
                .collect(),
        });
        crate::embedder::RuleSetInvalidationEngine.InvalidateForRuleSetChanges(context);
    }
}

impl InvalidationBatches {
    fn engine(&self, owner: &dom::DOM) -> StyleEngine {
        use crate::embedder::{StyleComponents, StyleInvalidationEngine};
        let invalidation = StyleInvalidationEngine::new(
            Box::new(self.clone()),
            Box::new(self.clone()),
        );
        StyleEngine::for_document(
            std::rc::Rc::new(icu_text::UnicodeProvider),
            owner,
            Default::default(),
            StyleComponents {
                invalidation: std::rc::Rc::new(invalidation),
                ..Default::default()
            },
        )
    }
}

#[test]
fn hover_and_active_follow_flat_tree_chain_label_and_top_layer_boundary() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html>\
         <div id=outer><label id=label for=control><span id=hit>hit</span></label>\
         <input id=control></div>\
         <div id=top-parent><dialog id=dialog><span id=modal-hit>modal</span></dialog></div>",
    );
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        "#outer:hover #hit{width:42px} #outer:hover{opacity:.11} #label:hover{opacity:.12} #control:hover{opacity:.13}\
         #outer:active{opacity:.21} #label:active{opacity:.22} #control:active{opacity:.23}\
         #top-parent:hover{opacity:.31} #dialog:hover{opacity:.32} #modal-hit:hover{opacity:.33}",
    ));
    let outer = node(&owner, "outer");
    let label = node(&owner, "label");
    let control = node(&owner, "control");
    let hit = node(&owner, "hit");
    let top_parent = node(&owner, "top-parent");
    let dialog = node(&owner, "dialog");
    let modal_hit = node(&owner, "modal-hit");
    owner.GetDocumentMut().ShowModalDialog(dialog);
    let hit_id = owner.GetDocument().ElementHandle(hit).unwrap();
    let modal_hit_id = owner.GetDocument().ElementHandle(modal_hit).unwrap();
    let opacity = |owner: &dom::DOM, element| unsafe { (&*pointer(owner, element)).Opacity() };
    let batches = InvalidationBatches::default();
    let mut engine = batches.engine(&owner);

    engine
        .SetUserInteractionState(
            owner.GetDocumentMut(),
            dom::UserInteractionState {
                hover_element: Some(hit_id),
                ..Default::default()
            },
        )
        .unwrap();
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let stats = engine.TranslatedRuleShadowStats();
    assert_eq!(stats.translated_style_resolver_failures, 0, "{stats:?}");
    assert_eq!(opacity(&owner, outer), 0.11);
    assert_eq!(opacity(&owner, label), 0.12);
    assert_eq!(opacity(&owner, control), 0.13);
    assert_eq!(width(&owner, hit), 42.0);
    assert!(batches.traversal.take().is_empty(), "full recalc skips traversal");

    engine
        .SetUserInteractionState(
            owner.GetDocumentMut(),
            dom::UserInteractionState {
                hover_element: Some(modal_hit_id),
                ..Default::default()
            },
        )
        .unwrap();
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(opacity(&owner, top_parent), 1.0);
    assert_eq!(opacity(&owner, dialog), 0.32);
    assert_eq!(opacity(&owner, modal_hit), 0.33);
    assert!(batches.traversal.take().iter().flatten().any(|&node| node == owner.GetDocument().NodeHandle(outer)));
    assert!(unsafe { &*pointer(&owner, hit) }.Width().IsAuto());

    engine
        .SetUserInteractionState(
            owner.GetDocumentMut(),
            dom::UserInteractionState {
                active_element: Some(hit_id),
                ..Default::default()
            },
        )
        .unwrap();
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(opacity(&owner, outer), 0.21);
    assert_eq!(opacity(&owner, label), 0.22);
    assert_eq!(opacity(&owner, control), 0.23);
}

#[test]
fn indeterminate_uses_live_checkbox_radio_group_and_progress_dom_state() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html>\
         <input id=check type=checkbox>\
         <input id=radio-a type=radio name=group>\
         <input id=radio-b type=radio name=group>\
         <progress id=pending></progress>\
         <progress id=determinate value=.5></progress>",
    );
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        "#check:indeterminate{opacity:.11} \
         #radio-a:indeterminate{opacity:.21} \
         #radio-b:indeterminate{opacity:.22} \
         #pending:indeterminate{opacity:.31} \
         #determinate:indeterminate{opacity:.32}",
    ));
    let check = node(&owner, "check");
    let radio_a = node(&owner, "radio-a");
    let radio_b = node(&owner, "radio-b");
    let pending = node(&owner, "pending");
    let determinate = node(&owner, "determinate");
    let opacity = |owner: &dom::DOM, element| unsafe {
        (&*owner
            .GetDocument()
            .ResolvedStyleFor(element)
            .unwrap()
            .computed_style_owner
            .Get())
            .Opacity()
    };
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();

    let first = engine.TranslatedRuleShadowStats();
    assert_eq!(first.translated_style_resolver_failures, 0, "{first:?}");
    assert_eq!(opacity(&owner, check), 1.0);
    assert_eq!(opacity(&owner, radio_a), 0.21);
    assert_eq!(opacity(&owner, radio_b), 0.22);
    assert_eq!(opacity(&owner, pending), 0.31);
    assert_eq!(opacity(&owner, determinate), 1.0);

    owner.GetDocumentMut().SetControlIndeterminate(check, true);
    owner.GetDocumentMut().SetControlChecked(radio_a, true);
    set_attribute(&mut owner, pending, "value", ".25");
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(opacity(&owner, check), 0.11);
    assert_eq!(opacity(&owner, radio_a), 1.0);
    assert_eq!(opacity(&owner, radio_b), 1.0);
    assert_eq!(opacity(&owner, pending), 1.0);

    owner.GetDocumentMut().SetControlChecked(radio_a, false);
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(opacity(&owner, radio_a), 0.21);
    assert_eq!(opacity(&owner, radio_b), 0.22);
}

#[test]
fn top_layer_selectors_use_dialog_and_popover_lifecycle_state() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><dialog id=dialog open></dialog><div id=popover popover></div>",
    );
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        "#dialog:modal{opacity:.11}#popover:popover-open{opacity:.21}",
    ));
    let ua = crate::ParseUserAgentCSS(
        "#dialog:-internal-dialog-in-top-layer{width:11px}\
         #popover:-internal-popover-in-top-layer{width:21px}",
    );
    let dialog = node(&owner, "dialog");
    let popover = node(&owner, "popover");
    // Standalone Style has no Interaction attribute hook. Register the
    // empty popover attribute as Auto, leaving show/hide to Document.
    let popover_id = owner.GetDocument().Node(popover).Id();
    owner
        .GetDocumentMut()
        .PopupLifecycleStateMut()
        .popovers
        .entry(popover_id)
        .or_default()
        .popover_type = dom::popup_state::PopoverValueType::Auto;
    assert!(!owner.GetDocument().PopoverOpen(popover));
    let opacity = |owner: &dom::DOM, element| unsafe {
        (&*owner
            .GetDocument()
            .ResolvedStyleFor(element)
            .unwrap()
            .computed_style_owner
            .Get())
            .Opacity()
    };
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[ua.clone()]).unwrap();

    // The content attribute opens a non-modal dialog; it does not put it in
    // the top layer and must not approximate either selector state.
    assert_eq!(opacity(&owner, dialog), 1.0);
    assert!(unsafe { &*pointer(&owner, dialog) }.Width().IsAuto());
    owner
        .GetDocumentMut()
        .RemoveAttributeDefault(dialog, "open");
    owner.GetDocumentMut().ShowModalDialog(dialog);
    owner.GetDocumentMut().ShowPopover(popover);
    engine.UpdateWith(&mut owner, &media(), &[ua.clone()]).unwrap();

    let active = engine.TranslatedRuleShadowStats();
    assert_eq!(active.translated_style_resolver_failures, 0, "{active:?}");
    assert_eq!(opacity(&owner, dialog), 0.11);
    assert_eq!(opacity(&owner, popover), 0.21);
    assert_eq!(width(&owner, dialog), 11.0);
    assert_eq!(width(&owner, popover), 21.0);

    owner.GetDocumentMut().CloseDialog(dialog);
    owner.GetDocumentMut().HidePopover(popover);
    engine.UpdateWith(&mut owner, &media(), &[ua]).unwrap();
    assert_eq!(opacity(&owner, dialog), 1.0);
    assert_eq!(opacity(&owner, popover), 1.0);
    assert!(unsafe { &*pointer(&owner, dialog) }.Width().IsAuto());
    assert!(unsafe { &*pointer(&owner, popover) }.Width().IsAuto());
}

#[test]
fn internal_is_html_uses_document_type_not_element_namespace() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><html><body><table id=table></table></body></html>",
    );
    let table = node(&owner, "table");
    let form = owner
        .GetDocumentMut()
        .CreateElementDefault(dom::persistent_document::DOMNamespace::kHTML, "form".into());
    owner.GetDocumentMut().AppendChild(table, form);
    let ua = crate::ParseUserAgentCSS(
        ":-webkit-any(table, thead, tbody, tfoot, tr) > form:-internal-is-html {\
           display:none !important\
         }",
    );
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[ua.clone()]).unwrap();

    let html = engine.TranslatedRuleShadowStats();
    assert_eq!(html.translated_style_resolver_failures, 0, "{html:?}");
    assert!(owner.GetDocument().ResolvedStyleFor(form).is_none());
    engine
        .EnsureComputedStyle(owner.GetDocumentMut(), &media(), &[ua.clone()], form)
        .unwrap();
    assert_eq!(
        unsafe { &*pointer(&owner, form) }.Display(),
        EDisplay::kNone
    );

    // XHTML uses the HTML namespace in an XML Document. The internal pseudo
    // follows Document::IsHTMLDocument(), not the element namespace.
    let root = owner.GetDocument().Root();
    owner
        .GetDocumentMut()
        .SetDocumentType(root, dom::persistent_document::DOMDocumentType::kXML);
    engine.UpdateWith(&mut owner, &media(), &[ua]).unwrap();
    assert_ne!(
        unsafe { &*pointer(&owner, form) }.Display(),
        EDisplay::kNone
    );
}

#[test]
fn internal_select_contains_input_tracks_associated_dom_descendants() {
    let _heap = foundation::LayoutHeapScope::new();
    // HTMLSelectElement counts associated inputs only with FilterableSelect
    // enabled. Bind that feature before constructing the first select.
    let mut owner = html_parser::html_parser::ParseHTML("<!doctype html><body id=body></body>");
    let body = node(&owner, "body");
    owner.GetDocumentMut().InstallSelectSourceFeatures(dom::persistent_document::DOMSelectSourceFeatures {
        filterable_select: true,
        ..Default::default()
    });
    let select = owner.GetDocumentMut().CreateElementDefault(
        dom::persistent_document::DOMNamespace::kHTML, "select".into(),
    );
    set_attribute(&mut owner, select, "id", "select");
    set_attribute(&mut owner, select, "multiple", "");
    owner.GetDocumentMut().AppendChild(body, select);
    let wrapper = owner
        .GetDocumentMut()
        .CreateElementDefault(dom::persistent_document::DOMNamespace::kHTML, "div".into());
    let input = owner.GetDocumentMut().CreateElementDefault(
        dom::persistent_document::DOMNamespace::kHTML,
        "input".into(),
    );
    owner.GetDocumentMut().AppendChild(select, wrapper);
    let ua = crate::ParseUserAgentCSS(
        "select:-internal-list-box:-internal-select-contains-input {\
           overflow:clip; display:inline-flex; flex-direction:column\
         }",
    );
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[ua.clone()]).unwrap();
    assert_ne!(
        unsafe { &*pointer(&owner, select) }.Display(),
        EDisplay::kInlineFlex
    );

    owner.GetDocumentMut().AppendChild(wrapper, input);
    engine.UpdateWith(&mut owner, &media(), &[ua.clone()]).unwrap();
    let inserted = engine.TranslatedRuleShadowStats();
    assert_eq!(
        inserted.translated_style_resolver_failures, 0,
        "{inserted:?}"
    );
    assert_eq!(
        unsafe { &*pointer(&owner, select) }.Display(),
        EDisplay::kInlineFlex
    );

    owner.GetDocumentMut().Remove(input);
    engine.UpdateWith(&mut owner, &media(), &[ua]).unwrap();
    assert_ne!(
        unsafe { &*pointer(&owner, select) }.Display(),
        EDisplay::kInlineFlex
    );
}

#[test]
fn internal_select_has_slotted_button_tracks_first_element_child() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML("<!doctype html><select id=select></select>");
    let select = node(&owner, "select");
    let button = owner.GetDocumentMut().CreateElementDefault(
        dom::persistent_document::DOMNamespace::kHTML,
        "button".into(),
    );
    let blocker = owner
        .GetDocumentMut()
        .CreateElementDefault(dom::persistent_document::DOMNamespace::kHTML, "span".into());
    owner.GetDocumentMut().AppendChild(select, button);
    let ua = crate::ParseUserAgentCSS("select:-internal-select-has-slotted-button { opacity:.41 }");
    let opacity = |owner: &dom::DOM| unsafe { (&*pointer(owner, select)).Opacity() };
    let mut engine = select_engine(&owner);
    engine.UpdateWith(&mut owner, &media(), &[ua.clone()]).unwrap();

    let initial = engine.TranslatedRuleShadowStats();
    assert_eq!(initial.translated_style_resolver_failures, 0, "{initial:?}");
    assert_eq!(opacity(&owner), 0.41);

    owner.GetDocumentMut().InsertBefore(select, blocker, button);
    engine.UpdateWith(&mut owner, &media(), &[ua.clone()]).unwrap();
    assert_eq!(opacity(&owner), 1.0);

    owner.GetDocumentMut().Remove(blocker);
    engine.UpdateWith(&mut owner, &media(), &[ua.clone()]).unwrap();
    assert_eq!(opacity(&owner), 0.41);

    set_attribute(&mut owner, select, "multiple", "");
    engine.UpdateWith(&mut owner, &media(), &[ua]).unwrap();
    assert_eq!(opacity(&owner), 1.0);
}

#[test]
fn style_engine_retains_each_typed_stylesheet_revision_without_reparsing() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><style id=sheet-owner></style><div class=item></div>",
    );
    let owner_node_id = owner.GetDocument().Node(node(&owner, "sheet-owner")).Id();
    let mut first = crate::ParseCSS(std::rc::Rc::new(weborigin::URLProvider), ".item { color: red }");
    first.owner_node_id = owner_node_id;
    let first_identity = first.Identity();
    owner.GetDocumentMut().AppendStyleSheet(first);

    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(engine.TypedSheetOwnershipStats(), (1, 0));
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(engine.TypedSheetOwnershipStats(), (1, 0));

    // A same-owner, same-source parse remains a CSSOM no-op. A changed source
    // keeps the stable identity, advances the revision, and transfers the new
    // typed owner instead of asking StyleEngine to parse the projection again.
    let mut unchanged = crate::ParseCSS(std::rc::Rc::new(weborigin::URLProvider), ".item { color: red }");
    unchanged.owner_node_id = owner_node_id;
    owner.GetDocumentMut().AppendStyleSheet(unchanged);
    let retained = owner.GetDocument().ActiveStyleSheets().next().unwrap();
    assert_eq!(
        (retained.Identity(), retained.Revision()),
        (first_identity, 1)
    );

    let mut replacement = crate::ParseCSS(std::rc::Rc::new(weborigin::URLProvider), ".item { color: blue }");
    replacement.owner_node_id = owner_node_id;
    owner.GetDocumentMut().AppendStyleSheet(replacement);
    let retained = owner.GetDocument().ActiveStyleSheets().next().unwrap();
    assert_eq!(
        (retained.Identity(), retained.Revision()),
        (first_identity, 2)
    );
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(engine.TypedSheetOwnershipStats(), (1, 0));

    // Distinct inline owners share contents/RuleSet just as CreateSheet does,
    // while a subsequent CSSOM edit still replaces only that owner's revision.
    let mut owner = html_parser::html_parser::ParseHTML(
        "<style id=a>.item{color:red}</style><style id=b>.item{color:red}</style><div class=item></div>",
    );
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let sheets = owner.GetDocument().ActiveStyleSheets().collect::<Vec<_>>();
    assert_eq!(sheets.len(), 2);
    assert_ne!(sheets[0].Identity(), sheets[1].Identity());
    let contents = |sheet: &cssom::CSSStyleSheet| {
        sheet
            .ParsedBacking::<crate::parsed_style_sheet::ParsedStyleSheet>()
            .unwrap()
    };
    assert!(std::rc::Rc::ptr_eq(
        &contents(sheets[0]),
        &contents(sheets[1])
    ));
    assert_eq!(engine.TranslatedRuleShadowStats().rule_sets_built, 1);
    let mut changed = crate::ParseCSS(std::rc::Rc::new(weborigin::URLProvider), ".item{color:blue}");
    changed.owner_node_id = sheets[1].owner_node_id;
    owner.GetDocumentMut().AppendStyleSheet(changed);
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(engine.TranslatedRuleShadowStats().rule_sets_built, 1);

    // Shared UA owners cross the package boundary without a CSSOM value copy.
    // Replacing one owner, and switching back to borrowed values, must still
    // invalidate the old rules; a raw address/length cache would miss the latter.
    let mut owner = html_parser::html_parser::ParseHTML("<!doctype html><div id=target></div>");
    let target = node(&owner, "target");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    let mut shared = vec![std::rc::Rc::new(crate::ParseUserAgentCSS(
        "div{width:11px}",
    ))];
    engine.UpdateWith(&mut owner, &media(), &shared).unwrap();
    assert_eq!(width(&owner, target), 11.0);
    assert!(
        std::rc::Rc::strong_count(&shared[0]) > 1,
        "retain the supplied sheet owner"
    );
    engine.UpdateWith(&mut owner, &media(), &shared).unwrap();
    assert_eq!(engine.TranslatedRuleShadowStats().rule_sets_built, 0);

    let author = owner.GetDocumentMut().CreateElement(
        dom::persistent_document::DOMNamespace::kHTML,
        "style".into(),
        vec![],
    );
    owner
        .GetDocumentMut()
        .AppendText(author, "#target{height:13px}");
    let root = owner.GetDocument().Node(target).Parent().unwrap();
    owner.GetDocumentMut().AppendChild(root, author);
    engine.UpdateWith(&mut owner, &media(), &shared).unwrap();
    assert!(
        std::rc::Rc::strong_count(&shared[0]) > 1,
        "author changes retain the UA owner too"
    );
    assert_eq!(width(&owner, target), 11.0);

    // Copy-on-write can change attachment metadata without changing the
    // parsed contents identity/revision. The retained owner must be replaced.
    std::rc::Rc::make_mut(&mut shared[0])
        .owner_media_conditions
        .push("(min-width:9999px)".into());
    engine.UpdateWith(&mut owner, &media(), &shared).unwrap();
    assert!(unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(target)
            .unwrap()
            .computed_style_owner
            .Get()
    }
    .Width()
    .IsAuto());
    std::rc::Rc::make_mut(&mut shared[0])
        .owner_media_conditions
        .clear();
    engine.UpdateWith(&mut owner, &media(), &shared).unwrap();
    assert_eq!(width(&owner, target), 11.0);

    shared[0] = std::rc::Rc::new(crate::ParseUserAgentCSS("div{width:22px}"));
    engine.UpdateWith(&mut owner, &media(), &shared).unwrap();
    assert_eq!(width(&owner, target), 22.0);
    let mut borrowed = vec![crate::ParseUserAgentCSS("div{width:33px}")];
    engine.UpdateWith(&mut owner, &media(), &borrowed).unwrap();
    assert_eq!(width(&owner, target), 33.0);
    borrowed[0] = crate::ParseUserAgentCSS("div{width:44px}");
    engine.UpdateWith(&mut owner, &media(), &borrowed).unwrap();
    assert_eq!(width(&owner, target), 44.0);
    borrowed[0]
        .owner_media_conditions
        .push("(min-width:9999px)".into());
    engine.UpdateWith(&mut owner, &media(), &borrowed).unwrap();
    assert!(unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(target)
            .unwrap()
            .computed_style_owner
            .Get()
    }
    .Width()
    .IsAuto());
}

#[test]
fn update_reaches_retained_translated_rule_set_and_selector_checker() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><main id=parent><span id=target class='item selected'></span></main>",
    );
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        ".item{color:red} #parent > span.item.selected{display:block} \
         .absent#never,.item{position:absolute} \
         .absent.item{width:1px} @media(min-width:700px){#target{height:3px}}",
    ));
    let target = node(&owner, "target");

    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let first = engine.TranslatedRuleShadowStats();
    assert_eq!(first.rule_sets_built, 1, "{first:?}");
    assert!(first.elements_probed >= 1, "{first:?}");
    assert!(first.rule_sets_consulted >= 1, "{first:?}");
    assert!(first.translated_collector_calls >= 1, "{first:?}");
    assert!(first.translated_property_sets_transferred >= 3, "{first:?}");
    assert_eq!(
        first.translated_property_sets_consumed, first.translated_property_sets_transferred,
        "collector output must be the production cascade input: {first:?}"
    );
    assert!(first.candidates_considered >= 4, "{first:?}");
    assert!(first.selector_matches >= 3, "{first:?}");
    assert!(first.typed_declarations_used >= 3, "{first:?}");
    assert_eq!(first.untransferred_declarations, 0, "{first:?}");
    // StyleResolver adds the document element's initial UA color even
    // without UA sheets (style_resolver.cc:1767-1776). The matched span
    // must account for exactly one additional cascade.
    assert_eq!(
        first.translated_style_cascade_attempts,
        first.translated_style_cascade_root_attempts + 1,
        "{first:?}"
    );
    assert_eq!(
        first.translated_style_cascade_applied,
        first.translated_style_cascade_root_applied + 1,
        "{first:?}"
    );
    assert_eq!(first.translated_style_cascade_failures, 0, "{first:?}");
    assert_eq!(
        first.translated_style_cascade_attempts,
        first.translated_style_cascade_applied + first.translated_style_cascade_failures,
        "every production translated-cascade trial must publish or wholly fall back: {first:?}"
    );
    let computed_style = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(target)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    assert_eq!(computed_style.Display(), EDisplay::kBlock);
    assert_eq!(computed_style.GetPosition(), EPosition::kAbsolute);

    // The typed sheet and its translated RuleSet survive a stable update.
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(engine.TranslatedRuleShadowStats().rule_sets_built, 0);

    // RuleSet media results are environment-owned. Changing the viewport
    // rebuilds that cache once and probes the real production traversal again.
    let mut narrow = media();
    narrow.viewport_width = 640.0;
    narrow.large_viewport_width = 640.0;
    engine.UpdateWith(&mut owner, &narrow, &[]).unwrap();
    let changed = engine.TranslatedRuleShadowStats();
    assert_eq!(changed.rule_sets_built, 1, "{changed:?}");
    assert!(changed.elements_probed >= 1, "{changed:?}");
    assert!(changed.rule_sets_consulted >= 1, "{changed:?}");

    // Parser-delivered inline sheets bypass DOM text reparsing. Distinct
    // CSSOM owners still share immutable contents/RuleSets in this engine.
    // Replace every owner repeatedly so the canonical owner can survive solely
    // in the retained typed cache while the new attachments are synchronized.
    for different_context in [false, true] {
        let mut parsed_owner = html_parser::html_parser::ParseHTML(
            "<!doctype html><head id=head><style id=one></style><style id=two></style></head><body><b id=target></b></body>",
        );
        let mut parsed_engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &parsed_owner, Default::default(), Default::default());
        let target = node(&parsed_owner, "target");
        let head = node(&parsed_owner, "head");
        let mut owners = [node(&parsed_owner, "one"), node(&parsed_owner, "two")];
        for round in 0..3 {
            if round != 0 {
                for index in &mut owners {
                    parsed_owner.GetDocumentMut().Remove(*index);
                    *index = parsed_owner.GetDocumentMut().CreateElementDefault(
                        dom::persistent_document::DOMNamespace::kHTML,
                        "style".into(),
                    );
                    parsed_owner.GetDocumentMut().AppendChild(head, *index);
                }
            }
            for (position, index) in owners.into_iter().enumerate() {
                let base = if different_context && position == 1 {
                    "https://two.test/"
                } else {
                    "https://one.test/"
                };
                let mut sheet = crate::ParseCSSWithBase(std::rc::Rc::new(weborigin::URLProvider), "b{width:17px}", base);
                sheet.owner_node_id = parsed_owner.GetDocument().Node(index).Id();
                parsed_owner.GetDocumentMut().AppendStyleSheet(sheet);
            }
            parsed_engine
                .UpdateWith(&mut parsed_owner, &media(), &[])
                .unwrap();
            assert_eq!(width(&parsed_owner, target), 17.0);
            assert_eq!(
                parsed_engine.TranslatedRuleShadowStats().rule_sets_built,
                if different_context {
                    2
                } else if round == 0 {
                    1
                } else {
                    0
                },
                "contexts differ={different_context}, round={round}"
            );
        }
    }
}

#[test]
fn update_publishes_translated_style_resolver_result_with_inline_owner() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><div id=target class=hit style='width:37px;opacity:.4'></div>",
    );
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        ".hit { display:block; position:absolute; width:12px }",
    ));
    let target = node(&owner, "target");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let stats = engine.TranslatedRuleShadowStats();
    assert!(stats.translated_style_resolver_attempts >= 1, "{stats:?}");
    assert!(stats.translated_style_resolver_applied >= 1, "{stats:?}");
    let style = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(target)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    assert_eq!(style.Display(), EDisplay::kBlock);
    assert_eq!(style.GetPosition(), EPosition::kAbsolute);
    assert_eq!(style.Width().Pixels(), 37.0);
    assert!((style.Opacity() - 0.4).abs() < f32::EPSILON);
}

// cpp: style_resolver.cc:1767-1776. With no explicit root rules, the UA
// initial color still contributes one cascade in builds that include color.
fn assert_cascades_with_initial_root(
    stats: &crate::document_style_engine::TranslatedRuleShadowStats,
    targets: usize,
) {
    let root = usize::from(
        style_model::css_registry::CSS_REGISTRY.HasCanonical(style_values::CSSPropertyID::kColor),
    );
    assert_eq!(stats.translated_style_cascade_root_attempts, root, "{stats:?}");
    assert_eq!(stats.translated_style_cascade_root_applied, root, "{stats:?}");
    assert_eq!(stats.translated_style_cascade_attempts, root + targets, "{stats:?}");
    assert_eq!(stats.translated_style_cascade_applied, root + targets, "{stats:?}");
    assert_eq!(stats.translated_style_cascade_failures, 0, "{stats:?}");
}

#[test]
fn update_publishes_translated_cascade_for_typed_numeric_math() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML("<!doctype html><div id=target></div>");
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        "#target { width:calc(1in + 24px); opacity:calc(.25 + .25) }",
    ));
    let target = node(&owner, "target");

    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let stats = engine.TranslatedRuleShadowStats();
    assert_cascades_with_initial_root(&stats, 1);
    let style = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(target)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    assert_eq!(style.Width().Pixels(), 120.0);
    assert_eq!(style.Opacity(), 0.5);
}

#[test]
fn update_resolves_pending_shorthand_from_typed_variable_data() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML("<!doctype html><div id=target></div>");
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        ":root { --edge: 3px solid rgb(10, 20, 30) } #target { border: var(--edge) }",
    ));
    let target = node(&owner, "target");

    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let stats = engine.TranslatedRuleShadowStats();
    assert_eq!(stats.translated_style_cascade_attempts, 2, "{stats:?}");
    assert_eq!(stats.translated_style_cascade_applied, 2, "{stats:?}");
    assert_eq!(stats.translated_style_cascade_failures, 0, "{stats:?}");
    let style = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(target)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    assert_eq!(style.BorderTopWidth(), 3);
    assert_eq!(style.BorderRightWidth(), 3);
    assert_eq!(style.BorderBottomWidth(), 3);
    assert_eq!(style.BorderLeftWidth(), 3);
}

#[test]
fn late_custom_property_sheet_recomputes_pending_logical_border_shorthand() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><html><body><div id=target></div></body></html>",
    );
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        "#target{border-block-end:var(--edge) solid var(--tone)}",
    ));
    let target = node(&owner, "target");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let border = |owner: &dom::DOM| unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(target)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    assert_eq!(
        border(&owner).BorderBottomStyle(),
        style_values::EBorderStyle::kNone
    );

    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        ":root{--base-tone:#e4ebe6;--edge:max(1px,.0625rem);--tone:var(--base-tone)}",
    ));
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let style = border(&owner);
    assert_eq!(style.BorderBottomStyle(), style_values::EBorderStyle::kSolid);
    assert_eq!(style.SpecifiedBorderBottomWidth(), &1);
    assert_eq!(
        style.BorderBottomColor().GetColor(),
        Color::FromRGB(228, 235, 230)
    );
}

#[test]
fn document_element_uses_translated_cascade_with_initial_parent_and_root_units() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><html id=root><body><div id=child></div></body></html>",
    );
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        "html { color-scheme: dark; font-size: 20px; width: 2rem } \
         #child { width: 2rem }",
    ));
    let root = node(&owner, "root");
    let child = node(&owner, "child");
    let mut environment = media();
    environment.em_size = 16.0;

    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &environment, &[]).unwrap();
    let stats = engine.TranslatedRuleShadowStats();
    assert_eq!(stats.translated_style_cascade_root_attempts, 1, "{stats:?}");
    assert_eq!(stats.translated_style_cascade_root_applied, 1, "{stats:?}");
    assert_eq!(stats.translated_style_cascade_root_failures, 0, "{stats:?}");
    assert_eq!(
        stats.translated_style_cascade_root_attempts,
        stats.translated_style_cascade_root_applied + stats.translated_style_cascade_root_failures,
        "a root trial must publish or wholly fall back: {stats:?}"
    );

    let root_style = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(root)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    let child_style = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(child)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    // On the root, rem resolves against the initial font size. Descendants use
    // the computed root font. The internal root color is applied only after
    // color-scheme establishes the builder's used scheme.
    assert_eq!(root_style.Width().Pixels(), 32.0);
    assert_eq!(child_style.Width().Pixels(), 40.0);
    assert_eq!(root_style.Color().GetColor(), Color::kWhite);
}

#[test]
fn light_dark_color_uses_each_elements_computed_color_scheme() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner =
        html_parser::html_parser::ParseHTML("<!doctype html><div id=light></div><div id=dark></div>");
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        "div { outline-color: color-mix(in oklch, light-dark(oklch(60% .24 240), oklch(60% .22 4)) 50%, transparent) } \
         #light { color-scheme: light; color: light-dark(rgb(17, 34, 51), rgb(221, 238, 255)); background:light-dark(#eee,#222) } \
         #dark { color-scheme: dark; color: light-dark(rgb(17, 34, 51), rgb(221, 238, 255)); background:light-dark(#eee,#222) }",
    ));
    let light = node(&owner, "light");
    let dark = node(&owner, "dark");

    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let stats = engine.TranslatedRuleShadowStats();
    assert_eq!(stats.translated_style_resolver_failures, 0, "{stats:?}");

    let style = |index| unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(index)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    for (index, hue) in [(light, 240.0), (dark, 4.0)] {
        let outline = style(index).OutlineColor();
        assert!(outline.IsAbsoluteColor());
        let color = outline.GetColor();
        assert_eq!(color.GetColorSpace(), foundation::ColorSpace::kOklch);
        assert!((color.Param2() - hue).abs() < 0.001, "{color:?}");
        assert_eq!(color.Alpha(), 0.5);
    }
    assert_eq!(
        style(light).GetCurrentColor(None),
        Color::FromRGB(17, 34, 51)
    );
    assert_eq!(
        style(dark).GetCurrentColor(None),
        Color::FromRGB(221, 238, 255)
    );
    assert_eq!(
        style(light).BackgroundColor().Resolve(
            style(light).GetCurrentColor(None),
            style(light).UsedColorScheme(),
            None,
        ),
        Color::FromRGB(238, 238, 238)
    );
    assert_eq!(
        style(dark).BackgroundColor().Resolve(
            style(dark).GetCurrentColor(None),
            style(dark).UsedColorScheme(),
            None,
        ),
        Color::FromRGB(34, 34, 34)
    );
}

#[test]
fn light_dark_url_images_use_computed_scheme_and_document_resource_owner() {
    use layout_style::style::style_fetched_image::FetchedImage;

    let _heap = foundation::LayoutHeapScope::new();
    let light_source = "https://example.test/light.svg";
    let dark_source = "https://example.test/dark.svg";
    let mut owner =
        html_parser::html_parser::ParseHTML("<!doctype html><div id=light></div><div id=dark></div>");
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(std::rc::Rc::new(weborigin::URLProvider), &format!(
        "#light {{ color-scheme:light; background-image:light-dark(url(\"{light_source}\"),url(\"{dark_source}\")) }} \
         #dark {{ color-scheme:dark; background-image:light-dark(url(\"{light_source}\"),url(\"{dark_source}\")) }}"
    )));
    for (source, id) in [(light_source, 81), (dark_source, 82)] {
        owner.GetDocumentMut().SetImageResource(
            source.into(),
            dom::ImageResourceMetadata {
                id,
                natural_width: 16.0,
                natural_height: 16.0,
                resolution_scale: 1.0,
                orientation: Default::default(),
                known_to_be_opaque: false,
                is_cors_same_origin: false,
            },
        );
    }

    let light = node(&owner, "light");
    let dark = node(&owner, "dark");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let stats = engine.TranslatedRuleShadowStats();
    assert_eq!(stats.translated_style_resolver_failures, 0, "{stats:?}");

    let fetched = |index| {
        let style = unsafe {
            &*owner
                .GetDocument()
                .ResolvedStyleFor(index)
                .unwrap()
                .computed_style_owner
                .Get()
        };
        FetchedImage(unsafe { &*style.BackgroundLayers().GetImage() }).unwrap()
    };
    assert_eq!(fetched(light).SourceURL(), light_source);
    assert_eq!(fetched(light).ResourceId(), 81);
    assert_eq!(fetched(dark).SourceURL(), dark_source);
    assert_eq!(fetched(dark).ResourceId(), 82);
}

#[test]
fn color_mix_retains_current_color_and_normalized_alpha_through_computed_style_style() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><main style='color:rgb(40, 80, 120)'>\
         <div id=surface></div><div id=text></div></main>",
    );
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        "#surface { background-color: color-mix(currentColor 20%, transparent) } \
         #text { color: color-mix(currentColor 50%, transparent) }",
    ));
    let surface = node(&owner, "surface");
    let text = node(&owner, "text");

    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let stats = engine.TranslatedRuleShadowStats();
    assert_eq!(stats.translated_style_resolver_failures, 0, "{stats:?}");

    let style = |index| unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(index)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    let surface = style(surface);
    let background = surface.BackgroundColor().Resolve(
        surface.GetCurrentColor(None),
        surface.UsedColorScheme(),
        None,
    );
    let text = style(text).GetCurrentColor(None);
    for color in [background, text] {
        // css_parsing_utils.cc:2067,2215-2301. An omitted interpolation
        // method gives Oklab coordinates. Compare the original RGB values
        // only after converting back to the source space.
        assert_eq!(color.GetColorSpace(), foundation::ColorSpace::kOklab);
        let color = color.ConvertToColorSpace(foundation::ColorSpace::kSRGBLegacy);
        assert!((color.Param0() - 40.0).abs() < 0.02, "{color:?}");
        assert!((color.Param1() - 80.0).abs() < 0.02, "{color:?}");
        assert!((color.Param2() - 120.0).abs() < 0.02, "{color:?}");
    }
    assert!((background.Alpha() - 0.2).abs() < f32::EPSILON);
    assert!((text.Alpha() - 0.5).abs() < f32::EPSILON);
}

#[test]
fn document_element_typed_inline_style_commits_in_the_same_resolver_cascade() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><html id=root style='height:23px'><body></body></html>",
    );
    owner
        .GetDocumentMut()
        .AppendStyleSheet(crate::ParseCSS(std::rc::Rc::new(weborigin::URLProvider), "html { width: 19px }"));
    let root = node(&owner, "root");

    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let stats = engine.TranslatedRuleShadowStats();
    assert_eq!(stats.translated_style_cascade_root_attempts, 1, "{stats:?}");
    assert_eq!(stats.translated_style_cascade_root_applied, 1, "{stats:?}");
    assert_eq!(stats.translated_style_cascade_root_failures, 0, "{stats:?}");
    assert_eq!(
        stats.translated_style_cascade_root_attempts,
        stats.translated_style_cascade_root_applied + stats.translated_style_cascade_root_failures,
        "a root trial must publish or wholly fall back: {stats:?}"
    );
    let style = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(root)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    assert_eq!(style.Width().Pixels(), 19.0);
    assert_eq!(style.Height().Pixels(), 23.0);
}

#[test]
fn mixed_sheet_keeps_ordinary_collector_output_as_final_cascade_input() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><main class=outer><span id=target class=item></span></main>",
    );
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        ".item{display:block} @scope (.outer){#target{position:absolute}}",
    ));
    let target = node(&owner, "target");

    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let stats = engine.TranslatedRuleShadowStats();
    assert!(stats.translated_property_sets_transferred >= 1, "{stats:?}");
    assert_eq!(
        stats.translated_property_sets_consumed, stats.translated_property_sets_transferred,
        "ordinary entries from a mixed sheet must remain collector-owned: {stats:?}"
    );
    // The @scope wrapper's retained nested declarations now enter routing
    // alongside the ordinary rule rather than being silently omitted.
    assert_eq!(stats.translated_style_cascade_attempts, 2, "{stats:?}");
    assert_eq!(stats.translated_style_cascade_applied, 2, "{stats:?}");
    assert_eq!(stats.translated_style_cascade_failures, 0, "{stats:?}");
    let computed_style = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(target)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    assert_eq!(computed_style.Display(), EDisplay::kBlock);
    assert_eq!(computed_style.GetPosition(), EPosition::kAbsolute);
}

#[test]
fn mixed_typed_and_inline_declarations_share_one_translated_cascade() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><div id=target class=item style='height:23px;position:absolute'></div>",
    );
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        ".item{display:block;width:19px;opacity:.5}",
    ));
    let target = node(&owner, "target");

    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let stats = engine.TranslatedRuleShadowStats();
    assert!(stats.translated_property_sets_consumed >= 1, "{stats:?}");
    // The document element contributes its own UA declarations. The
    // target's author rule and inline properties share one other cascade.
    assert_eq!(stats.translated_style_cascade_root_attempts, 1, "{stats:?}");
    assert_eq!(stats.translated_style_cascade_root_applied, 1, "{stats:?}");
    assert_eq!(stats.translated_style_cascade_attempts, 2, "{stats:?}");
    assert_eq!(stats.translated_style_cascade_applied, 2, "{stats:?}");
    assert_eq!(stats.translated_style_cascade_failures, 0, "{stats:?}");
    let computed_style = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(target)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    assert_eq!(computed_style.Display(), EDisplay::kBlock);
    assert_eq!(computed_style.GetPosition(), EPosition::kAbsolute);
    assert_eq!(computed_style.Width().Pixels(), 19.0);
    assert_eq!(computed_style.Height().Pixels(), 23.0);
    assert_eq!(computed_style.Opacity(), 0.5);
}

#[test]
fn translated_rule_path_evaluates_owner_media_outside_typed_rule_set() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML("<!doctype html><div class=item></div>");
    let mut sheet = crate::ParseCSS(std::rc::Rc::new(weborigin::URLProvider), ".item{color:red}");
    sheet.SetLinkMetadata(0, false, false, String::new(), "print".into());
    owner.GetDocumentMut().AppendStyleSheet(sheet);

    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let stats = engine.TranslatedRuleShadowStats();
    assert_eq!(stats.rule_sets_built, 1, "{stats:?}");
    assert!(stats.elements_probed >= 1, "{stats:?}");
    assert!(stats.skipped_owner_media >= 1, "{stats:?}");
    assert_eq!(stats.rule_sets_consulted, 0, "{stats:?}");
    assert_eq!(stats.selector_matches, 0, "{stats:?}");
}

#[test]
fn resolved_background_gradient_is_retained_by_computed_style_computed_style() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<div id=target style='background:linear-gradient(to right,red,blue) left top/16px 16px no-repeat,linear-gradient(to bottom,red,blue) right bottom/20px 20px no-repeat'></div>",
    );
    let target = node(&owner, "target");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let resolved = owner.GetDocument().ResolvedStyleFor(target).unwrap();
    let computed_style = unsafe { &*resolved.computed_style_owner.Get() };
    let first = computed_style.BackgroundLayers();
    let image = unsafe { first.GetImage().as_ref() }.expect("computed background image");
    assert!(image.IsGeneratedImage());
    assert!(
        layout_style::style::generated_gradient_image::ResolvedLinearGradient(image).is_some()
    );
    let second = unsafe { first.Next().as_ref() }.expect("second background layer");
    assert!(unsafe { second.GetImage().as_ref() }.is_some_and(|image| image.IsGeneratedImage()));
    assert_eq!(first.SizeLength().Width().Pixels(), 16.0);
    assert_eq!(second.SizeLength().Width().Pixels(), 20.0);
}

#[test]
fn url_images_cross_computed_style_style_resource_and_paint_boundaries() {
    use layout_style::style::style_fetched_image::FetchedImage;

    let _heap = foundation::LayoutHeapScope::new();
    let source = "https://example.test/assets/card.png";
    let mut owner = html_parser::html_parser::ParseHTML(&format!(
        "<div id=target style='background:center / auto 80% no-repeat url(\"{source}\") #005a9c'></div>"
    ));
    let target = node(&owner, "target");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();

    let resolved = owner.GetDocument().ResolvedStyleFor(target).unwrap();
    assert_eq!(resolved.ReferencedStyleImageSources(), [source]);
    let computed_style = unsafe { &*resolved.computed_style_owner.Get() };
    let fetched = FetchedImage(unsafe { &*computed_style.BackgroundLayers().GetImage() }).unwrap();
    assert_eq!(fetched.SourceURL(), source);
    assert_eq!(fetched.ResourceId(), 0);
    let background_images = layout_style_paint::style_paint_values::Backgrounds(computed_style);
    assert_eq!(background_images.len(), 1);
    assert_eq!(background_images[0].source_url, source);
    assert_eq!(background_images[0].resource_id, 0);

    owner.GetDocumentMut().SetImageResource(
        source.into(),
        dom::ImageResourceMetadata {
            id: 41,
            natural_width: 80.0,
            natural_height: 40.0,
            resolution_scale: 2.0,
            orientation: Default::default(),
            known_to_be_opaque: false,
            is_cors_same_origin: false,
        },
    );
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let resolved = owner.GetDocument().ResolvedStyleFor(target).unwrap();
    let computed_style = unsafe { &*resolved.computed_style_owner.Get() };
    let fetched = FetchedImage(unsafe { &*computed_style.BackgroundLayers().GetImage() }).unwrap();
    assert_eq!(fetched.ResourceId(), 41);
    let background_images = layout_style_paint::style_paint_values::Backgrounds(computed_style);
    assert_eq!(background_images[0].resource_id, 41);
    assert_eq!(background_images[0].source_url, source);
}

#[test]
fn inline_url_mask_is_retained_as_a_style_image_dependency() {
    use layout_style::style::{
        style_fetched_image::FetchedImage, style_mask_source_image::MaskSourceImage,
    };

    let _heap = foundation::LayoutHeapScope::new();
    let source = "https://example.test/assets/logo-mask.png";
    let mut owner = html_parser::html_parser::ParseHTML(&format!(
        "<span id=target style='mask-image:url(\"{source}\")'></span>"
    ));
    let target = node(&owner, "target");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();

    let resolved = owner.GetDocument().ResolvedStyleFor(target).unwrap();
    assert_eq!(resolved.ReferencedStyleImageSources(), [source]);
    let computed_style = unsafe { &*resolved.computed_style_owner.Get() };
    let mask = MaskSourceImage(unsafe { &*computed_style.MaskLayers().GetImage() })
        .expect("computed URL mask source");
    assert_eq!(mask.SourceURL(), source);
    let fetched = mask.FetchedImage().and_then(FetchedImage).unwrap();
    assert_eq!(fetched.ResourceId(), 0);

    owner.GetDocumentMut().SetImageResource(
        source.into(),
        dom::ImageResourceMetadata {
            id: 73,
            natural_width: 160.0,
            natural_height: 56.0,
            resolution_scale: 1.0,
            orientation: Default::default(),
            known_to_be_opaque: false,
            is_cors_same_origin: false,
        },
    );
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let resolved = owner.GetDocument().ResolvedStyleFor(target).unwrap();
    let computed_style = unsafe { &*resolved.computed_style_owner.Get() };
    let mask = MaskSourceImage(unsafe { &*computed_style.MaskLayers().GetImage() })
        .expect("completed URL mask source");
    let fetched = mask.FetchedImage().and_then(FetchedImage).unwrap();
    assert_eq!(fetched.ResourceId(), 73);
}

#[test]
fn image_set_reselects_for_device_scale_and_exports_per_use_resolution() {
    use layout_style::style::style_fetched_image::FetchedImage;

    let _heap = foundation::LayoutHeapScope::new();
    let one = "https://example.test/assets/card-1x.png";
    let two = "https://example.test/assets/card-2x.png";
    let mut owner = html_parser::html_parser::ParseHTML(&format!(
        "<div id=target style='background-image:image-set(url(\"{one}\") 1x, url(\"{two}\") 2x)'></div>"
    ));
    let target = node(&owner, "target");
    for (source, id, width, height) in [(one, 51, 80.0, 40.0), (two, 52, 160.0, 80.0)] {
        owner.GetDocumentMut().SetImageResource(
            source.into(),
            dom::ImageResourceMetadata {
                id,
                natural_width: width,
                natural_height: height,
                resolution_scale: 1.0,
                orientation: Default::default(),
                known_to_be_opaque: false,
                is_cors_same_origin: false,
            },
        );
    }

    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    let mut high_density = media();
    high_density.device_pixel_ratio = 1.5;
    engine.UpdateWith(&mut owner, &high_density, &[]).unwrap();
    let resolved = owner.GetDocument().ResolvedStyleFor(target).unwrap();
    assert_eq!(resolved.ReferencedStyleImageSources(), [two]);
    let computed_style = unsafe { &*resolved.computed_style_owner.Get() };
    let fetched = FetchedImage(unsafe { &*computed_style.BackgroundLayers().GetImage() }).unwrap();
    assert_eq!((fetched.ResourceId(), fetched.ResolutionScale()), (52, 2.0));
    let background_images = layout_style_paint::style_paint_values::Backgrounds(computed_style);
    assert_eq!(background_images[0].image_resolution_scale, 2.0);

    let mut low_density = media();
    low_density.device_pixel_ratio = 1.0;
    engine.UpdateWith(&mut owner, &low_density, &[]).unwrap();
    let resolved = owner.GetDocument().ResolvedStyleFor(target).unwrap();
    assert_eq!(resolved.ReferencedStyleImageSources(), [one]);
    let computed_style = unsafe { &*resolved.computed_style_owner.Get() };
    let fetched = FetchedImage(unsafe { &*computed_style.BackgroundLayers().GetImage() }).unwrap();
    assert_eq!((fetched.ResourceId(), fetched.ResolutionScale()), (51, 1.0));

    // Page publishes LocalFrame's effective DPR (host DSF × layout zoom).
    low_density.layout_zoom_factor = 2.0;
    low_density.device_pixel_ratio = 2.0;
    engine.UpdateWith(&mut owner, &low_density, &[]).unwrap();
    let resolved = owner.GetDocument().ResolvedStyleFor(target).unwrap();
    let computed_style = unsafe { &*resolved.computed_style_owner.Get() };
    let fetched = FetchedImage(unsafe { &*computed_style.BackgroundLayers().GetImage() }).unwrap();
    assert_eq!((fetched.ResourceId(), fetched.ResolutionScale()), (52, 2.0));
}

#[test]
fn list_marker_image_projects_selected_intrinsic_size_and_rebuilds_after_load() {
    let _heap = foundation::LayoutHeapScope::new();
    let one = "https://example.test/assets/marker-1x.png";
    let two = "https://example.test/assets/marker-2x.png";
    let mut owner = html_parser::html_parser::ParseHTML(&format!(
        "<ul><li id=target style='zoom:2;list-style-type:square;list-style-image:image-set(url(\"{one}\") 1x, url(\"{two}\") 2x)'>item</li></ul>"
    ));
    let target = node(&owner, "target");
    let mut high_density = media();
    high_density.device_pixel_ratio = 1.5;
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &high_density, &[]).unwrap();
    let pending = owner.GetDocument().ResolvedStyleFor(target).unwrap();
    let pending = unsafe { &*pending.computed_style_owner.Get() };
    assert!(layout::testing::ProjectListMarkerImage(pending).is_none());

    for (source, id, width, height) in [(one, 61, 80.0, 40.0), (two, 62, 160.0, 80.0)] {
        owner.GetDocumentMut().SetImageResource(
            source.into(),
            dom::ImageResourceMetadata {
                id,
                natural_width: width,
                natural_height: height,
                resolution_scale: 1.0,
                orientation: image_resource::ImageOrientation::kRotate90,
                known_to_be_opaque: false,
                is_cors_same_origin: false,
            },
        );
    }
    engine.UpdateWith(&mut owner, &high_density, &[]).unwrap();
    let resolved = owner.GetDocument().ResolvedStyleFor(target).unwrap();
    let resolved = unsafe { &*resolved.computed_style_owner.Get() };
    let image = layout::testing::ProjectListMarkerImage(resolved)
        .expect("loaded list-style-image boundary data");
    assert_eq!((image.resource_id, image.resolution_scale), (62, 2.0));
    assert_eq!((image.natural_width, image.natural_height), (40.0, 80.0));
    assert!(image.shader.is_none());
}

#[test]
fn completed_url_image_rejects_cached_pending_style_snapshot() {
    use layout_style::style::style_fetched_image::FetchedImage;

    let _heap = foundation::LayoutHeapScope::new();
    let source = "https://example.test/assets/shared-card.png";
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><div id=first class=card></div><div id=second class=card></div>",
    );
    owner
        .GetDocumentMut()
        .AppendStyleSheet(crate::ParseCSS(std::rc::Rc::new(weborigin::URLProvider), &format!(
            ".card{{background-image:url(\"{source}\")}}"
        )));
    let cards = [node(&owner, "first"), node(&owner, "second")];
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    for &card in &cards {
        let style = owner.GetDocument().ResolvedStyleFor(card).unwrap();
        let computed_style = unsafe { &*style.computed_style_owner.Get() };
        assert_eq!(
            FetchedImage(unsafe { &*computed_style.BackgroundLayers().GetImage() })
                .unwrap()
                .ResourceId(),
            0
        );
    }

    owner.GetDocumentMut().SetImageResource(
        source.into(),
        dom::ImageResourceMetadata {
            id: 91,
            natural_width: 80.0,
            natural_height: 40.0,
            resolution_scale: 1.0,
            orientation: Default::default(),
            known_to_be_opaque: false,
            is_cors_same_origin: false,
        },
    );
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    for card in cards {
        let style = owner.GetDocument().ResolvedStyleFor(card).unwrap();
        let computed_style = unsafe { &*style.computed_style_owner.Get() };
        assert_eq!(
            FetchedImage(unsafe { &*computed_style.BackgroundLayers().GetImage() })
                .unwrap()
                .ResourceId(),
            91
        );
    }
}

#[test]
fn translated_style_cascade_uses_document_substitution_and_image_owners() {
    use layout_style::style::style_fetched_image::FetchedImage;

    let _heap = foundation::LayoutHeapScope::new();
    let source = "https://example.test/translated-card.png";
    let mut owner =
        html_parser::html_parser::ParseHTML("<!doctype html><div id=target data-size=43></div>");
    let css = format!(
        "#target{{--fixture-width:37px;width:var(--fixture-width);\
         height:env(missing-size,41px);min-width:attr(data-size px);\
         background-image:url(\"{source}\")}}"
    );
    let retained = crate::parsed_style_sheet::ParseStyleSheet(
        &foundation::String::from(css.as_str()),
        crate::parser::css_parser_mode::CSSParserMode::kHTMLStandardMode,
    );
    assert!(
        retained.diagnostics.is_empty(),
        "{:?}",
        retained.diagnostics
    );
    assert!(retained.RetainedDeclarationsForProjectedRule(0).is_some());
    owner
        .GetDocumentMut()
        .AppendStyleSheet(crate::ParseCSS(std::rc::Rc::new(weborigin::URLProvider), &css));
    owner.GetDocumentMut().SetImageResource(
        source.into(),
        dom::ImageResourceMetadata {
            id: 73,
            natural_width: 60.0,
            natural_height: 30.0,
            resolution_scale: 1.0,
            orientation: Default::default(),
            known_to_be_opaque: false,
            is_cors_same_origin: false,
        },
    );
    let target = node(&owner, "target");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();

    let stats = engine.TranslatedRuleShadowStats();
    assert_cascades_with_initial_root(&stats, 1);
    let style = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(target)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    assert_eq!(style.Width().Pixels(), 37.0);
    assert_eq!(style.Height().Pixels(), 41.0);
    assert_eq!(style.MinWidth().Pixels(), 43.0);
    assert!(style.HasVariableReference());
    assert!(style.HasEnv());
    assert!(style.HasAttrFunction());
    let image = FetchedImage(unsafe { &*style.BackgroundLayers().GetImage() })
        .expect("URL image must stay a fetched-image subtype");
    assert_eq!(image.SourceURL(), source);
    assert_eq!(image.ResourceId(), 73);
}

#[test]
fn pseudo_background_and_content_urls_retain_resource_dependencies() {
    use dom::persistent_document::PseudoContent;
    use layout_style::style::{
        content_data::ImageContentData, style_fetched_image::FetchedImage,
    };

    let _heap = foundation::LayoutHeapScope::new();
    let background = "https://example.test/w3c-white.svg";
    let content = "https://example.test/flags.png";
    let mut owner =
        html_parser::html_parser::ParseHTML("<div class=home><a id=target></a></div><p id=language></p>");
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(std::rc::Rc::new(weborigin::URLProvider), &format!(
        ".home a:after{{content:\" \";display:block;background:center / auto 80% no-repeat url({background}) #005a9c}}#language:before{{content:url({content}) \"\\A\"}}"
    )));
    let target = node(&owner, "target");
    let language = node(&owner, "language");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(
        engine.Diagnostics().is_empty(),
        "{:?}",
        engine.Diagnostics()
    );

    let after = owner
        .GetDocument()
        .ResolvedStyleFor(target)
        .unwrap()
        .after
        .as_ref()
        .unwrap();
    let computed_style = unsafe { &*after.computed_style_owner.Get() };
    assert_eq!(
        FetchedImage(unsafe { &*computed_style.BackgroundLayers().GetImage() })
            .unwrap()
            .SourceURL(),
        background
    );
    let before = owner
        .GetDocument()
        .ResolvedStyleFor(language)
        .unwrap()
        .before
        .as_ref()
        .unwrap();
    assert!(matches!(
        before.content.as_slice(),
        [PseudoContent::Image { resource_id: 0, .. }, PseudoContent::Text(text)] if text == "\n"
    ));
    let computed_style = unsafe { &*before.computed_style_owner.Get() };
    let content_data = computed_style.GetContentData().unwrap();
    assert!(unsafe { &*content_data }.IsImage());
    let image = unsafe { &*(content_data as *const ImageContentData) }.GetImage();
    assert_eq!(
        FetchedImage(unsafe { &*image }).unwrap().SourceURL(),
        content
    );
    assert_eq!(
        owner
            .GetDocument()
            .ResolvedStyleFor(target)
            .unwrap()
            .ReferencedStyleImageSources(),
        [background]
    );
    assert_eq!(
        owner
            .GetDocument()
            .ResolvedStyleFor(language)
            .unwrap()
            .ReferencedStyleImageSources(),
        [content]
    );

    owner.GetDocumentMut().SetImageResource(
        content.into(),
        dom::ImageResourceMetadata {
            id: 42,
            natural_width: 90.0,
            natural_height: 30.0,
            resolution_scale: 2.0,
            orientation: image_resource::ImageOrientation::kRotate90,
            known_to_be_opaque: false,
            is_cors_same_origin: false,
        },
    );
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let before = owner
        .GetDocument()
        .ResolvedStyleFor(language)
        .unwrap()
        .before
        .as_ref()
        .unwrap();
    assert!(matches!(
        before.content.first(),
        Some(PseudoContent::Image {
            resource_id: 42,
            natural_width: Some(30.0),
            natural_height: Some(90.0),
            resolution_scale: 2.0,
            ..
        })
    ));
}

#[test]
fn generated_gradient_content_reaches_the_replaced_image_shader_boundary() {
    use dom::persistent_document::PseudoContent;
    use layout::values::PaintShaderKind;

    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML("<div id=target></div>");
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        "#target::before{content:repeating-conic-gradient(from 45deg at 25% 75%,red 0deg 30deg,blue 75%);display:block;width:80px;height:40px}",
    ));
    let target = node(&owner, "target");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(
        engine.Diagnostics().is_empty(),
        "{:?}",
        engine.Diagnostics()
    );

    let before = owner
        .GetDocument()
        .ResolvedStyleFor(target)
        .unwrap()
        .before
        .as_ref()
        .unwrap();
    let Some(PseudoContent::GeneratedImage { style_image, current_color }) = before.content.first()
    else {
        panic!("generated content must retain its CSS image")
    };
    assert!(current_color.is_none());
    let style = unsafe { &*before.computed_style_owner.Get() };
    let image = unsafe { &**style_image };
    let shader = layout::values::ComputeGeneratedImageShader(style, image).unwrap();
    assert_eq!(shader.kind, PaintShaderKind::kConicGradient);
    assert_eq!(shader.rotation_angle, 45.0);
}

#[test]
fn html_type_selectors_from_ua_styles_reach_computed_style_computed_style() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<html><head><style id=sheet>body{color:red}</style><title id=title>x</title></head><body id=body>ok</body></html>",
    );
    let sheet = node(&owner, "sheet");
    let title = node(&owner, "title");
    let body = node(&owner, "body");
    let ua = crate::ParseCSS(std::rc::Rc::new(weborigin::URLProvider), "head,script,style,title{display:none} html,body{display:block}");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[ua.clone()]).unwrap();
    assert!(owner.GetDocument().ResolvedStyleFor(sheet).is_none());
    assert!(owner.GetDocument().ResolvedStyleFor(title).is_none());
    engine
        .EnsureComputedStyle(owner.GetDocumentMut(), &media(), &[ua.clone()], sheet)
        .unwrap();
    engine
        .EnsureComputedStyle(owner.GetDocumentMut(), &media(), &[ua], title)
        .unwrap();

    let display = |index| unsafe {
        (&*owner
            .GetDocument()
            .ResolvedStyleFor(index)
            .unwrap()
            .computed_style_owner
            .Get())
            .Display()
    };
    assert_eq!(display(sheet), EDisplay::kNone);
    assert_eq!(display(title), EDisplay::kNone);
    assert_eq!(display(body), EDisplay::kBlock);
    assert!(
        !owner
            .GetDocument()
            .ResolvedStyleFor(sheet)
            .unwrap()
            .generates_box
    );
    assert!(
        !owner
            .GetDocument()
            .ResolvedStyleFor(title)
            .unwrap()
            .generates_box
    );
}

#[test]
fn non_inherited_flex_direction_does_not_cross_element_boundary() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<style>.outer{display:flex;flex-direction:column}.inner{display:inline-flex}</style><div id=outer class=outer><a id=inner class=inner>link</a></div>",
    );
    let outer = node(&owner, "outer");
    let inner = node(&owner, "inner");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();

    let outer = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(outer)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    let inner = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(inner)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    assert_eq!(outer.FlexDirection(), style_values::EFlexDirection::kColumn);
    assert_eq!(inner.FlexDirection(), style_values::EFlexDirection::kRow);
    assert_eq!(inner.Display(), EDisplay::kFlex);
}

#[test]
fn typed_length_division_in_zoom_reaches_computed_style_computed_style() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<div id=target style='zoom:min(calc(100vw / 1536px),calc(1080px / 1536px))'>x</div>",
    );
    let target = node(&owner, "target");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let computed_style = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(target)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    assert!(
        (computed_style.Zoom() - 800.0 / 1536.0).abs() < 0.000_01,
        "{}",
        computed_style.Zoom()
    );
}
#[test]
fn document_computed_style_style_ua_author_inline_inheritance_and_media() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<html><body id=parent style='font-size:20px;color:red;white-space:pre'><span id=child style='width:30px;position:absolute;font-family:serif, sans-serif'></span><div id=hidden><b id=inside></b></div></body></html>",
    );
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(std::rc::Rc::new(weborigin::URLProvider), "#child{width:50px !important;padding-inline-start:3px;opacity:.4;background-color:blue;border-top-style:solid;border-top-width:2.6px} #hidden{display:none} @media(min-width:700px){#child{font-weight:700}}"));
    let ua = crate::ParseCSS(std::rc::Rc::new(weborigin::URLProvider), "body{display:block;margin:8px} span{display:inline}");
    let child = node(&owner, "child");
    let inside = node(&owner, "inside");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[ua]).unwrap();
    assert!(
        engine.Diagnostics().is_empty(),
        "{:?}",
        engine.Diagnostics()
    );
    let s = owner.GetDocument().ResolvedStyleFor(child).unwrap();
    let computed_style = unsafe { &*s.computed_style_owner.Get() };
    assert_eq!(computed_style.Display(), EDisplay::kBlock);
    assert_eq!(computed_style.GetPosition(), EPosition::kAbsolute);
    assert_eq!(computed_style.Width().Pixels(), 50.0);
    assert_eq!(computed_style.PaddingLeft().Pixels(), 3.0);
    assert_eq!(computed_style.Opacity(), 0.4);
    assert_eq!(computed_style.BorderTopWidth(), 2);
    assert_eq!(
        computed_style.BackgroundColor().GetColor(),
        Color::FromRGB(0, 0, 255)
    );
    assert_eq!(computed_style.Color().GetColor(), Color::FromRGB(255, 0, 0));
    assert_eq!(computed_style.GetFontDescription().ComputedSize(), 20.0);
    assert_eq!(
        computed_style.GetFontDescription().Weight().ToFloat(),
        700.0
    );
    assert_eq!(
        computed_style.GetWhiteSpaceCollapse(),
        layout_style::css::white_space::WhiteSpaceCollapse::kPreserve
    );
    assert_eq!(
        computed_style
            .GetFontDescription()
            .Family()
            .FamilyName()
            .Utf8(),
        "serif"
    );
    assert!(owner.GetDocument().ResolvedStyleFor(inside).is_none());
}

#[test]
fn css_module_visually_hidden_rule_retains_all_supported_declarations() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<h2 id=target class='MarketingHeader-module__visuallyHidden__sqKsl'>Navigation Menu</h2>",
    );
    let sheet = crate::ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        ".MarketingHeader-module__visuallyHidden__sqKsl{clip-path:inset(50%);white-space:nowrap;border:0;width:1px;height:1px;margin:0;padding:0;position:absolute;overflow:hidden}",
    );
    assert_eq!(sheet.rules.len(), 1);
    assert_eq!(
        sheet.rules[0].selector_text,
        ".MarketingHeader-module__visuallyHidden__sqKsl"
    );
    assert!(sheet.rules[0]
        .declaration_text
        .contains("position:absolute"));
    let declarations = crate::ParseCSSDeclarationList(&sheet.rules[0].declaration_text);
    assert!(declarations
        .iter()
        .any(|declaration| declaration.property == "position"));
    owner.GetDocumentMut().AppendStyleSheet(sheet);
    let target = node(&owner, "target");
    assert!(
        crate::selector_document::SelectorDocumentState::default()
            .Matches(
                owner.GetDocument(),
                target,
                ".MarketingHeader-module__visuallyHidden__sqKsl",
            )
            .unwrap()
    );
    let compiled = crate::css_selector_list::CSSSelectorList::AdoptSelectorVector(
        crate::parser::css_selector_parser::CSSSelectorParser::ParseSelectorWithOptions(
            &foundation::String::from(".MarketingHeader-module__visuallyHidden__sqKsl"),
            &crate::parser::css_selector_parser::SelectorParserContext {
                html: true,
                quirks: false,
            },
            crate::parser::css_nesting_type::CSSNestingType::kNone,
            &Default::default(),
        ),
    );
    assert_eq!(
        compiled
            .First()
            .unwrap()
            .SimpleSelectors()
            .find(|selector| selector.Match() == crate::css_selector::MatchType::kClass)
            .unwrap()
            .Value()
            .Utf8(),
        "MarketingHeader-module__visuallyHidden__sqKsl"
    );
    assert!(
        crate::selector_document::SelectorDocumentState::default()
            .MatchingCompiledSpecificity(owner.GetDocument(), target, &compiled)
            .is_some()
    );
    for complex in compiled.ComplexSelectors() {
        let mut simple: Vec<_> = complex.SimpleSelectors().cloned().collect();
        for selector in &mut simple {
            selector.SetLastInComplexSelector(false);
            selector.SetLastInSelectorList(false);
        }
        simple.last_mut().unwrap().SetLastInComplexSelector(true);
        let retained = crate::css_selector_list::CSSSelectorList::AdoptSelectorVector(simple);
        assert!(
            crate::selector_document::SelectorDocumentState::default()
                .MatchingCompiledSpecificity(owner.GetDocument(), target, &retained)
                .is_some()
        );
    }
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(
        engine.Diagnostics().is_empty(),
        "{:?}",
        engine.Diagnostics()
    );
    let resolved = owner.GetDocument().ResolvedStyleFor(target).unwrap();
    let computed_style = unsafe { &*resolved.computed_style_owner.Get() };
    assert_eq!(computed_style.GetPosition(), EPosition::kAbsolute);
    assert_eq!(computed_style.Width().Pixels(), 1.0);
    assert_eq!(computed_style.Height().Pixels(), 1.0);
    assert_eq!(computed_style.OverflowX(), EOverflow::kHidden);
    assert_eq!(computed_style.OverflowY(), EOverflow::kHidden);
    assert!(computed_style.HasClipPath());
}

#[test]
fn list_style_none_and_position_cross_the_layout_boundary() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<ul id=none style='list-style:none'><li>x</li></ul><ol id=inside style='list-style:decimal inside'><li>y</li></ol>",
    );
    let none = node(&owner, "none");
    let inside = node(&owner, "inside");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();

    let none = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(none)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    assert!(none.ListStyleType().Get().is_null());
    let inside = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(inside)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    assert_eq!(
        unsafe { &*inside.ListStyleType().Get() }
            .GetCounterStyleName()
            .Utf8(),
        "decimal"
    );
    assert_eq!(
        inside.ListStylePosition(),
        style_values::EListStylePosition::kInside
    );
}
#[test]
fn supported_auto_repeat_does_not_drop_sibling_inline_declarations() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<div id=target style='width:7px;grid-template-columns:repeat(auto-fill,20px);padding-left:9px'></div>",
    );
    let target = node(&owner, "target");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(
        engine.Diagnostics().is_empty(),
        "{:?}",
        engine.Diagnostics()
    );
    let computed_style = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(target)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    assert_eq!(computed_style.Width().Pixels(), 7.0);
    assert_eq!(computed_style.PaddingLeft().Pixels(), 9.0);
    assert!(!owner.GetDocument().GetDirtyTraverser().GlobalInputsChanged());
    let mut other = html_parser::html_parser::ParseHTML("<div></div>");
    assert!(matches!(
        engine.UpdateWith(&mut other, &media(), &[]),
        Err(crate::DocumentStyleError::WrongDocument)
    ));
}

#[test]
fn svg_presentation_attributes_enter_the_author_cascade() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        r##"<svg xmlns="http://www.w3.org/2000/svg"><g id="group" transform="translate(-111.5 -66.5) scale(.35)"><path id="shape" fill="#15919d" d="M0 0L10 0L10 10Z"/></g></svg>"##,
    );
    let group = node(&owner, "group");
    let shape = node(&owner, "shape");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(
        engine.Diagnostics().is_empty(),
        "{:?}",
        engine.Diagnostics()
    );

    let group_resolved = owner.GetDocument().ResolvedStyleFor(group).unwrap();
    let group = unsafe { &*group_resolved.computed_style_owner.Get() };
    assert_eq!(group.Transform().size(), 1);

    let shape_resolved = owner.GetDocument().ResolvedStyleFor(shape).unwrap();
    let shape = unsafe { &*shape_resolved.computed_style_owner.Get() };
    assert_eq!(
        shape.FillPaint().GetColor().GetColor().Param0(),
        0x15 as f32
    );
    // SVGElement::HasSVGParent uses the flat tree. A <use> instance root is
    // parented by its shadow host, and display:none g keeps resource objects.
    let mut instances = html_parser::html_parser::ParseHTML(
        "<svg><defs><g id=template style='display:none'><rect width=24 height=32 /></g></defs><use href='#template' /></svg>",
    );
    instances.GetDocumentMut().UpdateSVGUseInstances();
    let mut instance_engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &instances, Default::default(), Default::default());
    instance_engine
        .UpdateWith(&mut instances, &media(), &[])
        .unwrap();
    let groups = instances
        .GetDocument()
        .SVGInstanceElements()
        .filter(|&index| {
            instances
                .GetDocument()
                .Node(index)
                .IsElement("g", dom::persistent_document::DOMNamespace::kSVG)
        })
        .collect::<Vec<_>>();
    assert_eq!(groups.len(), 1);
    let group = instances.GetDocument().ResolvedStyleFor(groups[0]).unwrap();
    assert_eq!(
        unsafe { &*group.computed_style_owner.Get() }.Display(),
        EDisplay::kNone
    );
    assert!(
        group.generates_box,
        "SVG hidden container must attach to its use host"
    );
}

#[test]
fn unnamed_white_space_combination_crosses_the_layout_boundary() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML("<div id=target></div>");
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        "#target{white-space:preserve-breaks nowrap}",
    ));
    let target = node(&owner, "target");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let style = owner.GetDocument().ResolvedStyleFor(target).unwrap();
    let computed_style = unsafe { &*style.computed_style_owner.Get() };
    assert_eq!(
        computed_style.GetWhiteSpaceCollapse(),
        layout_style::css::white_space::WhiteSpaceCollapse::kPreserveBreaks
    );
    assert_eq!(
        computed_style.GetTextWrapMode(),
        style_values::TextWrapMode::kNowrap
    );
}

#[test]
fn document_cascade_resolves_environment_values_and_records_style_state() {
    use crate::{
        css_value::CSSValuePayload,
        parser::{css_parser_mode::CSSParserMode, property_parser::ParseCustomProperty},
        resolver::style_builder::custom_properties::EnvironmentVariableResolver,
    };
    use foundation::{AtomicString, String};
    use std::rc::Rc;

    struct Environment(Rc<crate::css_values::CSSVariableData>);
    impl EnvironmentVariableResolver for Environment {
        fn ViewportSegmentsEnabled(&self) -> bool {
            false
        }
        fn ResolveEnvironmentVariable(
            &self,
            name: &AtomicString,
            indices: &[u32],
        ) -> Option<Rc<crate::css_values::CSSVariableData>> {
            (name == &AtomicString::from_str("safe-area-inset-top") && indices.is_empty())
                .then(|| self.0.clone())
        }
    }

    let value = ParseCustomProperty(
        "--environment-fixture",
        &String::from("23px"),
        false,
        CSSParserMode::kHTMLStandardMode,
    )
    .unwrap();
    let CSSValuePayload::kUnparsedDeclarationClass(value) = value.Value().Payload() else {
        panic!("environment fixture must retain its token stream")
    };
    let environment = Environment(value.data.clone());
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML("<div id=target></div>");
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        "#target{padding-top:env(safe-area-inset-top,7px);padding-bottom:env(safe-area-inset-bottom,9px)}",
    ));
    let target = node(&owner, "target");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine
        .UpdateWithEnvironment(&mut owner, &media(), &[], Some(&environment))
        .unwrap();
    let style = owner.GetDocument().ResolvedStyleFor(target).unwrap();
    let computed_style = unsafe { &*style.computed_style_owner.Get() };
    assert_eq!(computed_style.PaddingTop().Pixels(), 23.0);
    assert_eq!(computed_style.PaddingBottom().Pixels(), 9.0);
    assert!(computed_style.HasEnv());
    assert!(computed_style.HasEnvSafeAreaInsetBottom());
}

#[test]
fn production_declarations_preserve_comment_token_boundaries() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML("<div id=target></div>");
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        "#target{color:r/**/ed;width:1/**/0px;height:12px}",
    ));
    let target = node(&owner, "target");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let style = owner.GetDocument().ResolvedStyleFor(target).unwrap();
    let computed_style = unsafe { &*style.computed_style_owner.Get() };
    assert!(!computed_style.Width().IsFixed());
    assert_eq!(computed_style.Height().Pixels(), 12.0);
    assert!(computed_style.GetCurrentColor(None) == Color::kBlack);
}

#[test]
fn connected_style_element_text_is_collected_by_the_document_engine() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><html><head><style media='(min-width:700px)'>#target{width:23px;background-color:red}</style></head><body><div id=target></div></body></html>",
    );
    let target = node(&owner, "target");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(
        engine.Diagnostics().is_empty(),
        "{:?}",
        engine.Diagnostics()
    );
    let style = owner.GetDocument().ResolvedStyleFor(target).unwrap();
    assert_eq!(
        unsafe { &*style.computed_style_owner.Get() }
            .Width()
            .Pixels(),
        23.0
    );
    assert_eq!(
        unsafe { &*style.computed_style_owner.Get() }
            .BackgroundColor()
            .GetColor(),
        Color::FromRGB(255, 0, 0)
    );
    assert_eq!(owner.GetDocument().ActiveStyleSheets().count(), 1);
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(owner.GetDocument().ActiveStyleSheets().count(), 1);

    let mut narrow = media();
    narrow.viewport_width = 640.0;
    narrow.large_viewport_width = 640.0;
    engine.UpdateWith(&mut owner, &narrow, &[]).unwrap();
    let style = owner.GetDocument().ResolvedStyleFor(target).unwrap();
    let computed_style = unsafe { &*style.computed_style_owner.Get() };
    assert!(!computed_style.Width().IsFixed());
    assert_eq!(computed_style.BackgroundColor().GetColor().Alpha(), 0.0);
    assert!(
        engine.TranslatedRuleShadowStats().skipped_owner_media >= 1,
        "{:?}",
        engine.TranslatedRuleShadowStats()
    );
}

#[test]
fn compound_class_background_and_zoom_cross_the_layout_boundary_once() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner =
        html_parser::html_parser::ParseHTML("<button id=target class='button primary'>Text</button>");
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        ":root{--design-vw:15.36px}.button{width:200px}.button.primary{zoom:.5;background:#04203b;font-size:40px;gap:calc(2.7 * var(--design-vw));border-radius:20px 50%;box-shadow:2px 4px 6px 8px}",
    ));
    let target = node(&owner, "target");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(
        engine.Diagnostics().is_empty(),
        "{:?}",
        engine.Diagnostics()
    );
    let style = owner.GetDocument().ResolvedStyleFor(target).unwrap();
    let computed_style = unsafe { &*style.computed_style_owner.Get() };
    assert_eq!(computed_style.Width().Pixels(), 100.0);
    assert_eq!(computed_style.GetFontDescription().ComputedSize(), 20.0);
    assert!((computed_style.RowGap().as_ref().unwrap().Pixels() - 20.736).abs() < 0.001);
    assert!((computed_style.ColumnGap().as_ref().unwrap().Pixels() - 20.736).abs() < 0.001);
    assert!(computed_style.BackgroundColor().GetColor().Param2() > 0.1);
    assert!(computed_style.HasAuthorBackground());
    // Layout reads this same ComputedStyle owner: lengths carry the zoom once.
    assert_eq!(computed_style.EffectiveZoom(), 0.5);
    assert_eq!(computed_style.BorderTopLeftRadius().Width().Pixels(), 10.0);
    assert!(computed_style.BorderTopRightRadius().Width().IsPercent());
    assert_eq!(computed_style.BorderTopRightRadius().Width().PercentValue(), 50.0);
}
#[test]
fn source_layer_priorities_revert_layer_and_live_dom_mutations() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML("<div id=target class=x></div>");
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(std::rc::Rc::new(weborigin::URLProvider), "@layer first,second;@layer first{.x{width:11px !important;height:13px}}@layer second{#target{width:22px !important;height:24px}}#target{width:33px !important;height:revert-layer}"));
    let target = node(&owner, "target");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(
        engine.Diagnostics().is_empty(),
        "{:?}",
        engine.Diagnostics()
    );
    let s = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(target)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    assert_eq!(s.Width().Pixels(), 11.0);
    assert_eq!(s.Height().Pixels(), 24.0);
    owner.GetDocumentMut().SetAttribute(
        target,
        dom::persistent_document::DOMAttribute {
            prefix: String::new(),
            local_name: "style".into(),
            namespace_uri: String::new(),
            value: "width:44px!important".into(),
        },
    );
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let s = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(target)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    assert_eq!(s.Width().Pixels(), 44.0);
    owner
        .GetDocumentMut()
        .RemoveAttributeDefault(target, "style");
    owner.GetDocumentMut().SetAttribute(
        target,
        dom::persistent_document::DOMAttribute {
            prefix: String::new(),
            local_name: "class".into(),
            namespace_uri: String::new(),
            value: "different".into(),
        },
    );
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let s = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(target)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    assert_eq!(s.Width().Pixels(), 22.0);
}
#[test]
fn dynamic_style_element_replaces_owner_sheet_and_recalculates_connected_nodes() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<style id=sheet>#target{width:10px}</style><div id=target></div>",
    );
    let target = node(&owner, "target");
    let sheet = node(&owner, "sheet");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    owner
        .GetDocumentMut()
        .SetTextContent(sheet, "#target{width:19px}".into());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(owner.GetDocument().ActiveStyleSheets().count(), 1);
    let s = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(target)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    assert_eq!(s.Width().Pixels(), 19.0);
    // Discover only a new connected branch, then retain detached dirty style
    // content until its owner reconnects. A removed-before-update branch must
    // never become an active sheet.
    let parent = owner.GetDocument().Node(target).Parent().unwrap();
    let wrapper = owner.GetDocumentMut().CreateElement(
        dom::persistent_document::DOMNamespace::kHTML,
        "div".into(),
        vec![],
    );
    let inserted = owner.GetDocumentMut().CreateElement(
        dom::persistent_document::DOMNamespace::kHTML,
        "style".into(),
        vec![],
    );
    owner
        .GetDocumentMut()
        .AppendText(inserted, "#target{width:23px}");
    owner.GetDocumentMut().AppendChild(wrapper, inserted);
    owner.GetDocumentMut().AppendChild(parent, wrapper);
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(width(&owner, target), 23.0);
    owner.GetDocumentMut().Remove(inserted);
    owner
        .GetDocumentMut()
        .SetTextContent(inserted, "#target{width:29px}".into());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(width(&owner, target), 19.0);
    owner.GetDocumentMut().AppendChild(wrapper, inserted);
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(width(&owner, target), 29.0);
    let removed = owner.GetDocumentMut().CreateElement(
        dom::persistent_document::DOMNamespace::kHTML,
        "style".into(),
        vec![],
    );
    owner
        .GetDocumentMut()
        .AppendText(removed, "#target{width:99px}");
    owner.GetDocumentMut().AppendChild(parent, removed);
    owner.GetDocumentMut().Remove(removed);
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(width(&owner, target), 29.0);
}

fn set_attribute(owner: &mut dom::DOM, index: usize, name: &str, value: &str) {
    owner.GetDocumentMut().SetAttribute(
        index,
        dom::persistent_document::DOMAttribute {
            local_name: name.into(),
            value: value.into(),
            ..Default::default()
        },
    );
}
fn width(owner: &dom::DOM, index: usize) -> f32 {
    unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(index)
            .unwrap()
            .computed_style_owner
            .Get()
    }
    .Width()
    .Pixels()
}
fn pointer(
    owner: &dom::DOM,
    index: usize,
) -> *mut layout_style::style::computed_style::ComputedStyle {
    owner
        .GetDocument()
        .ResolvedStyleFor(index)
        .unwrap()
        .computed_style_owner
        .Get()
}
#[test]
fn incremental_inline_and_class_changes_retain_unrelated_computed_style_styles() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<html><body><div id=target class=small><b id=descendant></b></div><section id=unrelated><b></b><b></b><b></b></section><svg><defs><rect id=source width=10 height=10 /></defs><use href=\"#source\" /></svg></body></html>",
    );
    owner
        .GetDocumentMut()
        .AppendStyleSheet(crate::ParseCSS(std::rc::Rc::new(weborigin::URLProvider), ".small{width:10px}.large{width:20px}"));
    let target = node(&owner, "target");
    let descendant = node(&owner, "descendant");
    let unrelated = node(&owner, "unrelated");
    // An unrelated <use> instance must remain clean during these mutations.
    owner.GetDocumentMut().UpdateSVGUseInstances();
    assert_eq!(owner.GetDocument().SVGInstanceElements().count(), 1);
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let full = engine.Query().StyleStats().resolved_nodes;
    let unrelated_style = owner.GetDocument().ResolvedStyleHandle(unrelated).unwrap();
    let child_pointer = pointer(&owner, descendant);
    assert!(engine.UpdateWith(&mut owner, &media(), &[]).unwrap().IsEmpty());
    assert_eq!(engine.Query().StyleStats().resolved_nodes, 0);
    assert_eq!(engine.Query().StyleStats().rule_sets_built, 0);
    set_attribute(&mut owner, target, "class", "large");
    let impact = engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(impact.layout && !impact.reattach);
    assert_eq!(width(&owner, target), 20.0);
    assert_eq!(engine.Query().StyleStats().resolved_nodes, 1);
    assert!(engine.Query().StyleStats().resolved_nodes < full);
    assert_eq!(pointer(&owner, descendant), child_pointer);
    assert!(std::sync::Arc::ptr_eq(
        &unrelated_style,
        &owner.GetDocument().ResolvedStyleHandle(unrelated).unwrap()
    ));
    set_attribute(&mut owner, target, "style", "opacity:.25");
    let impact = engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(impact.paint && !impact.layout && !impact.reattach);
    assert_eq!(engine.Query().StyleStats().changed_nodes, 1);
    assert_eq!(engine.Query().StyleStats().resolved_nodes, 1);
    // A different selector state with an equal cascade preserves computed style identity.
    let target_style = pointer(&owner, target);
    set_attribute(&mut owner, target, "class", "large extra");
    assert!(engine.UpdateWith(&mut owner, &media(), &[]).unwrap().IsEmpty());
    assert_eq!(engine.Query().StyleStats().changed_nodes, 0);
    assert_eq!(pointer(&owner, target), target_style);

    // CSSOM's computed style SetResult, not a text diff, grants MISU eligibility.
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><style>#target{height:5px;--w:41px}#target::before{content:'';width:inherit}.blocked{width:60px!important}</style><div id=target style='width:10px'></div>",
    );
    let target = node(&owner, "target");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let write = |owner: &mut dom::DOM, property: &str, value: &str| {
        let old = owner
            .GetDocument()
            .Node(target)
            .FindAttribute("style")
            .map_or("", |a| a.value.as_str());
        let (value, independent) = match crate::SetCSSDeclaration(old, property, value, "").unwrap()
        {
            crate::CSSDeclarationMutation::Changed(value) => (value, false),
            crate::CSSDeclarationMutation::ChangedIndependent(value) => (value, true),
            crate::CSSDeclarationMutation::Unchanged => return,
        };
        let id = owner.GetDocument().Node(target).Id();
        owner
            .ApplyMutation(&dom::dom_mutation::DOMMutation {
                target_node_id: id,
                name: "style".into(),
                value,
                inline_style_independent: independent,
                ..Default::default()
            })
            .unwrap();
    };
    write(&mut owner, "width", "20px");
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(width(&owner, target), 20.0);
    assert_eq!(
        engine.TranslatedRuleShadowStats().incremental_style_updates,
        1
    );
    write(&mut owner, "height", "2px"); // added declaration: ordinary recalc
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(
        engine.TranslatedRuleShadowStats().incremental_style_updates,
        0
    );
    write(&mut owner, "width", "var(--w)"); // substitution: ordinary cascade
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(width(&owner, target), 41.0);
    assert_eq!(
        engine.TranslatedRuleShadowStats().incremental_style_updates,
        0
    );
    write(&mut owner, "width", "42px");
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(width(&owner, target), 42.0);
    assert_eq!(
        engine.TranslatedRuleShadowStats().incremental_style_updates,
        1
    );
    set_attribute(&mut owner, target, "class", "blocked");
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    write(&mut owner, "width", "44px"); // old inline lost to !important
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(width(&owner, target), 60.0);
    assert_eq!(
        engine.TranslatedRuleShadowStats().incremental_style_updates,
        0
    );
    set_attribute(&mut owner, target, "class", "");
    set_attribute(&mut owner, target, "style", "width:50px");
    write(&mut owner, "width", "51px"); // cannot downgrade pending cssText/class recalc
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(width(&owner, target), 51.0);
    assert_eq!(
        engine.TranslatedRuleShadowStats().incremental_style_updates,
        0
    );
}
#[test]
fn incremental_inheritance_and_combinator_invalidation_resolve_only_changed_targets() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<html><body><section id=host><b id=target class=item></b><b id=plain></b></section><section id=unrelated><b></b><b></b></section></body></html>",
    );
    owner
        .GetDocumentMut()
        .AppendStyleSheet(crate::ParseCSS(std::rc::Rc::new(weborigin::URLProvider), ".active > .item{width:31px}"));
    let host = node(&owner, "host");
    let target = node(&owner, "target");
    let plain = node(&owner, "plain");
    let unrelated = node(&owner, "unrelated");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let full = engine.Query().StyleStats().resolved_nodes;
    let plain_pointer = pointer(&owner, plain);
    let unrelated_pointer = pointer(&owner, unrelated);
    set_attribute(&mut owner, host, "class", "active");
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(width(&owner, target), 31.0);
    assert_eq!(engine.Query().StyleStats().resolved_nodes, 2);
    assert_eq!(pointer(&owner, plain), plain_pointer);
    set_attribute(&mut owner, host, "style", "color:red");
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(engine.Query().StyleStats().resolved_nodes, 3);
    assert!(engine.Query().StyleStats().resolved_nodes < full);
    assert_eq!(
        unsafe {
            &*owner
                .GetDocument()
                .ResolvedStyleFor(plain)
                .unwrap()
                .computed_style_owner
                .Get()
        }
        .Color()
        .GetColor(),
        Color::FromRGB(255, 0, 0)
    );
    assert_eq!(pointer(&owner, unrelated), unrelated_pointer);
    owner.GetDocumentMut().RemoveAttributeDefault(host, "class");
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(unsafe { &*pointer(&owner, target) }.Width().IsAuto());
    assert_eq!(engine.Query().StyleStats().resolved_nodes, 2);
}
#[test]
fn attribute_invalidation_uses_compiled_keys_and_link_pseudo_dependencies() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><html><body><script id=script></script><link id=preload><a id=anchor><b id=child></b></a><b id=target class=item></b><section id=unrelated><b class=item></b><b class=item></b></section></body></html>",
    );
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        ":root{color:black}.item+.item{color:blue}.item:nth-child(even){opacity:.9}",
    ));
    let script = node(&owner, "script");
    let preload = node(&owner, "preload");
    let anchor = node(&owner, "anchor");
    let child = node(&owner, "child");
    let target = node(&owner, "target");
    let unrelated = node(&owner, "unrelated");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let unrelated_pointer = pointer(&owner, unrelated);
    // Unrelated sibling/positional selectors must not widen attribute changes
    // to every element under the parent, even with incomplete match signatures.
    for (index, name, value) in [
        (script, "src", "one.js"),
        (script, "nonce", "one"),
        (preload, "href", "one.js"),
    ] {
        set_attribute(&mut owner, index, name, value);
        engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
        assert_eq!(
            engine.Query().StyleStats().resolved_nodes,
            1,
            "{name}"
        );
    }
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        "script[src='ready'] ~ #target{width:31px}script[nonce='accepted'] ~ #target{height:32px}body:has(script[src='ready']) #child{height:51px}a:any-link #child{width:41px}a:any-link ~ #target{min-width:42px}",
    ));
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    set_attribute(&mut owner, script, "src", "ready");
    set_attribute(&mut owner, script, "nonce", "accepted");
    set_attribute(&mut owner, anchor, "href", "/destination");
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(width(&owner, target), 31.0);
    assert_eq!(unsafe { &*pointer(&owner, target) }.Height().Pixels(), 32.0);
    assert_eq!(width(&owner, child), 41.0);
    assert_eq!(unsafe { &*pointer(&owner, child) }.Height().Pixels(), 51.0);
    assert_eq!(
        unsafe { &*pointer(&owner, target) }.MinWidth().Pixels(),
        42.0
    );
    owner
        .GetDocumentMut()
        .RemoveAttributeDefault(anchor, "href");
    owner.GetDocumentMut().RemoveAttributeDefault(script, "src");
    owner
        .GetDocumentMut()
        .RemoveAttributeDefault(script, "nonce");
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(unsafe { &*pointer(&owner, target) }.Width().IsAuto());
    assert!(unsafe { &*pointer(&owner, child) }.Width().IsAuto());
    assert!(unsafe { &*pointer(&owner, child) }.Height().IsAuto());
    assert_eq!(pointer(&owner, unrelated), unrelated_pointer);
}

#[test]
fn incremental_sheet_replacement_and_removal_invalidate_old_and_new_targets() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><html><head><style id=sheet>#first{width:10px}</style></head><body><div id=first></div><div id=second></div><div id=unrelated><b></b><b></b></div></body></html>",
    );
    let sheet = node(&owner, "sheet");
    let first = node(&owner, "first");
    let second = node(&owner, "second");
    let unrelated = node(&owner, "unrelated");
    let batches = InvalidationBatches::default();
    let mut engine = batches.engine(&owner);
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let full = engine.Query().StyleStats().resolved_nodes;
    let unrelated_pointer = pointer(&owner, unrelated);
    owner
        .GetDocumentMut()
        .SetTextContent(sheet, "#second{width:22px}".into());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(unsafe { &*pointer(&owner, first) }.Width().IsAuto());
    assert_eq!(width(&owner, second), 22.0);
    assert_eq!(engine.Query().StyleStats().resolved_nodes, 2);
    assert_eq!(engine.Query().StyleStats().rule_sets_built, 1);
    assert!(engine.Query().StyleStats().resolved_nodes < full);
    owner.GetDocumentMut().Remove(sheet);
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(unsafe { &*pointer(&owner, second) }.Width().IsAuto());
    assert_eq!(engine.Query().StyleStats().resolved_nodes, 1);
    assert_eq!(pointer(&owner, unrelated), unrelated_pointer);

    assert!(batches.traversal.take().is_empty(), "sheet changes use rule-set invalidation");
    let changes = batches.rules.take();
    assert_eq!(changes.len(), 2, "one replacement and one removal");
    for batch in changes {
        assert!(batch.document && !batch.media);
        assert_eq!(batch.scopes, [owner.GetDocument().RootHandle()]);
    }

    // Appending a sheet must preserve old matches in an unchanged sheet.
    // A later batch can remove it and change its ancestor selector together.
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><style id=sheet>.old #target{width:31px}</style><div id=parent class=old><b id=target></b></div><section id=other><b></b><b></b></section>",
    );
    let sheet = node(&owner, "sheet");
    let parent = node(&owner, "parent");
    let target = node(&owner, "target");
    let other = node(&owner, "other");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(width(&owner, target), 31.0);
    let target_pointer = pointer(&owner, target);
    owner
        .GetDocumentMut()
        .AppendStyleSheet(crate::ParseCSS(std::rc::Rc::new(weborigin::URLProvider), "section{height:7px}b+b{opacity:.9}"));
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(pointer(&owner, target), target_pointer);
    // DOM and stylesheet revisions are one batch. Attribute invalidation
    // must keep the old feature owner even after its map key is pruned; an
    // unrelated sibling rule must not widen the mutation to the whole body.
    owner
        .GetDocumentMut()
        .SetTextContent(sheet, ".new #target{width:42px}".into());
    set_attribute(&mut owner, parent, "class", "new");
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(width(&owner, target), 42.0);
    assert_eq!(engine.Query().StyleStats().resolved_nodes, 2);
    assert_eq!(unsafe { &*pointer(&owner, other) }.Height().Pixels(), 7.0);
    owner.GetDocumentMut().Remove(sheet);
    owner.GetDocumentMut().SetAttribute(
        parent,
        dom::persistent_document::DOMAttribute {
            local_name: "class".into(),
            value: "off".into(),
            ..Default::default()
        },
    );
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(unsafe { &*pointer(&owner, target) }.Width().IsAuto());
}
#[test]
fn incremental_append_and_reverse_position_invalidation_preserve_other_branches() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<html><body><ul id=list><li id=first></li><li id=last></li></ul><section id=unrelated><b></b><b></b><b></b></section></body></html>",
    );
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        "li:last-child{width:12px}li:nth-last-child(2){height:15px}",
    ));
    let list = node(&owner, "list");
    let first = node(&owner, "first");
    let last = node(&owner, "last");
    let unrelated = node(&owner, "unrelated");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let full = engine.Query().StyleStats().resolved_nodes;
    let unrelated_pointer = pointer(&owner, unrelated);
    let inserted = owner
        .GetDocumentMut()
        .CreateElementDefault(dom::persistent_document::DOMNamespace::kHTML, "li".into());
    owner.GetDocumentMut().AppendChild(list, inserted);
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(width(&owner, inserted), 12.0);
    assert!(unsafe { &*pointer(&owner, last) }.Width().IsAuto());
    assert_eq!(unsafe { &*pointer(&owner, last) }.Height().Pixels(), 15.0);
    assert!(unsafe { &*pointer(&owner, first) }.Height().IsAuto());
    assert_eq!(engine.Query().StyleStats().resolved_nodes, 3);
    assert!(engine.Query().StyleStats().resolved_nodes < full);
    assert_eq!(pointer(&owner, unrelated), unrelated_pointer);
}

#[test]
fn incremental_explicit_inheritance_and_display_suppression_follow_parent_changes() {
    use crate::embedder::{
        IStyleInvalidationEngine, IStyleRecalcEngine, RecalcChildrenContext, RecalcTraversal,
        StyleComponents, StyleInvalidationContext, StyleInvalidationEngine, StyleRecalcContext,
        StyleRecalcEngine,
    };
    use std::{cell::Cell, rc::Rc};

    // A broad result must still respect an element query's missing ancestor
    // chain. Cached reads must not call the injected engine again.
    struct ObserveEnsure {
        queries: Cell<usize>,
        scheduling: Cell<usize>,
        invalidation: StyleInvalidationEngine,
    }
    impl IStyleRecalcEngine for ObserveEnsure {
        fn ShouldRecalcStyleFor(&self, context: &StyleRecalcContext<'_>) -> bool {
            self.scheduling.set(self.scheduling.get() + 1);
            StyleRecalcEngine.ShouldRecalcStyleFor(context)
        }

        fn TraverseChildren(&self, context: &RecalcChildrenContext<'_>) -> RecalcTraversal {
            self.scheduling.set(self.scheduling.get() + 1);
            StyleRecalcEngine.TraverseChildren(context)
        }
    }
    impl IStyleInvalidationEngine for ObserveEnsure {
        fn InvalidateStyle(&self, context: &mut StyleInvalidationContext<'_>) {
            if context.EnsureTarget().is_some() {
                self.queries.set(self.queries.get() + 1);
                context.InvalidateAll();
            } else {
                self.invalidation.InvalidateStyle(context);
            }
        }
    }

    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<html><body><div id=parent style='opacity:.1;display:none'><span id=child style='opacity:inherit'><b id=grandchild style='opacity:inherit'></b></span></div><section id=unrelated><b></b><b></b></section></body></html>",
    );
    let parent = node(&owner, "parent");
    let child = node(&owner, "child");
    let grandchild = node(&owner, "grandchild");
    let unrelated = node(&owner, "unrelated");
    let resolver = Rc::new(ResolverCalls::default());
    let observer = Rc::new(ObserveEnsure {
        queries: Cell::new(0),
        scheduling: Cell::new(0),
        invalidation: StyleInvalidationEngine::default(),
    });
    let mut engine = StyleEngine::for_document(
        std::rc::Rc::new(icu_text::UnicodeProvider),
        &owner,
        Default::default(),
        StyleComponents {
            invalidation: observer.clone(),
            recalc: observer.clone(),
            resolver: resolver.clone(),
            ..Default::default()
        },
    );
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let unrelated_pointer = pointer(&owner, unrelated);
    assert!(owner.GetDocument().ResolvedStyleFor(parent).is_none());
    assert!(owner.GetDocument().ResolvedStyleFor(child).is_none());
    assert!(owner.GetDocument().ResolvedStyleFor(grandchild).is_none());
    let geometry_revision = owner.GetDocument().Query().GeometryRevision();
    let scheduled = observer.scheduling.get();
    assert!(scheduled > 0);
    engine
        .EnsureComputedStyle(owner.GetDocumentMut(), &media(), &[], grandchild)
        .unwrap();
    assert_eq!(observer.queries.get(), 1);
    assert_eq!(
        *resolver.ensured.borrow(),
        [parent, child, grandchild].map(|index| owner.GetDocument().ElementHandle(index).unwrap()),
    );
    assert_eq!(observer.scheduling.get(), scheduled, "a query entered the normal walk");
    assert_eq!(engine.Query().StyleStats().resolved_nodes, 3);
    for target in [parent, child, grandchild] {
        let resolved = owner.GetDocument().ResolvedStyleFor(target).unwrap();
        assert!(!resolved.generates_box);
        assert!(unsafe { &*resolved.computed_style_owner.Get() }.IsEnsuredInDisplayNone());
        assert_eq!(
            unsafe { &*resolved.computed_style_owner.Get() }.Opacity(),
            0.1
        );
    }
    assert_eq!(owner.GetDocument().Query().GeometryRevision(), geometry_revision);
    let cached = pointer(&owner, grandchild);
    engine
        .EnsureComputedStyle(owner.GetDocumentMut(), &media(), &[], grandchild)
        .unwrap();
    assert_eq!(observer.queries.get(), 1);
    assert_eq!(
        *resolver.ensured.borrow(),
        [parent, child, grandchild].map(|index| owner.GetDocument().ElementHandle(index).unwrap()),
    );
    assert_eq!(observer.scheduling.get(), scheduled, "a query entered the normal walk");
    assert_eq!(pointer(&owner, grandchild), cached);
    set_attribute(&mut owner, parent, "style", "opacity:.15;display:none");
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(engine.Query().StyleStats().resolved_nodes, 1);
    assert!(owner.GetDocument().ResolvedStyleFor(grandchild).is_none());
    engine
        .EnsureComputedStyle(owner.GetDocumentMut(), &media(), &[], grandchild)
        .unwrap();
    assert_eq!(observer.queries.get(), 2);
    assert_eq!(unsafe { &*pointer(&owner, grandchild) }.Opacity(), 0.15);
    set_attribute(&mut owner, parent, "style", "opacity:.2;display:contents");
    let impact = engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(impact.reattach);
    assert!(
        owner
            .GetDocument()
            .ResolvedStyleFor(child)
            .unwrap()
            .generates_box
    );
    assert!(
        owner
            .GetDocument()
            .ResolvedStyleFor(grandchild)
            .unwrap()
            .generates_box
    );
    assert_eq!(unsafe { &*pointer(&owner, child) }.Opacity(), 0.2);
    assert_eq!(unsafe { &*pointer(&owner, grandchild) }.Opacity(), 0.2);
    assert_eq!(engine.Query().StyleStats().resolved_nodes, 3);
    assert_eq!(pointer(&owner, unrelated), unrelated_pointer);
    set_attribute(&mut owner, parent, "style", "opacity:.3;display:contents");
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(unsafe { &*pointer(&owner, grandchild) }.Opacity(), 0.3);
    assert_eq!(engine.Query().StyleStats().resolved_nodes, 3);

    // Switching the parent to flex forces descendant recalc for blockification.
    // The grandchild still has the same computed values and explicit opacity;
    // traversal must not manufacture a changed style or replace its owner.
    let grandchild_style = pointer(&owner, grandchild);
    set_attribute(&mut owner, parent, "style", "opacity:.3;display:flex");
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(engine.Query().StyleStats().resolved_nodes, 3);
    assert_eq!(pointer(&owner, grandchild), grandchild_style);
    assert_eq!(unsafe { &*grandchild_style }.Opacity(), 0.3);
}

#[test]
fn display_suppression_queues_one_attachment_root_for_cleared_descendants() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut markup = String::from("<!doctype html><main id=parent>");
    for depth in 0..1_000 {
        markup.push_str(&format!("<div id=n{depth}>"));
    }
    for _ in 0..1_000 {
        markup.push_str("</div>");
    }
    markup.push_str("</main><section id=unrelated></section>");
    let mut owner = html_parser::html_parser::ParseHTML(&markup);
    let parent = node(&owner, "parent");
    let deepest = node(&owner, "n999");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());

    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(owner.GetDocument().ResolvedStyleFor(deepest).is_some());
    owner.DidCommitPaint();

    set_attribute(&mut owner, parent, "style", "display:none");
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(owner.GetDocument().ResolvedStyleFor(parent).is_none());
    assert!(owner.GetDocument().ResolvedStyleFor(deepest).is_none());
    let update = owner.GetDocument().GetUpdate();
    assert_eq!(update.TreeRoots().len(), 1);
    assert_eq!(update.LayoutStyleCount(), 1);
    assert_eq!(update.PaintNodes().len(), 1);
}

#[test]
fn incremental_child_state_and_sibling_selectors_invalidate_beyond_the_container() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<html><body><div id=container></div><div id=target></div><section id=unrelated><b></b><b></b></section></body></html>",
    );
    owner
        .GetDocumentMut()
        .AppendStyleSheet(crate::ParseCSS(std::rc::Rc::new(weborigin::URLProvider), "#container:empty + #target{width:14px}"));
    let container = node(&owner, "container");
    let target = node(&owner, "target");
    let unrelated = node(&owner, "unrelated");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(width(&owner, target), 14.0);
    let unrelated_pointer = pointer(&owner, unrelated);
    let inserted = owner
        .GetDocumentMut()
        .CreateElementDefault(dom::persistent_document::DOMNamespace::kHTML, "b".into());
    owner.GetDocumentMut().AppendChild(container, inserted);
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(unsafe { &*pointer(&owner, target) }.Width().IsAuto());
    assert_eq!(engine.Query().StyleStats().resolved_nodes, 2);
    owner.GetDocumentMut().Remove(inserted);
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(width(&owner, target), 14.0);
    assert_eq!(engine.Query().StyleStats().resolved_nodes, 1);
    assert_eq!(pointer(&owner, unrelated), unrelated_pointer);
}

#[test]
fn empty_state_keeps_self_invalidation_when_has_also_observes_it() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<html><body><section><div id=box></div><footer id=target></footer></section></body></html>",
    );
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        "#box:is(:empty){width:21px}section:has(> div:empty) footer{width:34px}",
    ));
    let container = node(&owner, "box");
    let target = node(&owner, "target");
    let batches = InvalidationBatches::default();
    let mut engine = batches.engine(&owner);
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(width(&owner, container), 21.0);
    assert_eq!(width(&owner, target), 34.0);
    let inserted = owner
        .GetDocumentMut()
        .CreateElementDefault(dom::persistent_document::DOMNamespace::kHTML, "b".into());
    owner.GetDocumentMut().AppendChild(container, inserted);
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(batches.traversal.take().iter().any(Vec::is_empty));
    assert!(!owner.GetDocument().NeedsStyleRecalc(container));
    for index in [container, target] {
        assert!(unsafe { &*pointer(&owner, index) }.Width().IsAuto());
    }
    owner.GetDocumentMut().Remove(inserted);
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(width(&owner, container), 21.0);
    assert_eq!(width(&owner, target), 34.0);
}

#[test]
fn incremental_has_and_filtered_nth_selectors_track_mutated_selector_dependencies() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<html><body><section id=host><b id=first class=selected></b><b id=second class=selected></b></section><section id=unrelated><b></b><b></b></section></body></html>",
    );
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        "#host:has(.active){width:25px}.selected:nth-child(2 of .selected){height:17px}#host:has(.active) #second{opacity:.41}",
    ));
    let host = node(&owner, "host");
    let first = node(&owner, "first");
    let second = node(&owner, "second");
    let unrelated = node(&owner, "unrelated");
    let batches = InvalidationBatches::default();
    let mut engine = batches.engine(&owner);
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(unsafe { &*pointer(&owner, second) }.Height().Pixels(), 17.0);
    let unrelated_pointer = pointer(&owner, unrelated);
    set_attribute(&mut owner, first, "class", "active");
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let anchor = owner.GetDocument().NodeHandle(host);
    assert!(batches.traversal.take().iter().any(|batch| batch.contains(&anchor)));
    assert_eq!(width(&owner, host), 25.0);
    assert_eq!(unsafe { &*pointer(&owner, second) }.Opacity(), 0.41);
    assert!(unsafe { &*pointer(&owner, second) }.Height().IsAuto());
    assert_eq!(engine.Query().StyleStats().resolved_nodes, 3);
    assert_eq!(pointer(&owner, unrelated), unrelated_pointer);
    // A temporary measurement node elsewhere must not promote the unrelated
    // branch through this non-subject :has descendant invalidation.
    let body = owner.GetDocument().Node(host).Parent().unwrap();
    let probe = owner.GetDocumentMut().CreateElementDefault(
        dom::persistent_document::DOMNamespace::kHTML,
        "canvas".into(),
    );
    owner.GetDocumentMut().AppendChild(body, probe);
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(pointer(&owner, unrelated), unrelated_pointer);
    assert_eq!(unsafe { &*pointer(&owner, second) }.Opacity(), 0.41);
    owner.GetDocumentMut().Remove(probe);
    set_attribute(&mut owner, first, "class", "selected");
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(batches.traversal.take().iter().any(|batch| batch.contains(&anchor)));
    assert_eq!(unsafe { &*pointer(&owner, second) }.Opacity(), 1.0);
    assert_eq!(pointer(&owner, unrelated), unrelated_pointer);

    // Two changed descendants schedule the same non-subject :has() anchor.
    set_attribute(&mut owner, first, "class", "active");
    set_attribute(&mut owner, second, "class", "selected active");
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let traversals = batches.traversal.take();
    assert_eq!(traversals.iter().filter(|batch| batch.contains(&anchor)).count(), 1);
    assert_eq!(unsafe { &*pointer(&owner, second) }.Opacity(), 0.41);
    assert_eq!(pointer(&owner, unrelated), unrelated_pointer);
}
#[test]
fn incremental_appended_sheet_resolves_its_targets_without_revisiting_older_rules() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<html><body style='--size:13px'><div id=first></div><div id=second></div><section id=unrelated><b></b><b></b></section></body></html>",
    );
    owner
        .GetDocumentMut()
        .AppendStyleSheet(crate::ParseCSS(std::rc::Rc::new(weborigin::URLProvider), "#first{width:10px}"));
    let first = node(&owner, "first");
    let second = node(&owner, "second");
    use crate::{embedder::RuleMatchPurpose, serialization_style_query::SerializationRuleScope};
    let cascade = std::rc::Rc::new(CascadeCalls::default());
    let calls = ResolverCalls::with_cascade(&cascade);
    let mut engine = calls.engine(&owner);
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let first_pointer = pointer(&owner, first);
    calls.matching.borrow_mut().clear();
    owner
        .GetDocumentMut()
        .AppendStyleSheet(crate::ParseCSS(std::rc::Rc::new(weborigin::URLProvider), "#second{width:20px}"));
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(width(&owner, second), 20.0);
    assert_eq!(pointer(&owner, first), first_pointer);
    assert_eq!(engine.Query().StyleStats().resolved_nodes, 1);
    assert_eq!(engine.Query().StyleStats().rule_sets_built, 1);
    let target = owner.GetDocument().ElementHandle(second).unwrap();
    let matches = calls.matching.take();
    let invalidation = matches.iter().position(|m| *m == (target, RuleMatchPurpose::Invalidation)).unwrap();
    let resolution = matches.iter().position(|m| *m == (target, RuleMatchPurpose::ResolveStyle)).unwrap();
    assert!(invalidation < resolution);
    let query = engine.SerializationStyleQuery(
        owner.GetDocument(), second, SerializationRuleScope::Author, None,
    ).unwrap();
    assert_eq!(query.declarations.len(), 1);
    assert_eq!(calls.matching.take(), [(target, RuleMatchPurpose::Serialization)]);
    // ComputeValue applies the one selected declaration on a temporary
    // builder. Rejection must not rematch or replace the published style.
    let published = pointer(&owner, second);
    let before = cascade.full.get();
    query.ForEachMatchedDeclaration(|set| {
        let property = set.PropertyAt(0);
        let compute = || engine.ResolveSerializationValue(
            owner.GetDocument(), second, &property.Name(), property.ValueRef(), None,
        );
        cascade.reject.set(true);
        assert!(matches!(compute(), Err(crate::serialization_style_query::SerializationValueError::Cascade { .. })));
        assert_eq!(compute().unwrap().unwrap().CssText().Utf8(), "20px");
    });
    assert_eq!(cascade.full.get(), before + 2);
    assert_eq!(cascade.substitutions.get(), 0);

    // Resolve --size against the original inherited value. The injected
    // substitution must change the result of this request alone.
    use crate::parser::{css_parser_mode::CSSParserMode, property_parser::ParseCustomProperty};
    let custom = |text: &str| {
        ParseCustomProperty(
            "--size",
            &foundation::String::from(text),
            false,
            CSSParserMode::kHTMLStandardMode,
        )
        .unwrap()
    };
    let property = custom("var(--size)");
    let compute = || {
        engine
            .ResolveSerializationValue(
                owner.GetDocument(),
                second,
                &property.Name(),
                property.ValueRef(),
                None,
            )
            .unwrap()
            .unwrap()
            .CssText()
            .Utf8()
    };
    assert_eq!(compute(), "13px");
    cascade.replacement.replace(Some(custom("23px").ValueRef()));
    assert_eq!(compute(), "23px");
    assert_eq!(compute(), "13px");
    assert_eq!(cascade.substitutions.get(), 3);
    assert_eq!(cascade.full.get(), before + 5);
    assert!(calls.matching.take().is_empty());
    assert_eq!(pointer(&owner, second), published);
    // Subsequent selector invalidation compares signatures for the new order.
    set_attribute(&mut owner, first, "class", "unrelated");
    assert!(engine.UpdateWith(&mut owner, &media(), &[]).unwrap().IsEmpty());
    assert_eq!(pointer(&owner, first), first_pointer);
}

#[test]
fn production_pseudo_styles_have_independent_cascade_and_computed_style_content() {
    use layout_style::style::{
        computed_style_constants::PseudoId, content_data::TextContentData,
    };
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><style>#target{display:block;color:red;font-size:20px} #target::before{content:'wrong';color:blue} .host::before{content:attr(data-label) ' \\41';color:green} #target::after{content:'';display:contents} #target::first-letter{font-size:40px} input::placeholder{color:blue;font-style:italic}</style><div id=target class=host data-label=hello style='color:red;content:none'>Alpha</div><input id=control placeholder=hint>",
    );
    // A normal selector in the same list applies only to its ordinary subject.
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        "#unmatched#another, .host::before{content:attr(data-label) ' \\41';color:blue !important}",
    ));
    let target = node(&owner, "target");
    let control = node(&owner, "control");
    let parent = owner.GetDocument().Node(control).Parent().unwrap();
    for _ in 0..24 {
        let hidden = owner.GetDocumentMut().CreateElement(
            dom::persistent_document::DOMNamespace::kHTML,
            "div".into(),
            vec![dom::persistent_document::DOMAttribute {
                local_name: "style".into(),
                value: "display:none".into(),
                ..Default::default()
            }],
        );
        owner.GetDocumentMut().AppendChild(parent, hidden);
    }
    let calls = std::rc::Rc::new(ResolverCalls::default());
    let inputs = std::rc::Rc::new(crate::embedder::StyleEnvironment::default());
    inputs.SetMedia(media());
    let mut engine = calls.engine_in(&owner, inputs);
    // html.css supplies the input's -internal-align-content-block: center.
    // Keep the same UA owners on the initial update and later sheet edits.
    engine.RecalcStyleForDocument(&mut owner).unwrap();
    let element = owner.GetDocument().ElementHandle(target).unwrap();
    assert!(calls.pseudos.borrow().contains(&(element, PseudoId::kPseudoIdBefore)));
    assert!(calls.matching.borrow().contains(&(
        element, crate::embedder::RuleMatchPurpose::CollectPseudoRules,
    )));
    let source = owner.GetDocument().Node(target).Id();
    let retained = owner.GetDocument().ResolvedStyleHandle(target).unwrap();
    calls.reject_corner.set(true);
    assert!(matches!(
        engine.ResolveScrollCorner(&mut owner, source),
        Err(crate::DocumentStyleError::Unsupported("scrollbar-part-style-resolution"))
    ));
    assert!(engine.ResolveScrollCorner(&mut owner, source).unwrap().is_none());
    assert!(calls.pseudos.borrow().ends_with(&[(element, PseudoId::kPseudoIdScrollbarCorner); 2]));
    assert!(std::sync::Arc::ptr_eq(
        &retained, &owner.GetDocument().ResolvedStyleHandle(target).unwrap()
    ));
    let style = owner.GetDocument().ResolvedStyleFor(target).unwrap();
    // #target has greater specificity than .host for content; inline content
    // belongs to the originating element and does not enter the pseudo cascade.
    let before = style.before.as_ref().unwrap();
    assert_eq!(before.text, "wrong");
    let computed_style = unsafe { &*before.computed_style_owner.Get() };
    let origin = unsafe { &*style.computed_style_owner.Get() };
    assert_eq!(computed_style.Color().GetColor(), Color::FromRGB(0, 0, 255));
    assert_eq!(origin.Color().GetColor(), Color::FromRGB(255, 0, 0));
    assert!(origin.HasPseudoElementStyle(PseudoId::kPseudoIdBefore));
    assert!(origin.CanGeneratePseudoElement(PseudoId::kPseudoIdBefore));
    assert_eq!(
        origin.GetCachedPseudoElementStyleWithoutArgument(PseudoId::kPseudoIdBefore),
        before.computed_style_owner.Get()
    );
    assert_eq!(computed_style.StyleType(), PseudoId::kPseudoIdBefore);
    assert_eq!(computed_style.GetFontDescription().ComputedSize(), 20.0);
    let data = computed_style.GetContentData().unwrap();
    assert!(unsafe { (&*data).IsText() });
    assert_eq!(
        unsafe { (&*(data as *const TextContentData)).GetText().Utf8() },
        "wrong"
    );
    let after = style.after.as_ref().unwrap();
    assert_eq!(after.text, "");
    assert!(after.display_contents);
    assert_eq!(
        unsafe {
            &*style
                .first_letter
                .as_ref()
                .unwrap()
                .computed_style_owner
                .Get()
        }
        .GetFontDescription()
        .ComputedSize(),
        40.0
    );
    let control_style = owner.GetDocument().ResolvedStyleFor(control).unwrap();
    let placeholder = control_style.placeholder.as_ref().unwrap();
    assert_eq!(
        unsafe { &*placeholder.computed_style_owner.Get() }.StyleType(),
        PseudoId::kPseudoIdPlaceholder
    );
    assert!(unsafe { &*control_style.computed_style_owner.Get() }.AlignContentBlockCenter());
    assert!(!unsafe { &*placeholder.computed_style_owner.Get() }.AlignContentBlockCenter());
    assert_eq!(
        unsafe { &*placeholder.computed_style_owner.Get() }
            .Color()
            .GetColor(),
        Color::FromRGB(0, 0, 255)
    );
    let stats = engine.TranslatedRuleShadowStats();
    assert_eq!(
        stats.translated_style_cascade_pseudo_failures, 0,
        "{stats:?}"
    );
    assert_eq!(
        stats.translated_style_cascade_pseudo_attempts,
        stats.translated_style_cascade_pseudo_applied,
        "{stats:?}"
    );
    // Changed author placeholder rules enter the retained UA shadow element,
    // while the public output remains cached on the originating control.
    let sheet = owner.GetDocumentMut().CreateElement(
        dom::persistent_document::DOMNamespace::kHTML,
        "style".into(),
        vec![],
    );
    owner
        .GetDocumentMut()
        .AppendText(sheet, "input::placeholder{color:red !important}");
    let parent = owner.GetDocument().Node(control).Parent().unwrap();
    owner.GetDocumentMut().AppendChild(parent, sheet);
    engine.RecalcStyleForDocument(&mut owner).unwrap();
    assert_eq!(
        unsafe {
            &*owner
                .GetDocument()
                .ResolvedStyleFor(control)
                .unwrap()
                .placeholder
                .as_ref()
                .unwrap()
                .computed_style_owner
                .Get()
        }
        .Color()
        .GetColor(),
        Color::FromRGB(255, 0, 0)
    );
    let resolved = engine.Query().StyleStats().resolved_nodes;
    assert!(resolved < 24, "resolved={resolved}");
    owner.GetDocumentMut().SetTextContent(
        sheet,
        "input::-webkit-input-placeholder{color:green !important}".into(),
    );
    engine.RecalcStyleForDocument(&mut owner).unwrap();
    assert_eq!(
        unsafe {
            &*owner
                .GetDocument()
                .ResolvedStyleFor(control)
                .unwrap()
                .placeholder
                .as_ref()
                .unwrap()
                .computed_style_owner
                .Get()
        }
        .Color()
        .GetColor(),
        Color::FromRGB(0, 128, 0)
    );
    owner.GetDocumentMut().Remove(sheet);
    engine.RecalcStyleForDocument(&mut owner).unwrap();
    assert_eq!(
        unsafe {
            &*owner
                .GetDocument()
                .ResolvedStyleFor(control)
                .unwrap()
                .placeholder
                .as_ref()
                .unwrap()
                .computed_style_owner
                .Get()
        }
        .Color()
        .GetColor(),
        Color::FromRGB(0, 0, 255)
    );
}

#[test]
fn production_marker_pseudo_owns_cascade_cache_and_content() {
    use layout_style::{
        css::white_space::EWhiteSpace, style::computed_style_constants::PseudoId,
    };
    let _heap = foundation::LayoutHeapScope::new();
    let marker_ua = crate::ParseUserAgentCSSWithRole(
        "::marker, ::before::marker, ::after::marker { unicode-bidi:isolate; font-variant-numeric:tabular-nums; text-transform:none; text-indent:0 !important; text-align:start !important; text-align-last:auto !important; }",
        cssom::CSSUserAgentStyleSheetRole::kMarker,
    );
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><style>#item{display:list-item}#item::marker{content:'owned';color:rgb(0 128 0);font-size:24px;width:123px}</style><ul><li id=item>text</li></ul><div id=ordinary>plain</div>",
    );
    let item = node(&owner, "item");
    let ordinary = node(&owner, "ordinary");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[marker_ua]).unwrap();

    let resolved = owner.GetDocument().ResolvedStyleFor(item).unwrap();
    let marker = resolved.marker.as_ref().expect("list item owns ::marker");
    let computed_style = unsafe { &*marker.computed_style_owner.Get() };
    let originating = unsafe { &*resolved.computed_style_owner.Get() };
    assert_eq!(marker.text, "owned");
    assert_eq!(computed_style.StyleType(), PseudoId::kPseudoIdMarker);
    assert_eq!(computed_style.GetFontDescription().ComputedSize(), 24.0);
    assert_eq!(computed_style.Display(), EDisplay::kInlineBlock);
    assert_eq!(computed_style.WhiteSpace(), EWhiteSpace::kPre);
    assert_eq!(
        computed_style.GetTextAlign(),
        style_values::ETextAlign::kStart
    );
    // width is not valid on ::marker and must be filtered by RuleData's
    // ValidPropertyFilter rather than leaking through the document adapter.
    assert!(computed_style.Width().IsAuto());
    assert_eq!(
        originating.GetCachedPseudoElementStyleWithoutArgument(PseudoId::kPseudoIdMarker),
        marker.computed_style_owner.Get()
    );
    assert!(originating.HasPseudoElementStyle(PseudoId::kPseudoIdMarker));
    assert!(owner
        .GetDocument()
        .ResolvedStyleFor(ordinary)
        .unwrap()
        .marker
        .is_none());
    // The UA defaults belong to a marker request, not to the ordinary div.
    // A phantom marker bit with no cached style makes equal styles differ.
    assert!(
        !unsafe { &*pointer(&owner, ordinary) }.HasPseudoElementStyle(PseudoId::kPseudoIdMarker)
    );
}

#[test]
fn nested_generated_marker_owns_originating_pseudo_cascade_and_invalidation() {
    use layout_style::style::computed_style_constants::PseudoId;
    let _heap = foundation::LayoutHeapScope::new();
    let marker_ua = crate::ParseUserAgentCSSWithRole(
        "::marker, ::before::marker, ::after::marker { unicode-bidi:isolate; font-variant-numeric:tabular-nums; text-transform:none; text-indent:0 !important; text-align:start !important; text-align-last:auto !important; }",
        cssom::CSSUserAgentStyleSheetRole::kMarker,
    );
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><style>\
         #item::before{content:'body';display:list-item;color:rgb(255 0 0);--marker-size:23px}\
         #item::before::marker{content:'before-marker';color:rgb(0 0 255);font-size:var(--marker-size);width:123px}\
         #item.swap::before::marker{content:'updated-marker'}\
         #item::after{content:'tail';display:list-item}\
         #item::after::marker{content:'after-marker'}\
         </style><div id=item>origin</div>",
    );
    let item = node(&owner, "item");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine
        .UpdateWith(&mut owner, &media(), &[marker_ua.clone()])
        .unwrap();

    let resolved = owner.GetDocument().ResolvedStyleFor(item).unwrap();
    assert!(
        resolved.marker.is_none(),
        "the DOM element is not a list item"
    );
    let before = resolved.before.as_ref().expect("generated ::before");
    let marker = before.marker.as_deref().expect("::before owns ::marker");
    let before_computed_style = unsafe { &*before.computed_style_owner.Get() };
    let marker_computed_style = unsafe { &*marker.computed_style_owner.Get() };
    assert_eq!(marker.text, "before-marker");
    assert_eq!(marker_computed_style.StyleType(), PseudoId::kPseudoIdMarker);
    assert_eq!(
        marker_computed_style.GetFontDescription().ComputedSize(),
        23.0
    );
    assert!(marker_computed_style.Width().IsAuto());
    assert!(before_computed_style.HasPseudoElementStyle(PseudoId::kPseudoIdMarker));
    assert_eq!(
        before_computed_style.GetCachedPseudoElementStyleWithoutArgument(PseudoId::kPseudoIdMarker),
        marker.computed_style_owner.Get()
    );
    assert_eq!(
        resolved
            .after
            .as_ref()
            .and_then(|pseudo| pseudo.marker.as_deref())
            .map(|marker| marker.text.as_str()),
        Some("after-marker")
    );
    let old_marker = marker.computed_style_owner.Get();

    set_attribute(&mut owner, item, "class", "swap");
    engine.UpdateWith(&mut owner, &media(), &[marker_ua]).unwrap();
    let marker = owner
        .GetDocument()
        .ResolvedStyleFor(item)
        .unwrap()
        .before
        .as_ref()
        .unwrap()
        .marker
        .as_deref()
        .unwrap();
    assert_eq!(marker.text, "updated-marker");
    assert_ne!(marker.computed_style_owner.Get(), old_marker);
}

#[test]
fn translated_style_cascade_publishes_pseudo_computed_style_style_with_exact_stats() {
    use layout_style::style::{
        computed_style_constants::PseudoId, content_data::TextContentData,
    };

    let _heap = foundation::LayoutHeapScope::new();
    let mut owner =
        html_parser::html_parser::ParseHTML("<!doctype html><div id=target class=host>originating</div>");
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        ".host{display:block;font-size:19px}.host::before{content:'translated';display:block;color:rgb(0 0 255)}",
    ));
    let target = node(&owner, "target");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();

    let stats = engine.TranslatedRuleShadowStats();
    assert_eq!(
        stats.translated_style_cascade_pseudo_attempts, 1,
        "{stats:?}"
    );
    assert_eq!(
        stats.translated_style_cascade_pseudo_applied, 1,
        "{stats:?}"
    );
    assert_eq!(
        stats.translated_style_cascade_pseudo_failures, 0,
        "{stats:?}"
    );
    assert_eq!(
        stats.translated_style_cascade_pseudo_attempts,
        stats.translated_style_cascade_pseudo_applied
            + stats.translated_style_cascade_pseudo_failures,
        "each pseudo trial must either publish or wholly fall back: {stats:?}"
    );

    let resolved = owner.GetDocument().ResolvedStyleFor(target).unwrap();
    let pseudo = resolved.before.as_ref().expect("generated ::before");
    let computed_style = unsafe { &*pseudo.computed_style_owner.Get() };
    assert_eq!(computed_style.StyleType(), PseudoId::kPseudoIdBefore);
    assert_eq!(computed_style.Display(), style_values::EDisplay::kBlock);
    assert_eq!(computed_style.GetFontDescription().ComputedSize(), 19.0);
    // css_color_function_parser.cc:48-51,375-397. rgb() uses legacy
    // sRGB channels with either separator. color(srgb ...) uses 0..1.
    assert_eq!(computed_style.Color().GetColor(), Color::FromRGB(0, 0, 255));
    let content = computed_style
        .GetContentData()
        .expect("computed_style pseudo content");
    assert!(unsafe { (&*content).IsText() });
    assert_eq!(
        unsafe { (&*(content as *const TextContentData)).GetText().Utf8() },
        "translated"
    );
}

#[test]
fn registered_property_owner_is_dependency_scoped_and_reports_exact_apply() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><div id=plain class=plain></div>\
         <div id=parent class=registered-parent><div id=dependent class=dependent></div></div>\
         <div id=own class=own></div><div id=invalid class=invalid></div>",
    );
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        "@property --size{syntax:'<length>';inherits:false;initial-value:17px}\
         .plain{display:block}\
         .registered-parent{--size:31px;display:block}\
         .dependent{display:block;width:var(--size)}\
         .own{--size:41px;display:block;width:var(--size)}\
         .invalid{--size:red;display:block;width:var(--size)}",
    ));
    let plain = node(&owner, "plain");
    let dependent = node(&owner, "dependent");
    let own = node(&owner, "own");
    let invalid = node(&owner, "invalid");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();

    let stats = engine.TranslatedRuleShadowStats();
    assert_cascades_with_initial_root(&stats, 5);
    assert_eq!(
        stats.translated_style_cascade_registered_attempts, 4,
        "{stats:?}"
    );
    assert_eq!(
        stats.translated_style_cascade_registered_applied, 4,
        "{stats:?}"
    );
    assert_eq!(
        stats.translated_style_cascade_registered_failures, 0,
        "{stats:?}"
    );
    let plain_style = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(plain)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    assert_eq!(plain_style.Display(), style_values::EDisplay::kBlock);
    let dependent_style = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(dependent)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    assert_eq!(dependent_style.Display(), style_values::EDisplay::kBlock);
    assert_eq!(dependent_style.Width().Pixels(), 17.0);
    let own_style = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(own)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    assert_eq!(own_style.Display(), style_values::EDisplay::kBlock);
    assert_eq!(own_style.Width().Pixels(), 41.0);
    let invalid_style = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(invalid)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    assert_eq!(invalid_style.Display(), style_values::EDisplay::kBlock);
    assert_eq!(invalid_style.Width().Pixels(), 17.0);
}

#[test]
fn production_pseudo_cache_retains_suppressed_attr_content_and_invalidates_it() {
    use layout_style::style::{
        computed_style_constants::PseudoId, content_data::TextContentData,
    };
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<style>.host::before{content:attr(data-label);display:none} .host.show::before{display:block} .host::after{content:none}</style><div id=target class=host data-label=one></div>",
    );
    let target = node(&owner, "target");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let old = owner.GetDocument().ResolvedStyleHandle(target).unwrap();
    assert!(old.before.is_none());
    assert!(old.after.is_none());
    let origin = unsafe { &*old.computed_style_owner.Get() };
    assert!(origin.HasPseudoElementStyle(PseudoId::kPseudoIdBefore));
    assert!(origin.HasPseudoElementStyle(PseudoId::kPseudoIdAfter));
    let cached = origin.GetCachedPseudoElementStyleWithoutArgument(PseudoId::kPseudoIdBefore);
    let before = unsafe { &*cached };
    assert!(before.HasAttrFunction());
    assert_eq!(before.Display(), style_values::EDisplay::kNone);
    assert!(unsafe {
        &*origin.GetCachedPseudoElementStyleWithoutArgument(PseudoId::kPseudoIdAfter)
    }
    .ContentPreventsBoxGeneration());
    set_attribute(&mut owner, target, "data-label", "two");
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let current = owner.GetDocument().ResolvedStyleFor(target).unwrap();
    assert!(current.before.is_none());
    let changed = unsafe { &*current.computed_style_owner.Get() }
        .GetCachedPseudoElementStyleWithoutArgument(PseudoId::kPseudoIdBefore);
    assert_ne!(changed, cached);
    let content = unsafe { &*changed }.GetContentData().unwrap();
    assert_eq!(
        unsafe { &*(content as *const TextContentData) }
            .GetText()
            .Utf8(),
        "two"
    );
    set_attribute(&mut owner, target, "class", "host show");
    assert!(engine.UpdateWith(&mut owner, &media(), &[]).unwrap().reattach);
    let current = owner.GetDocument().ResolvedStyleFor(target).unwrap();
    assert_eq!(current.before.as_ref().unwrap().text, "two");
    assert_eq!(
        unsafe { &*current.computed_style_owner.Get() }
            .GetCachedPseudoElementStyleWithoutArgument(PseudoId::kPseudoIdBefore),
        current.before.as_ref().unwrap().computed_style_owner.Get()
    );
    set_attribute(&mut owner, target, "class", "removed");
    assert!(engine.UpdateWith(&mut owner, &media(), &[]).unwrap().reattach);
    let current = owner.GetDocument().ResolvedStyleFor(target).unwrap();
    let origin = unsafe { &*current.computed_style_owner.Get() };
    assert!(!origin.HasAnyPseudoElementStyles());
    assert!(origin
        .GetCachedPseudoElementStyleWithoutArgument(PseudoId::kPseudoIdBefore)
        .is_null());
}

#[test]
fn first_line_resolves_the_receiving_block_and_inline_rules_against_the_override() {
    use crate::FirstLineStyleRequest;
    use layout_style::style::computed_style_constants::PseudoId;
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<style>
         section { --ink:red; color:blue }
         section::first-line { color:var(--ink); font-size:150% }
         div { --ink:lime; font-size:20px }
         .own { color:purple; font-size:50% }
         </style><section id=a><div id=b><span id=c>Text</span><span id=d class=own>Own</span></div></section>",
    );
    let inputs = std::rc::Rc::new(crate::embedder::StyleEnvironment::default());
    inputs.SetMedia(media());
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, inputs, Default::default());
    engine.RecalcStyleForDocument(&mut owner).unwrap();
    let document = owner.GetDocument();
    let ancestor = node(&owner, "a");
    let block = node(&owner, "b");
    let line = engine.ResolveFirstLineStyle(document, FirstLineStyleRequest::Block { ancestor, block })
        .unwrap().unwrap();
    let line_style = unsafe { &*line.Get() };
    assert_eq!(line_style.StyleType(), PseudoId::kPseudoIdFirstLine);
    assert_eq!(line_style.Color().GetColor(), Color::FromRGB(0, 255, 0));
    assert_eq!(line_style.GetFontDescription().ComputedSize(), 30.0);
    for (id, color, size) in [
        ("c", Color::FromRGB(0, 255, 0), 30.0),
        ("d", Color::FromRGB(128, 0, 128), 15.0),
    ] {
        let element = node(&owner, id);
        let ordinary = document.ResolvedStyleHandle(element).unwrap();
        let result = engine.ResolveFirstLineStyle(document, FirstLineStyleRequest::Inherited {
            element, parent: block, parent_style: line_style,
        }).unwrap().unwrap();
        let style = unsafe { &*result.Get() };
        assert_eq!(style.StyleType(), PseudoId::kPseudoIdFirstLineInherited);
        assert_eq!(style.Color().GetColor(), color);
        assert_eq!(style.GetFontDescription().ComputedSize(), size);
        assert!(std::sync::Arc::ptr_eq(&ordinary, &document.ResolvedStyleHandle(element).unwrap()));
    }
}

#[test]
fn first_line_inline_override_invalidates_even_when_ordinary_color_is_equal() {
    // external/wpt/css/css-pseudo/first-line-change-inline-color.html
    use crate::FirstLineStyleRequest;
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<style>p,.green{color:green}p::first-line{color:blue}</style>
         <p id=p>Blue <span id=target>Green</span> Blue</p>",
    );
    let inputs = std::rc::Rc::new(crate::embedder::StyleEnvironment::default());
    inputs.SetMedia(media());
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, inputs, Default::default());
    engine.RecalcStyleForDocument(&mut owner).unwrap();
    let parent = node(&owner, "p");
    let element = node(&owner, "target");
    let document = owner.GetDocument();
    let block = document.ResolvedStyleFor(parent).unwrap();
    let line = unsafe { &*block.computed_style_owner.Get() }.CachedFirstLineStyleForLayout().unwrap();
    let ordinary = document.ResolvedStyleFor(element).unwrap();
    let ordinary = unsafe { &*ordinary.computed_style_owner.Get() };
    let inherited = engine.ResolveFirstLineStyle(document, FirstLineStyleRequest::Inherited {
        element, parent, parent_style: line,
    }).unwrap().unwrap();
    let inherited = unsafe { &*inherited.Get() };
    assert_ne!(ordinary.Color().GetColor(), inherited.Color().GetColor());
    ordinary.SetCachedInheritedFirstLineStyle(Some(inherited));
    set_attribute(&mut owner, element, "class", "green");
    let change = engine.RecalcStyleForDocument(&mut owner).unwrap();
    assert!(change.paint && !change.layout && !change.reattach, "{change:?}");
}

#[test]
fn first_line_uses_the_originating_style_cache_and_invalidates_independently() {
    use layout_style::style::computed_style_constants::PseudoId;
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<style>
         div{display:block;font-size:16px;--size:24px}
         .on:first-line{font-size:var(--size);width:13px}
         .big::first-line{font-size:32px}
         .tint::first-line{color:red}
         </style><div id=target class=on>Text<br>more</div>",
    );
    let target = node(&owner, "target");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    let first_line_size = |owner: &dom::persistent_document::PersistentDocument| {
        let resolved = owner.ResolvedStyleFor(target).unwrap();
        let style = unsafe { &*resolved.computed_style_owner.Get() };
        assert_eq!(style.GetFontDescription().ComputedSize(), 16.0);
        assert!(resolved.first_letter.is_none());
        let line = style.GetCachedPseudoElementStyleWithoutArgument(PseudoId::kPseudoIdFirstLine);
        unsafe { line.as_ref() }.map(|line| {
            assert_eq!(line.StyleType(), PseudoId::kPseudoIdFirstLine);
            assert!(line.Width().IsAuto());
            line.GetFontDescription().ComputedSize()
        })
    };
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(first_line_size(owner.GetDocument()), Some(24.0));
    assert!(engine.UpdateWith(&mut owner, &media(), &[]).unwrap().IsEmpty());
    set_attribute(&mut owner, target, "class", "big");
    assert!(engine.UpdateWith(&mut owner, &media(), &[]).unwrap().layout);
    assert_eq!(first_line_size(owner.GetDocument()), Some(32.0));
    set_attribute(&mut owner, target, "class", "big tint");
    let change = engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(change.paint && !change.layout && !change.reattach, "{change:?}");
    set_attribute(&mut owner, target, "class", "");
    assert!(engine.UpdateWith(&mut owner, &media(), &[]).unwrap().layout);
    assert_eq!(first_line_size(owner.GetDocument()), None);
}

#[test]
fn production_pseudo_generation_respects_contents_and_suppressed_ancestors() {
    use layout_style::style::computed_style_constants::PseudoId;
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<style>.host{display:contents}.host::before{content:'yes'}.host::first-letter{font-size:40px}</style><div id=contents class=host>Text</div><section style='display:none'><div id=suppressed class=host>Text</div></section>",
    );
    let contents = node(&owner, "contents");
    let suppressed = node(&owner, "suppressed");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let contents = owner.GetDocument().ResolvedStyleFor(contents).unwrap();
    assert!(contents.before.is_some());
    assert!(contents.first_letter.is_none());
    assert!(unsafe { &*contents.computed_style_owner.Get() }
        .HasPseudoElementStyle(PseudoId::kPseudoIdFirstLetter));
    assert!(!unsafe { &*contents.computed_style_owner.Get() }
        .CanGeneratePseudoElement(PseudoId::kPseudoIdFirstLetter));
    assert!(owner.GetDocument().ResolvedStyleFor(suppressed).is_none());
    engine
        .EnsureComputedStyle(owner.GetDocumentMut(), &media(), &[], suppressed)
        .unwrap();
    let suppressed = owner.GetDocument().ResolvedStyleFor(suppressed).unwrap();
    assert!(unsafe { &*suppressed.computed_style_owner.Get() }.IsEnsuredInDisplayNone());
    assert!(suppressed.before.is_none());
    assert!(suppressed.first_letter.is_none());
    assert!(unsafe { &*suppressed.computed_style_owner.Get() }
        .GetCachedPseudoElementStyleWithoutArgument(PseudoId::kPseudoIdBefore)
        .is_null());
}

#[test]
fn production_pseudo_local_invalidation_and_unchanged_frame_reuse() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<style>.host{display:block;color:red} .host::before{content:attr(data-label) ' \\41'} .hidden::before{display:none} .host::after{content:none} .ancestor.on .host::after{content:'tail'}</style><section id=ancestor class=ancestor><div id=target class=host data-label=one>Text</div></section><div id=unrelated class=host data-label=other>Other</div>",
    );
    let target = node(&owner, "target");
    let ancestor = node(&owner, "ancestor");
    let unrelated = node(&owner, "unrelated");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(
        engine.Diagnostics().is_empty(),
        "{:?}",
        engine.Diagnostics()
    );
    let old = owner.GetDocument().ResolvedStyleHandle(target).unwrap();
    let other = owner.GetDocument().ResolvedStyleHandle(unrelated).unwrap();
    assert_eq!(old.before.as_ref().unwrap().text, "one A");
    assert!(old.after.is_none());
    assert!(engine.UpdateWith(&mut owner, &media(), &[]).unwrap().IsEmpty());
    assert_eq!(engine.Query().StyleStats().resolved_nodes, 0);
    assert!(std::sync::Arc::ptr_eq(
        &old,
        &owner.GetDocument().ResolvedStyleHandle(target).unwrap()
    ));
    set_attribute(&mut owner, target, "data-label", "two");
    assert!(engine.UpdateWith(&mut owner, &media(), &[]).unwrap().reattach);
    assert_eq!(
        owner
            .GetDocument()
            .ResolvedStyleFor(target)
            .unwrap()
            .before
            .as_ref()
            .unwrap()
            .text,
        "two A"
    );
    assert!(std::sync::Arc::ptr_eq(
        &other,
        &owner.GetDocument().ResolvedStyleHandle(unrelated).unwrap()
    ));
    set_attribute(&mut owner, ancestor, "class", "ancestor on");
    assert!(engine.UpdateWith(&mut owner, &media(), &[]).unwrap().reattach);
    assert_eq!(
        owner
            .GetDocument()
            .ResolvedStyleFor(target)
            .unwrap()
            .after
            .as_ref()
            .unwrap()
            .text,
        "tail"
    );
    let before = owner
        .GetDocument()
        .ResolvedStyleFor(target)
        .unwrap()
        .before
        .as_ref()
        .unwrap()
        .computed_style_owner
        .Get();
    set_attribute(&mut owner, target, "class", "host extra");
    assert!(engine.UpdateWith(&mut owner, &media(), &[]).unwrap().IsEmpty());
    assert_eq!(
        owner
            .GetDocument()
            .ResolvedStyleFor(target)
            .unwrap()
            .before
            .as_ref()
            .unwrap()
            .computed_style_owner
            .Get(),
        before
    );
    set_attribute(&mut owner, target, "class", "host hidden");
    assert!(engine.UpdateWith(&mut owner, &media(), &[]).unwrap().reattach);
    assert!(owner
        .GetDocument()
        .ResolvedStyleFor(target)
        .unwrap()
        .before
        .is_none());
}

#[test]
fn production_custom_properties_feed_cascade_and_invalidate_inheriting_children() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<div id=parent style='--size:31px;--tone:blue;--bottom:1px'><span id=child style='display:block;width:var(--size);height:var(--missing,9px);color:var(--tone);border:solid 1px;border-bottom-width:var(--bottom)'></span></div>",
    );
    let parent = node(&owner, "parent");
    let child = node(&owner, "child");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(
        engine.Diagnostics().is_empty(),
        "{:?}",
        engine.Diagnostics()
    );
    let resolved = owner.GetDocument().ResolvedStyleFor(child).unwrap();
    let style = unsafe { &*resolved.computed_style_owner.Get() };
    assert_eq!(style.Width().Pixels(), 31.0);
    assert_eq!(style.Height().Pixels(), 9.0);
    assert_eq!(style.Color().GetColor(), Color::FromRGB(0, 0, 255));
    assert_eq!(style.BorderBottomWidth(), 1);

    set_attribute(
        &mut owner,
        parent,
        "style",
        "--size:47px;--tone:red;--bottom:0",
    );
    let impact = engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(
        engine.Diagnostics().is_empty(),
        "{:?}",
        engine.Diagnostics()
    );
    let resolved = owner.GetDocument().ResolvedStyleFor(child).unwrap();
    let style = unsafe { &*resolved.computed_style_owner.Get() };
    assert_eq!(style.Width().Pixels(), 47.0);
    assert_eq!(style.Color().GetColor(), Color::FromRGB(255, 0, 0));
    assert_eq!(style.BorderBottomWidth(), 0);
    assert!(impact.layout);
}

#[test]
fn inherited_custom_property_change_skips_proven_passive_intermediaries() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut markup = String::from("<!doctype html><main id=parent style='--size:31px'>");
    for depth in 0..1_000 {
        markup.push_str(&format!("<div id=n{depth}>"));
    }
    markup.push_str("<span id=consumer style='width:var(--size)'></span>");
    for _ in 0..1_000 {
        markup.push_str("</div>");
    }
    markup.push_str("</main>");
    let mut owner = html_parser::html_parser::ParseHTML(&markup);
    let parent = node(&owner, "parent");
    let passive = node(&owner, "n500");
    let consumer = node(&owner, "consumer");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());

    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(width(&owner, consumer), 31.0);
    let passive_style = owner.GetDocument().ResolvedStyleHandle(passive).unwrap();

    set_attribute(&mut owner, parent, "style", "--size:47px");
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(width(&owner, consumer), 47.0);
    assert!(std::sync::Arc::ptr_eq(
        &passive_style,
        &owner.GetDocument().ResolvedStyleHandle(passive).unwrap()
    ));
    let stats = engine.Query().StyleStats();
    assert!(
        stats.resolved_nodes <= 2,
        "passive variable carriers must not repeat selector matching: {stats:?}"
    );
}

#[test]
fn inherited_custom_property_change_skips_unrelated_variable_consumers() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut markup =
        String::from("<!doctype html><main id=parent style='--size:31px;--tone:blue'>");
    for depth in 0..1_000 {
        markup.push_str(&format!("<div id=n{depth} style='color:var(--tone)'>"));
    }
    markup.push_str("<span id=consumer style='width:var(--size)'></span>");
    for _ in 0..1_000 {
        markup.push_str("</div>");
    }
    markup.push_str("</main>");
    let mut owner = html_parser::html_parser::ParseHTML(&markup);
    let parent = node(&owner, "parent");
    let unrelated = node(&owner, "n500");
    let consumer = node(&owner, "consumer");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());

    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(width(&owner, consumer), 31.0);
    let unrelated_style = owner.GetDocument().ResolvedStyleHandle(unrelated).unwrap();

    set_attribute(&mut owner, parent, "style", "--size:47px;--tone:blue");
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(width(&owner, consumer), 47.0);
    assert!(std::sync::Arc::ptr_eq(
        &unrelated_style,
        &owner.GetDocument().ResolvedStyleHandle(unrelated).unwrap()
    ));
    let stats = engine.Query().StyleStats();
    assert!(
        stats.resolved_nodes <= 2,
        "unrelated var() consumers must retain their computed_style style: {stats:?}"
    );
}

#[test]
fn inherited_custom_property_change_skips_unrelated_pseudo_variable_consumers() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut markup = String::from(
        "<!doctype html><style>.carrier::before{content:'';color:var(--tone)}</style>\
         <main id=parent style='--size:31px;--tone:blue'>",
    );
    for depth in 0..1_000 {
        markup.push_str(&format!("<div id=n{depth} class=carrier>"));
    }
    markup.push_str("<span id=consumer style='width:var(--size)'></span>");
    for _ in 0..1_000 {
        markup.push_str("</div>");
    }
    markup.push_str("</main>");
    let mut owner = html_parser::html_parser::ParseHTML(&markup);
    let parent = node(&owner, "parent");
    let unrelated = node(&owner, "n500");
    let consumer = node(&owner, "consumer");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());

    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(width(&owner, consumer), 31.0);
    let unrelated_style = owner.GetDocument().ResolvedStyleHandle(unrelated).unwrap();

    set_attribute(&mut owner, parent, "style", "--size:47px;--tone:blue");
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(width(&owner, consumer), 47.0);
    assert!(std::sync::Arc::ptr_eq(
        &unrelated_style,
        &owner.GetDocument().ResolvedStyleHandle(unrelated).unwrap()
    ));
    let stats = engine.Query().StyleStats();
    assert!(
        stats.resolved_nodes <= 2,
        "unrelated pseudo var() consumers must retain their computed_style style: {stats:?}"
    );
}

#[test]
fn inherited_custom_property_change_skips_proven_suppressed_elements() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut markup =
        String::from("<!doctype html><main id=parent style='--size:31px;--tone:blue'>");
    for depth in 0..1_000 {
        markup.push_str(&format!(
            "<div id=n{depth} style='display:none;color:var(--tone)'></div>"
        ));
    }
    markup.push_str("<span id=consumer style='width:var(--size)'></span></main>");
    let mut owner = html_parser::html_parser::ParseHTML(&markup);
    let parent = node(&owner, "parent");
    let suppressed = node(&owner, "n500");
    let consumer = node(&owner, "consumer");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());

    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(owner.GetDocument().ResolvedStyleFor(suppressed).is_none());
    assert_eq!(width(&owner, consumer), 31.0);

    set_attribute(&mut owner, parent, "style", "--size:47px;--tone:blue");
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(width(&owner, consumer), 47.0);
    assert!(owner.GetDocument().ResolvedStyleFor(suppressed).is_none());
    let stats = engine.Query().StyleStats();
    assert!(
        stats.resolved_nodes <= 2,
        "suppressed elements with unrelated var() dependencies must retain their proof: {stats:?}"
    );
}

#[test]
fn shadow_sheet_change_preserves_unrelated_document_dependency_proofs() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut markup =
        String::from("<!doctype html><main id=parent style='--size:31px;--tone:blue'>");
    for depth in 0..1_000 {
        markup.push_str(&format!(
            "<span id=n{depth} style='color:var(--tone)'></span>"
        ));
    }
    markup
        .push_str("<i id=consumer style='width:var(--size)'></i></main><x-host id=host></x-host>");
    let mut owner = html_parser::html_parser::ParseHTML(&markup);
    let parent = node(&owner, "parent");
    let unrelated = node(&owner, "n500");
    let consumer = node(&owner, "consumer");
    let host = node(&owner, "host");
    let shadow = owner
        .GetDocumentMut()
        .AttachShadowRoot(host, dom::persistent_document::DOMShadowRootMode::kOpen);
    let batches = InvalidationBatches::default();
    let mut engine = batches.engine(&owner);

    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let unrelated_style = owner.GetDocument().ResolvedStyleHandle(unrelated).unwrap();
    let identity = owner
        .GetDocumentMut()
        .RegisterConstructedStyleSheet(crate::ParseCSS(std::rc::Rc::new(weborigin::URLProvider), ":host{height:19px}"))
        .unwrap();
    owner
        .GetDocumentMut()
        .SetAdoptedStyleSheets(shadow, vec![identity, identity])
        .unwrap();
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();

    let changes = batches.rules.take();
    assert_eq!(changes.len(), 1);
    assert!(!changes[0].document && !changes[0].media);
    assert_eq!(changes[0].scopes, [owner.GetDocument().NodeHandle(shadow)]);
    assert_eq!(changes[0].new_owners, [identity, identity]);
    assert_eq!(unsafe { &*pointer(&owner, host) }.Height().Pixels(), 19.0);
    assert!(std::sync::Arc::ptr_eq(
        &unrelated_style,
        &owner.GetDocument().ResolvedStyleHandle(unrelated).unwrap()
    ));

    set_attribute(&mut owner, parent, "style", "--size:47px;--tone:blue");
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(batches.rules.borrow().is_empty(), "inline changes keep the active rules");
    assert_eq!(width(&owner, consumer), 47.0);
    assert!(std::sync::Arc::ptr_eq(
        &unrelated_style,
        &owner.GetDocument().ResolvedStyleHandle(unrelated).unwrap()
    ));
    assert!(
        engine.Query().StyleStats().resolved_nodes <= 2,
        "a shadow-only sheet change must retain document-scope variable dependency proofs"
    );
}

#[test]
fn incremental_inline_update_preserves_custom_property_dependency_proof() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><style>.carrier::before{content:'';color:var(--tone)}</style>\
         <main id=parent style='--size:31px;--tone:blue'>\
         <div id=target class=carrier style='width:10px'></div>\
         <span id=consumer style='width:var(--size)'></span></main>",
    );
    let parent = node(&owner, "parent");
    let target = node(&owner, "target");
    let consumer = node(&owner, "consumer");
    let cascade = std::rc::Rc::new(CascadeCalls::default());
    let mut engine = ResolverCalls::with_cascade(&cascade).engine(&owner);

    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    cascade.adjustments.borrow_mut().clear();
    let old = owner
        .GetDocument()
        .Node(target)
        .FindAttribute("style")
        .unwrap()
        .value
        .clone();
    let crate::CSSDeclarationMutation::ChangedIndependent(value) =
        crate::SetCSSDeclaration(&old, "width", "20px", "").unwrap()
    else {
        panic!("width replacement must be eligible for incremental inline style update");
    };
    let target_id = owner.GetDocument().Node(target).Id();
    owner
        .ApplyMutation(&dom::dom_mutation::DOMMutation {
            target_node_id: target_id,
            name: "style".into(),
            value,
            inline_style_independent: true,
            ..Default::default()
        })
        .unwrap();
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(
        engine.TranslatedRuleShadowStats().incremental_style_updates,
        1
    );
    assert_eq!(width(&owner, target), 20.0);
    let subject = owner.GetDocument().ElementHandle(target).unwrap();
    assert_eq!(cascade.inline.take(), [subject]);
    assert_eq!(
        cascade.adjustments.take(),
        [(subject, Adjustment::Computed), (subject, Adjustment::Uncacheable)]
    );
    let target_style = owner.GetDocument().ResolvedStyleHandle(target).unwrap();

    set_attribute(&mut owner, parent, "style", "--size:47px;--tone:blue");
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(width(&owner, consumer), 47.0);
    assert!(std::sync::Arc::ptr_eq(
        &target_style,
        &owner.GetDocument().ResolvedStyleHandle(target).unwrap()
    ));
    assert!(
        engine.Query().StyleStats().resolved_nodes <= 2,
        "incremental inline style must retain unrelated variable dependency proof"
    );
}

#[test]
fn suppressed_element_recalculates_when_its_display_variable_changes() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><main id=parent style='--visibility:none'>\
         <div id=target style='display:var(--visibility)'></div></main>",
    );
    let parent = node(&owner, "parent");
    let target = node(&owner, "target");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());

    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(owner.GetDocument().ResolvedStyleFor(target).is_none());

    set_attribute(&mut owner, parent, "style", "--visibility:block");
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let resolved = owner.GetDocument().ResolvedStyleFor(target).unwrap();
    assert!(resolved.generates_box);
    assert_eq!(
        unsafe { &*resolved.computed_style_owner.Get() }.Display(),
        EDisplay::kBlock
    );
}

#[test]
fn local_custom_property_declaration_stops_parent_change() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><main id=parent style='--size:31px'><div id=local style='--size:9px'><span id=consumer style='width:var(--size)'></span></div></main>",
    );
    let parent = node(&owner, "parent");
    let local = node(&owner, "local");
    let consumer = node(&owner, "consumer");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());

    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(width(&owner, consumer), 9.0);
    let local_style = owner.GetDocument().ResolvedStyleHandle(local).unwrap();
    assert!(unsafe { &*local_style.computed_style_owner.Get() }.HasVariableDeclaration());
    let consumer_style = owner.GetDocument().ResolvedStyleHandle(consumer).unwrap();

    set_attribute(&mut owner, parent, "style", "--size:47px");
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(width(&owner, consumer), 9.0);
    assert!(std::sync::Arc::ptr_eq(
        &local_style,
        &owner.GetDocument().ResolvedStyleHandle(local).unwrap()
    ));
    assert!(std::sync::Arc::ptr_eq(
        &consumer_style,
        &owner.GetDocument().ResolvedStyleHandle(consumer).unwrap()
    ));
}

#[test]
fn production_inherited_nested_custom_property_resolves_border_color() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<style>:root{--base:#d1d9e0;--alias:var(--base)}#target{border:1px solid transparent;border-color:var(--alias)}</style><button id=target>Text</button>",
    );
    let target = node(&owner, "target");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(
        engine.Diagnostics().is_empty(),
        "{:?}",
        engine.Diagnostics()
    );
    let style = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(target)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    assert_eq!(
        style.BorderTopColor().GetColor(),
        Color::FromRGB(209, 217, 224)
    );
}

#[test]
fn production_pseudo_sheet_removal_and_unsupported_requests_do_not_fake_content() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<style id=sheet>#target::before{content:'ok'} #target::after{content:'fallback';content:counter(item, symbols('x'))} #target::marker{color:red}</style><div id=target></div>",
    );
    let target = node(&owner, "target");
    let sheet = node(&owner, "sheet");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(engine
        .Diagnostics()
        .iter()
        .any(|d| matches!(d, crate::DocumentStyleError::Unsupported(_))));
    assert_eq!(
        owner
            .GetDocument()
            .ResolvedStyleFor(target)
            .unwrap()
            .before
            .as_ref()
            .unwrap()
            .text,
        "ok"
    );
    // An explicitly unsupported consumer is diagnosed and omitted through
    // the ordinary production parser; the valid earlier declaration remains.
    assert_eq!(
        owner
            .GetDocument()
            .ResolvedStyleFor(target)
            .unwrap()
            .after
            .as_ref()
            .unwrap()
            .text,
        "fallback"
    );
    owner
        .GetDocumentMut()
        .SetTextContent(sheet, "#target::before{content:normal}".into());
    assert!(engine.UpdateWith(&mut owner, &media(), &[]).unwrap().reattach);
    assert!(owner
        .GetDocument()
        .ResolvedStyleFor(target)
        .unwrap()
        .before
        .is_none());
}

#[test]
fn production_animation_transition_cascade_writes_computed_style_timing_lists() {
    use layout_style::style::css_timing_data::{
        PlaybackDirection, TimingFunction, TransitionBehavior, TransitionProperty,
    };
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<div id=parent style='animation-delay:250ms'><div id=target style='animation-delay:inherit;animation-duration:2s;transition-property:opacity,--progress;transition-behavior:allow-discrete'></div></div>",
    );
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        "#target{animation-duration:150ms!important;animation-direction:alternate-reverse;animation-timing-function:steps(3,jump-none);transition-duration:1s,200ms;transition-delay:-300ms}",
    ));
    let target = node(&owner, "target");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(
        engine.Diagnostics().is_empty(),
        "{:?}",
        engine.Diagnostics()
    );
    let initial = owner
        .GetDocument()
        .ResolvedStyleFor(target)
        .unwrap()
        .computed_style_owner
        .clone();
    let computed_style = unsafe { &*initial.Get() };
    let animation = unsafe { &*computed_style.Animations().Get() };
    assert_eq!(animation.DurationList(), &[Some(0.15)]);
    assert_eq!(animation.DelayStartList()[0].time_delay, 0.25);
    assert_eq!(
        animation.DirectionList(),
        &[PlaybackDirection::ALTERNATE_REVERSE]
    );
    assert!(matches!(
        &**animation.TimingFunctionList().first().unwrap(),
        TimingFunction::Steps {
            number_of_steps: 3,
            ..
        }
    ));
    let transition = unsafe { &*computed_style.Transitions().Get() };
    assert_eq!(transition.DurationList(), &[Some(1.0), Some(0.2)]);
    assert_eq!(transition.DelayStartList()[0].time_delay, -0.3);
    assert_eq!(
        transition.BehaviorList(),
        &[TransitionBehavior::kAllowDiscrete]
    );
    assert_eq!(
        transition.PropertyList()[0],
        TransitionProperty::Known(style_values::CSSPropertyID::kOpacity)
    );
    assert!(
        matches!(&transition.PropertyList()[1], TransitionProperty::Unknown(name) if name.Utf8() == "--progress")
    );

    set_attribute(
        &mut owner,
        target,
        "style",
        "animation-delay:500ms;transition-property:none;transition-duration:3s!important",
    );
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(
        engine.Diagnostics().is_empty(),
        "{:?}",
        engine.Diagnostics()
    );
    let updated = owner.GetDocument().ResolvedStyleFor(target).unwrap();
    let updated = unsafe { &*updated.computed_style_owner.Get() };
    assert_ne!(
        updated.Animations().Get(),
        computed_style.Animations().Get()
    );
    assert_ne!(
        updated.Transitions().Get(),
        computed_style.Transitions().Get()
    );
    assert_eq!(
        unsafe { &*updated.Animations().Get() }.DelayStartList()[0].time_delay,
        0.5
    );
    assert_eq!(
        unsafe { &*updated.Transitions().Get() }.DurationList(),
        &[Some(3.0)]
    );
    assert_eq!(
        unsafe { &*updated.Transitions().Get() }.PropertyList(),
        &[TransitionProperty::None]
    );
    assert_eq!(animation.DelayStartList()[0].time_delay, 0.25);
    assert_eq!(transition.DurationList(), &[Some(1.0), Some(0.2)]);
}

#[test]
fn production_position_and_repeat_values_reach_computed_style_style() {
    use layout_style::style::computed_style_constants::{BackgroundEdgeOrigin, EFillRepeat};
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML("<div id=target></div>");
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        "#target{object-position:left 10px top 20px;perspective-origin:25% 75%;transform-origin:10% 20% -3px;background-position:right 7px bottom 9px;background-repeat:round space;mask-position:left 3px top 4px;mask-repeat:no-repeat round}",
    ));
    let target = node(&owner, "target");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(
        engine.Diagnostics().is_empty(),
        "{:?}",
        engine.Diagnostics()
    );
    let style = owner.GetDocument().ResolvedStyleFor(target).unwrap();
    let computed_style = unsafe { &*style.computed_style_owner.Get() };
    assert_eq!(computed_style.ObjectPosition().X().Pixels(), 10.0);
    assert_eq!(computed_style.ObjectPosition().Y().Pixels(), 20.0);
    assert_eq!(computed_style.PerspectiveOrigin().X().PercentValue(), 25.0);
    assert_eq!(computed_style.PerspectiveOrigin().Y().PercentValue(), 75.0);
    assert_eq!(computed_style.GetTransformOrigin().X().PercentValue(), 10.0);
    assert_eq!(computed_style.GetTransformOrigin().Y().PercentValue(), 20.0);
    assert_eq!(computed_style.GetTransformOrigin().Z(), -3.0);
    let background = computed_style.BackgroundLayers();
    assert_eq!(background.PositionX().Pixels(), 7.0);
    assert_eq!(background.PositionY().Pixels(), 9.0);
    assert_eq!(background.BackgroundXOrigin(), BackgroundEdgeOrigin::kRight);
    assert_eq!(
        background.BackgroundYOrigin(),
        BackgroundEdgeOrigin::kBottom
    );
    assert_eq!(background.Repeat().x, EFillRepeat::kRoundFill);
    assert_eq!(background.Repeat().y, EFillRepeat::kSpaceFill);
    let mask = computed_style.MaskLayers();
    assert_eq!(mask.PositionX().Pixels(), 3.0);
    assert_eq!(mask.PositionY().Pixels(), 4.0);
    assert_eq!(mask.Repeat().x, EFillRepeat::kNoRepeatFill);
    assert_eq!(mask.Repeat().y, EFillRepeat::kRoundFill);
}

#[test]
fn production_scope_root_limit_nested_and_self_limit() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<main class=outer id=root><p id=direct class=item></p><section class=inner><p id=nested class=item></p></section><aside class=stop><p id=limited class=item></p><section class=inner><p id=blocked class=item></p></section></aside></main><p id=outside class=item></p>",
    );
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(std::rc::Rc::new(weborigin::URLProvider), ".item{width:1px;height:2px} @scope (.outer) to (.stop){.item{width:10px} :scope{padding-left:3px} @scope (.inner){& > .item{height:20px}}} @scope (.outer) to (:scope){.item{width:99px}}"));
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    for (id, width, height) in [
        ("direct", 10.0, 2.0),
        ("nested", 10.0, 20.0),
        ("limited", 1.0, 2.0),
        ("blocked", 1.0, 2.0),
        ("outside", 1.0, 2.0),
    ] {
        let style = owner
            .GetDocument()
            .ResolvedStyleFor(node(&owner, id))
            .unwrap();
        let computed_style = unsafe { &*style.computed_style_owner.Get() };
        assert_eq!(
            (
                computed_style.Width().Pixels(),
                computed_style.Height().Pixels()
            ),
            (width, height),
            "{id}: {:?}",
            engine.Diagnostics()
        );
    }
    let root = owner
        .GetDocument()
        .ResolvedStyleFor(node(&owner, "root"))
        .unwrap();
    assert_eq!(
        unsafe { &*root.computed_style_owner.Get() }
            .PaddingLeft()
            .Pixels(),
        3.0
    );
    assert!(
        engine.Diagnostics().is_empty(),
        "{:?}",
        engine.Diagnostics()
    );
}

#[test]
fn production_scope_proximity_precedes_order_after_specificity_and_layer() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<main class=far><section class=near><p id=target class=item></p></section></main>",
    );
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(std::rc::Rc::new(weborigin::URLProvider), "@layer first,second; @scope (.near){.item{width:11px;height:12px}} @scope (.far){.item{width:21px} #target{height:22px}} .item{width:31px} @layer first{@scope (.near){.item{padding-left:13px}}} @layer second{@scope (.far){.item{padding-left:23px}}}"));
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let computed_style = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(node(&owner, "target"))
            .unwrap()
            .computed_style_owner
            .Get()
    };
    assert_eq!(computed_style.Width().Pixels(), 11.0);
    assert_eq!(computed_style.Height().Pixels(), 22.0);
    assert_eq!(computed_style.PaddingLeft().Pixels(), 23.0);
    assert!(
        engine.Diagnostics().is_empty(),
        "{:?}",
        engine.Diagnostics()
    );
}

#[test]
fn production_scope_implicit_owner_and_root_limit_mutation_invalidation() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><main id=root class=active><style>@scope{.item{width:7px}} @scope (.active) to (.stop){.item{height:9px}}</style><section id=limit><p id=target class=item></p></section></main><p id=outside class=item></p>",
    );
    // An ownerless implicit scope must never become a document-wide rule.
    owner
        .GetDocumentMut()
        .AppendStyleSheet(crate::ParseCSS(std::rc::Rc::new(weborigin::URLProvider), "@scope{.item{width:99px}}"));
    let root = node(&owner, "root");
    let limit = node(&owner, "limit");
    let target = node(&owner, "target");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let stats = engine.TranslatedRuleShadowStats();
    assert!(stats.translated_style_resolver_applied >= 1, "{stats:?}");
    assert_eq!(stats.translated_style_resolver_failures, 0, "{stats:?}");
    let read = |owner: &dom::DOM| {
        let n = unsafe {
            &*owner
                .GetDocument()
                .ResolvedStyleFor(target)
                .unwrap()
                .computed_style_owner
                .Get()
        };
        (
            n.Width().Pixels(),
            n.Height().IsFixed().then(|| n.Height().Pixels()),
        )
    };
    assert_eq!(read(&owner), (7.0, Some(9.0)));
    let outside = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(node(&owner, "outside"))
            .unwrap()
            .computed_style_owner
            .Get()
    };
    assert!(!outside.Width().IsFixed());
    owner.GetDocumentMut().SetAttribute(
        limit,
        dom::persistent_document::DOMAttribute {
            local_name: "class".into(),
            value: "stop".into(),
            ..Default::default()
        },
    );
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(read(&owner), (7.0, None));
    owner.GetDocumentMut().SetAttribute(
        limit,
        dom::persistent_document::DOMAttribute {
            local_name: "class".into(),
            value: "".into(),
            ..Default::default()
        },
    );
    owner.GetDocumentMut().SetAttribute(
        root,
        dom::persistent_document::DOMAttribute {
            local_name: "class".into(),
            value: "inactive".into(),
            ..Default::default()
        },
    );
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(read(&owner), (7.0, None));
    owner.GetDocumentMut().SetAttribute(
        root,
        dom::persistent_document::DOMAttribute {
            local_name: "class".into(),
            value: "active".into(),
            ..Default::default()
        },
    );
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(read(&owner), (7.0, Some(9.0)));
    assert!(
        engine.Diagnostics().is_empty(),
        "{:?}",
        engine.Diagnostics()
    );
}

#[test]
fn production_container_query_reaches_translated_style_resolver_main_entry() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><main id=root><section id=container><p id=target class=item></p></section>         <p id=unrelated></p><p></p><p></p><p></p><p></p></main>",
    );
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        "#container{container-type:inline-size}.item{width:7px}.enabled .item{height:23px}\
         @container (width > 100px){.item{width:41px}}",
    ));
    let container = node(&owner, "container");
    let target = node(&owner, "target");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());

    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let full = engine.Query().StyleStats().resolved_nodes;
    let initial = owner
        .GetDocument()
        .ResolvedStyleFor(target)
        .unwrap()
        .computed_style_owner
        .clone();
    assert!(
        unsafe { &*initial.Get() }.DependsOnSizeContainerQueries(),
        "a false query still records its dependency"
    );
    let unrelated = node(&owner, "unrelated");
    owner.GetDocumentMut().SetAttribute(
        unrelated,
        dom::persistent_document::DOMAttribute {
            local_name: "data-value".into(),
            value: "typed".into(),
            ..Default::default()
        },
    );
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(
        engine.Query().StyleStats().resolved_nodes < full,
        "unrelated edits must not recalc the whole document because @container exists"
    );
    let root = node(&owner, "root");
    set_attribute(&mut owner, root, "class", "enabled");
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(unsafe { &*pointer(&owner, target) }.Height().Pixels(), 23.0);
    assert!(
        engine.Query().StyleStats().resolved_nodes <= 2,
        "compiled class invalidation must reach only its subject even beside conditional rules"
    );
    owner.GetDocumentMut().RemoveAttributeDefault(root, "class");
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(unsafe { &*pointer(&owner, target) }.Height().IsAuto());
    assert!(
        engine.Query().StyleStats().resolved_nodes <= 2,
        "removed class keys must remain available to invalidation"
    );

    assert!(engine
        .SetContainerSizes(owner.GetDocument(), [(container, 200.0, 50.0)])
        .unwrap());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let wide = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(target)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    assert_eq!(wide.Width().Pixels(), 41.0);
    assert!(
        engine.Query().StyleStats().resolved_nodes < full,
        "a size change visits container dependents rather than the whole document"
    );
    let stats = engine.TranslatedRuleShadowStats();
    assert!(stats.translated_style_resolver_applied >= 1, "{stats:?}");
    assert_eq!(stats.translated_style_resolver_failures, 0, "{stats:?}");

    assert!(engine
        .SetContainerSizes(owner.GetDocument(), [(container, 80.0, 50.0)])
        .unwrap());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let narrow = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(target)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    assert_eq!(narrow.Width().Pixels(), 7.0);
    let stats = engine.TranslatedRuleShadowStats();
    assert!(stats.translated_style_resolver_applied >= 1, "{stats:?}");
    assert_eq!(stats.translated_style_resolver_failures, 0, "{stats:?}");
}

#[test]
fn production_slotted_shadow_container_query_uses_flat_tree_ancestry_in_update() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><x-host id=host><p id=target class=item slot=named></p></x-host>",
    );
    let host = node(&owner, "host");
    let target = node(&owner, "target");
    let container = {
        let document = owner.GetDocumentMut();
        let shadow =
            document.AttachShadowRoot(host, dom::persistent_document::DOMShadowRootMode::kOpen);
        let container = document.CreateElement(
            dom::persistent_document::DOMNamespace::kHTML,
            "section".into(),
            vec![dom::persistent_document::DOMAttribute {
                local_name: "style".into(),
                value: "container-type:size".into(),
                ..Default::default()
            }],
        );
        let slot = document.CreateElement(
            dom::persistent_document::DOMNamespace::kHTML,
            "slot".into(),
            vec![dom::persistent_document::DOMAttribute {
                local_name: "name".into(),
                value: "named".into(),
                ..Default::default()
            }],
        );
        document.AppendChild(shadow, container);
        document.AppendChild(container, slot);
        assert_eq!(document.AssignedSlot(target), Some(slot));

        let initial = unsafe {
            &*layout_style::style::computed_style::ComputedStyle::GetInitialStyleSingleton()
        };
        let mut builder =
            layout_style::style::computed_style::ComputedStyleBuilder::from_style(initial);
        builder.SetContainerType(1);
        let computed_style = foundation::Persistent::from_ptr(
            builder.TakeStyle() as *mut layout_style::style::computed_style::ComputedStyle
        );
        let mut resolved = dom::persistent_document::ResolvedNodeStyle::default();
        resolved.SetComputedStyleOwner(computed_style);
        document.SetResolvedStyle(container, resolved);
        container
    };
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        ".item{width:7px}@container (width > 100px){.item{width:41px}}",
    ));
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());

    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(engine
        .SetContainerSizes(owner.GetDocument(), [(container, 200.0, 50.0)])
        .unwrap());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let wide = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(target)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    assert_eq!(wide.Width().Pixels(), 41.0);
    let stats = engine.TranslatedRuleShadowStats();
    assert!(stats.translated_style_resolver_applied >= 1, "{stats:?}");
    assert_eq!(stats.translated_style_resolver_failures, 0, "{stats:?}");

    assert!(engine
        .SetContainerSizes(owner.GetDocument(), [(container, 80.0, 50.0)])
        .unwrap());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let narrow = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(target)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    assert_eq!(narrow.Width().Pixels(), 7.0);
    let stats = engine.TranslatedRuleShadowStats();
    assert!(stats.translated_style_resolver_applied >= 1, "{stats:?}");
    assert_eq!(stats.translated_style_resolver_failures, 0, "{stats:?}");
}

#[test]
fn update_uses_flat_tree_style_parents_for_slot_assignment_and_fallback() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><x-host id=host style='font-size:31px'>\
         <span id=assigned slot=named></span>\
         <span id=unassigned slot=missing><i id=unassigned-child></i></span>\
         </x-host>",
    );
    let host = node(&owner, "host");
    let assigned = node(&owner, "assigned");
    let unassigned = node(&owner, "unassigned");
    let unassigned_child = node(&owner, "unassigned-child");
    let (slot, fallback, fallback_child, shadow_child) = {
        let document = owner.GetDocumentMut();
        let shadow =
            document.AttachShadowRoot(host, dom::persistent_document::DOMShadowRootMode::kOpen);
        let shadow_child = document.CreateElementDefault(
            dom::persistent_document::DOMNamespace::kHTML,
            "section".into(),
        );
        let slot = document.CreateElement(
            dom::persistent_document::DOMNamespace::kHTML,
            "slot".into(),
            vec![
                dom::persistent_document::DOMAttribute {
                    local_name: "name".into(),
                    value: "named".into(),
                    ..Default::default()
                },
                dom::persistent_document::DOMAttribute {
                    local_name: "style".into(),
                    value: "font-size:23px".into(),
                    ..Default::default()
                },
            ],
        );
        let fallback = document
            .CreateElementDefault(dom::persistent_document::DOMNamespace::kHTML, "b".into());
        let fallback_child = document.CreateElementDefault(
            dom::persistent_document::DOMNamespace::kHTML,
            "small".into(),
        );
        document.AppendChild(fallback, fallback_child);
        document.AppendChild(slot, fallback);
        document.AppendChild(shadow, shadow_child);
        document.AppendChild(shadow, slot);
        assert_eq!(document.AssignedSlot(assigned), Some(slot));
        assert_eq!(document.AssignedSlot(unassigned), None);
        (slot, fallback, fallback_child, shadow_child)
    };
    let initial = crate::resolver::style_resolver::InitialStyleForDocument(
        &media(),
        crate::resolver::style_builder::ColorSchemeSettings::default(),
    );
    let initial_size = unsafe { &*initial.Get() }
        .GetFontDescription()
        .SpecifiedSize();
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());

    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(font_size(&owner, host), 31.0);
    assert_eq!(font_size(&owner, shadow_child), 31.0);
    assert_eq!(font_size(&owner, slot), 23.0);
    assert_eq!(font_size(&owner, assigned), 23.0);
    assert_eq!(font_size(&owner, unassigned), initial_size);
    assert_eq!(font_size(&owner, unassigned_child), initial_size);
    assert_eq!(font_size(&owner, fallback), initial_size);
    assert_eq!(font_size(&owner, fallback_child), initial_size);

    owner.GetDocumentMut().Remove(assigned);
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(font_size(&owner, fallback), 23.0);
    assert_eq!(font_size(&owner, fallback_child), 23.0);
}

#[test]
fn update_consumes_ordered_manual_slot_owners_and_fallback_activation() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><x-host id=host style='font-size:31px'>\
         <span id=first></span><span id=second></span></x-host>",
    );
    let host = node(&owner, "host");
    let first = node(&owner, "first");
    let second = node(&owner, "second");
    let (primary, secondary, fallback) = {
        let document = owner.GetDocumentMut();
        let shadow = document.AttachShadowRootWithSlotAssignment(
            host,
            dom::persistent_document::DOMShadowRootMode::kOpen,
            dom::persistent_document::DOMSlotAssignmentMode::kManual,
        );
        let primary = document.CreateElement(
            dom::persistent_document::DOMNamespace::kHTML,
            "slot".into(),
            vec![dom::persistent_document::DOMAttribute {
                local_name: "style".into(),
                value: "font-size:23px".into(),
                ..Default::default()
            }],
        );
        let secondary = document.CreateElement(
            dom::persistent_document::DOMNamespace::kHTML,
            "slot".into(),
            vec![dom::persistent_document::DOMAttribute {
                local_name: "style".into(),
                value: "font-size:29px".into(),
                ..Default::default()
            }],
        );
        let fallback = document
            .CreateElementDefault(dom::persistent_document::DOMNamespace::kHTML, "b".into());
        document.AppendChild(primary, fallback);
        document.AppendChild(shadow, primary);
        document.AppendChild(shadow, secondary);
        assert!(document.AssignSlotNodes(primary, vec![second, first, second]));
        assert_eq!(document.ManuallyAssignedNodes(primary), [second, first]);
        assert_eq!(document.ManuallyAssignedSlot(first), Some(primary));
        assert_eq!(document.AssignedNodes(primary), [second, first]);
        (primary, secondary, fallback)
    };
    let initial = crate::resolver::style_resolver::InitialStyleForDocument(
        &media(),
        crate::resolver::style_builder::ColorSchemeSettings::default(),
    );
    let initial_size = unsafe { &*initial.Get() }
        .GetFontDescription()
        .SpecifiedSize();
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());

    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(font_size(&owner, first), 23.0);
    assert_eq!(font_size(&owner, second), 23.0);
    assert_eq!(font_size(&owner, fallback), initial_size);

    {
        let document = owner.GetDocumentMut();
        assert!(document.AssignSlotNodes(secondary, vec![first]));
        assert_eq!(document.ManuallyAssignedNodes(primary), [second]);
        assert_eq!(document.ManuallyAssignedNodes(secondary), [first]);
    }
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(font_size(&owner, first), 29.0);
    assert_eq!(font_size(&owner, second), 23.0);

    assert!(owner.GetDocumentMut().AssignSlotNodes(primary, Vec::new()));
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert_eq!(font_size(&owner, second), initial_size);
    assert_eq!(font_size(&owner, fallback), 23.0);
}

#[test]
fn production_animation_shorthand_names_composition_and_inheritance_reach_computed_style_data() {
    use layout_style::style::css_timing_data::{
        CompositeOperation, PlaybackDirection, StyleTimeline, TimingFunction,
    };
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<div id=parent style='animation:fade 2s steps(calc(3)) -250ms 2 alternate both paused,fade 1s linear;animation-composition:add,accumulate'><div id=target style='animation:inherit;animation-composition:inherit'></div></div>",
    );
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        "@keyframes fade{from{opacity:0}to{opacity:1}}",
    ));
    let target = node(&owner, "target");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(
        engine.Diagnostics().is_empty(),
        "{:?}",
        engine.Diagnostics()
    );
    let style = owner
        .GetDocument()
        .ResolvedStyleFor(target)
        .unwrap()
        .computed_style_owner
        .clone();
    let computed_style = unsafe { &*style.Get() };
    let animation = unsafe { &*computed_style.Animations().Get() };
    assert_eq!(
        unsafe { &*animation.NameList()[0].Get() }.GetName().Utf8(),
        "fade"
    );
    assert_eq!(animation.DurationList(), &[Some(2.0), Some(1.0)]);
    assert_eq!(
        animation.GetComposition(1),
        CompositeOperation::kCompositeAccumulate
    );
    assert_eq!(
        animation.ConvertToTiming(0).direction,
        PlaybackDirection::ALTERNATE_NORMAL
    );
    assert!(matches!(
        &*animation.ConvertToTiming(0).timing_function,
        TimingFunction::Steps {
            number_of_steps: 3,
            ..
        }
    ));
    assert_eq!(
        animation.TimelineList(),
        &[StyleTimeline::Keyword(style_values::CSSValueID::kAuto)]
    );
    assert!(animation.RangeStartList()[0].is_none() && animation.RangeEndList()[0].is_none());
    set_attribute(
        &mut owner,
        target,
        "style",
        "animation:none;animation-composition:replace",
    );
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(
        engine.Diagnostics().is_empty(),
        "{:?}",
        engine.Diagnostics()
    );
    let updated = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(target)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    let updated = unsafe { &*updated.Animations().Get() };
    assert!(updated.NameList()[0].Get().is_null());
    assert_eq!(updated.DurationList(), &[None]);
    assert_eq!(
        updated.GetComposition(0),
        CompositeOperation::kCompositeReplace
    );
    assert_eq!(animation.DurationList(), &[Some(2.0), Some(1.0)]);
}

#[test]
fn production_grid_template_areas_shorthand_and_inheritance_reach_computed_style_grid_data() {
    use foundation::String;
    use layout_style::style::computed_style_constants::GridAutoFlow;
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<div id=parent style='display:grid;grid: auto-flow dense 12px / 1fr 40px'><div id=target style='grid:inherit'></div></div>",
    );
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        "#target{grid-template:\"head head\" 20px \"main side\" / 2fr 30px!important}",
    ));
    let target = node(&owner, "target");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(
        engine.Diagnostics().is_empty(),
        "{:?}",
        engine.Diagnostics()
    );
    let style = owner
        .GetDocument()
        .ResolvedStyleFor(target)
        .unwrap()
        .computed_style_owner
        .clone();
    let computed_style = unsafe { &*style.Get() };
    let areas = unsafe { &*computed_style.GridTemplateAreas().Get() };
    assert_eq!((areas.row_count, areas.column_count), (2, 2));
    assert_eq!(
        areas.implicit_named_grid_row_lines[&String::from("head-end")],
        vec![1]
    );
    assert_eq!(
        computed_style.GetGridAutoFlow(),
        GridAutoFlow::kAutoFlowRowDense
    );
    assert_eq!(
        computed_style
            .GridAutoRows()
            .RepeatTrackSize(0, 0)
            .MinTrackBreadth()
            .Pixels(),
        12.0
    );
    let columns = unsafe { &*computed_style.SpecifiedGridTemplateColumns().Get() }.GetTrackList();
    assert_eq!(
        columns.RepeatTrackSize(0, 0).MaxTrackBreadth().FlexValue(),
        2.0
    );
    set_attribute(&mut owner, target, "style", "grid:none!important");
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(
        engine.Diagnostics().is_empty(),
        "{:?}",
        engine.Diagnostics()
    );
    let updated = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(target)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    assert!(
        updated.GridTemplateAreas().Get().is_null()
            && updated.SpecifiedGridTemplateColumns().Get().is_null()
            && updated.SpecifiedGridTemplateRows().Get().is_null()
    );
    assert_eq!(updated.GetGridAutoFlow(), GridAutoFlow::kAutoFlowRow);
    assert!(updated
        .GridAutoRows()
        .RepeatTrackSize(0, 0)
        .MinTrackBreadth()
        .IsAuto());
    assert_eq!(areas.row_count, 2);
}

#[test]
fn named_grid_lines_reach_computed_style_track_list_and_grid_positions() {
    use foundation::String;

    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML("<div id=target></div>");
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        "#target { display:grid; grid-template-rows:1fr [line1] 2fr [line2] 1fr; \
         grid-row-start:line1; grid-row-end:line2 }",
    ));
    let target = node(&owner, "target");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let stats = engine.TranslatedRuleShadowStats();
    assert_eq!(stats.translated_style_resolver_failures, 0, "{stats:?}");

    let computed_style = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(target)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    let rows = unsafe { &*computed_style.SpecifiedGridTemplateRows().Get() };
    assert_eq!(rows.GetTrackList().TrackCountWithoutAutoRepeat(), 3);
    assert_eq!(rows.GetNamedGridLines()[&String::from("line1")], [1]);
    assert_eq!(rows.GetNamedGridLines()[&String::from("line2")], [2]);
    assert!(computed_style.GridRowStart().IsNamedGridArea());
    assert_eq!(
        computed_style.GridRowStart().NamedGridLine().Utf8(),
        "line1"
    );
    assert!(computed_style.GridRowEnd().IsNamedGridArea());
    assert_eq!(computed_style.GridRowEnd().NamedGridLine().Utf8(), "line2");
}

#[test]
fn translated_element_resolution_retains_dynamic_pseudo_markers() {
    use layout_style::style::computed_style_constants::PseudoId;

    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML("<!doctype html><a id=target class=link></a>");
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        ".link{color:#123456}.link::before{content:'marker'}",
    ));
    let target = node(&owner, "target");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();

    let stats = engine.TranslatedRuleShadowStats();
    assert_eq!(stats.translated_style_resolver_failures, 0, "{stats:?}");
    assert!(stats.translated_style_resolver_applied > 0, "{stats:?}");
    let style = owner.GetDocument().ResolvedStyleFor(target).unwrap();
    let computed_style = unsafe { &*style.computed_style_owner.Get() };
    assert!(computed_style.HasPseudoElementStyle(PseudoId::kPseudoIdBefore));
    assert_eq!(
        style.before.as_ref().map(|pseudo| pseudo.text.as_str()),
        Some("marker")
    );
}

#[test]
fn fetched_background_css_values_reach_computed_style_fill_layer_cache() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><div id=pending></div><div id=loaded></div><div id=local></div><div id=data></div><div id=gradient></div><div id=relative></div>",
    );
    owner
        .GetDocumentMut()
        .AppendStyleSheet(crate::ParseCSSWithBase(
            std::rc::Rc::new(weborigin::URLProvider),
            "#pending{background-image:url(https://example.test/pending.svg)}\
         #loaded{background-image:url(https://example.test/loaded.png)}\
         #local{background-image:url(#icon)}\
         #data{background-image:url(\"data:image/svg+xml,%3Csvg/%3E\")}\
         #gradient{background-image:linear-gradient(red,blue)}\
         #relative{background-image:url(../image.svg)}",
            "https://example.test/css/main.css",
        ));
    owner.GetDocumentMut().SetImageResource(
        "https://example.test/loaded.png".into(),
        dom::ImageResourceMetadata {
            id: 104,
            natural_width: 100.0,
            natural_height: 100.0,
            resolution_scale: 1.0,
            orientation: Default::default(),
            known_to_be_opaque: false,
            is_cors_same_origin: false,
        },
    );
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(
        engine.Diagnostics().is_empty(),
        "{:?}",
        engine.Diagnostics()
    );
    assert_eq!(
        engine
            .TranslatedRuleShadowStats()
            .translated_style_resolver_failures,
        0
    );
    for (id, url) in [
        ("pending", Some("https://example.test/pending.svg")),
        ("loaded", Some("https://example.test/loaded.png")),
        ("local", Some("#icon")),
        ("data", Some("data:image/svg+xml,%3Csvg/%3E")),
        ("gradient", None),
        ("relative", Some("https://example.test/image.svg")),
    ] {
        let computed_style = unsafe {
            &*owner
                .GetDocument()
                .ResolvedStyleFor(node(&owner, id))
                .unwrap()
                .computed_style_owner
                .Get()
        };
        let layers = computed_style.BackgroundLayers();
        let image = layers.GetImage();
        assert!(!image.is_null(), "{id}");
        let value = unsafe { &*image }.CssValue();
        assert!(!value.is_null(), "{id}");
        assert!(layers.AnyLayerHasImage(), "{id}");
        assert_eq!(layers.AnyLayerHasUrlImage(), url.is_some(), "{id}");
        if let Some(url) = url {
            let value = unsafe { &*value }.AsImageValue().unwrap();
            assert_eq!(value.CachedImage(), image);
            assert_eq!(value.UrlData().unresolved_url.as_ref(), url);
        } else {
            assert!(unsafe { &*value }.IsImageGeneratorValue());
        }
    }
}

#[test]
fn html_hidden_presentation_hint_uses_computed_style_display_and_author_hint_origin() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><style>#override { display:block } #contents {display:contents}</style>\
         <div id=empty hidden></div><span id=invalid hidden=false></span>\
         <slot id=slot hidden></slot><div id=override hidden></div>\
         <div id=contents hidden></div><div id=inline hidden style='display:flex'></div>\
         <div id=direction hidden dir=rtl></div>",
    );
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    for (name, expected) in [
        ("empty", EDisplay::kNone),
        ("invalid", EDisplay::kNone),
        ("slot", EDisplay::kNone),
        ("override", EDisplay::kBlock),
        ("contents", EDisplay::kContents),
        ("inline", EDisplay::kFlex),
        ("direction", EDisplay::kNone),
    ] {
        let index = node(&owner, name);
        engine
            .EnsureComputedStyle(owner.GetDocumentMut(), &media(), &[], index)
            .unwrap();
        let resolved = owner.GetDocument().ResolvedStyleFor(index).unwrap();
        assert_eq!(
            unsafe { &*resolved.computed_style_owner.Get() }.Display(),
            expected,
            "{name}"
        );
        assert_eq!(
            resolved.display_contents,
            expected == EDisplay::kContents,
            "{name}"
        );
        assert_eq!(
            resolved.generates_box,
            !matches!(expected, EDisplay::kNone | EDisplay::kContents),
            "{name}"
        );
    }
    let rtl = node(&owner, "direction");
    assert_eq!(
        unsafe {
            &*owner
                .GetDocument()
                .ResolvedStyleFor(rtl)
                .unwrap()
                .computed_style_owner
                .Get()
        }
        .Direction(),
        foundation::TextDirection::kRtl
    );
    assert_eq!(
        engine
            .TranslatedRuleShadowStats()
            .translated_style_resolver_failures,
        0
    );
}

#[test]
fn html_hidden_until_found_uses_content_visibility_and_attribute_mutations_recompute() {
    use style_values::EContentVisibility;
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><div id=target hidden=until-found></div>\
         <div id=upper hidden=UNTIL-FOUND></div><div id=space hidden=' until-found'></div>\
         <div id=override hidden=until-found style='content-visibility:visible'></div>",
    );
    let target = node(&owner, "target");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    for name in ["target", "upper"] {
        let resolved = owner
            .GetDocument()
            .ResolvedStyleFor(node(&owner, name))
            .unwrap();
        let computed_style = unsafe { &*resolved.computed_style_owner.Get() };
        assert_ne!(computed_style.Display(), EDisplay::kNone, "{name}");
        assert_eq!(
            computed_style.ContentVisibility(),
            EContentVisibility::kHidden,
            "{name}"
        );
    }
    let space = node(&owner, "space");
    assert!(owner.GetDocument().ResolvedStyleFor(space).is_none());
    engine
        .EnsureComputedStyle(owner.GetDocumentMut(), &media(), &[], space)
        .unwrap();
    let spaced = owner
        .GetDocument()
        .ResolvedStyleFor(node(&owner, "space"))
        .unwrap();
    assert_eq!(
        unsafe { &*spaced.computed_style_owner.Get() }.Display(),
        EDisplay::kNone
    );
    let over = owner
        .GetDocument()
        .ResolvedStyleFor(node(&owner, "override"))
        .unwrap();
    assert_eq!(
        unsafe { &*over.computed_style_owner.Get() }.ContentVisibility(),
        EContentVisibility::kVisible
    );
    for value in ["", "until-found", "false", "UNTIL-FOUND"] {
        set_attribute(&mut owner, target, "hidden", value);
        engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
        engine
            .EnsureComputedStyle(owner.GetDocumentMut(), &media(), &[], target)
            .unwrap();
        let computed_style = unsafe {
            &*owner
                .GetDocument()
                .ResolvedStyleFor(target)
                .unwrap()
                .computed_style_owner
                .Get()
        };
        let until_found = value.eq_ignore_ascii_case("until-found");
        assert_eq!(
            computed_style.Display() == EDisplay::kNone,
            !until_found,
            "{value}"
        );
        assert_eq!(
            computed_style.ContentVisibility(),
            if until_found {
                EContentVisibility::kHidden
            } else {
                EContentVisibility::kVisible
            },
            "{value}"
        );
    }
    owner.GetDocumentMut().RemoveAttribute(target, "hidden", "");
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let computed_style = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(target)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    assert_ne!(computed_style.Display(), EDisplay::kNone);
    assert_eq!(
        computed_style.ContentVisibility(),
        EContentVisibility::kVisible
    );
    assert_eq!(
        engine
            .TranslatedRuleShadowStats()
            .translated_style_resolver_failures,
        0
    );
}

#[test]
fn html_hidden_hint_does_not_apply_to_foreign_elements_or_namespaced_attributes() {
    use dom::persistent_document::{DOMAttribute, DOMNamespace};
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML("<!doctype html><div id=host></div>");
    let host = node(&owner, "host");
    let mut cases = Vec::new();
    for namespace in [
        DOMNamespace::kSVG,
        DOMNamespace::kMathML,
        DOMNamespace::kNone,
        DOMNamespace::kHTML,
    ] {
        let name = match namespace {
            DOMNamespace::kSVG => "svg",
            DOMNamespace::kMathML => "math",
            _ => "div",
        };
        let index = owner
            .GetDocumentMut()
            .CreateElementDefault(namespace, name.into());
        owner.GetDocumentMut().SetAttribute(
            index,
            DOMAttribute {
                namespace_uri: if namespace == DOMNamespace::kHTML {
                    "urn:test".into()
                } else {
                    String::new()
                },
                local_name: "hidden".into(),
                value: String::new(),
                ..Default::default()
            },
        );
        owner.GetDocumentMut().AppendChild(host, index);
        cases.push(index);
    }
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    // Match the production embedding's admitted namespace RuleSet inputs.
    let sheets = [
        crate::ParseUserAgentCSSWithRole("", cssom::CSSUserAgentStyleSheetRole::kSVG),
        crate::ParseUserAgentCSSWithRole("", cssom::CSSUserAgentStyleSheetRole::kMathML),
    ];
    engine.UpdateWith(&mut owner, &media(), &sheets).unwrap();
    for index in &cases {
        let computed_style = unsafe {
            &*owner
                .GetDocument()
                .ResolvedStyleFor(*index)
                .unwrap()
                .computed_style_owner
                .Get()
        };
        assert_ne!(
            computed_style.Display(),
            EDisplay::kNone,
            "namespace {:?}",
            owner.GetDocument().Node(*index).Namespace()
        );
        assert_eq!(
            computed_style.ContentVisibility(),
            style_values::EContentVisibility::kVisible
        );
    }
    assert_eq!(
        engine
            .TranslatedRuleShadowStats()
            .translated_style_resolver_failures,
        0
    );
    // An earlier namespaced twin cannot mask the real unqualified attribute.
    let html = *cases.last().unwrap();
    set_attribute(&mut owner, html, "hidden", "until-found");
    engine.UpdateWith(&mut owner, &media(), &sheets).unwrap();
    let computed_style = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(html)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    assert_ne!(computed_style.Display(), EDisplay::kNone);
    assert_eq!(
        computed_style.ContentVisibility(),
        style_values::EContentVisibility::kHidden
    );
    set_attribute(&mut owner, html, "hidden", "");
    engine.UpdateWith(&mut owner, &media(), &sheets).unwrap();
    assert!(owner.GetDocument().ResolvedStyleFor(html).is_none());
    engine
        .EnsureComputedStyle(owner.GetDocumentMut(), &media(), &sheets, html)
        .unwrap();
    let computed_style = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(html)
            .unwrap()
            .computed_style_owner
            .Get()
    };
    assert_eq!(computed_style.Display(), EDisplay::kNone);
    assert_eq!(
        engine
            .TranslatedRuleShadowStats()
            .translated_style_resolver_failures,
        0
    );
}

#[test]
fn production_fit_content_tracks_preserve_typed_limits_and_inheritance() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><div id=parent style='font-size:10px;grid-template-columns:fit-content(2em) fit-content(25%);grid-template-rows:fit-content(calc(10px + 20%));grid-auto-columns:fit-content(32px)'><div id=target style='grid-template-columns:inherit;grid-template-rows:inherit;grid-auto-columns:inherit'></div></div>",
    );
    let target = node(&owner, "target");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(
        engine.Diagnostics().is_empty(),
        "{:?}",
        engine.Diagnostics()
    );
    let style = owner
        .GetDocument()
        .ResolvedStyleFor(target)
        .unwrap()
        .computed_style_owner
        .clone();
    let style = unsafe { &*style.Get() };
    let columns = unsafe { &*style.SpecifiedGridTemplateColumns().Get() }.GetTrackList();
    assert!(columns.RepeatTrackSize(0, 0).IsFitContent());
    assert_eq!(
        columns
            .RepeatTrackSize(0, 0)
            .FitContentTrackBreadth()
            .Pixels(),
        20.0
    );
    assert_eq!(
        columns
            .RepeatTrackSize(1, 0)
            .FitContentTrackBreadth()
            .PercentValue(),
        25.0
    );
    let rows = unsafe { &*style.SpecifiedGridTemplateRows().Get() }.GetTrackList();
    assert!(rows.RepeatTrackSize(0, 0).IsFitContent());
    assert!(rows
        .RepeatTrackSize(0, 0)
        .FitContentTrackBreadth()
        .IsCalculated());
    assert!(style.GridAutoColumns().RepeatTrackSize(0, 0).IsFitContent());
    assert_eq!(
        style
            .GridAutoColumns()
            .RepeatTrackSize(0, 0)
            .FitContentTrackBreadth()
            .Pixels(),
        32.0
    );
}

#[test]
fn production_fit_content_rejects_invalid_arguments_without_losing_prior_declaration() {
    let _heap = foundation::LayoutHeapScope::new();
    for argument in [
        "",
        "auto",
        "min-content",
        "max-content",
        "1fr",
        "-1px",
        "-1%",
        "12",
        "1px,2px",
        "1px 2px",
        "fit-content(10px)",
        "minmax(0,10px)",
    ] {
        let mut owner = html_parser::html_parser::ParseHTML("<!doctype html><div id=target></div>");
        owner
            .GetDocumentMut()
            .AppendStyleSheet(crate::ParseCSS(std::rc::Rc::new(weborigin::URLProvider), &format!(
            "#target{{grid-template-columns:17px;grid-template-columns:fit-content({argument})}}"
        )));
        let target = node(&owner, "target");
        let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
        engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
        let style = owner
            .GetDocument()
            .ResolvedStyleFor(target)
            .unwrap()
            .computed_style_owner
            .clone();
        let style = unsafe { &*style.Get() };
        assert!(
            !style.SpecifiedGridTemplateColumns().Get().is_null(),
            "{argument}"
        );
        let columns = unsafe { &*style.SpecifiedGridTemplateColumns().Get() }.GetTrackList();
        let track = columns.RepeatTrackSize(0, 0);
        assert!(!track.IsFitContent(), "{argument}");
        assert_eq!(track.MaxTrackBreadth().Pixels(), 17.0, "{argument}");
    }
}

/// Whole-document StyleEngine updates through the translated StyleCascade
/// (moved from `resolver::document_cascade`, which sits below the engine).
mod style_cascade_document_tests {
    use crate::testing::StyleEngineTesting as _;
    use crate::{media_queries::MediaValuesCachedData, parsed_style_sheet};

    fn media() -> MediaValuesCachedData {
        MediaValuesCachedData {
            em_size: 16.0,
            ..super::media()
        }
    }

    #[test]
    fn document_update_consumes_sampled_animations_through_style_cascade() {
        let _heap = foundation::LayoutHeapScope::new();
        let media = media();
        let mut owner = html_parser::html_parser::ParseHTML("<!doctype html><div id=target></div>");
        owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
            std::rc::Rc::new(weborigin::URLProvider),
            "#target { width:10px; height:10px; opacity:.2!important }",
        ));
        let target = (0..owner.GetDocument().NodeCount())
            .find(|&index| {
                owner
                    .GetDocument()
                    .Node(index)
                    .FindAttribute("id")
                    .is_some_and(|a| a.value == "target")
            })
            .unwrap();
        let target_id = owner.GetDocument().Node(target).Id();
        owner.GetDocumentMut().SetAnimationStyle(
            target_id,
            1,
            crate::ParseCSSDeclarationList("width:40px;height:40px;opacity:.4"),
        );
        owner.GetDocumentMut().SetAnimationStyle(
            target_id,
            2,
            crate::ParseCSSDeclarationList("width:80px;height:80px;opacity:.8"),
        );
        let mut engine = crate::StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
        engine.UpdateWith(&mut owner, &media, &[]).unwrap();
        let style = unsafe {
            &*owner
                .GetDocument()
                .ResolvedStyleFor(target)
                .unwrap()
                .computed_style_owner
                .Get()
        };
        let stats = engine.TranslatedRuleShadowStats();
        assert_eq!(style.Width().Pixels(), 80.0, "{stats:?}");
        assert_eq!(style.Height().Pixels(), 80.0, "{stats:?}");
        assert_eq!(
            style.Opacity(),
            0.2,
            "author !important beats animation: {stats:?}"
        );
        assert_eq!(stats.translated_style_cascade_animation_attempts, 1);
        assert_eq!(stats.translated_style_cascade_animation_applied, 1);
        assert_eq!(stats.translated_style_cascade_animation_failures, 0);
    }


    #[test]
    fn document_update_uses_translated_if_media_and_supports_path() {
        let _heap = foundation::LayoutHeapScope::new();
        let media = media();
        let mut owner = html_parser::html_parser::ParseHTML("<!doctype html><div id=target></div>");
        let source = "#target { --theme:dark; \
             width:if(media(width > 500px):53px;else:13px); \
             height:if(supports(display:block):59px;else:17px); \
             min-width:if(style(--theme:dark):61px;else:19px) }";
        let sheet = crate::ParseCSS(std::rc::Rc::new(weborigin::URLProvider), source);
        let typed = sheet
            .ParsedBacking::<parsed_style_sheet::ParsedStyleSheet>()
            .expect("ParseCSS retains the typed stylesheet owner");
        assert!(typed.diagnostics.is_empty(), "{:?}", typed.diagnostics);
        assert!(typed.RetainedDeclarationsForProjectedRule(0).is_some());
        assert!(typed.TypedDeclarationsForProjectedRule(0).is_some());
        let rule_set = typed.BuildRuleSet(
            &parsed_style_sheet::CachedMediaQueryEvaluator::FromCachedData(&media),
        );
        assert_eq!(rule_set.AllRuleData().count(), 1);
        owner.GetDocumentMut().AppendStyleSheet(sheet);
        let mut engine = crate::StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
        engine.UpdateWith(&mut owner, &media, &[]).unwrap();
        let target = (0..owner.GetDocument().NodeCount())
            .find(|&index| {
                owner
                    .GetDocument()
                    .Node(index)
                    .FindAttribute("id")
                    .is_some_and(|attribute| attribute.value == "target")
            })
            .unwrap();
        let style = unsafe {
            &*owner
                .GetDocument()
                .ResolvedStyleFor(target)
                .unwrap()
                .computed_style_owner
                .Get()
        };
        let stats = engine.TranslatedRuleShadowStats();
        assert!(
            style.Width().IsFixed(),
            "width={:?} {stats:?}",
            style.Width()
        );
        assert!(
            style.Height().IsFixed(),
            "height={:?} {stats:?}",
            style.Height()
        );
        assert!(
            style.MinWidth().IsFixed(),
            "min-width={:?} {stats:?}",
            style.MinWidth()
        );
        assert_eq!(style.Width().Pixels(), 53.0);
        assert_eq!(style.Height().Pixels(), 59.0);
        assert_eq!(style.MinWidth().Pixels(), 61.0);
        assert!(style.AffectedByFunctionalMedia());
        assert!(stats.translated_style_cascade_applied > 0, "{stats:?}");
        assert_eq!(stats.translated_style_cascade_failures, 0, "{stats:?}");
    }


    #[test]
    fn document_update_resolves_registered_css_function_without_fallback() {
        let _heap = foundation::LayoutHeapScope::new();
        let media = media();
        let mut owner = html_parser::html_parser::ParseHTML("<!doctype html><div id=target></div>");
        owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
            std::rc::Rc::new(weborigin::URLProvider),
            "@function --size(--base type(<length>): 4px) returns type(<length>) {\
                 result: var(--base);\
             }\
             #target { width: --size(29px); }",
        ));
        let mut engine = crate::StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
        engine.UpdateWith(&mut owner, &media, &[]).unwrap();
        let target = (0..owner.GetDocument().NodeCount())
            .find(|&index| {
                owner
                    .GetDocument()
                    .Node(index)
                    .FindAttribute("id")
                    .is_some_and(|attribute| attribute.value == "target")
            })
            .unwrap();
        let style = unsafe {
            &*owner
                .GetDocument()
                .ResolvedStyleFor(target)
                .unwrap()
                .computed_style_owner
                .Get()
        };
        let stats = engine.TranslatedRuleShadowStats();
        assert!(
            style.Width().IsFixed(),
            "width={:?} {stats:?}",
            style.Width()
        );
        assert_eq!(style.Width().Pixels(), 29.0);
        assert!(style.AffectedByCSSFunction());
        assert!(stats.translated_style_cascade_applied > 0, "{stats:?}");
        assert_eq!(stats.translated_style_cascade_failures, 0, "{stats:?}");
    }


    #[test]
    fn document_update_resolves_apply_mixin_through_translated_owners() {
        let _heap = foundation::LayoutHeapScope::new();
        let media = media();
        let mut owner = html_parser::html_parser::ParseHTML("<!doctype html><div id=target></div>");
        owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(
            std::rc::Rc::new(weborigin::URLProvider),
            "@mixin --box(--edge type(<length>): 3px) {\
                 @result { width: var(--edge); }\
             }\
             #target { @apply --box(37px); }",
        ));
        let mut engine = crate::StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
        engine.UpdateWith(&mut owner, &media, &[]).unwrap();
        let target = (0..owner.GetDocument().NodeCount())
            .find(|&index| {
                owner
                    .GetDocument()
                    .Node(index)
                    .FindAttribute("id")
                    .is_some_and(|attribute| attribute.value == "target")
            })
            .unwrap();
        let style = unsafe {
            &*owner
                .GetDocument()
                .ResolvedStyleFor(target)
                .unwrap()
                .computed_style_owner
                .Get()
        };
        let stats = engine.TranslatedRuleShadowStats();
        assert!(
            style.Width().IsFixed(),
            "width={:?} {stats:?}",
            style.Width()
        );
        assert_eq!(style.Width().Pixels(), 37.0);
        assert!(stats.translated_style_cascade_applied > 0, "{stats:?}");
        assert_eq!(stats.translated_style_cascade_failures, 0, "{stats:?}");
    }
}

#[test]
fn style_resource_queries_keep_request_identity_and_read_live_settings() {
    use crate::embedder::{IStyleDocument, StyleImageResource};
    use std::rc::Rc;

    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = dom::DOM::new();
    let url = "https://example.test/a.svg";
    assert!(matches!(owner.Query(owner.Root()).Image(url), StyleImageResource::Missing));
    let request = owner.GetDocumentMut().EnsureImageResourceContent(url);
    let before = Rc::strong_count(&request);
    let StyleImageResource::Pending(pending) = owner.Query(owner.Root()).Image(url) else {
        panic!("expected a pending request");
    };
    assert_eq!(pending, request.RequestId());
    assert_eq!(Rc::strong_count(&request), before);
    assert!(owner.GetDocumentMut().SetImageResourceFailed(url.into()));
    assert!(matches!(owner.Query(owner.Root()).Image(url),
        StyleImageResource::Failed(failed) if failed == request.RequestId()));

    let doc = owner.GetDocumentMut();
    doc.ResetFailedImageResource(url);
    let retry = doc.EnsureImageResourceContent(url);
    assert!(!Rc::ptr_eq(&request, &retry));
    doc.SetImageResourceIsDocument(17, true);
    doc.SetImageResource(url.into(), dom::ImageResourceMetadata {
        id: 17,
        natural_width: 20.,
        natural_height: 10.,
        resolution_scale: 1.,
        orientation: Default::default(),
        known_to_be_opaque: false,
        is_cors_same_origin: false,
    });
    let StyleImageResource::Loaded { metadata, request: loaded, is_document, frame } = owner.Query(owner.Root()).Image(url) else {
        panic!("expected the successful retry");
    };
    assert!(is_document && loaded == retry.RequestId());
    assert_ne!(loaded, pending);
    assert!(frame.is_none(), "metadata alone cannot produce a drawable frame");
    assert!(std::ptr::eq(metadata, owner.GetDocument().ImageResourceFor(url).unwrap()));
    let doc = owner.GetDocumentMut();
    doc.SetDefaultFontSize(18.);
    doc.SetAccessibilityFontScaleFactor(1.5);
    let info = owner.Query(owner.Root()).DocumentInfo();
    let doc = owner.GetDocument();
    assert!(std::ptr::eq(info.settings, doc.StyleSettings()));
    assert_eq!(info.settings.default_font_size, 18.);
    assert_eq!(info.settings.accessibility_scale_factor, 1.5);
    assert!(std::ptr::eq(&info.caches.selectors, doc.SelectorCacheAllocator()));
    assert!(std::ptr::eq(&info.caches.properties, doc.MatchedPropertiesAllocator()));
    assert_eq!(info.DomTreeVersion(), doc.DomTreeVersion());
    assert_eq!(info.CollectionMembershipKey(), doc.CollectionMembershipKey());
    assert_eq!(info.SelectorFilterKey(), doc.SelectorFilterKey());
}

#[test]
fn style_ensure_keeps_unrelated_document_changes_pending() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><div style='display:none'><span id=query></span></div><p id=visible></p>",
    );
    let query = node(&owner, "query");
    let visible = node(&owner, "visible");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    assert!(owner.GetDocument().ResolvedStyleFor(query).is_none());
    set_attribute(&mut owner, visible, "style", "opacity:.25");
    assert!(owner.GetDirtyTraverser().HasNodeChanges());
    engine.EnsureComputedStyle(owner.GetDocumentMut(), &media(), &[], query).unwrap();
    assert!(owner.GetDocument().ResolvedStyleFor(query).is_some());
    assert!(owner.GetDirtyTraverser().HasNodeChanges());
    engine.UpdateWith(&mut owner, &media(), &[]).unwrap();
    let current = owner.GetDocument().ResolvedStyleFor(visible).unwrap();
    assert_eq!(current.ComputedStyle().unwrap().Opacity(), 0.25);
    assert!(!owner.GetDirtyTraverser().HasNodeChanges());
}
