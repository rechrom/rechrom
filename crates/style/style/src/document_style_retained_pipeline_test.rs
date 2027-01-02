use crate::testing::StyleEngineTesting as _;
use dom::style_document::IStyleDocument as _;
use crate::{media_queries::MediaValuesCachedData, ParseCSS, ParseUserAgentCSS, StyleEngine};
use dom::persistent_document::{DOMAttribute, DOMNamespace, DOMShadowRootMode};
use foundation::{TextDirection};
use style_values::{EDisplay};

fn media(width: f64) -> MediaValuesCachedData {
    MediaValuesCachedData {
        media_type: foundation::String::from("screen"),
        viewport_width: width,
        viewport_height: 600.0,
        large_viewport_width: width,
        large_viewport_height: 600.0,
        ..Default::default()
    }
}

fn node(owner: &dom::DOM, id: &str) -> usize {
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

fn width(owner: &dom::DOM, index: usize) -> f32 {
    let style = owner.GetDocument().ResolvedStyleFor(index).unwrap();
    unsafe { &*style.computed_style_owner.Get() }
        .Width()
        .Pixels()
}

fn height(owner: &dom::DOM, index: usize) -> f32 {
    let style = owner.GetDocument().ResolvedStyleFor(index).unwrap();
    unsafe { &*style.computed_style_owner.Get() }
        .Height()
        .Pixels()
}

fn display(owner: &dom::DOM, index: usize) -> EDisplay {
    let style = owner.GetDocument().ResolvedStyleFor(index).unwrap();
    unsafe { &*style.computed_style_owner.Get() }.Display()
}

#[test]
fn stylesheet_will_change_transform_reaches_retained_computed_style() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><style>.layer{will-change:transform}</style><div id=target class=layer></div>",
    );
    let target = node(&owner, "target");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());

    engine.UpdateWith(&mut owner, &media(800.0), &[]).unwrap();

    let retained = owner.GetDocument().ResolvedStyleFor(target).unwrap();
    let style = unsafe { &*retained.computed_style_owner.Get() };
    assert!(style.HasWillChangeTransformProperty());
    assert!(style.HasWillChangeAnyTransformProperty());
    assert!(style.HasWillChangeProperty(style_values::CSSPropertyID::kTransform));
}

#[test]
fn viewport_resize_retains_unaffected_styles_until_media_result_changes() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><style media=screen>\
         #sized{width:10vw}\
         #retained{height:17px}\
         .unrelated::part(label){height:19px}\
         @media(min-width:500px){#breakpoint{width:80px}}\
         </style><div id=sized></div><div id=retained></div><div id=breakpoint></div>",
    );
    let sized = node(&owner, "sized");
    let retained = node(&owner, "retained");
    let breakpoint = node(&owner, "breakpoint");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());

    engine.UpdateWith(&mut owner, &media(800.0), &[]).unwrap();
    assert_eq!(engine.TranslatedRuleShadowStats().rule_sets_built, 1);
    assert_eq!(width(&owner, sized), 80.0);
    assert!(unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(sized)
            .unwrap()
            .computed_style_owner
            .Get()
    }
    .HasViewportUnits());
    assert_eq!(width(&owner, breakpoint), 80.0);
    let retained_style = owner.GetDocument().ResolvedStyleHandle(retained).unwrap();

    engine.UpdateWith(&mut owner, &media(700.0), &[]).unwrap();
    assert_eq!(engine.TranslatedRuleShadowStats().rule_sets_built, 0);
    assert_eq!(width(&owner, sized), 70.0);
    assert_eq!(width(&owner, breakpoint), 80.0);
    assert!(std::sync::Arc::ptr_eq(
        &retained_style,
        &owner.GetDocument().ResolvedStyleHandle(retained).unwrap()
    ));
    assert!(engine.Query().StyleStats().resolved_nodes < 3);

    engine.UpdateWith(&mut owner, &media(400.0), &[]).unwrap();
    assert_eq!(engine.TranslatedRuleShadowStats().rule_sets_built, 1);
    assert_eq!(width(&owner, sized), 40.0);
    assert!(unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(breakpoint)
            .unwrap()
            .computed_style_owner
            .Get()
    }
    .Width()
    .IsAuto());
    assert!(std::sync::Arc::ptr_eq(
        &retained_style,
        &owner.GetDocument().ResolvedStyleHandle(retained).unwrap()
    ));
    let resolved = engine.Query().StyleStats().resolved_nodes;
    assert!(
        resolved <= 3,
        "resolved {resolved} nodes across one media-query change"
    );
}

#[test]
fn shadow_media_breakpoint_does_not_recalc_unrelated_document_scope() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut source =
        String::from("<!doctype html><p id=unrelated>Unchanged</p><x-host id=host></x-host>");
    for _ in 0..1_000 {
        source.push_str("<p>Unrelated document node</p>");
    }
    let mut owner = html_parser::html_parser::ParseHTML(&source);
    let host = node(&owner, "host");
    let inner = {
        let document = owner.GetDocumentMut();
        let shadow = document.AttachShadowRoot(host, DOMShadowRootMode::kOpen);
        let style = document.CreateElementDefault(DOMNamespace::kHTML, "style".into());
        document.AppendText(
            style,
            "@media(min-width:500px){:host{width:101px}.inner{height:102px}}".into(),
        );
        document.AppendChild(shadow, style);
        let inner = document.CreateElement(
            DOMNamespace::kHTML,
            "span".into(),
            vec![DOMAttribute {
                local_name: "class".into(),
                value: "inner".into(),
                ..Default::default()
            }],
        );
        document.AppendChild(shadow, inner);
        inner
    };
    let unrelated = node(&owner, "unrelated");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());

    engine.UpdateWith(&mut owner, &media(800.0), &[]).unwrap();
    assert_eq!(width(&owner, host), 101.0);
    assert_eq!(height(&owner, inner), 102.0);
    let unrelated_style = owner.GetDocument().ResolvedStyleHandle(unrelated).unwrap();

    engine.UpdateWith(&mut owner, &media(400.0), &[]).unwrap();
    assert!(unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(host)
            .unwrap()
            .computed_style_owner
            .Get()
    }
    .Width()
    .IsAuto());
    assert!(unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(inner)
            .unwrap()
            .computed_style_owner
            .Get()
    }
    .Height()
    .IsAuto());
    assert!(std::sync::Arc::ptr_eq(
        &unrelated_style,
        &owner.GetDocument().ResolvedStyleHandle(unrelated).unwrap()
    ));
    let resolved = engine.Query().StyleStats().resolved_nodes;
    assert!(
        resolved <= 3,
        "resolved {resolved} nodes for one shadow-scope media change"
    );
}

#[test]
fn media_breakpoint_does_not_recalc_unrelated_matches_from_the_same_sheet() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut source = String::from(
        "<!doctype html><style>.unrelated{height:17px}\
         .bridge::part(label){padding:1px}\
         @media(min-width:500px){#breakpoint{width:80px}}</style>\
         <div id=breakpoint></div>",
    );
    for _ in 0..1_000 {
        source.push_str("<div class=unrelated></div>");
    }
    let mut owner = html_parser::html_parser::ParseHTML(&source);
    let breakpoint = node(&owner, "breakpoint");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());

    engine.UpdateWith(&mut owner, &media(800.0), &[]).unwrap();
    assert_eq!(width(&owner, breakpoint), 80.0);

    engine.UpdateWith(&mut owner, &media(400.0), &[]).unwrap();
    assert!(unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(breakpoint)
            .unwrap()
            .computed_style_owner
            .Get()
    }
    .Width()
    .IsAuto());
    let resolved = engine.Query().StyleStats().resolved_nodes;
    assert!(
        resolved <= 2,
        "resolved {resolved} nodes for one breakpoint selector"
    );
}

fn direction(owner: &dom::DOM, index: usize) -> TextDirection {
    let style = owner.GetDocument().ResolvedStyleFor(index).unwrap();
    unsafe { &*style.computed_style_owner.Get() }.Direction()
}

#[test]
fn retained_directionality_drives_presentational_hints_and_flat_tree_auto() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html>\
         <div id=rtl dir=rtl><span id=inherited></span><span id=ltr dir=ltr></span></div>\
         <div id=auto dir=auto>123 אבג</div>\
         <x-host id=host dir=rtl><span id=assigned slot=named>abc</span></x-host>",
    );
    let rtl = node(&owner, "rtl");
    let inherited = node(&owner, "inherited");
    let ltr = node(&owner, "ltr");
    let auto = node(&owner, "auto");
    let host = node(&owner, "host");
    let assigned = node(&owner, "assigned");
    let (shadow_inherited, slot_ancestor, slot) = {
        let document = owner.GetDocumentMut();
        let shadow = document.AttachShadowRoot(host, DOMShadowRootMode::kOpen);
        let shadow_inherited = document.CreateElement(
            DOMNamespace::kHTML,
            "span".into(),
            vec![DOMAttribute {
                local_name: "id".into(),
                value: "shadow-inherited".into(),
                ..Default::default()
            }],
        );
        document.AppendChild(shadow, shadow_inherited);
        let slot_ancestor = document.CreateElement(
            DOMNamespace::kHTML,
            "div".into(),
            vec![
                DOMAttribute {
                    local_name: "id".into(),
                    value: "slot-ancestor".into(),
                    ..Default::default()
                },
                DOMAttribute {
                    local_name: "dir".into(),
                    value: "auto".into(),
                    ..Default::default()
                },
            ],
        );
        let slot = document.CreateElement(
            DOMNamespace::kHTML,
            "slot".into(),
            vec![
                DOMAttribute {
                    local_name: "id".into(),
                    value: "slot".into(),
                    ..Default::default()
                },
                DOMAttribute {
                    local_name: "name".into(),
                    value: "named".into(),
                    ..Default::default()
                },
                DOMAttribute {
                    local_name: "dir".into(),
                    value: "auto".into(),
                    ..Default::default()
                },
            ],
        );
        document.AppendChild(slot_ancestor, slot);
        document.AppendChild(shadow, slot_ancestor);
        (shadow_inherited, slot_ancestor, slot)
    };

    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(800.0), &[]).unwrap();
    let probe = owner
        .GetDocumentMut()
        .CreateElementDefault(DOMNamespace::kHTML, "canvas".into());
    assert_eq!(
        owner.GetDocument().CachedDirectionality(probe),
        TextDirection::kLtr
    );
    assert!(!owner.GetDocument().GetDirtyTraverser().Notifications().any(|change| matches!(change,
        dom::style_state::StyleChange::Node(index) | dom::style_state::StyleChange::Directionality(index) if *index == probe)));
    for element in [rtl, inherited, host, shadow_inherited] {
        assert_eq!(
            owner.GetDocument().CachedDirectionality(element),
            TextDirection::kRtl,
            "cached direction for {}",
            owner
                .GetDocument()
                .Node(element)
                .FindAttribute("id")
                .unwrap()
                .value
        );
        assert_eq!(
            direction(&owner, element),
            TextDirection::kRtl,
            "computed direction for {}",
            owner
                .GetDocument()
                .Node(element)
                .FindAttribute("id")
                .unwrap()
                .value
        );
    }
    assert_eq!(direction(&owner, ltr), TextDirection::kLtr);
    assert_eq!(direction(&owner, auto), TextDirection::kRtl);
    // A nested element with dir=auto skips a descendant with its own valid
    // dir value, including this independently auto-directional slot.
    assert_eq!(direction(&owner, slot_ancestor), TextDirection::kLtr);
    assert_eq!(direction(&owner, slot), TextDirection::kLtr);

    owner
        .GetDocumentMut()
        .SetTextContent(auto, "plain ltr".into());
    owner
        .GetDocumentMut()
        .SetTextContent(assigned, "مرحبا".into());
    engine.UpdateWith(&mut owner, &media(800.0), &[]).unwrap();
    assert_eq!(direction(&owner, auto), TextDirection::kLtr);
    assert_eq!(direction(&owner, slot), TextDirection::kRtl);
    assert_eq!(direction(&owner, slot_ancestor), TextDirection::kLtr);
    assert_eq!(
        engine
            .TranslatedRuleShadowStats()
            .translated_style_resolver_failures,
        0
    );
}

#[test]
fn update_discovers_shadow_scope_and_cascades_host_slotted_and_part_rules() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><style>x-host::part(label){padding-left:104px}</style>\
         <p id=unrelated>Unchanged document scope</p>\
         <x-host id=host><span id=light class=light slot=named></span>\
         <input id=control slot=named placeholder=hint></x-host>",
    );
    let host = node(&owner, "host");
    let light = node(&owner, "light");
    let control = node(&owner, "control");
    let (shadow, inner, shadow_style) = {
        let document = owner.GetDocumentMut();
        let shadow = document.AttachShadowRoot(host, DOMShadowRootMode::kOpen);
        let style = document.CreateElementDefault(DOMNamespace::kHTML, "style".into());
        let text = document.CreateText(
            "*{box-sizing:border-box}:host{width:101px}\
             ::slotted(.light){height:102px}\
             ::slotted(input)::placeholder{font-size:37px}\
             .inner{width:103px}\
             :host::part(label){margin-left:105px}"
                .into(),
        );
        document.AppendChild(style, text);
        document.AppendChild(shadow, style);
        let slot = document.CreateElement(
            DOMNamespace::kHTML,
            "slot".into(),
            vec![DOMAttribute {
                local_name: "name".into(),
                value: "named".into(),
                ..Default::default()
            }],
        );
        document.AppendChild(shadow, slot);
        let inner = document.CreateElement(
            DOMNamespace::kHTML,
            "span".into(),
            vec![
                DOMAttribute {
                    local_name: "id".into(),
                    value: "inner".into(),
                    ..Default::default()
                },
                DOMAttribute {
                    local_name: "class".into(),
                    value: "inner".into(),
                    ..Default::default()
                },
                DOMAttribute {
                    local_name: "part".into(),
                    value: "label".into(),
                    ..Default::default()
                },
                // Force the compatibility-entry merge so the per-TreeScope
                // MatchResult owner is preserved when inline style is present.
                DOMAttribute {
                    local_name: "style".into(),
                    value: "color:rgb(1 2 3)".into(),
                    ..Default::default()
                },
            ],
        );
        document.AppendChild(shadow, inner);
        (shadow, inner, style)
    };

    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    let ua = [ParseUserAgentCSS("*{color:black}")];
    engine.UpdateWith(&mut owner, &media(800.0), &ua).unwrap();
    let unrelated = node(&owner, "unrelated");
    let unrelated_style = owner
        .GetDocument()
        .ResolvedStyleFor(unrelated)
        .unwrap()
        .computed_style_owner
        .clone();
    let translated = engine.TranslatedRuleShadowStats();
    assert!(translated.translated_style_resolver_applied >= 4);
    assert_eq!(translated.translated_style_resolver_failures, 0);

    assert_eq!(width(&owner, host), 101.0);
    assert_eq!(height(&owner, light), 102.0);
    assert_eq!(width(&owner, inner), 103.0);
    let placeholder = owner
        .GetDocument()
        .ResolvedStyleFor(control)
        .unwrap()
        .placeholder
        .as_ref()
        .unwrap();
    assert_eq!(
        unsafe { &*placeholder.computed_style_owner.Get() }
            .GetFontDescription()
            .SpecifiedSize(),
        37.0
    );
    let inner_style = owner.GetDocument().ResolvedStyleFor(inner).unwrap();
    let inner_computed_style = unsafe { &*inner_style.computed_style_owner.Get() };
    assert_eq!(inner_computed_style.PaddingLeft().Pixels(), 104.0);
    assert_eq!(inner_computed_style.MarginLeft().Pixels(), 105.0);
    assert_eq!(owner.GetDocument().TreeScopeRoot(inner), shadow);
    assert_eq!(
        owner
            .GetDocument()
            .ActiveStyleSheetsForTreeScope(shadow)
            .count(),
        1
    );

    owner.GetDocumentMut().SetTextContent(
        shadow_style,
        "*{box-sizing:border-box}:host{width:121px}\
         ::slotted(.light){height:122px}\
         ::slotted(input)::placeholder{font-size:47px}\
         .inner{width:123px}\
         :host::part(label){margin-left:125px}"
            .into(),
    );
    engine.UpdateWith(&mut owner, &media(800.0), &ua).unwrap();
    assert_eq!(owner.GetDocument().ResolvedStyleFor(unrelated).unwrap().computed_style_owner.Get(), unrelated_style.Get(),
        "shadow sheet changes must not recalc an unrelated document-scope UA match with the same selector text");
    assert_eq!(width(&owner, host), 121.0);
    assert_eq!(height(&owner, light), 122.0);
    assert_eq!(width(&owner, inner), 123.0);
    let placeholder = owner
        .GetDocument()
        .ResolvedStyleFor(control)
        .unwrap()
        .placeholder
        .as_ref()
        .unwrap();
    assert_eq!(
        unsafe { &*placeholder.computed_style_owner.Get() }
            .GetFontDescription()
            .SpecifiedSize(),
        47.0
    );
    let inner_style = owner.GetDocument().ResolvedStyleFor(inner).unwrap();
    assert_eq!(
        unsafe { &*inner_style.computed_style_owner.Get() }
            .MarginLeft()
            .Pixels(),
        125.0
    );
}

#[test]
fn update_forwards_part_names_through_nested_exportparts_maps() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><style>x-outer::part(public){width:303px}</style>\
         <x-outer id=outer></x-outer>",
    );
    let outer = node(&owner, "outer");
    let (middle, target) = {
        let document = owner.GetDocumentMut();
        let outer_shadow = document.AttachShadowRoot(outer, DOMShadowRootMode::kOpen);
        let outer_style = document.CreateElementDefault(DOMNamespace::kHTML, "style".into());
        document.AppendText(outer_style, "x-middle::part(middle){height:202px}");
        document.AppendChild(outer_shadow, outer_style);
        let middle = document.CreateElement(
            DOMNamespace::kHTML,
            "x-middle".into(),
            vec![DOMAttribute {
                local_name: "exportparts".into(),
                value: "middle: public".into(),
                ..Default::default()
            }],
        );
        document.AppendChild(outer_shadow, middle);

        let middle_shadow = document.AttachShadowRoot(middle, DOMShadowRootMode::kOpen);
        let middle_style = document.CreateElementDefault(DOMNamespace::kHTML, "style".into());
        document.AppendText(middle_style, "x-inner::part(inner){margin-left:101px}");
        document.AppendChild(middle_shadow, middle_style);
        let inner = document.CreateElement(
            DOMNamespace::kHTML,
            "x-inner".into(),
            vec![DOMAttribute {
                local_name: "exportparts".into(),
                value: "inner: middle".into(),
                ..Default::default()
            }],
        );
        document.AppendChild(middle_shadow, inner);

        let inner_shadow = document.AttachShadowRoot(inner, DOMShadowRootMode::kOpen);
        let target = document.CreateElement(
            DOMNamespace::kHTML,
            "span".into(),
            vec![
                DOMAttribute {
                    local_name: "id".into(),
                    value: "target".into(),
                    ..Default::default()
                },
                DOMAttribute {
                    local_name: "part".into(),
                    value: "inner".into(),
                    ..Default::default()
                },
            ],
        );
        document.AppendChild(inner_shadow, target);
        (middle, target)
    };

    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(800.0), &[]).unwrap();

    let style = owner.GetDocument().ResolvedStyleFor(target).unwrap();
    let style = unsafe { &*style.computed_style_owner.Get() };
    assert_eq!(style.MarginLeft().Pixels(), 101.0);
    assert_eq!(style.Height().Pixels(), 202.0);
    assert_eq!(style.Width().Pixels(), 303.0);

    owner.GetDocumentMut().SetAttribute(
        middle,
        DOMAttribute {
            local_name: "exportparts".into(),
            value: "middle: private".into(),
            ..Default::default()
        },
    );
    engine.UpdateWith(&mut owner, &media(800.0), &[]).unwrap();
    let style = owner.GetDocument().ResolvedStyleFor(target).unwrap();
    let style = unsafe { &*style.computed_style_owner.Get() };
    assert_eq!(style.MarginLeft().Pixels(), 101.0);
    assert_eq!(style.Height().Pixels(), 202.0);
    assert!(style.Width().IsAuto());
}

#[test]
fn ua_placeholder_tree_scope_order_prefers_outer_normal_and_inner_important() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><style>\
         input::placeholder{font-size:51px!important;margin-left:61px}\
         </style><x-host id=host><input id=control slot=named placeholder=hint></x-host>",
    );
    let host = node(&owner, "host");
    let control = node(&owner, "control");
    {
        let document = owner.GetDocumentMut();
        let shadow = document.AttachShadowRoot(host, DOMShadowRootMode::kOpen);
        let style = document.CreateElementDefault(DOMNamespace::kHTML, "style".into());
        let text = document.CreateText(
            "::slotted(input)::placeholder{font-size:41px!important;margin-left:31px}".into(),
        );
        document.AppendChild(style, text);
        document.AppendChild(shadow, style);
        let slot = document.CreateElement(
            DOMNamespace::kHTML,
            "slot".into(),
            vec![DOMAttribute {
                local_name: "name".into(),
                value: "named".into(),
                ..Default::default()
            }],
        );
        document.AppendChild(shadow, slot);
    }

    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(800.0), &[]).unwrap();

    let placeholder = owner
        .GetDocument()
        .ResolvedStyleFor(control)
        .unwrap()
        .placeholder
        .as_ref()
        .unwrap();
    let placeholder = unsafe { &*placeholder.computed_style_owner.Get() };
    assert_eq!(
        placeholder.MarginLeft().Pixels(),
        61.0,
        "normal declarations prefer the outer document tree scope"
    );
    assert_eq!(
        placeholder.GetFontDescription().SpecifiedSize(),
        41.0,
        "important declarations reverse tree-scope order and prefer the inner slotted scope"
    );
}

#[test]
fn text_control_placeholder_owner_tracks_visibility_and_suggested_value() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><style>input::placeholder{font-size:43px}</style>\
         <input id=control placeholder=hint maxlength=1>",
    );
    let control = node(&owner, "control");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(800.0), &[]).unwrap();

    let placeholder = owner
        .GetDocument()
        .TextControlPlaceholderElement(control)
        .expect("text controls retain their placeholder implementation element");
    let editor = owner
        .GetDocument()
        .TextControlInnerEditorElement(control)
        .expect("text controls retain their inner editor");
    let root = owner.GetDocument().ShadowRoot(control).unwrap();
    assert_eq!(
        owner.GetDocument().Node(root).Children(),
        &[placeholder, editor]
    );
    assert_eq!(
        owner.GetDocument().ShadowPseudoId(placeholder),
        Some("-webkit-input-placeholder")
    );
    assert_eq!(
        owner
            .GetDocument()
            .Node(placeholder)
            .FindAttribute("style")
            .unwrap()
            .value,
        "display:block!important"
    );
    assert_eq!(
        owner
            .GetDocument()
            .Node(owner.GetDocument().Node(placeholder).Children()[0])
            .Data(),
        "hint"
    );
    assert_eq!(display(&owner, placeholder), EDisplay::kBlock);
    assert_eq!(display(&owner, editor), EDisplay::kFlowRoot);
    assert_eq!(
        unsafe {
            &*owner
                .GetDocument()
                .ResolvedStyleFor(editor)
                .unwrap()
                .computed_style_owner
                .Get()
        }
        .Opacity(),
        1.0
    );
    assert_eq!(
        unsafe {
            &*owner
                .GetDocument()
                .ResolvedStyleFor(placeholder)
                .unwrap()
                .computed_style_owner
                .Get()
        }
        .GetFontDescription()
        .SpecifiedSize(),
        43.0
    );

    owner
        .GetDocumentMut()
        .SetControlValue(control, "typed".into());
    engine.UpdateWith(&mut owner, &media(800.0), &[]).unwrap();
    // Ordinary hidden placeholder styles are absent. A CSSOM request may
    // ensure one without reattaching its layout subtree.
    assert!(owner.GetDocument().ResolvedStyleFor(placeholder).is_none());
    engine
        .EnsureComputedStyle(owner.GetDocumentMut(), &media(800.0), &[], placeholder)
        .unwrap();
    assert_eq!(display(&owner, placeholder), EDisplay::kNone);

    owner
        .GetDocumentMut()
        .SetSuggestedValue(control, Some("😀x".into()));
    engine.UpdateWith(&mut owner, &media(800.0), &[]).unwrap();
    assert_eq!(
        owner.GetDocument().ShadowPseudoId(placeholder),
        Some("-internal-input-suggested")
    );
    assert_eq!(
        owner
            .GetDocument()
            .UAShadowPseudoElement(control, "-internal-input-suggested"),
        Some(placeholder)
    );
    assert_eq!(
        owner
            .GetDocument()
            .Node(owner.GetDocument().Node(placeholder).Children()[0])
            .Data(),
        "�"
    );
    assert_eq!(display(&owner, placeholder), EDisplay::kBlock);
    assert_eq!(owner.GetDocument().SuggestedValue(control), Some("�"));
    assert_eq!(
        unsafe {
            &*owner
                .GetDocument()
                .ResolvedStyleFor(editor)
                .unwrap()
                .computed_style_owner
                .Get()
        }
        .Opacity(),
        0.0
    );

    owner.GetDocumentMut().SetSuggestedValue(control, None);
    engine.UpdateWith(&mut owner, &media(800.0), &[]).unwrap();
    assert_eq!(
        unsafe {
            &*owner
                .GetDocument()
                .ResolvedStyleFor(editor)
                .unwrap()
                .computed_style_owner
                .Get()
        }
        .Opacity(),
        1.0
    );
}

#[test]
fn internal_input_suggested_rules_use_the_retained_ua_shadow_owner() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner =
        html_parser::html_parser::ParseHTML("<!doctype html><input id=control placeholder=hint>");
    let control = node(&owner, "control");
    owner
        .GetDocumentMut()
        .SetSuggestedValue(control, Some("suggested".into()));
    let suggested = owner
        .GetDocument()
        .TextControlPlaceholderElement(control)
        .expect("suggested value creates its retained UA-shadow element");
    assert_eq!(
        owner.GetDocument().ShadowPseudoId(suggested),
        Some("-internal-input-suggested")
    );

    let ua = ParseUserAgentCSS(
        "input::-internal-input-suggested { \
             font-size:47px; text-overflow:ellipsis; white-space:nowrap; overflow:hidden \
         }",
    );
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine
        .UpdateWith(&mut owner, &media(800.0), &[ua.clone()])
        .unwrap();

    let computed_style = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(suggested)
            .expect("suggested UA-shadow element must be styled")
            .computed_style_owner
            .Get()
    };
    assert_eq!(computed_style.GetFontDescription().SpecifiedSize(), 47.0);
    let stats = engine.TranslatedRuleShadowStats();
    assert_eq!(stats.translated_style_resolver_failures, 0, "{stats:?}");

    owner.GetDocumentMut().SetSuggestedValue(control, None);
    engine.UpdateWith(&mut owner, &media(800.0), &[ua]).unwrap();
    assert_eq!(
        owner.GetDocument().ShadowPseudoId(suggested),
        Some("-webkit-input-placeholder")
    );
    let computed_style = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(suggested)
            .expect("placeholder remains in the retained UA-shadow tree")
            .computed_style_owner
            .Get()
    };
    assert_ne!(computed_style.GetFontDescription().SpecifiedSize(), 47.0);
}

#[test]
fn meter_ua_shadow_tree_routes_custom_pseudo_rules_to_retained_nodes() {
    use foundation::String;

    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><meter id=meter min=0 max=10 low=3 high=7 optimum=1 value=9></meter>",
    );
    let meter = node(&owner, "meter");
    let root = owner
        .GetDocument()
        .ShadowRoot(meter)
        .expect("meter constructor creates a UA ShadowRoot");
    let inner = owner
        .GetDocument()
        .UAShadowPseudoElement(meter, "-webkit-meter-inner-element")
        .expect("meter inner implementation element");
    let bar = owner
        .GetDocument()
        .UAShadowPseudoElement(meter, "-webkit-meter-bar")
        .expect("meter bar implementation element");
    let value = owner
        .GetDocument()
        .UAShadowPseudoElement(meter, "-webkit-meter-even-less-good-value")
        .expect("meter value implementation element");
    assert_eq!(owner.GetDocument().Node(root).Children(), &[inner]);
    assert_eq!(owner.GetDocument().Node(inner).Children(), &[bar]);
    assert_eq!(owner.GetDocument().Node(bar).Children(), &[value]);

    let ua = ParseUserAgentCSS(
        "meter::-webkit-meter-inner-element { \
             display:grid; grid-template-rows:1fr [line1] 2fr [line2] 1fr \
         } \
         meter::-webkit-meter-bar { \
             position:absolute; grid-row-start:line1; grid-row-end:line2 \
         } \
         meter::-webkit-meter-even-less-good-value { opacity:.37 } \
         meter::-webkit-meter-optimum-value { opacity:.83 }",
    );
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine
        .UpdateWith(&mut owner, &media(800.0), &[ua.clone()])
        .unwrap();

    let inner_style = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(inner)
            .expect("meter inner style")
            .computed_style_owner
            .Get()
    };
    assert_eq!(inner_style.Display(), EDisplay::kGrid);
    let rows = unsafe { &*inner_style.SpecifiedGridTemplateRows().Get() };
    assert_eq!(rows.GetTrackList().TrackCountWithoutAutoRepeat(), 3);
    assert_eq!(rows.GetNamedGridLines()[&String::from("line1")], [1]);
    assert_eq!(rows.GetNamedGridLines()[&String::from("line2")], [2]);
    let bar_style = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(bar)
            .expect("meter bar style")
            .computed_style_owner
            .Get()
    };
    assert!(bar_style.GridRowStart().IsNamedGridArea());
    assert_eq!(bar_style.GridRowStart().NamedGridLine().Utf8(), "line1");
    assert!(bar_style.GridRowEnd().IsNamedGridArea());
    assert_eq!(bar_style.GridRowEnd().NamedGridLine().Utf8(), "line2");
    let value_style = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(value)
            .expect("meter value style")
            .computed_style_owner
            .Get()
    };
    assert_eq!(value_style.Opacity(), 0.37);
    let stats = engine.TranslatedRuleShadowStats();
    assert_eq!(stats.translated_style_resolver_failures, 0, "{stats:?}");

    owner.GetDocumentMut().SetAttribute(
        meter,
        DOMAttribute {
            local_name: "value".into(),
            value: "2".into(),
            ..Default::default()
        },
    );
    engine.UpdateWith(&mut owner, &media(800.0), &[ua]).unwrap();
    assert_eq!(
        owner.GetDocument().ShadowPseudoId(value),
        Some("-webkit-meter-optimum-value")
    );
    let value_style = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(value)
            .expect("updated meter value style")
            .computed_style_owner
            .Get()
    };
    assert_eq!(value_style.Opacity(), 0.83);
    assert_eq!(
        owner
            .GetDocument()
            .Node(value)
            .FindAttribute("style")
            .expect("meter value owns its percentage style")
            .value,
        "inline-size:20%;block-size:100%"
    );
}

#[test]
fn range_thumb_follows_host_appearance_and_input_type() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><input type=range id=slider value=25>",
    );
    let slider = node(&owner, "slider");
    let thumb = owner.GetDocument().RangeSliderThumb(slider).unwrap();
    let ua = ParseUserAgentCSS(
        "input[type=range] { display:inline-block; appearance:auto } \
         input::-webkit-slider-container { display:flex; appearance:inherit } \
         input::-webkit-slider-runnable-track { display:block } \
         input::-webkit-slider-thumb { display:block; appearance:auto }",
    );
    owner.GetDocumentMut().AppendStyleSheet(ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        "input::-webkit-slider-thumb { appearance:none; width:24px; height:18px }",
    ));
    let mut engine = StyleEngine::for_document(
        std::rc::Rc::new(icu_text::UnicodeProvider),
        &owner,
        Default::default(),
        Default::default(),
    );
    let sheets = [ua];
    // The container explicitly inherits appearance. The track does not.
    // The thumb reads the host when its own style is recalculated, here
    // via the inherited color (slider_thumb_element.cc:289-309).
    for (css, native) in [
        ("", true),
        ("appearance:none", true),
        ("appearance:none;color:blue", false),
        ("color:red", true),
    ] {
        owner.GetDocumentMut().SetAttribute(slider, DOMAttribute {
            local_name: "style".into(),
            value: css.into(),
            ..Default::default()
        });
        engine.UpdateWith(&mut owner, &media(800.0), &sheets).unwrap();
        let doc = owner.GetDocument();
        let track = doc.UAShadowPseudoElement(slider, "-webkit-slider-runnable-track").unwrap();
        let container = doc.UAShadowPseudoElement(slider, "-webkit-slider-container").unwrap();
        assert_eq!(doc.FlatTreeParentElement(thumb), Some(track));
        assert_eq!(doc.FlatTreeParentElement(track), Some(container));
        let container_style = doc.ResolvedStyleFor(container).unwrap().ComputedStyle().unwrap();
        assert_eq!(container_style.GetTouchAction(), foundation::TouchAction::kPanY);
        let style = doc.ResolvedStyleFor(thumb).unwrap().ComputedStyle().unwrap();
        assert_eq!(style.HasEffectiveAppearance(), native, "{css}");
        assert_eq!(style.Width().Pixels(), if native { 16.0 } else { 24.0 });
        assert_eq!(style.Height().Pixels(), if native { 16.0 } else { 18.0 });
    }
    for kind in ["text", "range"] {
        owner.GetDocumentMut().SetAttribute(slider, DOMAttribute {
            local_name: "type".into(),
            value: kind.into(),
            ..Default::default()
        });
        engine.UpdateWith(&mut owner, &media(800.0), &sheets).unwrap();
        let doc = owner.GetDocument();
        for pseudo in ["-webkit-slider-container", "-webkit-slider-runnable-track", "-webkit-slider-thumb"] {
            assert_eq!(doc.UAShadowPseudoElement(slider, pseudo).is_some(), kind == "range");
        }
    }
    let current = owner.GetDocument().RangeSliderThumb(slider).unwrap();
    assert_ne!(current, thumb);
    assert!(owner.GetDocument().ResolvedStyleFor(current).is_some());
}

#[test]
fn progress_shadow_follows_effective_appearance_across_restyle() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><progress id=p max=100 value=25>fallback</progress>",
    );
    let progress = node(&owner, "p");
    let inner = owner
        .GetDocument()
        .UAShadowPseudoElement(progress, "-webkit-progress-inner-element")
        .unwrap();
    // html.css explicitly inherits box-sizing on the inner div. Keep the
    // real dependency so the parent change exercises the normal recalc path.
    let ua = ParseUserAgentCSS(
        "div { display:block } \
         progress { display:inline-block; appearance:auto; box-sizing:border-box } \
         progress::-webkit-progress-inner-element { box-sizing:inherit }",
    );
    let mut engine = StyleEngine::for_document(
        std::rc::Rc::new(icu_text::UnicodeProvider),
        &owner,
        Default::default(),
        Default::default(),
    );
    for (css, native) in [
        ("", true),
        ("appearance:none", false),
        ("appearance:auto", true),
        ("appearance:auto;background:red", false),
        ("", true),
    ] {
        owner.GetDocumentMut().SetAttribute(
            progress,
            DOMAttribute {
                local_name: "style".into(),
                value: css.into(),
                ..Default::default()
            },
        );
        engine
            .UpdateWith(&mut owner, &media(800.0), std::slice::from_ref(&ua))
            .unwrap();
        let style = owner.GetDocument().ResolvedStyleFor(progress).unwrap();
        assert_eq!(
            style.ComputedStyle().unwrap().HasEffectiveAppearance(),
            native,
            "{css}"
        );
        let display = owner
            .GetDocument()
            .ResolvedStyleFor(inner)
            .and_then(|style| style.ComputedStyle())
            .map(|style| style.Display());
        assert_eq!(
            display.unwrap_or(EDisplay::kNone),
            if native {
                EDisplay::kNone
            } else {
                EDisplay::kBlock
            },
            "{css}"
        );
    }
}

#[test]
fn progress_ua_shadow_tree_tracks_indeterminate_value_and_max() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner =
        html_parser::html_parser::ParseHTML("<!doctype html><progress id=progress></progress>");
    let progress = node(&owner, "progress");
    let root = owner
        .GetDocument()
        .ShadowRoot(progress)
        .expect("progress constructor creates a UA ShadowRoot");
    let inner = owner
        .GetDocument()
        .UAShadowPseudoElement(progress, "-webkit-progress-inner-element")
        .expect("progress inner implementation element");
    let bar = owner
        .GetDocument()
        .UAShadowPseudoElement(progress, "-webkit-progress-bar")
        .expect("progress bar implementation element");
    let value = owner
        .GetDocument()
        .UAShadowPseudoElement(progress, "-webkit-progress-value")
        .expect("progress value implementation element");
    assert_eq!(owner.GetDocument().Node(root).Children(), &[inner]);
    assert_eq!(owner.GetDocument().Node(inner).Children(), &[bar]);
    assert_eq!(owner.GetDocument().Node(bar).Children(), &[value]);
    assert!(owner.GetDocument().ShouldAppearIndeterminate(progress));
    assert_eq!(
        owner
            .GetDocument()
            .Node(value)
            .FindAttribute("style")
            .expect("indeterminate progress owns its percentage style")
            .value,
        "inline-size:-100%;block-size:100%"
    );

    let ua = ParseUserAgentCSS(
        "progress:indeterminate { opacity:.23 } \
         progress[value] { opacity:.77 } \
         progress::-webkit-progress-inner-element { display:block } \
         progress::-webkit-progress-bar { width:73px } \
         progress::-webkit-progress-value { opacity:.41 }",
    );
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine
        .UpdateWith(&mut owner, &media(800.0), &[ua.clone()])
        .unwrap();
    let host_style = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(progress)
            .expect("indeterminate progress host style")
            .computed_style_owner
            .Get()
    };
    assert_eq!(host_style.Opacity(), 0.23);
    assert_eq!(display(&owner, inner), EDisplay::kBlock);
    assert_eq!(width(&owner, bar), 73.0);
    let value_style = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(value)
            .expect("progress value style")
            .computed_style_owner
            .Get()
    };
    assert_eq!(value_style.Opacity(), 0.41);
    let stats = engine.TranslatedRuleShadowStats();
    assert_eq!(stats.translated_style_resolver_failures, 0, "{stats:?}");

    owner.GetDocumentMut().SetAttribute(
        progress,
        DOMAttribute {
            local_name: "value".into(),
            value: "3".into(),
            ..Default::default()
        },
    );
    owner.GetDocumentMut().SetAttribute(
        progress,
        DOMAttribute {
            local_name: "max".into(),
            value: "8".into(),
            ..Default::default()
        },
    );
    engine
        .UpdateWith(&mut owner, &media(800.0), &[ua.clone()])
        .unwrap();
    assert!(!owner.GetDocument().ShouldAppearIndeterminate(progress));
    assert_eq!(
        owner.GetDocument().ShadowPseudoId(value),
        Some("-webkit-progress-value")
    );
    assert_eq!(
        owner
            .GetDocument()
            .Node(value)
            .FindAttribute("style")
            .expect("determinate progress owns its percentage style")
            .value,
        "inline-size:37.5%;block-size:100%"
    );
    let host_style = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(progress)
            .expect("determinate progress host style")
            .computed_style_owner
            .Get()
    };
    assert_eq!(host_style.Opacity(), 0.77);

    owner
        .GetDocumentMut()
        .RemoveAttributeDefault(progress, "value");
    engine.UpdateWith(&mut owner, &media(800.0), &[ua]).unwrap();
    assert!(owner.GetDocument().ShouldAppearIndeterminate(progress));
    assert_eq!(
        owner
            .GetDocument()
            .Node(value)
            .FindAttribute("style")
            .expect("indeterminate progress restores its percentage style")
            .value,
        "inline-size:-100%;block-size:100%"
    );
}

#[test]
fn search_cancel_button_is_a_retained_typed_ua_shadow_owner() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner =
        html_parser::html_parser::ParseHTML("<!doctype html><input id=search type=search value=needle>");
    let search = node(&owner, "search");
    let root = owner
        .GetDocument()
        .ShadowRoot(search)
        .expect("search input creates a UA ShadowRoot");
    let container = owner
        .GetDocument()
        .UAShadowPseudoElement(search, "-webkit-textfield-decoration-container")
        .expect("search input retains its decoration container");
    let cancel = owner
        .GetDocument()
        .UAShadowPseudoElement(search, "-webkit-search-cancel-button")
        .expect("search input retains its cancel button");
    let editor = owner
        .GetDocument()
        .TextControlInnerEditorElement(search)
        .expect("search input retains its editor");
    assert_eq!(owner.GetDocument().Node(root).Children(), &[container]);
    let container_children = owner.GetDocument().Node(container).Children();
    assert_eq!(container_children.len(), 2);
    let viewport = container_children[0];
    assert_eq!(owner.GetDocument().Node(viewport).Children(), &[editor]);
    assert_eq!(container_children[1], cancel);
    assert_eq!(
        owner.GetDocument().SearchCancelButtonHost(cancel),
        Some(search)
    );
    assert!(owner
        .GetDocument()
        .Node(cancel)
        .FindAttribute("style")
        .is_none());

    let ua = ParseUserAgentCSS(
        "input::-webkit-textfield-decoration-container { display:flex } \
         input[type=search]::-webkit-search-cancel-button { opacity:.61; width:19px }",
    );
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine
        .UpdateWith(&mut owner, &media(800.0), &[ua.clone()])
        .unwrap();
    assert_eq!(display(&owner, container), EDisplay::kFlex);
    assert_eq!(width(&owner, cancel), 19.0);
    let cancel_style = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(cancel)
            .expect("search cancel style")
            .computed_style_owner
            .Get()
    };
    assert_eq!(cancel_style.Opacity(), 0.61);
    let stats = engine.TranslatedRuleShadowStats();
    assert_eq!(stats.translated_style_resolver_failures, 0, "{stats:?}");

    owner
        .GetDocumentMut()
        .SetControlValue(search, String::new());
    engine
        .UpdateWith(&mut owner, &media(800.0), &[ua.clone()])
        .unwrap();
    assert_eq!(
        owner
            .GetDocument()
            .Node(cancel)
            .FindAttribute("style")
            .expect("empty search suppresses its cancel button")
            .value,
        "opacity:0;pointer-events:none"
    );
    let cancel_style = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(cancel)
            .expect("empty search cancel style")
            .computed_style_owner
            .Get()
    };
    assert_eq!(cancel_style.Opacity(), 0.0);

    owner
        .GetDocumentMut()
        .SetControlValue(search, "again".into());
    engine.UpdateWith(&mut owner, &media(800.0), &[ua]).unwrap();
    assert!(owner
        .GetDocument()
        .Node(cancel)
        .FindAttribute("style")
        .is_none());
    let cancel_style = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(cancel)
            .expect("restored search cancel style")
            .computed_style_owner
            .Get()
    };
    assert_eq!(cancel_style.Opacity(), 0.61);
}

#[test]
fn color_input_swatch_is_a_retained_value_owned_ua_shadow_tree() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><input id=color type=color value='rgba(12,34,56,.2)'>",
    );
    let color = node(&owner, "color");
    let root = owner
        .GetDocument()
        .ShadowRoot(color)
        .expect("color input creates a UA ShadowRoot");
    let wrapper = owner
        .GetDocument()
        .UAShadowPseudoElement(color, "-webkit-color-swatch-wrapper")
        .expect("color input retains its swatch wrapper");
    let swatch = owner
        .GetDocument()
        .UAShadowPseudoElement(color, "-webkit-color-swatch")
        .expect("color input retains its swatch");
    assert_eq!(owner.GetDocument().Node(root).Children(), &[wrapper]);
    assert_eq!(owner.GetDocument().Node(wrapper).Children(), &[swatch]);
    assert!(owner
        .GetDocument()
        .TextControlInnerEditorElement(color)
        .is_none());
    assert_eq!(owner.GetDocument().ControlValue(color), "#0c2238");
    assert_eq!(
        owner
            .GetDocument()
            .Node(swatch)
            .FindAttribute("style")
            .expect("swatch owns the sanitized color")
            .value,
        "background-color:#0c2238"
    );

    let ua = ParseUserAgentCSS(
        "input[type=color]::-webkit-color-swatch-wrapper { display:flex } \
         input[type=color]::-webkit-color-swatch { opacity:.64; width:21px }",
    );
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine
        .UpdateWith(&mut owner, &media(800.0), &[ua.clone()])
        .unwrap();
    assert_eq!(display(&owner, wrapper), EDisplay::kFlex);
    assert_eq!(width(&owner, swatch), 21.0);
    let swatch_style = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(swatch)
            .expect("color swatch style")
            .computed_style_owner
            .Get()
    };
    assert_eq!(swatch_style.Opacity(), 0.64);
    let stats = engine.TranslatedRuleShadowStats();
    assert_eq!(stats.translated_style_resolver_failures, 0, "{stats:?}");

    owner
        .GetDocumentMut()
        .SetControlValue(color, "rgba(255,0,0,.2)".into());
    engine.UpdateWith(&mut owner, &media(800.0), &[ua]).unwrap();
    assert_eq!(owner.GetDocument().ControlValue(color), "#ff0000");
    assert_eq!(
        owner
            .GetDocument()
            .Node(swatch)
            .FindAttribute("style")
            .expect("same swatch tracks the live color value")
            .value,
        "background-color:#ff0000"
    );
}

#[test]
fn file_input_button_and_status_are_retained_ua_shadow_owners() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><input id=file type=file value='must-not-be-a-file-name'>",
    );
    let file = node(&owner, "file");
    let root = owner
        .GetDocument()
        .ShadowRoot(file)
        .expect("file input creates a UA ShadowRoot");
    let button = owner
        .GetDocument()
        .FileUploadButtonElement(file)
        .expect("file input retains its upload button");
    let status = owner
        .GetDocument()
        .FileStatusElement(file)
        .expect("file input retains its status element");
    assert_eq!(owner.GetDocument().Node(root).Children(), &[button, status]);
    assert_eq!(
        owner.GetDocument().ShadowPseudoId(button),
        Some("-webkit-file-upload-button")
    );
    assert_eq!(owner.GetDocument().UltimateOriginatingElement(button), file);
    assert_eq!(
        owner
            .GetDocument()
            .Node(button)
            .FindAttribute("type")
            .unwrap()
            .value,
        "button"
    );
    assert_eq!(
        owner
            .GetDocument()
            .Node(button)
            .FindAttribute("value")
            .unwrap()
            .value,
        "Choose File"
    );
    let status_text = owner.GetDocument().Node(status).Children()[0];
    assert_eq!(
        owner.GetDocument().Node(status_text).Data(),
        "No file chosen"
    );
    assert_eq!(owner.GetDocument().ControlValue(file), "");
    assert!(owner
        .GetDocument()
        .TextControlInnerEditorElement(file)
        .is_none());

    let ua = ParseUserAgentCSS(
        "input[type=file]::-webkit-file-upload-button { opacity:.58; width:31px } \
         input[type=file]:disabled::-webkit-file-upload-button { opacity:.27 }",
    );
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine
        .UpdateWith(&mut owner, &media(800.0), &[ua.clone()])
        .unwrap();
    assert_eq!(width(&owner, button), 31.0);
    let button_style = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(button)
            .expect("file upload button style")
            .computed_style_owner
            .Get()
    };
    assert_eq!(button_style.Opacity(), 0.58);
    let stats = engine.TranslatedRuleShadowStats();
    assert_eq!(stats.translated_style_resolver_failures, 0, "{stats:?}");

    owner.GetDocumentMut().SetAttribute(
        file,
        DOMAttribute {
            local_name: "multiple".into(),
            value: String::new(),
            ..Default::default()
        },
    );
    owner.GetDocumentMut().SetAttribute(
        file,
        DOMAttribute {
            local_name: "disabled".into(),
            value: String::new(),
            ..Default::default()
        },
    );
    assert_eq!(
        owner
            .GetDocument()
            .Node(button)
            .FindAttribute("value")
            .unwrap()
            .value,
        "Choose Files"
    );
    assert!(owner
        .GetDocument()
        .Node(button)
        .FindAttribute("disabled")
        .is_some());
    engine.UpdateWith(&mut owner, &media(800.0), &[ua]).unwrap();
    let disabled_button_style = unsafe {
        &*owner
            .GetDocument()
            .ResolvedStyleFor(button)
            .expect("disabled file upload button style")
            .computed_style_owner
            .Get()
    };
    assert_eq!(disabled_button_style.Opacity(), 0.27);

    owner.GetDocumentMut().SetAttribute(
        file,
        DOMAttribute {
            local_name: "type".into(),
            value: "text".into(),
            ..Default::default()
        },
    );
    assert!(owner.GetDocument().FileUploadButtonElement(file).is_none());
    assert!(owner.GetDocument().FileStatusElement(file).is_none());
    assert_eq!(owner.GetDocument().Node(button).Parent(), None);
    assert_eq!(owner.GetDocument().Node(status).Parent(), None);
}

#[test]
fn update_discovers_constructed_sheet_adopted_by_shadow_scope() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML("<!doctype html><x-host id=host></x-host>");
    let host = node(&owner, "host");
    let (shadow, inner) = {
        let document = owner.GetDocumentMut();
        let shadow = document.AttachShadowRoot(host, DOMShadowRootMode::kOpen);
        let inner = document.CreateElement(
            DOMNamespace::kHTML,
            "span".into(),
            vec![DOMAttribute {
                local_name: "class".into(),
                value: "inner".into(),
                ..Default::default()
            }],
        );
        document.AppendChild(shadow, inner);
        let identity = document
            .RegisterConstructedStyleSheet(ParseCSS(std::rc::Rc::new(weborigin::URLProvider), ":host{width:111px}.inner{height:112px}"))
            .unwrap();
        document
            .SetAdoptedStyleSheets(shadow, vec![identity])
            .unwrap();
        (shadow, inner)
    };

    let parent = owner.GetDocument().Node(host).Parent().unwrap();
    owner.GetDocumentMut().Remove(host);
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(800.0), &[]).unwrap();
    owner.GetDocumentMut().AppendChild(parent, host);
    engine.UpdateWith(&mut owner, &media(800.0), &[]).unwrap();
    let translated = engine.TranslatedRuleShadowStats();
    assert!(
        translated.translated_style_resolver_applied >= 2,
        "{translated:?}"
    );
    assert_eq!(
        translated.translated_style_resolver_failures, 0,
        "{translated:?}"
    );

    assert_eq!(width(&owner, host), 111.0);
    assert_eq!(height(&owner, inner), 112.0);
    assert_eq!(
        owner
            .GetDocument()
            .ActiveStyleSheetsForTreeScope(shadow)
            .count(),
        1
    );

    // A connected-scope change must revoke the active sheet view even when
    // neither the adopted sequence nor the constructed contents changed.
    owner.GetDocumentMut().Remove(host);
    engine.UpdateWith(&mut owner, &media(800.0), &[]).unwrap();
    owner.GetDocumentMut().AppendChild(parent, host);
    engine.UpdateWith(&mut owner, &media(800.0), &[]).unwrap();
    assert_eq!(width(&owner, host), 111.0);
    assert_eq!(height(&owner, inner), 112.0);

    owner
        .GetDocumentMut()
        .SetAdoptedStyleSheets(shadow, vec![])
        .unwrap();
    engine.UpdateWith(&mut owner, &media(800.0), &[]).unwrap();
    let host_style = owner.GetDocument().ResolvedStyleFor(host).unwrap();
    let inner_style = owner.GetDocument().ResolvedStyleFor(inner).unwrap();
    assert!(unsafe { &*host_style.computed_style_owner.Get() }
        .Width()
        .IsAuto());
    assert!(unsafe { &*inner_style.computed_style_owner.Get() }
        .Height()
        .IsAuto());
    let inline = owner
        .GetDocumentMut()
        .CreateElement(DOMNamespace::kHTML, "style".into(), vec![]);
    owner
        .GetDocumentMut()
        .AppendText(inline, ":host{height:118px}");
    owner.GetDocumentMut().AppendChild(shadow, inline);
    engine.UpdateWith(&mut owner, &media(800.0), &[]).unwrap();
    assert_eq!(height(&owner, host), 118.0);
    owner.GetDocumentMut().Remove(host);
    engine.UpdateWith(&mut owner, &media(800.0), &[]).unwrap();
    owner.GetDocumentMut().AppendChild(parent, host);
    engine.UpdateWith(&mut owner, &media(800.0), &[]).unwrap();
    assert_eq!(height(&owner, host), 118.0);

    // A containing host moves the nested scope, even though its sheet owner
    // has no ordinary Parent path to that containing host.
    let outer = owner
        .GetDocumentMut()
        .CreateElement(DOMNamespace::kHTML, "div".into(), vec![]);
    let outer_shadow = owner
        .GetDocumentMut()
        .AttachShadowRoot(outer, DOMShadowRootMode::kOpen);
    owner.GetDocumentMut().AppendChild(parent, outer);
    owner.GetDocumentMut().AppendChild(outer_shadow, host);
    engine.UpdateWith(&mut owner, &media(800.0), &[]).unwrap();
    assert_eq!(height(&owner, host), 118.0);
    owner.GetDocumentMut().Remove(outer);
    engine.UpdateWith(&mut owner, &media(800.0), &[]).unwrap();
    owner.GetDocumentMut().AppendChild(parent, outer);
    engine.UpdateWith(&mut owner, &media(800.0), &[]).unwrap();
    assert_eq!(height(&owner, host), 118.0);
}

#[test]
fn translated_resolver_retains_unvisited_link_state_for_link_and_descendants() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><style>\
         a:link{width:31px}a:visited{width:97px}\
         a:link span{height:32px}a:visited span{height:98px}\
         </style><a id=link href='/target'><span id=child></span></a>",
    );
    let link = node(&owner, "link");
    let child = node(&owner, "child");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());

    engine.UpdateWith(&mut owner, &media(800.0), &[]).unwrap();

    let translated = engine.TranslatedRuleShadowStats();
    assert!(
        translated.translated_style_resolver_applied >= 2,
        "{translated:?}"
    );
    assert_eq!(
        translated.translated_style_resolver_failures, 0,
        "{translated:?}"
    );
    assert_eq!(width(&owner, link), 31.0);
    assert_eq!(height(&owner, child), 32.0);
}

#[test]
fn pseudo_container_query_starts_at_its_originating_element() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><style>\
         @container (width > 100px){\
           #target{width:99px}\
           #target::before{content:'x';font-size:43px}\
         }\
         </style><div id=target style='container-type:size'></div>",
    );
    let target = node(&owner, "target");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(800.0), &[]).unwrap();
    assert!(engine
        .SetContainerSizes(owner.GetDocument(), [(target, 200.0, 50.0)])
        .unwrap());
    engine.UpdateWith(&mut owner, &media(800.0), &[]).unwrap();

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

    let before = owner
        .GetDocument()
        .ResolvedStyleFor(target)
        .unwrap()
        .before
        .as_ref()
        .unwrap();
    assert_eq!(
        unsafe { &*before.computed_style_owner.Get() }
            .GetFontDescription()
            .SpecifiedSize(),
        43.0
    );
}

#[test]
fn retained_pipeline_covers_selector_lists_media_and_layers() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner =
        html_parser::html_parser::ParseHTML("<!doctype html><div id=target class='item selected'></div>");
    owner.GetDocumentMut().AppendStyleSheet(ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        "@layer base, override; \
         @layer base { #target, .absent { width:11px; height:12px } } \
         @media (min-width:700px) { \
           @layer override { .item, .other { width:22px } } \
         }",
    ));
    let target = node(&owner, "target");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());

    engine.UpdateWith(&mut owner, &media(800.0), &[]).unwrap();
    assert_eq!(width(&owner, target), 22.0);
    assert_eq!(height(&owner, target), 12.0);
    let wide = engine.TranslatedRuleShadowStats();
    assert_eq!(wide.rule_sets_built, 1, "{wide:?}");
    assert!(wide.selector_matches >= 2, "{wide:?}");
    assert!(wide.typed_declarations_used >= 2, "{wide:?}");
    assert_eq!(wide.untransferred_declarations, 0, "{wide:?}");

    engine.UpdateWith(&mut owner, &media(640.0), &[]).unwrap();
    assert_eq!(width(&owner, target), 11.0);
    assert_eq!(height(&owner, target), 12.0);
    let narrow = engine.TranslatedRuleShadowStats();
    assert_eq!(narrow.rule_sets_built, 1, "{narrow:?}");
    assert!(narrow.selector_matches >= 1, "{narrow:?}");
    assert!(narrow.typed_declarations_used >= 1, "{narrow:?}");
    assert_eq!(narrow.untransferred_declarations, 0, "{narrow:?}");
}

#[test]
fn all_reset_respects_stronger_inherited_longhands() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><h2 id=target class=title>Title</h2>",
    );
    owner.GetDocumentMut().AppendStyleSheet(ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        "body { font-size:16px } h2 { all:unset; display:revert } .title { font-size:60px; color:white }",
    ));
    let target = node(&owner, "target");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(800.0), &[]).unwrap();
    let style = owner.GetDocument().ResolvedStyleFor(target).unwrap();
    let computed = unsafe { &*style.computed_style_owner.Get() };
    assert_eq!(computed.GetFontDescription().SpecifiedSize(), 60.0);
    assert_eq!(computed.Color().GetColor(), foundation::Color::kWhite);
}

#[test]
fn translated_cascade_expands_all_through_cascade_expansion() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner =
        html_parser::html_parser::ParseHTML("<!doctype html><x-control id=target class=item></x-control>");
    owner.GetDocumentMut().AppendStyleSheet(ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        ".item { display:block; width:41px } \
         .item { all:initial; height:13px }",
    ));
    let target = node(&owner, "target");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());

    engine.UpdateWith(&mut owner, &media(800.0), &[]).unwrap();
    assert_eq!(display(&owner, target), EDisplay::kInline);
    assert_eq!(height(&owner, target), 13.0);
    let stats = engine.TranslatedRuleShadowStats();
    assert_eq!(stats.typed_declarations_used, 2, "{stats:?}");
    assert_eq!(stats.untransferred_declarations, 0, "{stats:?}");
}

#[test]
fn owner_replacement_transfers_a_new_typed_revision_without_reparse() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><style id=sheet-owner></style><div id=target class=item></div>",
    );
    let owner_node_id = owner.GetDocument().Node(node(&owner, "sheet-owner")).Id();
    let target = node(&owner, "target");
    let mut first = ParseCSS(std::rc::Rc::new(weborigin::URLProvider), ".item, .other { width:13px }");
    first.owner_node_id = owner_node_id;
    let identity = first.Identity();
    owner.GetDocumentMut().AppendStyleSheet(first);

    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(800.0), &[]).unwrap();
    assert_eq!(width(&owner, target), 13.0);
    assert_eq!(engine.TypedSheetOwnershipStats(), (1, 0));

    let mut replacement = ParseCSS(std::rc::Rc::new(weborigin::URLProvider), ".item, .other { width:29px }");
    replacement.owner_node_id = owner_node_id;
    owner.GetDocumentMut().AppendStyleSheet(replacement);
    let retained = owner.GetDocument().ActiveStyleSheets().next().unwrap();
    assert_eq!(retained.Identity(), identity);
    assert_eq!(retained.Revision(), 2);

    engine.UpdateWith(&mut owner, &media(800.0), &[]).unwrap();
    assert_eq!(width(&owner, target), 29.0);
    assert_eq!(engine.TypedSheetOwnershipStats(), (1, 0));
    let stats = engine.TranslatedRuleShadowStats();
    assert_eq!(stats.rule_sets_built, 1, "{stats:?}");
    assert!(stats.selector_matches >= 1, "{stats:?}");
    assert!(stats.typed_declarations_used >= 1, "{stats:?}");
    assert_eq!(stats.untransferred_declarations, 0, "{stats:?}");
}

#[test]
fn typed_repeat_declaration_stays_on_the_production_rule_boundary() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML("<!doctype html><div id=target class=item></div>");
    // The translated grid parser now admits repeat(); the whole block must
    // retain its typed declaration owner rather than force a legacy reparse.
    owner.GetDocumentMut().AppendStyleSheet(ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        ".item { width:37px; grid-template-columns:repeat(2, 1fr) }",
    ));
    let target = node(&owner, "target");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());

    engine.UpdateWith(&mut owner, &media(800.0), &[]).unwrap();
    assert_eq!(width(&owner, target), 37.0);
    let stats = engine.TranslatedRuleShadowStats();
    assert_eq!(stats.rule_sets_built, 1, "{stats:?}");
    assert!(stats.selector_matches >= 1, "{stats:?}");
    assert!(stats.typed_declarations_used >= 1, "{stats:?}");
    assert_eq!(stats.untransferred_declarations, 0, "{stats:?}");
}

#[test]
fn user_agent_mode_typed_owner_feeds_the_ua_cascade() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner =
        html_parser::html_parser::ParseHTML("<!doctype html><x-control id=target></x-control>");
    let target = node(&owner, "target");
    let ua = ParseUserAgentCSS("x-control { display:block; width:17px }");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());

    engine.UpdateWith(&mut owner, &media(800.0), &[ua]).unwrap();
    assert_eq!(display(&owner, target), EDisplay::kBlock);
    assert_eq!(width(&owner, target), 17.0);
    let stats = engine.TranslatedRuleShadowStats();
    assert_eq!(stats.rule_sets_built, 1, "{stats:?}");
    assert!(stats.rule_sets_consulted >= 1, "{stats:?}");
    assert!(stats.selector_matches >= 1, "{stats:?}");
    assert!(stats.typed_declarations_used >= 1, "{stats:?}");
    assert_eq!(stats.untransferred_declarations, 0, "{stats:?}");
}

#[test]
fn author_mode_owner_passed_as_ua_is_reparsed_at_the_origin_boundary() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner =
        html_parser::html_parser::ParseHTML("<!doctype html><x-control id=target></x-control>");
    let target = node(&owner, "target");
    let ua_with_author_mode = ParseCSS(std::rc::Rc::new(weborigin::URLProvider), "x-control { display:block; width:19px }");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());

    engine
        .UpdateWith(&mut owner, &media(800.0), &[ua_with_author_mode])
        .unwrap();
    assert_eq!(display(&owner, target), EDisplay::kBlock);
    assert_eq!(width(&owner, target), 19.0);
    let stats = engine.TranslatedRuleShadowStats();
    assert!(stats.rule_sets_consulted >= 1, "{stats:?}");
    assert!(stats.selector_matches >= 1, "{stats:?}");
    assert!(stats.typed_declarations_used >= 1, "{stats:?}");
    assert_eq!(stats.untransferred_declarations, 0, "{stats:?}");
}

#[test]
fn user_agent_pseudo_rules_use_translated_context_aware_collector() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner =
        html_parser::html_parser::ParseHTML("<!doctype html><x-control id=target></x-control>");
    let target = node(&owner, "target");
    let ua = ParseUserAgentCSS(
        "x-control { display:block } x-control::before { content:'ua'; display:block }",
    );
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());

    engine.UpdateWith(&mut owner, &media(800.0), &[ua]).unwrap();
    let style = owner.GetDocument().ResolvedStyleFor(target).unwrap();
    assert_eq!(
        style.before.as_ref().map(|pseudo| pseudo.text.as_str()),
        Some("ua")
    );
    let stats = engine.TranslatedRuleShadowStats();
    assert!(stats.rule_sets_consulted >= 1, "{stats:?}");
    assert!(stats.selector_matches >= 1, "{stats:?}");
    assert_eq!(stats.untransferred_declarations, 0, "{stats:?}");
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
}

#[test]
fn retained_nested_declarations_keep_ua_and_author_cascade_owners() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><button id=target style='color:white'>Search</button>",
    );
    let ua = ParseUserAgentCSS(
        "button {color:red; @supports not blink-feature(AppearanceBase) {text-align:center}}",
    );
    owner.GetDocumentMut().AppendStyleSheet(ParseCSS(
        std::rc::Rc::new(weborigin::URLProvider),
        "button {width:90px; @media screen {width:108px} height:44px}",
    ));
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(800.0), &[ua]).unwrap();
    let index = node(&owner, "target");
    let resolved = owner.GetDocument().ResolvedStyleFor(index).unwrap();
    let computed_style = unsafe { &*resolved.computed_style_owner.Get() };
    assert_eq!(
        computed_style.GetTextAlign(),
        style_values::ETextAlign::kCenter
    );
    assert_eq!(computed_style.Width().Pixels(), 108.0);
    assert_eq!(computed_style.Height().Pixels(), 44.0);
    let stats = engine.TranslatedRuleShadowStats();
    assert!(stats.translated_style_resolver_applied >= 3, "{stats:?}");
    assert_eq!(stats.translated_style_resolver_failures, 0, "{stats:?}");
}

#[test]
fn detached_preparation_does_not_queue_document_invalidation_and_attaches_current_style() {
    let _heap = foundation::LayoutHeapScope::new();
    let mut owner = html_parser::html_parser::ParseHTML(
        "<!doctype html><main id=host></main><style>.prepared { width:61px }</style>",
    );
    let host = node(&owner, "host");
    let mut engine = StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
    engine.UpdateWith(&mut owner, &media(800.0), &[]).unwrap();
    let prepared = {
        let document = owner.GetDocumentMut();
        let root = document.CreateElement(DOMNamespace::kHTML, "section".into(), Vec::new());
        for i in 0..100 {
            let child = document.CreateElement(DOMNamespace::kHTML, "div".into(), Vec::new());
            for (name, value) in [
                ("id", i.to_string()),
                ("class", "prepared".into()),
                ("data-state", "ready".into()),
                ("style", "height:17px".into()),
            ] {
                document.SetAttribute(
                    child,
                    DOMAttribute {
                        local_name: name.into(),
                        value,
                        ..Default::default()
                    },
                );
            }
            document.AppendChild(root, child);
            document.AppendText(child, "prepared while detached");
            document.RemoveAttribute(child, "data-state", "");
        }
        let shadow = document.AttachShadowRoot(root, DOMShadowRootMode::kOpen);
        let slot = document.CreateElement(DOMNamespace::kHTML, "slot".into(), Vec::new());
        document.AppendChild(shadow, slot);
        let shadow_child = document.CreateElement(DOMNamespace::kHTML, "span".into(), Vec::new());
        document.AppendChild(shadow, shadow_child);
        document.SetAttribute(
            shadow_child,
            DOMAttribute {
                local_name: "style".into(),
                value: "height:29px".into(),
                ..Default::default()
            },
        );
        let state = document.GetDirtyTraverser();
        assert!(!state.HasNodeChanges());
        assert!(state.AttributeChanges().is_empty());
        assert!(state.SiblingSensitiveNodes().is_empty());
        assert!(state.DescendantSensitiveNodes().is_empty());
        assert!(!state.HasChildListChanges());
        assert!(state.ChildChangeBoundaries().is_empty());
        assert!(state.InsertedStyleSubtrees().is_empty());
        (root, shadow_child)
    };
    engine.UpdateWith(&mut owner, &media(800.0), &[]).unwrap();
    assert_eq!(engine.Query().StyleStats().resolved_nodes, 0);
    let first = owner.GetDocument().Node(prepared.0).Children()[0];
    owner.GetDocumentMut().AppendChild(host, prepared.0);
    engine.UpdateWith(&mut owner, &media(800.0), &[]).unwrap();
    assert_eq!(width(&owner, first), 61.0);
    assert_eq!(height(&owner, first), 17.0);
    assert_eq!(height(&owner, prepared.1), 29.0);
    owner.GetDocumentMut().Remove(prepared.0);
    assert!(owner.GetDocument().ResolvedStyleFor(first).is_none());
    assert!(owner.GetDocument().ResolvedStyleFor(prepared.1).is_none());
    owner.GetDocumentMut().SetAttribute(
        first,
        DOMAttribute {
            local_name: "style".into(),
            value: "width:73px;height:19px".into(),
            ..Default::default()
        },
    );
    owner.GetDocumentMut().AppendChild(host, prepared.0);
    engine.UpdateWith(&mut owner, &media(800.0), &[]).unwrap();
    assert_eq!(width(&owner, first), 73.0);
    assert_eq!(height(&owner, first), 19.0);
}
