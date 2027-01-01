use dom::dom_mutation::{ApplyDOMMutations, DOMMutation, DOMMutationType};
use dom::{Document, DOM};
use crate::page::lifecycle::test_support::{ClientRects, RasterizeCurrentLayout};
use std::sync::Arc;
use style::*;

fn element(document: &Document, id: &str) -> usize {
    (0..document.NodeCount())
        .find(|&i| {
            document
                .Node(i)
                .FindAttribute("id")
                .is_some_and(|a| a.value == id)
        })
        .unwrap()
}
/// The element's live ComputedStyle (Element::GetComputedStyle).
fn computed(
    document: &Document,
    node: usize,
) -> &layout_style::style::computed_style::ComputedStyle {
    document
        .ResolvedStyleFor(node)
        .and_then(|resolved| resolved.ComputedStyle())
        .expect("element has a ComputedStyle")
}
/// A fixed computed length in CSS pixels; None for auto, percentages, ...
fn fixed(length: &foundation::Length) -> Option<f64> {
    length.IsFixed().then(|| f64::from(length.Pixels()))
}
fn width(document: &Document, node: usize) -> Option<f64> {
    fixed(computed(document, node).Width())
}
fn height(document: &Document, node: usize) -> Option<f64> {
    fixed(computed(document, node).Height())
}
/// The resource id of the first layer's StyleFetchedImage. A mask-image url()
/// is a StyleMaskSourceImage wrapping the fetched image (Chromium
/// ElementStyleResources::LoadMaskSource, style_mask_source_image.h).
fn fetched_image_id(layers: &layout_style::style::fill_layer::FillLayer) -> u64 {
    let mut image = unsafe { layers.GetImage().as_ref() }.expect("first layer has an image");
    if let Some(mask) = layout_style::style::style_mask_source_image::MaskSourceImage(image) {
        image = mask.FetchedImage().expect("external mask source has a fetched image");
    }
    layout_style::style::style_fetched_image::FetchedImage(image)
        .expect("image is a StyleFetchedImage")
        .ResourceId()
}
fn background_image_id(document: &Document, node: usize) -> u64 {
    fetched_image_id(computed(document, node).BackgroundLayers())
}
fn update(owner: &mut DOM) {
    update_with_environment(owner, &Default::default());
}
fn update_with_environment(
    owner: &mut DOM,
    environment: &media_queries::media_values_cached::MediaValuesCachedData,
) {
    // These fixtures run the style step directly, outside PageLifecycle.
    let mut heap = foundation::LayoutHeapScope::new();
    heap.DeferCollection();
    // The Document's one StyleEngine, kept across its updates: a new engine
    // has no active sheets or RuleSets and recalculates every element.
    let engine = crate::page::lifecycle::test_support::FixtureStyleEngine(owner, |document| {
        StyleEngine::new(document, Default::default())
    });
    let mut engine = engine.borrow_mut();
    let _ = engine.Apply(
        owner,
        style::mutation::StyleMutation::MediaChanged(environment.clone()),
    );
    engine.Update(owner).expect("style update");
}
/// base::ValuesEquivalent over two ComputedStyle owners: the same object or
/// equal values (ComputedStyle::operator==).
fn computed_styles_equivalent(
    a: &foundation::Persistent<layout_style::style::computed_style::ComputedStyle>,
    b: &foundation::Persistent<layout_style::style::computed_style::ComputedStyle>,
) -> bool {
    a.Get() == b.Get()
        || match unsafe { (a.Get().as_ref(), b.Get().as_ref()) } {
            (Some(a), Some(b)) => a == b,
            _ => false,
        }
}
fn pseudo_equivalent(
    a: &dom::persistent_document::PseudoElement,
    b: &dom::persistent_document::PseudoElement,
) -> bool {
    computed_styles_equivalent(&a.computed_style_owner, &b.computed_style_owner)
        && a.text == b.text
        && a.content == b.content
        && a.display_contents == b.display_contents
        && match (&a.marker, &b.marker) {
            (Some(a), Some(b)) => pseudo_equivalent(a, b),
            (None, None) => true,
            _ => false,
        }
}
fn optional_pseudo_equivalent(
    a: &Option<dom::persistent_document::PseudoElement>,
    b: &Option<dom::persistent_document::PseudoElement>,
) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => pseudo_equivalent(a, b),
        (None, None) => true,
        _ => false,
    }
}
/// Whether two resolved element styles hold equal computed values.
/// `ResolvedNodeStyle`'s own `==` compares ComputedStyle identity (the
/// retained-owner check), which can never hold between two Documents or for
/// styles a full recalc rebuilt; a full recalc must instead produce the same
/// values (Blink's StyleRecalc builds new ComputedStyle objects).
fn styles_equivalent(
    a: Option<&dom::persistent_document::ResolvedNodeStyle>,
    b: Option<&dom::persistent_document::ResolvedNodeStyle>,
) -> bool {
    let (a, b) = match (a, b) {
        (Some(a), Some(b)) => (a, b),
        (None, None) => return true,
        _ => return false,
    };
    computed_styles_equivalent(&a.computed_style_owner, &b.computed_style_owner)
        && a.generates_box == b.generates_box
        && a.own_generates_box == b.own_generates_box
        && a.own_display_contents == b.own_display_contents
        && a.display_contents == b.display_contents
        && a.custom_properties == b.custom_properties
        && a.has_explicit_inheritance == b.has_explicit_inheritance
        && optional_pseudo_equivalent(&a.before, &b.before)
        && optional_pseudo_equivalent(&a.after, &b.after)
        && optional_pseudo_equivalent(&a.first_letter, &b.first_letter)
        && optional_pseudo_equivalent(&a.placeholder, &b.placeholder)
        && optional_pseudo_equivalent(&a.marker, &b.marker)
        && optional_pseudo_equivalent(&a.backdrop, &b.backdrop)
}
fn assert_full_recalc_equal(owner: &mut DOM) {
    let before: Vec<_> = (0..owner.GetDocument().NodeCount())
        .map(|i| owner.GetDocument().ResolvedStyleHandle(i))
        .collect();
    owner.GetDocumentMut().InvalidateAllStyles();
    update(owner);
    for (i, expected) in before.iter().enumerate() {
        assert!(
            styles_equivalent(expected.as_deref(), owner.GetDocument().ResolvedStyleFor(i)),
            "incremental style differs at node {}",
            i
        );
    }
}
fn attribute(owner: &mut DOM, id: &str, name: &str, value: &str) {
    let node = element(owner.GetDocument(), id);
    let mutation = DOMMutation {
        mutation_type: DOMMutationType::kSetAttribute,
        target_node_id: owner.GetDocument().Node(node).Id(),
        name: name.into(),
        value: value.into(),
        ..Default::default()
    };
    ApplyDOMMutations(owner.GetDocumentMut(), &[mutation]);
}
fn fixture(css: &str) -> DOM {
    let mut owner = html_parser::html_parser::ParseHTML("<html><body><section id=left><div id=a class=box><span id=leaf>text</span></div><div id=b class=box></div></section><section id=right><div id=c class=box><span id=other>text</span></div></section></body></html>");
    owner
        .GetDocumentMut()
        .AppendStyleSheet(style::ParseCSS(css));
    update(&mut owner);
    owner.GetDocumentMut().StyleStateMut().impact = Default::default();
    owner
}

#[test]
fn inline_style_without_selector_dependency_stays_local_and_matches_old_fallback() {
    crate::test_thread::run(|| {
        let css="body:has(.unrelated){color:blue}.box + .box{height:17px}.box{--w:10px;width:var(--w)}span{color:inherit}::view-transition-old(sb){opacity:0}html:active-view-transition-type(aimc)::view-transition-new(sb){opacity:0}";
        let mut optimized = fixture(css);
        let mut baseline = fixture(css);
        let other = element(optimized.GetDocument(), "c");
        let retained = optimized.GetDocument().ResolvedStyleHandle(other).unwrap();
        for value in [
            "width:45px;height:23px",
            "--w:29px;color:red",
            "display:none",
            "",
        ] {
            attribute(&mut optimized, "a", "style", value);
            attribute(&mut baseline, "a", "style", value);
            let a = element(baseline.GetDocument(), "a");
            // Reproduce the previous Node invalidation on the same frozen DOM
            // and CSS fixture; this still promotes through unrelated :has.
            baseline.GetDocumentMut().InvalidateNodeStyle(a);
            update(&mut optimized);
            update(&mut baseline);
            assert!(optimized.GetDocument().StyleState().stats.resolved_nodes <= 2);
            assert!(baseline.GetDocument().StyleState().stats.resolved_nodes > 2);
            for i in 0..optimized.GetDocument().NodeCount() {
                assert!(
                    styles_equivalent(
                        optimized.GetDocument().ResolvedStyleFor(i),
                        baseline.GetDocument().ResolvedStyleFor(i)
                    ),
                    "node {i}, style {value}"
                );
            }
            assert!(Arc::ptr_eq(
                &retained,
                &optimized.GetDocument().ResolvedStyleHandle(other).unwrap()
            ));
        }
        attribute(&mut optimized, "a", "style", "");
        update(&mut optimized);
        assert_eq!(
            optimized.GetDocument().StyleState().stats.resolved_nodes,
            0,
            "ineffective style write retains exact state"
        );
        assert_full_recalc_equal(&mut optimized);
    });
}

#[test]
fn inline_style_selector_dependency_and_unknown_syntax_keep_full_fallback() {
    crate::test_thread::run(|| {
        let mut owner=fixture(".box{width:10px}body:has(:is(#a[style],.missing)) #b{width:99px}#a[style] + #b{height:44px}");
        attribute(&mut owner, "a", "style", "color:red");
        update(&mut owner);
        let b = element(owner.GetDocument(), "b");
        assert_eq!(
            width(owner.GetDocument(), b),
            Some(99.)
        );
        assert_eq!(
            height(owner.GetDocument(), b),
            Some(44.)
        );
        assert!(owner.GetDocument().StyleState().stats.resolved_nodes > 2);
        assert_full_recalc_equal(&mut owner);
        let a = element(owner.GetDocument(), "a");
        owner.GetDocumentMut().RemoveAttributeDefault(a, "style");
        update(&mut owner);
        assert_eq!(
            width(owner.GetDocument(), b),
            Some(10.)
        );
        assert!(owner.GetDocument().StyleState().stats.resolved_nodes > 2);
        assert_full_recalc_equal(&mut owner);
        // `[st\79le]` is the escaped `[style]` and keeps the dependency.
        // `[ns|style]` (undeclared namespace prefix) and `:future(.x)` (no
        // functional :future) are invalid selectors: CSSSelectorParser drops
        // the whole rule (css_selector_parser.cc ConsumeAttribute /
        // ConsumePseudo), so no rule depends on the style attribute and the
        // write stays local, as for a sheet without the rule.
        for (selector, dependent) in [
            (r"[st\79le]", true),
            ("[ns|style]", false),
            (":future(.x)", false),
        ] {
            let mut owner = fixture(&format!(
                "body:has(.missing){{color:red}}{selector} + .box{{height:12px}}"
            ));
            attribute(&mut owner, "a", "style", "width:45px");
            update(&mut owner);
            let resolved = owner.GetDocument().StyleState().stats.resolved_nodes;
            let b = element(owner.GetDocument(), "b");
            if dependent {
                // StyleEngine::AttributeChangedForElement schedules the
                // `[style] + .box` sibling set: #a (its own declarations)
                // and the next .box #b. Quirks mode (no doctype) keeps this
                // precise route; it only folds class case.
                assert_eq!(resolved, 2, "selector {selector} invalidates its sibling");
                assert_eq!(height(owner.GetDocument(), b), Some(12.), "{selector}");
            } else {
                assert!(resolved <= 2, "invalid selector {selector} is dropped");
                assert_ne!(height(owner.GetDocument(), b), Some(12.));
            }
            assert_full_recalc_equal(&mut owner);
        }
    });
}

#[test]
fn inline_style_control_source_geometry_computed_style_and_pixels_match_old_fallback() {
    crate::test_thread::run(|| {
        use javascript::{
            javascript_runtime::JavaScriptRuntime,
            quickjs_javascript_runtime::QuickJsJavaScriptRuntime,
        };
        use std::{cell::RefCell, rc::Rc};
        use webapi::dom_bindings::DOMJavaScriptBindings;
        fn run(old_fallback: bool) -> (Vec<paint::artifact::PaintRect>, Vec<u8>, usize) {
            let document=Rc::new(RefCell::new(html_parser::html_parser::ParseHTML("<html><body style='margin:0'><textarea id=q style='box-sizing:border-box;border:0;padding:0;width:80px;height:20px'>abc</textarea><div id=other class=row>retained text</div><div class=row>other text</div></body></html>")));
            document.borrow_mut().GetDocumentMut().AppendStyleSheet(style::ParseCSS("body:has(.missing){color:red}.row + .row{width:70px}::view-transition-old(sb){opacity:0}html:active-view-transition-type(aimc)::view-transition-new(sb){opacity:0}"));
            let constraints = Rc::new(RefCell::new(crate::CreatePageHostEnvironment(320, 200)));
            crate::page::lifecycle::test_support::ResolveLayoutStyles(
                &mut document.borrow_mut(),
                &constraints.borrow(),
            );
            let q = element(document.borrow().GetDocument(), "q");
            let qid = document.borrow().GetDocument().Node(q).Id();
            let interaction = dom::UserInteractionState::default();
            let mut layout_engine = crate::LayoutEngine::new(&crate::CreateLayoutRegistry());
            crate::page::lifecycle::test_support::LayoutPersistentDocument(
                &mut layout_engine,
                &mut document.borrow_mut(),
                &interaction,
                &constraints.borrow(),
            );
            let old_rects =
                ClientRects(&layout_engine, document.borrow().GetDocument(), qid);
            assert_eq!(old_rects[0].height, 20.);
            document
                .borrow_mut()
                .GetDocumentMut()
                .SetControlValue(q, "abcd".into());
            attribute(
                &mut document.borrow_mut(),
                "q",
                "style",
                "box-sizing:border-box;border:0;padding:0;width:80px;height:30px",
            );
            if old_fallback {
                document
                    .borrow_mut()
                    .GetDocumentMut()
                    .InvalidateNodeStyle(q);
            }
            crate::page::lifecycle::test_support::ResolveLayoutStyles(
                &mut document.borrow_mut(),
                &constraints.borrow(),
            );
            let resolved = document
                .borrow()
                .GetDocument()
                .StyleState()
                .stats
                .resolved_nodes;
            let host = crate::page::lifecycle::test_support::CreateLayoutBindingsHost(
                document.clone(),
                constraints.clone(),
                Rc::new(RefCell::new(interaction)),
            );
            let mutated = document.clone();
            let bindings = Rc::new(RefCell::new(DOMJavaScriptBindings::WithHost(
                document.clone(),
                Box::new(move |m| {
                    crate::dom_mutation::ApplyDOMTreeMutation(&mut mutated.borrow_mut(), m)
                }),
                host,
            )));
            let mut runtime = QuickJsJavaScriptRuntime::new();
            let realm = runtime.CreateRealm(bindings);
            let bootstrap = runtime.Evaluate(&realm, webapi::DOMBootstrapSource(), "dom-webidl");
            assert!(bootstrap.Succeeded(), "{:?}", bootstrap.exception);
            let checked=runtime.Evaluate(&realm,"const q=document.getElementById('q');if(q.value!=='abcd'||getComputedStyle(q).height!=='30px'||q.offsetHeight!==30||q.getClientRects().length!==1||q.getBoundingClientRect().height!==30)throw Error('native control CSSOM mismatch')","inline-style-native-cssom");
            assert!(checked.Succeeded(), "{:?}", checked.exception);
            crate::page::lifecycle::test_support::LayoutPersistentDocument(
                &mut layout_engine,
                &mut document.borrow_mut(),
                &interaction,
                &constraints.borrow(),
            );
            let rects = ClientRects(&layout_engine, document.borrow().GetDocument(), qid);
            let pixels = RasterizeCurrentLayout(&layout_engine, document.borrow().GetDocument(), 320, 200);
            (rects, pixels, resolved)
        }
        let (old_rects, old_pixels, old_resolved) = run(true);
        let (rects, pixels, resolved) = run(false);
        assert_eq!(rects, old_rects);
        assert_eq!(pixels, old_pixels);
        // The value write recalculates the textarea's own subtree
        // (HTMLTextAreaElement::SetValueCommon ->
        // SetNeedsStyleRecalc(kSubtreeStyleChange, kControlValue),
        // html_text_area_element.cc): the textarea and its UA inner editor.
        // The inline style write adds no other element.
        assert_eq!(resolved, 2);
        assert!(old_resolved > resolved);
    });
}

#[test]
fn no_op_and_local_mutation_preserve_rule_and_style_handles() {
    crate::test_thread::run(|| {
        let mut owner =
            fixture(".box{height:20px}.active .box{height:40px}.active span{color:red}");
        let c = element(owner.GetDocument(), "c");
        let a = element(owner.GetDocument(), "a");
        let old_c = owner.GetDocument().ResolvedStyleHandle(c).unwrap();
        let old_a = owner.GetDocument().ResolvedStyleHandle(a).unwrap();
        update(&mut owner);
        assert_eq!(owner.GetDocument().StyleState().stats.resolved_nodes, 0);
        assert_eq!(owner.GetDocument().StyleState().stats.rule_sets_built, 0);
        attribute(&mut owner, "left", "class", "active");
        update(&mut owner);
        assert!(Arc::ptr_eq(
            &old_c,
            &owner.GetDocument().ResolvedStyleHandle(c).unwrap()
        ));
        assert!(!Arc::ptr_eq(
            &old_a,
            &owner.GetDocument().ResolvedStyleHandle(a).unwrap()
        ));
        assert_eq!(owner.GetDocument().StyleState().stats.resolved_nodes, 4);
        assert_full_recalc_equal(&mut owner);
    });
}

#[test]
fn sibling_selectors_and_inherited_variables_match_full_recalc() {
    crate::test_thread::run(|| {
        let mut owner = fixture(".box{--size:10px;width:var(--size)}.selected + .box{width:70px}.selected ~ .box span{color:blue}.selected{--size:30px}span{height:var(--size)}");
        attribute(&mut owner, "a", "class", "box selected");
        update(&mut owner);
        let b = element(owner.GetDocument(), "b");
        assert_eq!(
            width(owner.GetDocument(), b),
            Some(70.0)
        );
        assert_full_recalc_equal(&mut owner);
        attribute(&mut owner, "a", "class", "box");
        update(&mut owner);
        assert_eq!(
            width(owner.GetDocument(), b),
            Some(10.0)
        );
        assert_full_recalc_equal(&mut owner);
    });
}

#[test]
fn child_order_empty_and_reparenting_match_full_recalc() {
    crate::test_thread::run(|| {
        let mut owner = fixture(".box:first-child{width:11px}.box:last-child{height:33px}.box:empty{width:44px}#right span{color:blue}");
        let a = element(owner.GetDocument(), "a");
        let left = element(owner.GetDocument(), "left");
        let right = element(owner.GetDocument(), "right");
        owner.GetDocumentMut().AppendChild(left, a);
        update(&mut owner);
        assert_full_recalc_equal(&mut owner);
        owner.GetDocumentMut().SetTextContent(a, String::new());
        update(&mut owner);
        assert_full_recalc_equal(&mut owner);
        owner.GetDocumentMut().AppendChild(right, a);
        update(&mut owner);
        assert_full_recalc_equal(&mut owner);
        owner.GetDocumentMut().Remove(a);
        update(&mut owner);
        assert!(owner.GetDocument().ResolvedStyleFor(a).is_none());
        assert_full_recalc_equal(&mut owner);
    });
}

#[test]
fn stylesheet_media_and_hidden_subtree_updates_match_full_recalc() {
    crate::test_thread::run(|| {
        let mut owner = fixture(".box{width:10px}@media(min-width:500px){.box{width:80px}}");
        let a = element(owner.GetDocument(), "a");
        let env = media_queries::media_values_cached::MediaValuesCachedData {
            viewport_width: 600.0,
            viewport_height: 300.0,
            small_viewport_width: 600.0,
            small_viewport_height: 300.0,
            large_viewport_width: 600.0,
            large_viewport_height: 300.0,
            dynamic_viewport_width: 600.0,
            dynamic_viewport_height: 300.0,
            ..Default::default()
        };
        update_with_environment(&mut owner, &env);
        assert_eq!(
            width(owner.GetDocument(), a),
            Some(80.0)
        );
        assert_eq!(owner.GetDocument().StyleState().stats.rule_sets_built, 0);
        attribute(&mut owner, "left", "style", "display:none");
        update(&mut owner);
        assert_full_recalc_equal(&mut owner);
        // A display:none ancestor stores no style for its descendants
        // (Element::RecalcOwnStyle resolves only under a stored parent style;
        // getComputedStyle reaches them through EnsureComputedStyle), so #a
        // has no resolved style, and in any case generates no box.
        assert!(owner
            .GetDocument()
            .ResolvedStyleFor(a)
            .is_none_or(|style| !style.generates_box));
        attribute(&mut owner, "left", "style", "display:block");
        update(&mut owner);
        assert_full_recalc_equal(&mut owner);
        assert!(
            owner
                .GetDocument()
                .ResolvedStyleFor(a)
                .unwrap()
                .generates_box
        );
        owner
            .GetDocumentMut()
            .AppendStyleSheet(style::ParseCSS(".box{width:99px}"));
        update(&mut owner);
        assert_eq!(owner.GetDocument().StyleState().stats.rule_sets_built, 1);
        assert_eq!(
            width(owner.GetDocument(), a),
            Some(99.0)
        );
        assert_full_recalc_equal(&mut owner);
    });
}

#[test]
fn paint_only_and_ineffective_changes_report_correct_impact() {
    crate::test_thread::run(|| {
        let mut owner = fixture(".box{width:20px;color:black}.red{color:red}");
        attribute(&mut owner, "a", "class", "box red");
        update(&mut owner);
        let impact = owner.GetDocument().StyleState().impact;
        assert!(impact.paint);
        assert!(!impact.layout);
        assert!(!impact.reattach);
        owner.GetDocumentMut().StyleStateMut().impact = Default::default();
        attribute(&mut owner, "a", "class", "box red unused");
        update(&mut owner);
        assert!(owner.GetDocument().StyleState().impact.IsEmpty());
        attribute(&mut owner, "a", "style", "width:40px");
        update(&mut owner);
        assert!(owner.GetDocument().StyleState().impact.layout);
    });
}

#[test]
fn relational_selector_and_pseudo_content_match_full_recalc() {
    crate::test_thread::run(|| {
        let mut owner = fixture("section:has(.selected){width:90px}section:has(.selected) + section{height:55px}.selected::before{content:'prefix';color:red}");
        attribute(&mut owner, "a", "class", "box selected");
        update(&mut owner);
        assert_full_recalc_equal(&mut owner);
        attribute(&mut owner, "a", "class", "box");
        update(&mut owner);
        assert_full_recalc_equal(&mut owner);
    });
}

#[test]
fn unchanged_inline_declarations_are_retained_and_edits_replace_them() {
    crate::test_thread::run(|| {
        let mut owner = fixture("");
        attribute(&mut owner, "a", "style", "width:40px;color:red");
        update(&mut owner);
        let a = element(owner.GetDocument(), "a");
        let old = owner.GetDocument().ResolvedStyleHandle(a).unwrap();
        attribute(&mut owner, "a", "class", "unused");
        update(&mut owner);
        assert!(Arc::ptr_eq(
            &old,
            &owner.GetDocument().ResolvedStyleHandle(a).unwrap()
        ));
        attribute(&mut owner, "a", "style", "width:50px");
        update(&mut owner);
        assert!(!Arc::ptr_eq(
            &old,
            &owner.GetDocument().ResolvedStyleHandle(a).unwrap()
        ));
        assert_full_recalc_equal(&mut owner);
    });
}

#[test]
fn removing_and_reconnecting_stylesheet_owner_updates_other_subtrees() {
    crate::test_thread::run(|| {
        let mut owner = fixture(".box{width:10px}");
        let left = element(owner.GetDocument(), "left");
        let style = owner.GetDocumentMut().CreateElementDefault(
            dom::persistent_document::DOMNamespace::kHTML,
            "style".into(),
        );
        // StyleElement::RemovedFrom clears the sheet and reconnection
        // processes the element's text again (style_element.cc:125-141), so
        // the rule is the element's text, as in a parsed document.
        owner.GetDocumentMut().AppendText(style, ".box{width:90px}");
        owner.GetDocumentMut().AppendChild(left, style);
        update(&mut owner);
        let c = element(owner.GetDocument(), "c");
        assert_eq!(
            width(owner.GetDocument(), c),
            Some(90.0)
        );
        owner.GetDocumentMut().Remove(style);
        update(&mut owner);
        assert_eq!(
            width(owner.GetDocument(), c),
            Some(10.0)
        );
        assert_full_recalc_equal(&mut owner);
        owner.GetDocumentMut().AppendChild(left, style);
        update(&mut owner);
        assert_eq!(
            width(owner.GetDocument(), c),
            Some(90.0)
        );
        assert_full_recalc_equal(&mut owner);
    });
}

#[test]
fn animation_and_control_state_changes_use_the_same_invalidation_path() {
    crate::test_thread::run(|| {
        let mut owner = fixture("span{color:inherit}");
        let a = element(owner.GetDocument(), "a");
        let c = element(owner.GetDocument(), "c");
        let old_c = owner.GetDocument().ResolvedStyleHandle(c).unwrap();
        let a_id = owner.GetDocument().Node(a).Id();
        owner.GetDocumentMut().SetAnimationStyle(
            a_id,
            1,
            style::ParseCSSDeclarationList("color:red;width:80px"),
        );
        update(&mut owner);
        assert!(Arc::ptr_eq(
            &old_c,
            &owner.GetDocument().ResolvedStyleHandle(c).unwrap()
        ));
        assert_full_recalc_equal(&mut owner);
        let left = element(owner.GetDocument(), "left");
        let input = owner.GetDocumentMut().CreateElementDefault(
            dom::persistent_document::DOMNamespace::kHTML,
            "input".into(),
        );
        owner.GetDocumentMut().SetAttribute(
            input,
            dom::persistent_document::DOMAttribute {
                local_name: "placeholder".into(),
                value: "search".into(),
                ..Default::default()
            },
        );
        owner.GetDocumentMut().AppendChild(left, input);
        owner.GetDocumentMut().AppendStyleSheet(style::ParseCSS(
            "input:placeholder-shown{width:11px}input:not(:placeholder-shown){width:42px}",
        ));
        update(&mut owner);
        owner
            .GetDocumentMut()
            .SetControlValue(input, "typed".into());
        update(&mut owner);
        assert_eq!(
            width(owner.GetDocument(), input),
            Some(42.0)
        );
        assert_full_recalc_equal(&mut owner);
    });
}

#[test]
fn image_completion_updates_consumers_without_recalculating_unrelated_styles() {
    crate::test_thread::run(|| {
        let mut owner = fixture(".box + .box{padding:2px}body:has(.active){color:red}#a{background-image:url(test:background)}#b{mask-image:url(test:mask)}#c::before{content:'icon';background-image:url(test:pseudo)}");
        let other = element(owner.GetDocument(), "other");
        let handle = owner.GetDocument().ResolvedStyleHandle(other).unwrap();
        let mut id = 1;
        for (source, consumer) in [
            ("test:background", "a"),
            ("test:mask", "b"),
            ("test:pseudo", "c"),
            ("test:unreferenced", ""),
        ] {
            owner.GetDocumentMut().SetImageResource(
                source.into(),
                dom::ImageResourceMetadata {
                    id,
                    natural_width: 10.0,
                    natural_height: 20.0,
                    resolution_scale: 1.0,
                    orientation: Default::default(),
                    known_to_be_opaque: false,
                    ..Default::default()
                },
            );
            assert!(!owner.GetDocument().StyleState().all_dirty);
            update(&mut owner);
            let stats = owner.GetDocument().StyleState().stats;
            assert_eq!(
                stats.resolved_nodes,
                usize::from(!consumer.is_empty()),
                "{source} updates only its consumer"
            );
            assert!(Arc::ptr_eq(
                &handle,
                &owner.GetDocument().ResolvedStyleHandle(other).unwrap()
            ));
            if !consumer.is_empty() {
                let style = owner
                    .GetDocument()
                    .ResolvedStyleFor(element(owner.GetDocument(), consumer))
                    .unwrap();
                let element_style = style.ComputedStyle().expect("element has a ComputedStyle");
                let actual = match consumer {
                    "a" => fetched_image_id(element_style.BackgroundLayers()),
                    "b" => fetched_image_id(element_style.MaskLayers()),
                    "c" => {
                        let before = unsafe {
                            style.before.as_ref().unwrap().computed_style_owner.Get().as_ref()
                        }
                        .expect("::before has a ComputedStyle");
                        fetched_image_id(before.BackgroundLayers())
                    }
                    _ => unreachable!(),
                };
                assert_eq!(actual, id);
            } else {
                assert_eq!(stats.resolved_nodes, 0);
            }
            assert_full_recalc_equal(&mut owner);
            id += 1;
        }
    });
}

#[test]
#[ignore = "manual Debug resource and resident heap timing"]
fn profile_loading_resource_and_shared_heap() {
    crate::test_thread::run(|| {
        let mut html = String::from("<html><body>");
        for i in 0..1200 {
            html.push_str(&format!(
                "<div class='box c{}'><span>article {i}</span></div>",
                i % 30
            ));
        }
        html.push_str("</body></html>");
        let mut owner = html_parser::html_parser::ParseHTML(&html);
        let mut css = String::from("body{background-image:url(test:loading)}.box + .box{padding:1px}body:has(.missing){color:red}");
        for i in 0..30 {
            css.push_str(&format!(".c{i}{{height:20px;color:rgb({i},10,20)}}"));
        }
        owner
            .GetDocumentMut()
            .AppendStyleSheet(style::ParseCSS(&css));
        update(&mut owner);
        let started = std::time::Instant::now();
        owner.GetDocumentMut().SetImageResource(
            "test:loading".into(),
            dom::ImageResourceMetadata {
                id: 77,
                natural_width: 10.0,
                natural_height: 20.0,
                resolution_scale: 1.0,
                orientation: Default::default(),
                known_to_be_opaque: false,
                ..Default::default()
            },
        );
        update(&mut owner);
        eprintln!(
            "loading-resource-bench ms={:.3} resolved={}",
            started.elapsed().as_secs_f64() * 1000.0,
            owner.GetDocument().StyleState().stats.resolved_nodes
        );
        let cs = crate::CreatePageHostEnvironment(1024, 768);
        let interaction = dom::UserInteractionState::default();
        let mut layout_engine = crate::LayoutEngine::new(&crate::CreateLayoutRegistry());
        let _large =
            crate::page::lifecycle::test_support::LayoutPersistentDocument(&mut layout_engine, &mut owner, &interaction, &cs);
        let mut toolbar =
            html_parser::html_parser::ParseHTML("<html><body><input value='address'></body></html>");
        update(&mut toolbar);
        let mut toolbar_engine = crate::LayoutEngine::new(&crate::CreateLayoutRegistry());
        let _first =
            crate::page::lifecycle::test_support::LayoutPersistentDocument(&mut toolbar_engine, &mut toolbar, &interaction, &cs);
        for i in 0..3 {
            let started = std::time::Instant::now();
            let frame = crate::page::lifecycle::test_support::LayoutPersistentDocument(
                &mut toolbar_engine,
                &mut toolbar,
                &interaction,
                &cs,
            );
            eprintln!(
                "shared-heap-toolbar-bench iteration={i} ms={:.3}",
                started.elapsed().as_secs_f64() * 1000.0
            );
            std::hint::black_box(frame);
        }
    });
}

#[test]
fn image_notification_does_not_hide_simultaneous_dom_invalidation() {
    crate::test_thread::run(|| {
        let mut owner = fixture("#a{background-image:url(test:background)}.active{--size:29px;color:red}#leaf{width:var(--size,10px)}");
        owner.GetDocumentMut().SetImageResource(
            "test:background".into(),
            dom::ImageResourceMetadata {
                id: 23,
                natural_width: 10.0,
                natural_height: 20.0,
                resolution_scale: 1.0,
                orientation: Default::default(),
                known_to_be_opaque: false,
                ..Default::default()
            },
        );
        attribute(&mut owner, "a", "class", "box active");
        update(&mut owner);
        let a = element(owner.GetDocument(), "a");
        let leaf = element(owner.GetDocument(), "leaf");
        assert_eq!(
            background_image_id(owner.GetDocument(), a),
            23
        );
        assert_eq!(
            width(owner.GetDocument(), leaf),
            Some(29.0)
        );
        assert_full_recalc_equal(&mut owner);
    });
}

#[test]
fn image_completion_updates_intrinsic_size_and_keeps_unrelated_styles() {
    crate::test_thread::run(|| {
        let mut owner = html_parser::html_parser::ParseHTML(
            "<html><body><img id=photo src='test:photo'><div id=other>text</div></body></html>",
        );
        // The LayoutImage observes its ImageLoader's ImageResourceContent
        // (image_loader.cc DoUpdateFromElement -> UpdateLayoutObject ->
        // LayoutImageResource::SetImageResource), which completes in place
        // (ImageResourceContent::UpdateImage -> LayoutImage::ImageChanged).
        // This fixture has no ResourceFetcher, so start the element's request
        // with the Document's pending content for its URL, as the fetcher
        // does, before the first attachment.
        {
            let photo = element(owner.GetDocument(), "photo");
            let content = owner
                .GetDocumentMut()
                .EnsureImageResourceContent("test:photo");
            let loader = owner.GetDocument().EnsureHTMLImageLoader(photo);
            let task = loader
                .UpdateFromElement(
                    Some("test:photo".into()),
                    true,
                    dom::persistent_document::ImageLoaderUpdate::Normal,
                    false,
                    false,
                )
                .expect("active image element starts a request");
            assert!(loader.DoUpdateFromElement(&task, Some(content), true));
        }
        update(&mut owner);
        let other = element(owner.GetDocument(), "other");
        let handle = owner.GetDocument().ResolvedStyleHandle(other).unwrap();
        let id = owner
            .GetDocument()
            .Node(element(owner.GetDocument(), "photo"))
            .Id();
        let cs = crate::CreatePageHostEnvironment(320, 200);
        // The frame's image catalog (ImageResourceContent), which reaches
        // Layout through LayoutMutation::ImagesChanged.
        let mut images: std::sync::Arc<[layout::values::PaintImage]> = std::sync::Arc::from(Vec::new());
        let interaction = dom::UserInteractionState::default();
        let mut layout_engine = crate::LayoutEngine::new(&crate::CreateLayoutRegistry());
        let _initial =
            crate::page::lifecycle::test_support::LayoutPersistentDocument(&mut layout_engine, &mut owner, &interaction, &cs);
        owner.GetDocumentMut().StyleStateMut().impact = Default::default();
        dom::image_resource::AddImageResource(
            &mut owner,
            &mut images,
            "test:photo".into(),
            layout::values::PaintImage {
                id: 9,
                revision: 1,
                width: 128,
                height: 64,
                resolution_scale: 2.0,
                orientation: Default::default(),
                document_container_key: None,
                content: image_resource::PaintImageContent::bitmap(vec![255; 128 * 64 * 4]),
                ..Default::default()
            },
        );
        layout_engine.UpdateFrame(layout::mutation::FrameUpdate::Input(
            owner.GetDocument(),
            layout::mutation::LayoutMutation::ImagesChanged(images.clone()),
        ));
        assert!(!owner.GetDocument().StyleState().layout_inputs_require_tree);
        assert!(owner
            .GetDocument()
            .StyleState()
            .geometry_input_nodes
            .contains(&id));
        update(&mut owner);
        assert!(owner.GetDocument().StyleState().impact.layout);
        assert_eq!(owner.GetDocument().StyleState().stats.resolved_nodes, 0);
        assert!(Arc::ptr_eq(
            &handle,
            &owner.GetDocument().ResolvedStyleHandle(other).unwrap()
        ));
        let current =
            crate::page::lifecycle::test_support::LayoutPersistentDocument(&mut layout_engine, &mut owner, &interaction, &cs);
        let image = crate::page::lifecycle::test_support::FindFragment(
            layout::result::PaintFragmentCursor::FromHandle(&current),
            id,
        )
        .unwrap();
        let size = image.ViewSize();
        assert_eq!((size.width, size.height), (64.0, 32.0));
        assert_full_recalc_equal(&mut owner);
    });
}

#[test]
fn coalesced_nonempty_text_keeps_selector_styles_and_updates_content() {
    crate::test_thread::run(|| {
        let mut owner = fixture(".box + .box{width:70px}.box{color:red}");
        let leaf = element(owner.GetDocument(), "leaf");
        let text = owner.GetDocument().Node(leaf).Children()[0];
        let old = owner.GetDocument().ResolvedStyleHandle(leaf).unwrap();
        let returned = owner.GetDocumentMut().AppendText(leaf, " appended");
        assert_eq!(text, returned);
        update(&mut owner);
        assert_eq!(owner.GetDocument().Node(text).Data(), "text appended");
        assert_eq!(owner.GetDocument().StyleState().stats.resolved_nodes, 0);
        assert!(owner.GetDocument().StyleState().impact.layout);
        assert!(Arc::ptr_eq(
            &old,
            &owner.GetDocument().ResolvedStyleHandle(leaf).unwrap()
        ));
        assert_full_recalc_equal(&mut owner);
        owner.GetDocumentMut().SetTextContent(text, String::new());
        update(&mut owner);
        // Emptying the text changes the parent's :empty state, but no rule
        // here depends on :empty: Element::ChildrenChanged ->
        // CheckForEmptyStyleChange returns unless StyleAffectedByEmpty, and
        // Text::UpdateTextLayoutObject only reattaches the text's layout
        // object. No element style is recalculated.
        assert_eq!(owner.GetDocument().StyleState().stats.resolved_nodes, 0);
        assert_full_recalc_equal(&mut owner);
    });
}

#[test]
fn inherited_custom_properties_remain_isolated_after_local_override() {
    crate::test_thread::run(|| {
        let mut owner =
            fixture("section{--size:20px}.box{width:var(--size)}span{height:var(--size)}");
        let a = element(owner.GetDocument(), "a");
        let b = element(owner.GetDocument(), "b");
        let leaf = element(owner.GetDocument(), "leaf");
        // Siblings that only inherit their parent's custom properties share
        // one StyleInheritedVariables (ComputedStyle::InheritedVariables,
        // carried by the shared inherited field group), as Blink's
        // StyleResolverState::InheritFrom shares the parent's group. The
        // ResolvedNodeStyle::custom_properties map is no longer populated:
        // the variables live on the ComputedStyle.
        assert!(std::ptr::eq(
            computed(owner.GetDocument(), a).InheritedVariables(),
            computed(owner.GetDocument(), b).InheritedVariables()
        ));
        attribute(&mut owner, "a", "style", "--size:45px");
        update(&mut owner);
        assert_eq!(
            width(owner.GetDocument(), a),
            Some(45.0)
        );
        assert_eq!(
            height(owner.GetDocument(), leaf),
            Some(45.0)
        );
        assert_eq!(
            width(owner.GetDocument(), b),
            Some(20.0)
        );
        assert_full_recalc_equal(&mut owner);
    });
}

#[test]
fn character_data_keeps_textarea_default_and_style_sheet_invalidation() {
    crate::test_thread::run(|| {
        let mut owner = html_parser::html_parser::ParseHTML("<html><head><style id=sheet>textarea{width:20px}</style></head><body><textarea id=control placeholder=hint>old</textarea></body></html>");
        owner.GetDocumentMut().AppendStyleSheet(style::ParseCSS(
            "textarea{width:20px}textarea:placeholder-shown{width:40px}",
        ));
        update(&mut owner);
        let control = element(owner.GetDocument(), "control");
        let text = owner.GetDocument().Node(control).Children()[0];
        owner.GetDocumentMut().AppendText(control, " suffix");
        update(&mut owner);
        assert_eq!(owner.GetDocument().ControlValue(control), "old suffix");
        assert!(owner.GetDocument().StyleState().stats.resolved_nodes > 0);
        assert_full_recalc_equal(&mut owner);
        owner.GetDocumentMut().SetTextContent(text, String::new());
        update(&mut owner);
        assert_eq!(owner.GetDocument().ControlValue(control), "");
        assert_eq!(
            width(owner.GetDocument(), control),
            Some(40.0)
        );
        assert_full_recalc_equal(&mut owner);
        let sheet = element(owner.GetDocument(), "sheet");
        let sheet_id = owner.GetDocument().Node(sheet).Id();
        owner
            .GetDocumentMut()
            .StyleStateMut()
            .dirty_style_elements
            .clear();
        owner
            .GetDocumentMut()
            .AppendText(sheet, "textarea{height:30px}");
        assert!(owner
            .GetDocument()
            .StyleState()
            .dirty_style_elements
            .contains(&sheet_id));
    });
}

#[test]
fn repeated_media_conditions_refresh_for_environment_and_cssom() {
    crate::test_thread::run(|| {
        let mut owner = fixture(".box{width:10px}@media screen and (min-width:600px){.box{width:80px}.box::before{content:'wide'}}@media(prefers-color-scheme:dark){.box{height:90px}}");
        let a = element(owner.GetDocument(), "a");
        let mut env = media_queries::media_values_cached::MediaValuesCachedData {
            viewport_width: 800.0,
            viewport_height: 600.0,
            small_viewport_width: 800.0,
            small_viewport_height: 600.0,
            large_viewport_width: 800.0,
            large_viewport_height: 600.0,
            dynamic_viewport_width: 800.0,
            dynamic_viewport_height: 600.0,
            preferred_color_scheme: PreferredColorScheme::kLight,
            // A frame's MediaValues report its media type (LocalFrameView::
            // MediaType, "screen" unless printing; MediaValuesCachedData::
            // FromFrame); the default data has a null type, which matches no
            // `screen` query (MediaQueryEvaluator::MediaTypeMatch).
            media_type: "screen".into(),
            ..Default::default()
        };
        update_with_environment(&mut owner, &env);
        assert_eq!(
            width(owner.GetDocument(), a),
            Some(80.0)
        );
        let expected = owner.GetDocument().ResolvedStyleFor(a).unwrap().clone();
        owner.GetDocumentMut().InvalidateAllStyles();
        update_with_environment(&mut owner, &env);
        assert!(styles_equivalent(owner.GetDocument().ResolvedStyleFor(a), Some(&expected)));
        env.viewport_width = 400.0;
        env.small_viewport_width = 400.0;
        env.large_viewport_width = 400.0;
        env.dynamic_viewport_width = 400.0;
        env.preferred_color_scheme = PreferredColorScheme::kDark;
        update_with_environment(&mut owner, &env);
        assert_eq!(
            width(owner.GetDocument(), a),
            Some(10.0)
        );
        assert_eq!(
            height(owner.GetDocument(), a),
            Some(90.0)
        );
        owner
            .GetDocumentMut()
            .AppendStyleSheet(style::ParseCSS("@media(max-width:500px){.box{width:55px}}"));
        update_with_environment(&mut owner, &env);
        assert_eq!(
            width(owner.GetDocument(), a),
            Some(55.0)
        );
        let expected = owner.GetDocument().ResolvedStyleFor(a).unwrap().clone();
        owner.GetDocumentMut().InvalidateAllStyles();
        update_with_environment(&mut owner, &env);
        assert!(styles_equivalent(owner.GetDocument().ResolvedStyleFor(a), Some(&expected)));
    });
}

#[test]
fn content_on_originating_element_keeps_pseudo_generated_content() {
    crate::test_thread::run(|| {
        let mut owner = fixture(
            ".box{content:'ordinary';width:23px}.box::before{content:'pseudo';height:12px}",
        );
        let a = element(owner.GetDocument(), "a");
        let resolved = owner.GetDocument().ResolvedStyleFor(a).unwrap();
        assert_eq!(width(owner.GetDocument(), a), Some(23.0));
        assert_eq!(resolved.before.as_ref().unwrap().text, "pseudo");
        attribute(&mut owner, "a", "style", "content:normal");
        update(&mut owner);
        assert_eq!(
            owner
                .GetDocument()
                .ResolvedStyleFor(a)
                .unwrap()
                .before
                .as_ref()
                .unwrap()
                .text,
            "pseudo"
        );
        assert_full_recalc_equal(&mut owner);
    });
}

#[test]
fn bounded_has_class_membership_structure_moves_cascade_and_pseudo_match_full_recalc() {
    crate::test_thread::run(|| {
        fn owner() -> DOM {
            let mut owner = html_parser::html_parser::ParseHTML("<html><body><section id=unrelated><span id=retained>outside</span></section><section id=wrap><div id=host class=host><div id=bin><div id=x class=item></div><div id=y></div></div><div id=target class=target></div></div><div id=host2 class=host><div id=bin2></div><div id=target2 class=target></div></div></section></body></html>");
            owner.GetDocumentMut().AppendStyleSheet(style::ParseCSS(".target{width:20px;height:10px}.host:has(.active) .target{height:42px;color:red}.host:has(.item:first-child) .target{width:11px}.host:has(.active,#x) .target{--custom:29px}.host:has(.active) .target::before{content:'active';width:var(--custom,7px)}.host + .host{padding:2px}"));
            update(&mut owner);
            owner
        }
        let mut optimized = owner();
        let mut baseline = owner();
        let outside = element(optimized.GetDocument(), "retained");
        let handle = optimized
            .GetDocument()
            .ResolvedStyleHandle(outside)
            .unwrap();
        let check = |optimized: &mut DOM, baseline: &mut DOM| {
            baseline.GetDocumentMut().InvalidateAllStyles();
            update(optimized);
            update(baseline);
            for node in 0..optimized.GetDocument().NodeCount() {
                assert!(
                    styles_equivalent(
                        optimized.GetDocument().ResolvedStyleFor(node),
                        baseline.GetDocument().ResolvedStyleFor(node)
                    ),
                    "node {node}"
                );
            }
            assert!(
                optimized.GetDocument().StyleState().stats.resolved_nodes
                    < baseline.GetDocument().StyleState().stats.resolved_nodes
            );
            assert!(Arc::ptr_eq(
                &handle,
                &optimized
                    .GetDocument()
                    .ResolvedStyleHandle(outside)
                    .unwrap()
            ));
        };
        for (id, value) in [("x", "item active"), ("host", ""), ("host", "host")] {
            attribute(&mut optimized, id, "class", value);
            attribute(&mut baseline, id, "class", value);
            check(&mut optimized, &mut baseline);
        }
        for owner in [&mut optimized, &mut baseline] {
            let x = element(owner.GetDocument(), "x");
            let bin2 = element(owner.GetDocument(), "bin2");
            owner.GetDocumentMut().AppendChild(bin2, x);
        }
        check(&mut optimized, &mut baseline);
        let target = element(optimized.GetDocument(), "target");
        let target2 = element(optimized.GetDocument(), "target2");
        assert_eq!(
            height(optimized.GetDocument(), target),
            Some(10.)
        );
        assert_eq!(
            height(optimized.GetDocument(), target2),
            Some(42.)
        );
        assert_eq!(
            optimized
                .GetDocument()
                .ResolvedStyleFor(target2)
                .unwrap()
                .before
                .as_ref()
                .unwrap()
                .text,
            "active"
        );
        for owner in [&mut optimized, &mut baseline] {
            let x = element(owner.GetDocument(), "x");
            let y = element(owner.GetDocument(), "y");
            let bin = element(owner.GetDocument(), "bin");
            owner.GetDocumentMut().AppendChild(bin, x);
            owner.GetDocumentMut().InsertBefore(bin, y, x);
        }
        check(&mut optimized, &mut baseline);
        assert_eq!(
            width(optimized.GetDocument(), target),
            Some(20.)
        );
        for owner in [&mut optimized, &mut baseline] {
            let x = element(owner.GetDocument(), "x");
            owner.GetDocumentMut().Remove(x);
        }
        check(&mut optimized, &mut baseline);
        assert_eq!(
            height(optimized.GetDocument(), target),
            Some(10.)
        );
    });
}

#[test]
fn bounded_has_nonlocal_and_unknown_grammar_still_recalculates_the_root() {
    crate::test_thread::run(|| {
        // `body .box:has(.active)` is a subject :has whose argument is a
        // descendant class: Blink marks the matched .box elements
        // AffectedBySubjectHas and StyleEngine::InvalidateElementAffectedByHas
        // (style_engine.cc) walks only the changed element's ancestors, so the
        // ancestor combinator before the subject does not widen it.
        {
            let mut owner = fixture("body .box:has(.active){width:88px}.box{width:10px}");
            attribute(&mut owner, "leaf", "class", "active");
            update(&mut owner);
            assert!(owner.GetDocument().StyleState().stats.resolved_nodes <= 2);
            let a = element(owner.GetDocument(), "a");
            assert_eq!(width(owner.GetDocument(), a), Some(88.));
            assert_full_recalc_equal(&mut owner);
        }
        // A non-subject :has (`+ .box` after the anchor) schedules the :has
        // sibling invalidation set on the anchor #a
        // (RuleInvalidationDataVisitor::UpdateFeaturesFromCombinator,
        // StyleEngine::InvalidateElementAffectedByHas): only its next .box
        // sibling #b is recalculated, not the whole document.
        {
            let selector = ".box:has(.active) + .box";
            let mut owner = fixture(&format!("{selector}{{width:88px}}.box{{width:10px}}"));
            attribute(&mut owner, "leaf", "class", "active");
            update(&mut owner);
            assert!(
                owner.GetDocument().StyleState().stats.resolved_nodes <= 2,
                "{selector}"
            );
            let b = element(owner.GetDocument(), "b");
            assert_eq!(width(owner.GetDocument(), b), Some(88.), "{selector}");
            assert_full_recalc_equal(&mut owner);
        }
        // The fixture has no doctype (quirks mode), which only folds class
        // case (Element::ClassAttributeChanged `should_fold_case`);
        // StyleEngine::ClassChangedForElement / AttributeChangedForElement
        // still invalidate precisely. For a subject :has the class write
        // recalculates the changed element and at most the :has anchor
        // (StyleEngine::InvalidateAncestorsOrSiblingsAffectedByHas walks the
        // flagged ancestors only):
        // - `:future(.x)` has no functional form and `:has` cannot nest
        //   (css_selector_parser.cc ConsumePseudo), so the first rule is
        //   dropped and the nested argument of the forgiving `:is()` is
        //   discarded: nothing matches and the write stays local;
        // - `.active ~ .other` and the escaped `[class]` are subject :has
        //   arguments whose anchor is the changed element's ancestor .box.
        for (selector, anchor_width) in [
            (".box:has(:future(.active))", 10.),
            (".box:has(.active ~ .other)", 10.),
            (".box:has(:is(.active:has(.other)))", 10.),
            (r".box:has([cl\61ss])", 88.),
        ] {
            let mut owner = fixture(&format!("{selector}{{width:88px}}.box{{width:10px}}"));
            attribute(&mut owner, "leaf", "class", "active");
            update(&mut owner);
            assert!(
                owner.GetDocument().StyleState().stats.resolved_nodes <= 2,
                "{selector}"
            );
            let a = element(owner.GetDocument(), "a");
            assert_eq!(width(owner.GetDocument(), a), Some(anchor_width), "{selector}");
            assert_full_recalc_equal(&mut owner);
        }
    });
}

#[test]
fn bounded_has_source_control_cssom_geometry_pixels_match_full_recalc() {
    crate::test_thread::run(|| {
        use javascript::{
            javascript_runtime::JavaScriptRuntime,
            quickjs_javascript_runtime::QuickJsJavaScriptRuntime,
        };
        use std::{cell::RefCell, rc::Rc};
        use webapi::dom_bindings::DOMJavaScriptBindings;
        fn run(full: bool) -> (Vec<paint::artifact::PaintRect>, Vec<u8>, usize) {
            let document=Rc::new(RefCell::new(html_parser::html_parser::ParseHTML("<html><body style='margin:0'><section class=host><div><span id=toggle></span></div><textarea id=q style='box-sizing:border-box;border:0;padding:0;width:80px'>abc</textarea></section><section><div>outside retained text</div></section></body></html>")));
            document.borrow_mut().GetDocumentMut().AppendStyleSheet(style::ParseCSS("textarea{height:20px}.host:has(.active) textarea{height:30px}section + section{padding:1px}"));
            let constraints = Rc::new(RefCell::new(crate::CreatePageHostEnvironment(320, 200)));
            crate::page::lifecycle::test_support::ResolveLayoutStyles(
                &mut document.borrow_mut(),
                &constraints.borrow(),
            );
            let q = element(document.borrow().GetDocument(), "q");
            let qid = document.borrow().GetDocument().Node(q).Id();
            let interaction = dom::UserInteractionState::default();
            let mut layout_engine = crate::LayoutEngine::new(&crate::CreateLayoutRegistry());
            crate::page::lifecycle::test_support::LayoutPersistentDocument(
                &mut layout_engine,
                &mut document.borrow_mut(),
                &interaction,
                &constraints.borrow(),
            );
            let old_rects =
                ClientRects(&layout_engine, document.borrow().GetDocument(), qid);
            assert_eq!(old_rects[0].height, 20.);
            document
                .borrow_mut()
                .GetDocumentMut()
                .SetControlValue(q, "abcd".into());
            attribute(&mut document.borrow_mut(), "toggle", "class", "active");
            if full {
                document.borrow_mut().GetDocumentMut().InvalidateAllStyles();
            }
            crate::page::lifecycle::test_support::ResolveLayoutStyles(
                &mut document.borrow_mut(),
                &constraints.borrow(),
            );
            let resolved = document
                .borrow()
                .GetDocument()
                .StyleState()
                .stats
                .resolved_nodes;
            let host = crate::page::lifecycle::test_support::CreateLayoutBindingsHost(
                document.clone(),
                constraints.clone(),
                Rc::new(RefCell::new(interaction.clone())),
            );
            let mutated = document.clone();
            let bindings = Rc::new(RefCell::new(DOMJavaScriptBindings::WithHost(
                document.clone(),
                Box::new(move |m| {
                    crate::dom_mutation::ApplyDOMTreeMutation(&mut mutated.borrow_mut(), m)
                }),
                host,
            )));
            let mut runtime = QuickJsJavaScriptRuntime::new();
            let realm = runtime.CreateRealm(bindings);
            let bootstrap = runtime.Evaluate(&realm, webapi::DOMBootstrapSource(), "dom-webidl");
            assert!(bootstrap.Succeeded(), "{:?}", bootstrap.exception);
            let checked=runtime.Evaluate(&realm,"const q=document.getElementById('q');if(q.value!=='abcd'||getComputedStyle(q).height!=='30px'||q.offsetHeight!==30||q.getClientRects().length!==1||q.getBoundingClientRect().height!==30)throw Error('bounded has native control CSSOM mismatch')","bounded-has-native-cssom");
            assert!(checked.Succeeded(), "{:?}", checked.exception);
            crate::page::lifecycle::test_support::LayoutPersistentDocument(
                &mut layout_engine,
                &mut document.borrow_mut(),
                &interaction,
                &constraints.borrow(),
            );
            let rects = ClientRects(&layout_engine, document.borrow().GetDocument(), qid);
            let pixels = RasterizeCurrentLayout(&layout_engine, document.borrow().GetDocument(), 320, 200);
            (rects, pixels, resolved)
        }
        let (old_rects, old_pixels, old_resolved) = run(true);
        let (rects, pixels, resolved) = run(false);
        assert_eq!(rects, old_rects);
        assert_eq!(pixels, old_pixels);
        assert!(resolved < old_resolved);
    });
}

#[test]
fn parent_changed_stops_at_unchanged_children_and_matches_source_fresh_pixels() {
    crate::test_thread::run(|| {
        fn owner() -> DOM {
            let mut owner=html_parser::html_parser::ParseHTML("<html><body style='margin:0'><div id=a><div id=mid class=branch><div id=leaf><span id=text>nested text</span><textarea id=q>abc</textarea></div></div></div><div id=outside>outside text</div></body></html>");
            owner.GetDocumentMut().AppendStyleSheet(style::ParseCSS("#a{width:80px;height:30px;--label:'before';--tone:black}#mid{width:50%;height:inherit}#leaf{height:inherit;color:var(--tone)}#a::before{content:var(--label);width:inherit;height:2px;background:red;opacity:inherit}textarea{width:40px;height:10px;border:0;padding:0}"));
            owner
        }
        let mut optimized = owner();
        let mut optimized_engine = crate::LayoutEngine::new(&crate::CreateLayoutRegistry());
        let constraints = crate::CreatePageHostEnvironment(320, 200);
        let interaction = dom::UserInteractionState::default();
        crate::page::lifecycle::test_support::ResolveLayoutStyles(&mut optimized, &constraints);
        let outside = element(optimized.GetDocument(), "outside");
        let retained = optimized
            .GetDocument()
            .ResolvedStyleHandle(outside)
            .unwrap();
        let q = element(optimized.GetDocument(), "q");
        let qid = optimized.GetDocument().Node(q).Id();
        for (iteration, value) in [
            "width:160px",
            "width:160px;height:45px",
            "width:160px;height:45px;--tone:red;--label:'after'",
            "display:none",
            "display:contents;--tone:blue",
            "width:120px;height:25px;opacity:0.5",
            "",
        ]
        .into_iter()
        .enumerate()
        {
            crate::page::lifecycle::test_support::LayoutPersistentDocument(
                &mut optimized_engine,
                &mut optimized,
                &interaction,
                &constraints,
            );
            // Independently parsed owner has no persistent native layout tree.
            let mut baseline = owner();
            let mut baseline_engine = crate::LayoutEngine::new(&crate::CreateLayoutRegistry());
            attribute(&mut optimized, "a", "style", value);
            attribute(&mut baseline, "a", "style", value);
            baseline.GetDocumentMut().InvalidateAllStyles();
            crate::page::lifecycle::test_support::ResolveLayoutStyles(&mut optimized, &constraints);
            crate::page::lifecycle::test_support::ResolveLayoutStyles(&mut baseline, &constraints);
            let resolved = optimized.GetDocument().StyleState().stats.resolved_nodes;
            for node in 0..optimized.GetDocument().NodeCount() {
                // Generated PseudoElements are arena nodes created and disposed
                // by style recalc (Element::UpdatePseudoElement); the arena
                // never reuses a slot, so a ::before disposed at display:none
                // and recreated later has a different index in the retained
                // Document than in the freshly parsed one. Their styles are
                // compared through the originating element's `before`.
                if optimized.GetDocument().PseudoElementFacts(node).is_some() {
                    continue;
                }
                assert!(
                    styles_equivalent(
                        optimized.GetDocument().ResolvedStyleFor(node),
                        baseline.GetDocument().ResolvedStyleFor(node)
                    ),
                    "iteration {iteration}, node {node}"
                );
            }
            if iteration == 0 {
                assert!(
                    resolved <= 2,
                    "non-inherited width change stops after the unchanged immediate child"
                );
            }
            assert!(Arc::ptr_eq(
                &retained,
                &optimized
                    .GetDocument()
                    .ResolvedStyleHandle(outside)
                    .unwrap()
            ));
            crate::page::lifecycle::test_support::LayoutPersistentDocument(
                &mut optimized_engine,
                &mut optimized,
                &interaction,
                &constraints,
            );
            crate::page::lifecycle::test_support::LayoutPersistentDocument(
                &mut baseline_engine,
                &mut baseline,
                &interaction,
                &constraints,
            );
            let expected_qid = baseline
                .GetDocument()
                .Node(element(baseline.GetDocument(), "q"))
                .Id();
            assert_eq!(
                ClientRects(&optimized_engine, optimized.GetDocument(), qid),
                ClientRects(&baseline_engine, baseline.GetDocument(), expected_qid)
            );
            assert_eq!(
                RasterizeCurrentLayout(&optimized_engine, optimized.GetDocument(), 320, 200),
                RasterizeCurrentLayout(&baseline_engine, baseline.GetDocument(), 320, 200),
                "iteration {iteration}"
            );
        }
    });
}

#[test]
fn parent_changed_explicit_variable_inherit_and_custom_override_remain_exact() {
    crate::test_thread::run(|| {
        let mut owner=html_parser::html_parser::ParseHTML("<html><body><div id=a><div id=mid><div id=deep></div></div><div id=isolated><span id=isolatedleaf>text</span></div></div></body></html>");
        owner.GetDocumentMut().AppendStyleSheet(style::ParseCSS("#a{width:10px;--keyword:inherit;--tone:red}#mid{width:var(--keyword,inherit)}#deep{width:inherit}#isolated{--tone:black}#isolatedleaf{color:var(--tone)}"));
        update(&mut owner);
        attribute(&mut owner, "a", "style", "width:45px");
        update(&mut owner);
        assert_eq!(
            width(owner.GetDocument(), element(owner.GetDocument(), "deep")),
            Some(45.)
        );
        assert_full_recalc_equal(&mut owner);
        let leaf = element(owner.GetDocument(), "isolatedleaf");
        let handle = owner.GetDocument().ResolvedStyleHandle(leaf).unwrap();
        attribute(&mut owner, "a", "style", "width:45px;--tone:blue");
        update(&mut owner);
        assert!(
            Arc::ptr_eq(
                &handle,
                &owner.GetDocument().ResolvedStyleHandle(leaf).unwrap()
            ),
            "unchanged overridden child inputs do not force deeper descendants"
        );
        assert_full_recalc_equal(&mut owner);
    });
}

#[test]
fn parent_changed_does_not_shorten_node_or_children_selector_subtrees() {
    crate::test_thread::run(|| {
        let mut owner=html_parser::html_parser::ParseHTML("<html><body><div id=a><div id=mid><section id=branch class=branch><div><span id=deep>deep</span></div></section></div></div></body></html>");
        owner.GetDocumentMut().AppendStyleSheet(style::ParseCSS("#deep{height:10px;width:10px}.active #deep{height:77px}#mid > .branch:first-child #deep{width:33px}"));
        update(&mut owner);
        attribute(&mut owner, "a", "class", "active");
        update(&mut owner);
        let deep = element(owner.GetDocument(), "deep");
        assert_eq!(
            height(owner.GetDocument(), deep),
            Some(77.)
        );
        assert_full_recalc_equal(&mut owner);
        let mid = element(owner.GetDocument(), "mid");
        let branch = element(owner.GetDocument(), "branch");
        let inserted = owner
            .GetDocumentMut()
            .CreateElementDefault(dom::persistent_document::DOMNamespace::kHTML, "div".into());
        owner.GetDocumentMut().InsertBefore(mid, inserted, branch);
        update(&mut owner);
        assert_eq!(
            width(owner.GetDocument(), deep),
            Some(10.)
        );
        assert_full_recalc_equal(&mut owner);
        owner.GetDocumentMut().Remove(inserted);
        update(&mut owner);
        assert_eq!(
            width(owner.GetDocument(), deep),
            Some(33.)
        );
        assert_full_recalc_equal(&mut owner);
        attribute(&mut owner, "a", "class", "");
        update(&mut owner);
        assert_eq!(
            height(owner.GetDocument(), deep),
            Some(10.)
        );
        assert_full_recalc_equal(&mut owner);
    });
}

#[test]
fn parent_changed_bypasses_resource_only_shortcut_when_inherited_inputs_change() {
    crate::test_thread::run(|| {
        let mut owner = html_parser::html_parser::ParseHTML(
            "<html><body><div id=a><div id=mid><span id=deep>deep</span></div></div></body></html>",
        );
        owner.GetDocumentMut().AppendStyleSheet(style::ParseCSS("#a{height:20px}#mid{height:inherit;background-image:url(test:child)}#deep{color:inherit}"));
        update(&mut owner);
        attribute(&mut owner, "a", "style", "height:30px;color:red");
        owner.GetDocumentMut().SetImageResource(
            "test:child".into(),
            dom::ImageResourceMetadata {
                id: 2,
                natural_width: 20.,
                natural_height: 20.,
                resolution_scale: 1.,
                orientation: Default::default(),
                known_to_be_opaque: false,
                ..Default::default()
            },
        );
        update(&mut owner);
        let mid = element(owner.GetDocument(), "mid");
        assert_eq!(
            height(owner.GetDocument(), mid),
            Some(30.)
        );
        assert_eq!(
            background_image_id(owner.GetDocument(), mid),
            2
        );
        assert_full_recalc_equal(&mut owner);
    });
}

#[test]
fn appending_and_removing_a_body_child_recalculates_only_what_blink_invalidates() {
    crate::test_thread::run(|| {
        use dom::persistent_document::{DOMAttribute, DOMNamespace};
        // A VitePress-shaped page: :has() anchors on the root and on <body>,
        // and a universal :last-child subject that flags every child of
        // <body>. Appending or removing a plain element at the end of <body>
        // runs StyleEngine::ScheduleInvalidationsForHasPseudoAffectedByInsertion
        // / ...ByRemoval, whose NeedsHasInvalidationForInsertedOrRemovedElement
        // gate leaves the :has() anchors alone (style_engine.cc:2304-2423),
        // and ContainerNode::CheckForSiblingStyleChanges, which calls
        // PseudoStateChanged(kPseudoLastChild) on the old / new last child
        // (container_node.cc:1704-1709): that element and the descendants its
        // :last-child invalidation set names recalc, not its whole subtree.
        let rows = "<div class=row></div>".repeat(20);
        let mut owner = html_parser::html_parser::ParseHTML(&format!(
            "<html><body><section id=left><div id=a class=box><span id=leaf>text</span></div></section><section id=right>{rows}<span id=other>text</span></section></body></html>"
        ));
        owner.GetDocumentMut().AppendStyleSheet(style::ParseCSS(
            "body:has(.graded){outline:3px solid}:root:where(:has(.missing)){--g:1px}:last-child{z-index:1}section:last-child{width:50px}section:last-child span{height:7px}.row:last-child{height:33px}.row + .row{padding:1px}",
        ));
        update(&mut owner);
        let body = (0..owner.GetDocument().NodeCount())
            .find(|&i| owner.GetDocument().Node(i).IsHTMLElement("body"))
            .unwrap();
        let right = element(owner.GetDocument(), "right");
        let other = element(owner.GetDocument(), "other");
        assert_eq!(width(owner.GetDocument(), right), Some(50.));
        assert_eq!(height(owner.GetDocument(), other), Some(7.));

        // An element no :has() argument names.
        let hidden = owner
            .GetDocumentMut()
            .CreateElementDefault(DOMNamespace::kHTML, "textarea".into());
        owner.GetDocumentMut().AppendChild(body, hidden);
        update(&mut owner);
        let resolved = owner.GetDocument().StyleState().stats.resolved_nodes;
        // The textarea and its UA inner editor, the old last child #right and
        // the span `section:last-child span` names. The 20 rows under #right
        // and the :has() anchors <html> / <body> keep their styles.
        assert!(resolved <= 8, "append recalculated {resolved} elements");
        assert_eq!(width(owner.GetDocument(), right), None);
        assert_eq!(height(owner.GetDocument(), other), None);
        assert_full_recalc_equal(&mut owner);
        owner.GetDocumentMut().Remove(hidden);
        update(&mut owner);
        let resolved = owner.GetDocument().StyleState().stats.resolved_nodes;
        assert!(resolved <= 4, "removal recalculated {resolved} elements");
        assert_eq!(width(owner.GetDocument(), right), Some(50.));
        assert_eq!(height(owner.GetDocument(), other), Some(7.));
        assert_full_recalc_equal(&mut owner);

        // An element a :has() argument names: <body> (the anchor) recalcs on
        // insertion and on removal.
        let graded = owner.GetDocumentMut().CreateElement(
            DOMNamespace::kHTML,
            "div".into(),
            vec![DOMAttribute {
                prefix: String::new(),
                local_name: "class".into(),
                namespace_uri: String::new(),
                value: "graded".into(),
            }],
        );
        owner.GetDocumentMut().AppendChild(body, graded);
        update(&mut owner);
        assert_eq!(width(owner.GetDocument(), right), None);
        assert_full_recalc_equal(&mut owner);
        owner.GetDocumentMut().Remove(graded);
        update(&mut owner);
        assert_eq!(width(owner.GetDocument(), right), Some(50.));
        assert_full_recalc_equal(&mut owner);
    });
}