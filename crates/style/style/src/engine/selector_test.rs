//! Regression coverage for the document's shared selector identity owner.
use crate::testing::StyleEngineTesting as _;
use super::*;
use dom::persistent_document::{DOMAttribute, DOMShadowRootMode};

fn media() -> MediaValuesCachedData {
    MediaValuesCachedData {
        media_type: foundation::String::from("screen"),
        viewport_width: 800.0,
        viewport_height: 600.0,
        ..Default::default()
    }
}

fn node(owner: &DOM, id: &str) -> usize {
    let document = owner.GetDocument();
    (0..document.NodeCount())
        .find(|&index| {
            document
                .Node(index)
                .FindAttribute("id")
                .is_some_and(|attribute| attribute.value == id)
        })
        .unwrap()
}

fn attribute(owner: &mut DOM, element: usize, name: &str, value: &str) {
    owner.GetDocumentMut().SetAttribute(
        element,
        DOMAttribute {
            local_name: name.into(),
            value: value.into(),
            ..Default::default()
        },
    );
}

fn style(owner: &DOM, element: usize) -> &ComputedStyle {
    unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(element)
            .unwrap()
            .computed_style_owner
            .Get()
    }
}

fn update(engine: &mut DocumentStyleEngine, owner: &mut DOM) {
    engine.UpdateWith(owner, &media(), &[]).unwrap();
    let stats = engine.TranslatedRuleShadowStats();
    assert_eq!(stats.translated_style_resolver_failures, 0, "{stats:?}");
}

#[test]
fn shared_selector_owner_reuses_handles_after_growth_mutation_and_interaction() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><style>\
         .item{width:10px;height:2px;margin-left:0px}\
         .changed{width:20px} #marked{width:30px}\
         .item:hover{height:7px} .item:focus{height:9px}\
         .item:hover::after{content:'+'}\
         .item:hover ~ .item{margin-right:6px}\
         main:has(> .item:hover){padding-right:3px}\
         .item:first-child{margin-left:4px}\
         main:has(> .changed){padding-left:3px}\
         </style><main id=root><div id=first class=item tabindex=0></div>\
         <div id=second class=item></div></main>\
         <aside id=unrelated><p>stable</p><p>stable</p><p>stable</p></aside>",
    );
    let root = node(&owner, "root");
    let first = node(&owner, "first");
    let second = node(&owner, "second");
    let first_id = owner.GetDocument().ElementHandle(first).unwrap();
    let second_id = owner.GetDocument().ElementHandle(second).unwrap();
    let mut engine = DocumentStyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    update(&mut engine, &mut owner);
    assert!(
        engine
            .TranslatedRuleShadowStats()
            .translated_style_resolver_applied
            >= 2
    );
    let selectors = engine.selectors.clone();
    assert_eq!(style(&owner, first).Width().Pixels(), 10.0);
    assert_eq!(style(&owner, first).MarginLeft().Pixels(), 4.0);
    assert_eq!(style(&owner, second).MarginLeft().Pixels(), 0.0);

    // Streaming parser growth extends the existing selector owner.
    let added = owner
        .GetDocumentMut()
        .CreateElementDefault(DOMNamespace::kHTML, "div".into());
    attribute(&mut owner, added, "class", "item");
    owner.GetDocumentMut().AppendChild(root, added);
    update(&mut engine, &mut owner);
    assert_eq!(style(&owner, added).Width().Pixels(), 10.0);

    attribute(&mut owner, first, "class", "item changed");
    engine
        .SetUserInteractionState(
            owner.GetDocumentMut(),
            UserInteractionState {
                hover_element: Some(first_id),
                ..Default::default()
            },
        )
        .unwrap();
    update(&mut engine, &mut owner);
    assert_eq!(style(&owner, first).Width().Pixels(), 20.0);
    assert_eq!(style(&owner, first).Height().Pixels(), 7.0);
    assert_eq!(style(&owner, root).PaddingLeft().Pixels(), 3.0);

    // A fresh backend must see both changed interaction and cached-id input.
    attribute(&mut owner, first, "id", "marked");
    // No FocusController in this fixture. Element::SetFocused (element.cc:8615)
    // stores the DOM focus flag before publishing the interaction snapshot.
    owner.GetDocumentMut().StoreElementFocused(first, true);
    engine
        .SetUserInteractionState(
            owner.GetDocumentMut(),
            UserInteractionState {
                hover_element: Some(second_id),
                focused_element: Some(first_id),
                ..Default::default()
            },
        )
        .unwrap();
    update(&mut engine, &mut owner);
    assert_eq!(style(&owner, first).Width().Pixels(), 30.0);
    assert_eq!(style(&owner, first).Height().Pixels(), 9.0);
    assert_eq!(style(&owner, second).Height().Pixels(), 7.0);

    owner.GetDocumentMut().StoreElementFocused(first, false);
    owner.GetDocumentMut().Remove(first);
    owner.GetDocumentMut().AppendChild(root, first);
    engine
        .SetUserInteractionState(owner.GetDocumentMut(), UserInteractionState::default())
        .unwrap();
    update(&mut engine, &mut owner);
    assert_eq!(style(&owner, first).MarginLeft().Pixels(), 0.0);
    assert_eq!(style(&owner, second).MarginLeft().Pixels(), 4.0);
    assert_eq!(style(&owner, first).Height().Pixels(), 2.0);
    assert_eq!(style(&owner, second).Height().Pixels(), 2.0);
    assert!(Rc::ptr_eq(&selectors, &engine.selectors));
    let unrelated = node(&owner, "unrelated");
    let retained = owner
        .GetDocument()
        .ResolvedStyleFor(unrelated)
        .unwrap()
        .computed_style_owner
        .clone();
    engine
        .SetUserInteractionState(
            owner.GetDocumentMut(),
            UserInteractionState {
                hover_element: Some(second_id),
                ..Default::default()
            },
        )
        .unwrap();
    update(&mut engine, &mut owner);
    assert_eq!(style(&owner, second).Height().Pixels(), 7.0);
    assert_eq!(style(&owner, first).MarginRight().Pixels(), 6.0);
    assert_eq!(style(&owner, root).PaddingRight().Pixels(), 3.0);
    assert_eq!(
        retained.Get(),
        owner
            .GetDocument()
            .ResolvedStyleFor(unrelated)
            .unwrap()
            .computed_style_owner
            .Get(),
        "unrelated styles must retain their canonical owner across hover changes"
    );
}

#[test]
fn shared_selector_sessions_refresh_scope_and_shadow_tree_state() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><style>.item{width:1px}\
         @scope (.active){.item{width:9px}}</style>\
         <section id=root class=active><span id=target class=item></span></section>\
         <section id=outside></section><x-host id=host></x-host>",
    );
    let root = node(&owner, "root");
    let target = node(&owner, "target");
    let outside = node(&owner, "outside");
    let host = node(&owner, "host");
    struct RetrySheets(Cell<bool>);
    impl IActiveStyleSheetsEngine for RetrySheets {
        fn CollectActiveStyleSheets(
            &self,
            context: &mut ActiveStyleSheetsContext<'_>,
        ) -> Result<(), StyleSheetError> {
            ActiveStyleSheetsEngine.CollectActiveStyleSheets(context)?;
            if self.0.replace(false) {
                return Err(StyleSheetError::Unsupported("reject pending sheets"));
            }
            Ok(())
        }
    }
    let collection = Rc::new(RetrySheets(Cell::new(false)));
    let mut engine = DocumentStyleEngine::for_document(
        std::rc::Rc::new(icu_text::UnicodeProvider),
        &owner,
        Default::default(),
        StyleComponents {
            style_sheets: Rc::new(StyleSheetEngine::new(
                Some(Rc::new(crate::embedder::UserAgentStyleSheetEngine::default())),
                Some(Rc::new(crate::embedder::StyleSheetSourceEngine)),
                collection.clone(),
                Rc::new(RuleSetSynchronizationEngine),
            )),
            ..Default::default()
        },
    );
    update(&mut engine, &mut owner);
    assert_eq!(style(&owner, target).Width().Pixels(), 9.0);
    let first_sheets = engine.active_sheets.clone();
    let first_scopes = engine.active_sheet_scopes.clone();
    let first_index = engine.sheet_index.clone();
    let first_dependencies = engine.sheet_dependencies.clone();

    attribute(&mut owner, root, "class", "inactive");
    update(&mut engine, &mut owner);
    assert!(Arc::ptr_eq(&first_sheets, &engine.active_sheets));
    assert!(Arc::ptr_eq(&first_scopes, &engine.active_sheet_scopes));
    assert!(Rc::ptr_eq(&first_index, &engine.sheet_index));
    assert!(Rc::ptr_eq(&first_dependencies, &engine.sheet_dependencies));
    assert_eq!(style(&owner, target).Width().Pixels(), 1.0);
    attribute(&mut owner, root, "class", "active");
    update(&mut engine, &mut owner);
    assert_eq!(style(&owner, target).Width().Pixels(), 9.0);
    owner.GetDocumentMut().AppendChild(outside, target);
    update(&mut engine, &mut owner);
    assert_eq!(style(&owner, target).Width().Pixels(), 1.0);

    let unrelated_style = owner
        .GetDocument()
        .ResolvedStyleFor(root)
        .unwrap()
        .computed_style_owner
        .clone();
    // Attach a new TreeScope after the selector service has already interned
    // the light DOM. Style and scope caches must come from the next session.
    let (shadow, shadow_style) = {
        let document = owner.GetDocumentMut();
        let shadow = document.AttachShadowRoot(host, DOMShadowRootMode::kOpen);
        let sheet = document.CreateElementDefault(DOMNamespace::kHTML, "style".into());
        document.AppendText(sheet, ".item{width:27px}");
        document.AppendChild(shadow, sheet);
        document.AppendChild(shadow, target);
        (shadow, sheet)
    };
    update(&mut engine, &mut owner);
    assert_eq!(
        owner
            .GetDocument()
            .ResolvedStyleFor(root)
            .unwrap()
            .computed_style_owner
            .Get(),
        unrelated_style.Get()
    );
    assert_eq!(owner.GetDocument().TreeScopeRoot(target), shadow);
    assert_eq!(style(&owner, target).Width().Pixels(), 27.0);
    assert!(Rc::ptr_eq(&first_sheets[0].0, &engine.active_sheets[0].0));
    let committed = engine.active_sheets.clone();
    let scopes = engine.active_sheet_scopes.clone();
    let scoped_index = engine.sheet_index.clone();
    let scoped_dependencies = engine.sheet_dependencies.clone();
    assert!(!Rc::ptr_eq(&first_index, &scoped_index));
    let revision = engine.sheet_revision;
    let old_shadow_sheet = &committed[1].0;
    let old_rules = Rc::downgrade(engine.rule_set_cache.ActiveRules().RuleSetForSheet(old_shadow_sheet).unwrap());
    owner
        .GetDocumentMut()
        .SetTextContent(shadow_style, ".item{width:31px}".into());
    // A failed collection must leave the old scope list and rule baseline
    // available for the next attempt, even after CSSOM has been synchronized.
    collection.0.set(true);
    assert!(matches!(
        engine.UpdateWith(&mut owner, &media(), &[]),
        Err(DocumentStyleError::Unsupported("reject pending sheets"))
    ));
    assert!(Arc::ptr_eq(&committed, &engine.active_sheets));
    assert!(Arc::ptr_eq(&scopes, &engine.active_sheet_scopes));
    assert!(Rc::ptr_eq(&scoped_index, &engine.sheet_index));
    assert!(Rc::ptr_eq(&scoped_dependencies, &engine.sheet_dependencies));
    assert_eq!(engine.sheet_revision, revision);
    assert!(Rc::ptr_eq(
        &old_rules.upgrade().unwrap(),
        engine.rule_set_cache.ActiveRules().RuleSetForSheet(old_shadow_sheet).unwrap(),
    ));
    assert_eq!(style(&owner, target).Width().Pixels(), 27.0);
    update(&mut engine, &mut owner);
    assert!(!Arc::ptr_eq(&committed, &engine.active_sheets));
    // A CSSOM edit changes the rule owners, but the same positions still
    // select the document and shadow stylesheets.
    assert!(Rc::ptr_eq(&scoped_index, &engine.sheet_index));
    assert!(!Rc::ptr_eq(&scoped_dependencies, &engine.sheet_dependencies));
    assert!(Rc::ptr_eq(&committed[0].0, &engine.active_sheets[0].0));
    assert!(!Rc::ptr_eq(&committed[1].0, &engine.active_sheets[1].0));
    assert_eq!(style(&owner, target).Width().Pixels(), 31.0);
    assert!(old_rules.upgrade().is_none(), "stale shadow rules survived the diff");
    owner.GetDocumentMut().AppendChild(root, target);
    update(&mut engine, &mut owner);
    assert_eq!(style(&owner, target).Width().Pixels(), 9.0);

    // Connected traversal must include shadow scopes and hidden elements,
    // while detached hosts and their descendants stay outside invalidation.
    let detached = owner
        .GetDocumentMut()
        .CreateElementDefault(DOMNamespace::kHTML, "x-detached".into());
    let detached_shadow = owner
        .GetDocumentMut()
        .AttachShadowRoot(detached, DOMShadowRootMode::kOpen);
    let child = owner
        .GetDocumentMut()
        .CreateElementDefault(DOMNamespace::kHTML, "span".into());
    owner.GetDocumentMut().AppendChild(detached_shadow, child);
    attribute(&mut owner, shadow_style, "hidden", "");
    let document = owner.GetDocument();
    let connected = ConnectedElements(document).collect::<Vec<_>>();
    let expected = (0..document.NodeCount())
        .filter(|&index| ConnectedElement(document, index))
        .collect::<std::collections::HashSet<_>>();
    assert_eq!(
        connected.len(),
        expected.len(),
        "each active element is visited once"
    );
    assert_eq!(
        connected
            .iter()
            .copied()
            .collect::<std::collections::HashSet<_>>(),
        expected
    );
    assert!(connected.contains(&shadow_style));
    assert!(!connected.contains(&child));
}

#[test]
fn canonical_candidate_signatures_preserve_cascade_and_diagnostic_fallbacks() {
    let _heap = foundation::LayoutHeapScope::new();
    let id = |rule_identity| crate::resolver::style_resolver::MatchedRuleIdentity {
        sheet_identity: 1,
        sheet_revision: 1,
        rule_identity,
    };
    let a = RetainedRuleSignature::new(vec![(id(2), 10, 9), (id(1), 100, 8)], true);
    assert!(a.Equivalent(&RetainedRuleSignature::new(
        vec![(id(1), 100, 8), (id(2), 10, 9)],
        true
    )));
    for (values, complete) in [
        (vec![(id(1), 100, 8), (id(2), 10, 9)], false),
        (vec![(id(1), 100, 8), (id(2), 11, 9)], true),
        (vec![(id(1), 100, 8), (id(2), 10, 8)], true),
        (vec![(id(1), 100, 8), (id(2), 10, 9), (id(2), 10, 9)], true),
    ] {
        assert!(!a.Equivalent(&RetainedRuleSignature::new(values, complete)));
    }
    let mut owner = html_parser::html_parser::ParseHTML("<!doctype html><style>#target{width:20px}.hit{width:10px}.never .hit{height:5px}</style><main id=root><div id=target class=hit></div></main>");
    let target = node(&owner, "target");
    let root = node(&owner, "root");
    let mut engine = DocumentStyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    update(&mut engine, &mut owner);
    assert!(engine.matches[&target].complete);
    assert_eq!(style(&owner, target).Width().Pixels(), 20.);
    let inputs_owner = engine.active_sheets.clone();
    let inputs = inputs_owner
        .iter()
        .map(|(sheet, origin)| (sheet.as_ref(), *origin))
        .collect::<Vec<_>>();
    let probe = engine.MatchingRules(
        owner.GetDocument(),
        target,
        &media(),
        &inputs,
        None,
        None,
        None,
    );
    assert!(
        engine.matches[&target].Equivalent(&RetainedRuleSignature::new(probe.clone(), true)),
        "retained={:?}, probe={probe:?}",
        engine.matches[&target].values
    );

    attribute(&mut owner, root, "class", "unrelated");
    update(&mut engine, &mut owner);
    assert_eq!(style(&owner, target).Width().Pixels(), 20.);
    assert_eq!(engine.Query().StyleStats().resolved_nodes, 1);

    // Global-to-ordinary transitions must not upgrade an unresolved empty
    // signature. This also covers inactive/global rules outside AllRuleData.
    for global in [
        "@function --pick(){result:1px;}",
        "@layer theme;",
        "@media print{.absent{width:1px}}",
    ] {
        let mut changing = html_parser::html_parser::ParseHTML(&format!(
            "<!doctype html><style id=rules>{global}</style><div id=empty></div>"
        ));
        let rules = node(&changing, "rules");
        let empty = node(&changing, "empty");
        let mut changing_engine = DocumentStyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &changing, Default::default(), Default::default());
        update(&mut changing_engine, &mut changing);
        assert!(!changing_engine.matches[&empty].complete, "{global}");
        assert!(changing_engine.matches[&empty].values.is_empty());
        changing
            .GetDocumentMut()
            .SetTextContent(rules, ".absent{width:2px}".into());
        update(&mut changing_engine, &mut changing);
        let fully_recalculated = !global.starts_with("@media print");
        assert_eq!(
            changing_engine.matches[&empty].complete, fully_recalculated,
            "replacement signature completeness: {global}"
        );
        let sheets_owner = changing_engine.active_sheets.clone();
        let sheets = sheets_owner
            .iter()
            .map(|(sheet, origin)| (sheet.as_ref(), *origin))
            .collect::<Vec<_>>();
        assert_eq!(
            changing_engine.CandidateRequiresRecalc(
                changing.GetDocument(),
                empty,
                &media(),
                &sheets,
                None,
                false,
                true,
                true
            ),
            !fully_recalculated
        );
        attribute(&mut changing, empty, "class", "unrelated");
        update(&mut changing_engine, &mut changing);
        assert!(changing_engine.matches[&empty].complete);
        assert!(!changing_engine.CandidateRequiresRecalc(
            changing.GetDocument(),
            empty,
            &media(),
            &sheets,
            None,
            false,
            true,
            true
        ));
        assert!(changing_engine.CandidateRequiresRecalc(
            changing.GetDocument(),
            empty,
            &media(),
            &sheets,
            None,
            false,
            false,
            true
        ));
    }

    // Built-in UA special pseudos remain conservative. The warm discarded
    // ordinary probe may be omitted, but ordinary resolution must still run.
    let ua = vec![crate::ParseUserAgentCSS(include_str!(
        "../../../sheets/user_agent_sheets/resources/user_agent/html.css"
    ))];
    engine.UpdateWith(&mut owner, &media(), &ua).unwrap();
    assert!(!engine.matches[&target].complete);
    let sheets_owner = engine.active_sheets.clone();
    let sheets = sheets_owner
        .iter()
        .map(|(sheet, origin)| (sheet.as_ref(), *origin))
        .collect::<Vec<_>>();
    // Fully typed UA sheets do not construct the legacy candidate index.
    assert!(engine.rule_candidate_index.is_none());
    engine.diagnostics.clear();
    let baseline = engine.MatchingRules(
        owner.GetDocument(),
        target,
        &media(),
        &sheets,
        None,
        None,
        None,
    );
    assert!(engine.diagnostics.is_empty(), "{:?}", engine.diagnostics);
    assert!(!engine.matches[&target].Equivalent(&RetainedRuleSignature::new(baseline, false)));
    assert!(engine.CandidateRequiresRecalc(
        owner.GetDocument(),
        target,
        &media(),
        &sheets,
        None,
        true,
        true,
        false
    ));
    assert!(engine.diagnostics.is_empty());
    if std::env::var_os("RECHROM_STYLE_CANDIDATE_TIMING").is_some() {
        let medium = media();
        let iterations = 2000;
        let start = std::time::Instant::now();
        for _ in 0..iterations {
            let signatures = engine.MatchingRules(
                owner.GetDocument(),
                target,
                &medium,
                &sheets,
                None,
                None,
                None,
            );
            std::hint::black_box(
                engine.matches[&target].Equivalent(&RetainedRuleSignature::new(signatures, false)),
            );
        }
        let baseline = start.elapsed();
        let start = std::time::Instant::now();
        for _ in 0..iterations {
            assert!(std::hint::black_box(engine.CandidateRequiresRecalc(
                owner.GetDocument(),
                target,
                &medium,
                &sheets,
                None,
                true,
                true,
                false
            )));
        }
        eprintln!(
            "candidate helper iterations={iterations} baseline_ns={} guarded_ns={}",
            baseline.as_nanos(),
            start.elapsed().as_nanos()
        );
    }
    // The compiled invalidation owner can exclude unrelated class keys even
    // with an incomplete signature. Exercise an actual ancestor key here so
    // that the conservative candidate-resolution contract is still covered.
    attribute(&mut owner, root, "class", "never");
    engine.UpdateWith(&mut owner, &media(), &ua).unwrap();
    assert_eq!(style(&owner, target).Width().Pixels(), 20.);
    assert_eq!(style(&owner, target).Height().Pixels(), 5.);
    assert!(engine.Query().StyleStats().resolved_nodes >= 2);
    // Conditional probes retain the old diagnostic path and multiplicity.
    owner.GetDocumentMut().AppendStyleSheet(crate::ParseCSS(std::rc::Rc::new(weborigin::URLProvider), "@scope (.scope::before){.hit{width:21px}} @container style(--x: var(--y)){.hit{height:1px}}"));
    engine.UpdateWith(&mut owner, &media(), &ua).unwrap();
    let sheets_owner = engine.active_sheets.clone();
    let sheets = sheets_owner
        .iter()
        .map(|(sheet, origin)| (sheet.as_ref(), *origin))
        .collect::<Vec<_>>();
    engine.diagnostics.clear();
    engine.MatchingRules(
        owner.GetDocument(),
        target,
        &media(),
        &sheets,
        None,
        None,
        None,
    );
    assert!(
        engine
            .rule_candidate_index
            .as_ref()
            .unwrap()
            .matching_may_report_diagnostics
    );
    let diagnostics = format!("{:?}", engine.Diagnostics());
    engine.diagnostics.clear();
    assert!(engine.CandidateRequiresRecalc(
        owner.GetDocument(),
        target,
        &media(),
        &sheets,
        None,
        true,
        true,
        false
    ));
    assert_eq!(format!("{:?}", engine.Diagnostics()), diagnostics);
}

#[test]
fn style_document_standalone_traversal_tracks_siblings_and_publication() {
    use crate::embedder::{IStyleDocument, StyleRelation::*};
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><style>span{width:3px}b + span{width:17px}</style>\
         <main id=parent><b id=before></b>text<span id=after></span></main>",
    );
    let parent = node(&owner, "parent");
    let before = node(&owner, "before");
    let after = node(&owner, "after");
    let mut engine = DocumentStyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.RecalcStyleForDocument(&mut owner).unwrap();
    {
        let document: &dyn IStyleDocument = owner.GetDocument();
        assert!(!document.GetDirtyTraverser().GlobalInputsChanged());
        let sheets = document.StyleSheets();
        assert_eq!(sheets.Active().len(), 1);
        assert_eq!(sheets.Registered().len(), 1);
        assert!(std::ptr::eq(sheets.Active().next().unwrap().1, &sheets.Registered()[0]));
        assert!(document.Traverse(document.Root(), Children).First().is_some());
        let children = document.Traverse(parent, Children);
        let text = children.AsSlice()[1];
        assert_eq!(children.AsSlice(), &[before, text, after]);
        assert_eq!(document.Traverse(after, Parent).First(), Some(parent));
        assert_eq!(document.Traverse(after, PreviousSibling).First(), Some(text));
        assert_eq!(document.Traverse(before, NextSibling).First(), Some(text));
        assert_eq!(document.Query(text).node.Type(), DOMNodeType::kText);
        assert!(document.Query(text).Has(crate::embedder::StyleNodeState::Connected));
        assert!(document.Query(text).Has(crate::embedder::StyleNodeState::InHTMLDocument));
        let style = document.Query(after).style.unwrap().ComputedStyle().unwrap();
        assert_eq!(style.Width().Pixels(), 17.0);
    }
    let middle = owner.GetDocumentMut().CreateElementDefault(DOMNamespace::kHTML, "i".into());
    owner.GetDocumentMut().InsertBefore(parent, middle, after);
    engine.RecalcStyleForDocument(&mut owner).unwrap();
    assert_eq!(style(&owner, after).Width().Pixels(), 3.0);
    owner.GetDocumentMut().Remove(middle);
    let detached = owner.Query(middle);
    assert!(!detached.Has(crate::embedder::StyleNodeState::Connected));
    assert!(!detached.Has(crate::embedder::StyleNodeState::InTreeScope));
    assert!(detached.Has(crate::embedder::StyleNodeState::InHTMLDocument));
    engine.RecalcStyleForDocument(&mut owner).unwrap();
    assert_eq!(style(&owner, after).Width().Pixels(), 17.0);

    let document: &mut dyn IStyleDocument = owner.GetDocumentMut();
    document.SetComputedStyle(after, ComputedStyleChange::Clear);
    assert!(document.Query(after).style.is_none());
}

#[test]
fn style_document_distinguishes_dom_children_and_slot_assignment() {
    use crate::embedder::{IStyleDocument, StyleRelation::*};
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><x-host id=host><span id=child></span></x-host>",
    );
    let host = node(&owner, "host");
    let child = node(&owner, "child");
    let tree = owner.GetDocumentMut();
    let shadow = tree.AttachShadowRoot(host, DOMShadowRootMode::kOpen);
    let slot = tree.CreateElementDefault(DOMNamespace::kHTML, "slot".into());
    tree.AppendChild(shadow, slot);
    let fallback = tree.CreateElementDefault(DOMNamespace::kHTML, "b".into());
    tree.AppendChild(slot, fallback);
    tree.SetAttribute(fallback, DOMAttribute {
        local_name: "id".into(),
        value: "child".into(),
        ..Default::default()
    });
    let document: &dyn IStyleDocument = tree;
    let root = document.Root();
    // Stable IDs are document-wide. HTML IDs follow the supplied tree scope
    // even when distribution gives the two nodes the same flat parent.
    assert_eq!(document.Traverse(root, ActiveTreeScopes).AsSlice(), &[root, shadow]);
    assert!(document.Traverse(host, ActiveTreeScopes).First().is_none());
    let scope = document.Query(shadow).StyleTreeScope().unwrap();
    let identity = unsafe { &*scope.Get() };
    assert_eq!(document.StyleTreeScopeRoot(Some(identity)), Some(shadow));
    let other = dom::DOM::new();
    let foreign: &dyn IStyleDocument = &other;
    assert_eq!(foreign.StyleTreeScopeRoot(Some(identity)), None);
    let fallback_id = document.Query(fallback).node.Id();
    assert_eq!(document.Traverse(root, NodeId(fallback_id)).First(), Some(fallback));
    assert_eq!(document.Traverse(root, FirstWithId("child")).First(), Some(child));
    assert_eq!(document.Traverse(shadow, FirstWithId("child")).First(), Some(fallback));
    assert_eq!(document.Traverse(shadow, AllWithId("child")).AsSlice(), &[fallback]);
    assert_eq!(document.Traverse(root, AllWithId("child")).AsSlice(), &[child]);
    assert_eq!(document.Traverse(host, ShadowRoot).First(), Some(shadow));
    assert_eq!(document.Traverse(child, Parent).First(), Some(host));
    assert_eq!(document.Traverse(host, Children).AsSlice(), &[child]);
    assert_eq!(document.Traverse(slot, Children).AsSlice(), &[fallback]);
    assert_eq!(document.Traverse(slot, AssignedNodes).AsSlice(), &[child]);
    assert_eq!(document.Traverse(child, AssignedSlot).First(), Some(slot));
    assert_eq!(document.Traverse(child, FlatParent).First(), Some(slot));
    assert_eq!(document.Traverse(slot, FlatParent).First(), Some(host));
    assert_eq!(document.Traverse(fallback, FlatParent).First(), None);
    assert_eq!(document.Traverse(shadow, ShadowHost).First(), Some(host));
    assert_eq!(document.Query(shadow).ShadowRootMode(), Some(DOMShadowRootMode::kOpen));
    assert!(document.Query(fallback).Has(crate::embedder::StyleNodeState::InTreeScope));
    assert!(document.Query(fallback).Has(crate::embedder::StyleNodeState::Connected));
}

// Invalidation schedules a sparse batch. In-flight recalc marks are
// independent, even when both passes touch the same node.
fn check_invalidation_batch(tree: &dyn IStyleDocument, parent: usize, child: usize) {
    use dom::persistent_document::StyleChangeType::{LocalStyleChange, SubtreeStyleChange};
    let dirty = tree.GetDirtyTraverser();
    let child_flags = tree.DirtyFlags(child);
    let parent_flags = tree.DirtyFlags(parent);
    child_flags.MarkStyleRecalc();
    dirty.SetNeedsStyleInvalidation(child);
    assert!(child_flags.NeedsStyleInvalidation());
    assert!(parent_flags.ChildNeedsStyleInvalidation());
    dirty.SetNeedsStyleRecalc(child, SubtreeStyleChange);
    dirty.SetNeedsStyleRecalc(child, LocalStyleChange);
    dirty.SetNeedsStyleRecalc(parent, LocalStyleChange);
    let mut batch = dirty.DrainStyleChanges();
    assert_eq!(batch.next(), Some((child, SubtreeStyleChange)));
    drop(batch);
    assert!(child_flags.NeedsStyleRecalc());
    assert!(!child_flags.NeedsStyleInvalidation());
    assert!(dirty.DrainStyleChanges().eq([(parent, LocalStyleChange)]));
    assert!(!parent_flags.ChildNeedsStyleInvalidation());
    assert!(dirty.DrainStyleChanges().next().is_none());

    // A callback can schedule the visited node again before the old
    // iterator is dropped. Keep both that request and the untouched one.
    dirty.SetNeedsStyleRecalc(child, LocalStyleChange);
    dirty.SetNeedsStyleRecalc(parent, LocalStyleChange);
    let mut batch = dirty.DrainStyleChanges();
    assert_eq!(batch.next(), Some((child, LocalStyleChange)));
    dirty.SetNeedsStyleRecalc(child, SubtreeStyleChange);
    drop(batch);
    let mut pending = dirty.DrainStyleChanges().collect::<Vec<_>>();
    pending.sort_unstable();
    let mut expected = [(child, SubtreeStyleChange), (parent, LocalStyleChange)];
    expected.sort_unstable();
    assert_eq!(pending, expected);
    assert!(child_flags.NeedsStyleRecalc());
    child_flags.Clear(DirtyType::StyleRecalc);
}

#[test]
fn invalidation_uses_node_flags_and_preserves_unvisited_targets() {
    let _heap = foundation::LayoutHeapScope::new();
    let owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><div id=parent><div id=child></div></div>",
    );
    check_invalidation_batch(&owner, node(&owner, "parent"), node(&owner, "child"));
}

#[test]
fn style_document_traverses_sparse_registries_from_root() {
    use crate::embedder::{IStyleDocument, StyleRelation::*};
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<button id=focus></button><svg><g id=original></g><g id=instance></g></svg>",
    );
    let focus = node(&owner, "focus");
    let original = node(&owner, "original");
    let instance = node(&owner, "instance");
    owner.GetDocumentMut().StoreElementFocused(focus, true);
    owner.GetDocumentMut().SetCorrespondingSVGElement(instance, Some(original));
    let doc: &dyn IStyleDocument = owner.GetDocument();
    for (edge, expected) in [(FocusedElements, focus), (SVGInstances, instance)] {
        let ids = doc.Traverse(doc.Root(), edge);
        assert_eq!(ids.First(), Some(expected));
        assert!(ids.Iter().eq([expected]));
        assert_eq!(ids.AsSlice(), &[expected]);
        assert_eq!(doc.Traverse(expected, edge).First(), None);
    }
}

#[test]
fn standalone_host_recalculates_without_a_browser_document() {
    use crate::embedder::{
        IStyleDocument,
        StyleDocumentContext, StyleNodeFlags, StyleNodeState, StyleNodeView, StyleNodes,
        StyleRelation, StyleSheetCollection,
    };
    use crate::embedder::StyleNodeData;

    // The host owns a linear tree. Detached nodes have no parent or child
    // links, so descendant matching must follow the host's Traverse edges.
    struct Tree {
        context: StyleDocumentContext,
        nodes: Vec<StyleNodeData>,
        scrollbar_dependencies: std::collections::HashSet<usize>,
        subject: StyleNodeFlags,
        styles: Vec<Option<ResolvedNodeStyle>>,
    }
    impl IStyleDocument for Tree {
        fn DirtyFlags(&self, i: usize) -> &dom::style_document::StyleDirtyFlags {
            &self.nodes[i].dirty
        }
        fn RecordScrollbarFontDependency(&mut self, i: usize) {
            self.scrollbar_dependencies.insert(i);
        }
        fn GetDirtyTraverser(&self) -> dom::style_document::StyleDirtyTraverser<'_> {
            self.context.GetDirtyTraverser(self)
        }
        fn ClearDirty(&mut self, index: usize, kind: DirtyType) {
            if let DirtyType::StyleChanges(consumed) = kind {
                assert_eq!(index, self.Root());
                let current = self.GetDirtyTraverser().Revision();
                self.context.ClearStyleChanges(current, consumed);
            } else {
                self.DirtyFlags(index).Clear(kind);
            }
        }
        fn SetCounterStyles(&mut self, counters: dom::style_document::CounterStyles) {
            self.context.SetCounterStyles(counters);
        }
        fn InvalidateStyle(&mut self, _: StyleInvalidationScope) {
            self.context.InvalidateAllStyles();
        }
        fn SetUserActionTargets(&mut self, hover: Option<dom::Element>, active: Option<dom::Element>) {
            self.context.SetUserActionTargets(hover, active);
        }
        fn SetStyleSheet(&mut self, update: StyleSheetUpdate<'_>) {
            self.context.UpdateSheets(update);
        }
        fn StyleSheets(&self) -> StyleSheetCollection<'_> {
            self.context.StyleSheets(self.Root())
        }
        fn Root(&self) -> usize {
            0
        }
        fn Traverse(&self, i: usize, edge: StyleRelation) -> StyleNodes<'_> {
            StyleNodes::Single(match edge {
                StyleRelation::ActiveTreeScopes if i == self.Root() => Some(i),
                StyleRelation::NodeId(id) => id
                    .checked_sub(10)
                    .and_then(|n| usize::try_from(n).ok())
                    .filter(|&i| i < self.nodes.len() && self.nodes[i].Id() == id),
                StyleRelation::FirstWithId(id) => self.nodes.iter().position(|node| {
                    node.FindAttribute("id").is_some_and(|a| a.value == id)
                }),
                StyleRelation::AllWithId(id) => {
                    let matches = (0..self.nodes.len()).filter(|&i| {
                        self.nodes[i].FindAttribute("id").is_some_and(|a| a.value == id)
                    });
                    return StyleNodes::Owned(matches.collect());
                }
                StyleRelation::Parent | StyleRelation::FlatParent | StyleRelation::LayoutParent => i.checked_sub(1),
                StyleRelation::LayoutFirstChild | StyleRelation::LayoutLastChild => (i + 1 < self.nodes.len()).then_some(i + 1),
                StyleRelation::Children => (i + 1 < self.nodes.len()).then_some(i + 1),
                _ => None,
            })
        }
        fn Query(&self, i: usize) -> StyleNodeView<'_> {
            let flags = if i == 3 { self.subject } else { StyleNodeFlags::default() };
            self.context.NodeView(i, self.nodes.len(), &self.nodes[i], self.styles[i].as_ref(), flags, &[])
        }
        fn SetComputedStyle(
            &mut self,
            i: usize,
            change: ComputedStyleChange,
        ) -> Option<(usize, foundation::Persistent<ComputedStyle>)> {
            self.context.StoreStyle(i, &mut self.styles[i], change);
            None
        }
    }
    let _heap = foundation::LayoutHeapScope::new();
    let nodes = ["#document", "html", "body", "div"]
        .into_iter()
        .enumerate()
        .map(|(i, name)| {
            let (kind, ns) = if i == 0 {
                (DOMNodeType::kDocument, DOMNamespace::kNone)
            } else {
                (DOMNodeType::kElement, DOMNamespace::kHTML)
            };
            let mut attrs = Vec::new();
            if i == 3 {
                attrs.push(DOMAttribute {
                    local_name: "class".into(),
                    value: "target".into(),
                    ..Default::default()
                });
            }
            StyleNodeData::new(10 + i as u64, kind, ns, name.into(), String::new(), attrs)
        })
        .collect();
    let mut tree = Tree {
        context: StyleDocumentContext::new(Rc::new(weborigin::URLProvider)),
        nodes,
        scrollbar_dependencies: Default::default(),
        subject: StyleNodeFlags::default(),
        styles: (0..4).map(|_| None).collect(),
    };
    // The standalone owner uses the same index and identity path as the
    // browser without allocating a second table for dense IDs.
    {
        let owner: &dom::style_document::StyleDocument = &tree;
        let id: usize = owner.Root();
        let root = owner.Query(id).DocumentInfo();
        assert_eq!(root.handle.StyleIndex(owner), Some(id));
        assert_eq!(root.node_count, tree.nodes.len());
        assert_eq!(root.CollectionMembershipKey(), None);
        assert_eq!(root.SelectorFilterKey(), None);
        assert_eq!(owner.FindNodeById(owner.Query(3).node.Id()), Some(3));
        let class = owner.Query(3).node.AttributeValueUTF16Slice("class").unwrap();
        assert!(class.iter().copied().eq("target".encode_utf16()));
        assert_eq!(std::mem::size_of_val(owner.DirtyFlags(3)), 1);
        assert_eq!(owner.FindNodeById(u64::MAX), None);
        assert_eq!(owner.Traverse(owner.Root(), StyleRelation::FocusedElements).First(), None);
        assert_eq!(owner.Traverse(owner.Root(), StyleRelation::SVGInstances).First(), None);
        assert!(std::ptr::eq(root.settings, &tree.context.settings));
    }
    check_invalidation_batch(&tree, 2, 3);
    let sheet = crate::ParseCSSIn(
        std::rc::Rc::new(weborigin::URLProvider),
        "body > div.target { width: 19px } body > div.target:hover { width: 27px }",
        tree.StyleSheets().Allocators(),
    );
    tree.SetStyleSheet(StyleSheetUpdate::Parsed(vec![sheet]));
    let source = Rc::new(RefCell::new(tree));
    let inputs = Rc::new(StyleEnvironment::default());
    let weak = Rc::downgrade(&source);
    // Count actual collections, not borrows of the sheet allocator or CSSOM
    // pending bit. A state-only recalc must leave the candidate cache intact.
    #[derive(Default)]
    struct CountCollections(Cell<usize>);
    impl IActiveStyleSheetsEngine for CountCollections {
        fn CollectActiveStyleSheets(
            &self,
            context: &mut ActiveStyleSheetsContext<'_>,
        ) -> Result<(), StyleSheetError> {
            self.0.set(self.0.get() + 1);
            ActiveStyleSheetsEngine.CollectActiveStyleSheets(context)
        }
    }
    let collections = Rc::new(CountCollections::default());
    let components = StyleComponents {
        style_sheets: Rc::new(StyleSheetEngine::new(
            Some(Rc::new(crate::embedder::UserAgentStyleSheetEngine::default())),
            Some(Rc::new(crate::embedder::StyleSheetSourceEngine)),
            collections.clone(),
            Rc::new(RuleSetSynchronizationEngine),
        )),
        ..Default::default()
    };
    #[derive(Default)]
    struct Probes(Cell<usize>);
    impl trace_event::ITracingProvider for Probes {
        fn begin(&self, _: &'static str, name: &'static str) -> Option<trace_event::Recording> {
            if name == "StyleResolver.ResolveStyle" { self.0.set(self.0.get() + 1); }
            None
        }
    }
    let probes = Rc::new(Probes::default());
    let mut engine = DocumentStyleEngine::new(weak, inputs.clone(), components, None, None, Some(probes.clone()), Rc::new(icu_text::UnicodeProvider));
    let engine: &mut dyn IStyleEngine = &mut engine;
    engine.RecalcStyle().unwrap();
    let width = || {
        source
            .borrow()
            .Query(3)
            .style
            .unwrap()
            .ComputedStyle()
            .unwrap()
            .Width()
            .Pixels()
    };
    assert_eq!(width(), 19.);
    assert!(probes.0.get() > 0);
    assert_eq!(collections.0.get(), 1);
    let read = source.borrow();
    let sheets = read.StyleSheets();
    assert!(std::ptr::eq(sheets.Active().next().unwrap().1, &read.context.sheets[0]));
    assert_eq!(read.Traverse(read.Root(), StyleRelation::ActiveTreeScopes).AsSlice(), &[read.Root()]);
    assert!(!sheets.HasPendingEdits());
    let info = read.Query(read.Root()).DocumentInfo();
    assert!(!info.has_media_elements);
    assert!(!info.has_fullscreen_elements);
    assert!(engine.RecalcStyle().unwrap().impact.IsEmpty());
    drop(read);
    source.borrow_mut().subject.Set(StyleNodeState::Hover, true);
    source.borrow_mut().InvalidateStyle(StyleInvalidationScope::All);
    engine.RecalcStyle().unwrap();
    assert_eq!(width(), 27.);
    assert_eq!(collections.0.get(), 1);
    source.borrow_mut().subject.Set(StyleNodeState::Hover, false);
    let sheet = crate::ParseCSSIn(
        std::rc::Rc::new(weborigin::URLProvider),
        "body > div.target { width: 31px }",
        source.borrow().StyleSheets().Allocators(),
    );
    source.borrow_mut().SetStyleSheet(StyleSheetUpdate::Parsed(vec![sheet]));
    engine.RecalcStyle().unwrap();
    assert_eq!(width(), 31.);
    assert_eq!(collections.0.get(), 2);

    // Pending edits are visible before the next collection. Materialize the
    // revision through the same writer the engine uses during a style pass.
    let mut tree = source.borrow_mut();
    tree.context.MarkCSSOMEditsPending();
    assert!(tree.StyleSheets().HasPendingEdits());
    let mut seen = 0;
    tree.SetStyleSheet(StyleSheetUpdate::LiveEdits(&mut |_| {
        seen += 1;
        None
    }));
    assert_eq!(seen, 2);
    assert!(!tree.StyleSheets().HasPendingEdits());
    assert_eq!(collections.0.get(), 2);
}


#[test]
fn style_document_font_invalidation_marks_only_dependent_elements() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><div id=dependent></div><div id=independent></div>",
    );
    let mut engine = DocumentStyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    update(&mut engine, &mut owner);
    let tree: &mut dyn IStyleDocument = &mut owner;
    let root = tree.Root();
    let dependent = tree.Traverse(root, StyleRelation::FirstWithId("dependent")).First().unwrap();
    let independent = tree.Traverse(root, StyleRelation::FirstWithId("independent")).First().unwrap();
    tree.RecordScrollbarFontDependency(dependent);
    tree.InvalidateStyle(StyleInvalidationScope::FontMetrics);
    let dirty = tree.GetDirtyTraverser();
    assert!(!dirty.GlobalInputsChanged());
    assert!(dirty.Notifications().any(|c| matches!(c, StyleChange::Node(i) if *i == dependent)));
    assert!(!dirty.Notifications().any(|c| matches!(c, StyleChange::Node(i) if *i == independent)));
    update(&mut engine, &mut owner);
    assert!(!owner.GetDirtyTraverser().HasNodeChanges());
}

#[test]
fn dirty_traverser_borrows_pending_changes_until_publication() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><style>.wide { width: 55px }</style><div id=target></div>",
    );
    let index = node(&owner, "target");
    let mut engine = DocumentStyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    update(&mut engine, &mut owner);
    attribute(&mut owner, index, "class", "wide");
    let dirty = owner.GetDirtyTraverser();
    assert!(!dirty.GlobalInputsChanged());
    let mut found = false;
    for change in dirty {
        found |= matches!(change, dom::style_state::StyleDirtyNode::Change(StyleChange::AttributeValue(n)) if *n == index);
    }
    assert!(found);
    assert!(owner.GetDirtyTraverser().HasNodeChanges());
    update(&mut engine, &mut owner);
    assert!(!owner.GetDirtyTraverser().HasNodeChanges());
    assert_eq!(style(&owner, index).Width().Pixels(), 55.);
}


#[test]
fn full_dirty_traversal_is_lazy_and_style_ack_preserves_downstream_work() {
    use dom::style_state::StyleDirtyNode;
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML("<!doctype html><body><div id=target>text</div></body>");
    let index = node(&owner, "target");
    let tree = owner.GetDocumentMut();
    let id = tree.Node(index).Id();
    let orphan = tree.CreateElementDefault(DOMNamespace::kHTML, "aside".into());
    tree.InvalidateAllStyles();
    let mut elements = Vec::new();
    for item in tree.GetDirtyTraverser() {
        let StyleDirtyNode::Recalc(i) = item else { panic!("expected an element") };
        elements.push(i);
    }
    assert!(elements.contains(&index));
    assert!(!elements.contains(&orphan));
    assert!(elements.iter().all(|&i| tree.ElementHandle(i).is_some()));
    tree.SetComputedStyle(index, ComputedStyleChange::Resolved {
        style: Default::default(),
        impact: StyleUpdateImpact::TREE,
        reattach: true,
    });
    let revision = tree.GetDirtyTraverser().Revision();
    tree.ClearDirty(tree.Root(), DirtyType::StyleChanges(revision));
    assert_eq!(tree.GetDirtyTraverser().into_iter().count(), 0);
    assert!(tree.GetUpdate().HasLayoutStyle(id));
    assert!(tree.GetUpdate().NeedsPaint(id));
}

#[test]
fn recalc_flags_skip_clean_siblings_and_survive_an_interrupted_pass() {
    use ::recalc::{
        engine::StyleRecalcEngine,
        traversal::{RecalcParent, RecalcWalk},
    };
    use style_invalidation::style_recalc_root::StyleRecalcRoot;
    let _heap = foundation::LayoutHeapScope::new();
    let html = format!(
        "<!doctype html><main>{}<section id=parent><b id=target></b></section><i id=other></i></main>",
        "<span></span>".repeat(256)
    );
    let mut owner = html_parser::html_parser::ParseHTML(&html);
    let target = node(&owner, "target");
    let parent = node(&owner, "parent");
    let other = node(&owner, "other");
    let document: &mut dyn IStyleDocument = owner.GetDocumentMut();
    let count = document.Query(document.Root()).DocumentInfo().node_count;
    let root = StyleRecalcRoot::new(document, [target].into_iter().collect());
    assert!(document.DirtyFlags(target).NeedsStyleRecalc());
    assert!(document.DirtyFlags(parent).ChildNeedsStyleRecalc());
    assert!(!document.DirtyFlags(other).IsDirtyForStyleRecalc());
    let entry = root.Root().unwrap();
    let mut walk = RecalcWalk::new(
        &StyleRecalcEngine, document, entry, document.FlatTreeParentElement(entry), false,
    );
    let mut visited = Vec::new();
    while let Some((index, _)) = walk.Pop(document) {
        visited.push(index);
        assert!(document.DirtyFlags(parent).ChildNeedsStyleRecalc());
        document.ClearDirty(index, DirtyType::StyleRecalc);
        assert!(!document.DirtyFlags(index).NeedsStyleRecalc());
        assert!(document.DirtyFlags(parent).ChildNeedsStyleRecalc());
        walk.RecalcDescendantStyles(document, index, RecalcParent::default());
    }
    assert_eq!(visited, [target]);
    assert_eq!(walk.children_probed, 0);
    assert!((0..count).all(|i| !document.DirtyFlags(i).IsDirtyForStyleRecalc()));

    // A parent with work of its own keeps the child bit until the walk
    // exits the branch. Its next sibling must see the branch as clean.
    let root = StyleRecalcRoot::new(document, [parent, target, other].into_iter().collect());
    let entry = root.Root().unwrap();
    let mut walk = RecalcWalk::new(
        &StyleRecalcEngine, document, entry, document.FlatTreeParentElement(entry), false,
    );
    let mut branch = Vec::new();
    while let Some((index, _)) = walk.Pop(document) {
        walk.RecalcDescendantStyles(document, index, RecalcParent::default());
        document.ClearDirty(index, DirtyType::StyleRecalc);
        if index == parent || index == target || index == other {
            branch.push(index);
            assert!(!document.DirtyFlags(parent).NeedsStyleRecalc());
            assert_eq!(document.DirtyFlags(parent).ChildNeedsStyleRecalc(), index != other);
        }
    }
    assert_eq!(branch, [parent, target, other]);
    assert!((0..count).all(|i| !document.DirtyFlags(i).IsDirtyForStyleRecalc()));

    let root = StyleRecalcRoot::new(document, [target, other].into_iter().collect());
    let entry = root.Root().unwrap();
    let mut walk = RecalcWalk::new(
        &StyleRecalcEngine, document, entry, document.FlatTreeParentElement(entry), false,
    );
    while let Some((index, _)) = walk.Pop(document) {
        document.ClearDirty(index, DirtyType::StyleRecalc);
        if index == target {
            assert!(document.DirtyFlags(parent).ChildNeedsStyleRecalc());
            break;
        }
        walk.RecalcDescendantStyles(document, index, RecalcParent::default());
    }
    root.Abort(document);
    assert!((0..count).all(|i| !document.DirtyFlags(i).IsDirtyForStyleRecalc()));
}
