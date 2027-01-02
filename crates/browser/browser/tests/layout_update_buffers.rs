/// These fixtures attach synthetic node ids with no DOM; each Layout door
// call borrows an empty Document for its call-scoped lease.
use style::testing::StyleEngineTesting as _;
use layout::lifecycle::PaintInputScope as _;
mod support;
use browser::PageHostEnvironment;
use support::layout_environment::ApplyFixtureEnvironment;
use support::test_thread;
use std::sync::Arc;

use layout::{
    LayoutEngine,
    result::{LayoutResultHandle, PaintFragmentCursor},
    values::{NodeKind, PaintImage, StyleResourceBindings},
    testing::{LayoutObject, StyleResourceData},
    mutation::{LayoutMutation, LayoutTreeBuilder, LayoutTreeUpdate},
};
use layout_style::style::computed_style::{ComputedStyle, ComputedStyleBuilder};

/// A real display:block ComputedStyle of the given size, built from the
/// initial style as StyleEngine would. Equal sizes share one style object, as
/// StyleEngine keeps an unchanged element's style identity.
fn box_style(width: Option<f64>, height: Option<f64>) -> &'static ComputedStyle {
    thread_local! {
        static STYLES: std::cell::RefCell<
            std::collections::HashMap<(Option<u64>, Option<u64>), foundation::Persistent<ComputedStyle>>,
        > = Default::default();
    }
    let key = (width.map(f64::to_bits), height.map(f64::to_bits));
    let style = STYLES.with(|styles| {
        styles
            .borrow_mut()
            .entry(key)
            .or_insert_with(|| {
                let _heap = foundation::LayoutHeapScope::new();
                let initial = unsafe { &*ComputedStyle::GetInitialStyleSingleton() };
                let mut builder = ComputedStyleBuilder::from_style(initial);
                builder.SetDisplay(style_values::EDisplay::kBlock);
                if let Some(width) = width {
                    builder.SetWidth(&foundation::Length::Fixed(width));
                }
                if let Some(height) = height {
                    builder.SetHeight(&foundation::Length::Fixed(height));
                }
                foundation::Persistent::from_ptr(builder.TakeStyle().cast_mut())
            })
            .Get()
    });
    unsafe { &*style }
}

fn attach(engine: &mut LayoutEngine, children: &mut dyn FnMut(&mut LayoutTreeBuilder<'_>, &mut LayoutObject)) {
    let mut owner = dom::DOM::new();
    let style = box_style(Some(200.), Some(200.));
    owner.GetDocumentMut().SetViewportStyle(foundation::Persistent::from_ptr(
        (style as *const ComputedStyle).cast_mut(),
    ));
    engine.UpdateTree(owner.GetDocument(), LayoutTreeUpdate::Attach(children));
}

fn add_box(
    tree: &mut LayoutTreeBuilder<'_>,
    parent: &mut LayoutObject,
    id: u64,
    style: &ComputedStyle,
) -> *mut LayoutObject {
    let none = StyleResourceData::default();
    tree.AddBoxFromStyle(
        parent,
        id,
        style,
        &StyleResourceBindings::FromData(&none),
        None,
        String::new(),
        NodeKind::kBox,
        false,
    ) as *mut LayoutObject
}

fn project(engine: &mut LayoutEngine, ids: &[u64]) {
    attach(engine, &mut |tree, root| {
        for &id in ids {
            add_box(tree, root, id, box_style(Some(20. + id as f64), Some(10.)));
        }
    });
}

fn new_engine(space: &PageHostEnvironment) -> LayoutEngine {
    let registry = browser::CreateLayoutRegistry();
    let mut engine = LayoutEngine::new(&registry);
    ApplyFixtureEnvironment(&mut engine, dom::DOM::new().GetDocument(), space);
    engine
}

/// Document::UpdateStyleAndLayoutTree's layout-tree stage and
/// LocalFrameView::UpdateLayout to PrePaint over `owner`, through the DOM and
/// Layout doors the Page's lifecycle drives; returns a second owner of the
/// resident result.
fn layout_persistent_document(
    engine: &mut LayoutEngine,
    owner: &mut dom::DOM,
    interaction: &dom::UserInteractionState,
    space: &PageHostEnvironment,
    images: Option<&Arc<[PaintImage]>>,
) -> LayoutResultHandle {
    use dom::DOMLayoutMutations;
    let mut heap_scope = foundation::LayoutHeapScope::new();
    ApplyFixtureEnvironment(engine, owner.GetDocument(), space);
    // ImageResourceContent::NotifyObservers: the frame's image catalog.
    if let Some(images) = images {
        engine.UpdateFrame(layout::mutation::FrameUpdate::Input(owner.GetDocument(), LayoutMutation::ImagesChanged(images.clone())));
    }
    owner.UpdateLayoutTree(engine, interaction);
    {
        let _lease = layout::lifecycle::DocumentLease::new(owner.GetDocument());
        engine.Layout();
        engine.UpdateFrame(layout::mutation::FrameUpdate::PreparePaint);
    }
    heap_scope.DeferCollection();
    engine
        .WithPaintInput(|input| input.Handle().clone()).unwrap()
}

fn geometry(handle: &LayoutResultHandle, out: &mut Vec<(u64, f64, f64, f64, f64)>) {
    fn visit(fragment: PaintFragmentCursor<'_>, out: &mut Vec<(u64, f64, f64, f64, f64)>) {
        let offset = fragment.ViewOffsetInContainer();
        let size = fragment.ViewSize();
        // Read the node through the fragment's LayoutObject: these fixtures
        // lay out without a Paint lifecycle, so no paint sidecar is bound.
        let node_id = fragment
            .ViewLayoutObject()
            .and_then(|object| object.DOMNodeHandle())
            .map_or(0, |node| node.Id());
        out.push((node_id, offset.x, offset.y, size.width, size.height));
        for child in fragment.Children() {
            visit(child, out);
        }
    }
    visit(PaintFragmentCursor::FromHandle(handle), out);
}

/// Paints the engine's resident result through a fresh PaintEngine's
/// lifecycle door (Until::Paint) and rasterizes the committed artifact.
fn paint_pixels(engine: &LayoutEngine, owner: &dom::DOM) -> Vec<u8> {
    engine.WithPaintInput(|layout| {
        let _svg_resources = engine.Query().SVGResourceQueryScope();
        let mut paint = paint::PaintEngine::default();
        let update = paint.Update(
            paint::PaintUpdateInput {
                layout,
                dom: owner.GetDocument(),
                frames: None,
                editing: Default::default(),
                lifecycle: None,
                document: None,
            },
            paint::Until::Paint,
        );
        let output = update.output.expect("Until::Paint commits the recording");
        browser::paint_artifact_raster::RasterizePaintArtifactTransparent(output.Artifact(), 320, 240)
    }).expect("successful layout has fragments")
}

fn layout_geometry(engine: &mut LayoutEngine) -> Vec<(u64, f64, f64, f64, f64)> {
    {
        let owner = dom::DOM::new();
        let _lease = layout::lifecycle::DocumentLease::new(owner.GetDocument());
        engine.Layout();
        engine.UpdateFrame(layout::mutation::FrameUpdate::PreparePaint);
    }
    let mut result = Vec::new();
    engine.WithPaintInput(|input| geometry(input.Handle(), &mut result)).unwrap();
    result
}

#[test]
fn layout_update_buffers_accept_root_size_without_document_or_page() {
    test_thread::run(|| {
        use layout::mutation::FrameUpdate;
        let registry = layout::CreateLayoutRegistry(Default::default());
        let mut engine = LayoutEngine::new(&registry);
        let engine: &mut dyn layout::lifecycle::ILayoutEngine = &mut engine;
        let size = layout::values::Size { width: 320., height: 180. };
        let resize = || FrameUpdate::SetLayoutSize { available_size: size, viewport: None };
        assert!(engine.UpdateFrame(resize()).layout);
        assert!(engine.UpdateFrame(resize()).is_empty());
        assert_eq!(engine.Query().LayoutSize(), (size, None));
        assert!(!engine.Layout().updated);
        assert!(engine.Query().Output().is_none());
        assert!(engine.Fragments().is_none());
    });
}

#[test]
fn empty_document_owns_one_view_until_detach() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let space = browser::CreatePageHostEnvironment(320, 240);
        let mut engine = new_engine(&space);
        let owner = dom::DOM::new();
        let doc = owner.GetDocument();
        assert!(engine.UpdateTree(doc, LayoutTreeUpdate::Initialize).layout);
        assert!(layout::testing::ResidentLayoutTree(engine.Query()).unwrap().Root().IsLayoutView());
        assert!(engine.UpdateTree(doc, LayoutTreeUpdate::Initialize).is_empty());
        assert!(engine.Fragments().is_none());
        let root = layout::testing::ResidentLayoutTree(engine.Query()).unwrap().Root() as *const LayoutObject;
        assert!(engine.UpdateTree(doc, LayoutTreeUpdate::EnsureAttached(&mut |_, _| {
            panic!("a clean document must not reattach")
        })).is_empty());
        assert_eq!(root, layout::testing::ResidentLayoutTree(engine.Query()).unwrap().Root() as *const LayoutObject);
        {
            let _lease = layout::lifecycle::DocumentLease::new(doc);
            assert!(engine.Layout().updated);
            assert!(engine.Query().Output().is_some());
            assert!(engine.Fragments().is_none());
            assert!(engine.UpdateFrame(layout::mutation::FrameUpdate::PreparePaint).paint);
            assert_eq!(engine.Fragments().unwrap().Ids().unwrap().count(), 1);
            assert!(!engine.Layout().laid_out);
        }
        assert!(engine.UpdateTree(doc, LayoutTreeUpdate::DetachDocument).layout);
        assert!(layout::testing::ResidentLayoutTree(engine.Query()).is_none());
        assert!(engine.Fragments().is_none());
    });
}

#[test]
fn complete_tree_updates_survive_reorder_removal_and_failed_build() {
    test_thread::run(|| {
        let space = browser::CreatePageHostEnvironment(320, 240);
        let mut engine = new_engine(&space);
        for ids in [
            &[2, 3, 4][..],
            &[2, 3, 4],
            &[4, 2],
            &[4, 2, 5, 6],
            &[],
            &[7],
        ] {
            project(&mut engine, ids);
            let actual = layout_geometry(&mut engine);
            let mut fresh = new_engine(&space);
            project(&mut fresh, ids);
            assert_eq!(actual, layout_geometry(&mut fresh));
            let root = layout::testing::ResidentLayoutTree(engine.Query()).unwrap().Root() as *const LayoutObject;
            project(&mut engine, ids);
            assert_eq!(
                root,
                layout::testing::ResidentLayoutTree(engine.Query()).unwrap().Root() as *const LayoutObject
            );
            assert_eq!(
                layout::testing::ResidentLayoutTree(engine.Query()).unwrap().UpdateStats().reused,
                ids.len() + 1
            );
            assert_eq!(layout::testing::ResidentLayoutTree(engine.Query()).unwrap().UpdateStats().created, 0);
            assert_eq!(actual, layout_geometry(&mut engine));
        }
        let failure = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            attach(&mut engine, &mut |_, _| panic!("intentional failed projection"));
        }));
        assert!(failure.is_err());
        project(&mut engine, &[8, 9]);
        assert_eq!(
            layout::testing::ResidentLayoutTree(engine.Query()).unwrap().UpdateStats().created,
            3,
            "failed-build cleanup removes both maps' records"
        );
        let actual = layout_geometry(&mut engine);
        let mut fresh = new_engine(&space);
        project(&mut fresh, &[8, 9]);
        assert_eq!(actual, layout_geometry(&mut fresh));
        project(&mut engine, &[8, 9]);
        assert_eq!(layout::testing::ResidentLayoutTree(engine.Query()).unwrap().UpdateStats().reused, 3);
        assert_eq!(actual, layout_geometry(&mut engine));
    });
}

fn inline_text(engine: &LayoutEngine) -> String {
    use layout::result::FragmentCursor;
    engine.WithPaintInput(|result| {
        let mut walk = vec![result.FragmentCursor()];
        let mut text = String::new();
        while let Some(cursor) = walk.pop() {
            if let FragmentCursor::Inline { item, items, .. } = cursor {
                if item.IsText() {
                    text.push_str(&item.Text(items).ToString().Utf8());
                }
            }
            let next = walk.len();
            walk.extend(cursor.Children());
            walk[next..].reverse();
        }
        text
    }).unwrap()
}

#[test]
fn generated_text_keeps_its_original_across_style_and_content_changes() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let mut owner = html_parser::html_parser::ParseHTML(
            r#"<!doctype html><style>p::before{content:var(--label)}
                p::after{content:"aB"}</style><p>MiX</p>"#,
        );
        let p = (0..owner.GetDocument().NodeCount())
            .find(|&i| owner.GetDocument().Node(i).IsHTMLElement("p"))
            .unwrap();
        let space = browser::CreatePageHostEnvironment(320, 240);
        let mut engine = new_engine(&space);
        let mut styles = style::StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
        for (label, transform, expected) in [
            ("Straße", "uppercase", "STRASSEMIXAB"),
            ("Straße", "none", "StraßeMiXaB"),
            ("RePlace", "lowercase", "replacemixab"),
            ("RePlace", "none", "RePlaceMiXaB"),
        ] {
            owner.GetDocumentMut().SetAttribute(
                p,
                dom::persistent_document::DOMAttribute {
                    local_name: "style".into(),
                    value: format!("--label:'{label}';text-transform:{transform}"),
                    ..Default::default()
                },
            );
            styles.RecalcStyleForDocument(&mut owner).unwrap();
            layout_persistent_document(&mut engine, &mut owner, &Default::default(), &space, None);
            assert_eq!(inline_text(&engine), expected);
        }
    });
}

#[test]
fn contents_pseudos_keep_their_inherited_text_style_during_attachment() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let mut owner = html_parser::html_parser::ParseHTML(
            r#"<!doctype html><style>
                p::before { display:contents; content:"abc"; text-transform:uppercase }
                p::after { display:contents; content:"DEF"; text-transform:lowercase }
                p.swap::before { display:inline; content:"new" }
            </style><p>MiX</p>"#,
        );
        let p = (0..owner.GetDocument().NodeCount())
            .find(|&i| owner.GetDocument().Node(i).IsHTMLElement("p"))
            .unwrap();
        let space = browser::CreatePageHostEnvironment(320, 240);
        let mut engine = new_engine(&space);
        let mut styles = style::StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
        for (class, expected) in [("", "ABCMiXdef"), ("swap", "NEWMiXdef"), ("", "ABCMiXdef")] {
            owner.GetDocumentMut().SetAttribute(
                p,
                dom::persistent_document::DOMAttribute {
                    local_name: "class".into(),
                    value: class.into(),
                    ..Default::default()
                },
            );
            styles.RecalcStyleForDocument(&mut owner).unwrap();
            layout_persistent_document(&mut engine, &mut owner, &Default::default(), &space, None);
            assert_eq!(inline_text(&engine), expected);
        }
    });
}

#[test]
fn capitalize_skips_out_of_flow_ancestors_for_the_previous_character() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let space = browser::CreatePageHostEnvironment(320, 240);
        for (position, expected) in [
            ("relative", "xLittle Green"),
            ("absolute", "xlittle Green"),
            ("fixed", "xlittle Green"),
        ] {
            let mut owner = html_parser::html_parser::ParseHTML(&format!(
                "<!doctype html><style>div{{position:{position};text-transform:capitalize}}</style>\
                 <span>x</span><div>little green</div>"
            ));
            let mut engine = new_engine(&space);
            let mut styles = style::StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
            styles.RecalcStyleForDocument(&mut owner).unwrap();
            layout_persistent_document(&mut engine, &mut owner, &Default::default(), &space, None);
            assert_eq!(inline_text(&engine), expected, "{position}");
        }
    });
}

#[test]
fn retained_style_inputs_survive_dom_replacement_and_collection() {
    test_thread::run(|| {
        let mut owner = html_parser::html_parser::ParseHTML(
            "<html><head><style>html:active {color:red}</style></head>\
             <body><p>Retained layout must own its previous style.</p></body></html>",
        );
        let html = (0..owner.GetDocument().NodeCount())
            .find(|&i| owner.GetDocument().Node(i).IsHTMLElement("html"))
            .unwrap();
        let interaction = dom::UserInteractionState {
            active_element: owner.GetDocument().ElementHandle(html),
            ..Default::default()
        };
        let space = browser::CreatePageHostEnvironment(320, 240);
        let registry = browser::CreateLayoutRegistry();
        let mut engine = LayoutEngine::new(&registry);
        let inputs = std::rc::Rc::new(style::embedder::StyleEnvironment::default());
        inputs.SetInteraction(interaction);
        let mut styles = style::StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, inputs, Default::default());
        let old;
        {
            let _heap = foundation::LayoutHeapScope::new();
            styles.RecalcStyleForDocument(&mut owner).unwrap();
            layout_persistent_document(&mut engine, &mut owner, &interaction, &space, None);
            let canonical = owner
                .GetDocument()
                .ResolvedStyleFor(html)
                .unwrap()
                .computed_style_owner
                .Get();
            old = foundation::WeakPersistent::from_ptr(canonical);
            assert_ne!(
                layout::testing::ResidentLayoutTree(engine.Query()).unwrap().Root().StyleRef() as *const _,
                canonical.cast_const(),
                "font binding must exercise a distinct native style"
            );
            owner.GetDocumentMut().SetAttribute(
                html,
                dom::persistent_document::DOMAttribute {
                    local_name: "style".into(),
                    value: "font-size:19px; gap:7px; color:blue".into(),
                    ..Default::default()
                },
            );
            styles.RecalcStyleForDocument(&mut owner).unwrap();
            assert_ne!(
                owner
                    .GetDocument()
                    .ResolvedStyleFor(html)
                    .unwrap()
                    .computed_style_owner
                    .Get(),
                old.Get(),
                "DOM must have replaced the canonical style before GC"
            );
        }
        foundation::CollectLayoutHeapForTesting();
        assert!(
            !old.Get().is_null(),
            "resident comparison inputs must survive collection"
        );
        let actual =
            layout_persistent_document(&mut engine, &mut owner, &interaction, &space, None);
        let mut fresh = LayoutEngine::new(&registry);
        let expected =
            layout_persistent_document(&mut fresh, &mut owner, &interaction, &space, None);
        let mut actual_geometry = Vec::new();
        let mut expected_geometry = Vec::new();
        geometry(&actual, &mut actual_geometry);
        geometry(&expected, &mut expected_geometry);
        assert_eq!(actual_geometry, expected_geometry);
        drop((actual, expected, fresh, engine, styles, owner));
        foundation::CollectLayoutHeapForTesting();
        assert!(old.Get().is_null(), "retired style inputs must not leak");
    });
}

#[test]
fn complete_dom_projection_matches_fresh_after_input_changes() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        use dom::persistent_document::{DOMAttribute, DOMNamespace};
        let mut owner = html_parser::html_parser::ParseHTML(
            "<html><head><style>p::before{content:'prefix';color:red} \
                 p::first-letter{font-size:20px}</style></head><body style='margin:0'>\
                 <section id=container><p id=text>Hello</p><input id=control value=abc>\
                 <img id=image src=first></section><div id=other>Other</div></body></html>",
        );
        let index = |owner: &dom::DOM, id: &str| {
            (0..owner.GetDocument().NodeCount())
                .find(|&i| {
                    owner
                        .GetDocument()
                        .Node(i)
                        .FindAttribute("id")
                        .is_some_and(|attribute| attribute.value == id)
                })
                .unwrap()
        };
        let text = index(&owner, "text");
        let control = index(&owner, "control");
        let image = index(&owner, "image");
        let container = index(&owner, "container");
        let other = index(&owner, "other");
        let set = |owner: &mut dom::DOM, element, name: &str, value: &str| {
            owner.GetDocumentMut().SetAttribute(
                element,
                DOMAttribute {
                    local_name: name.into(),
                    value: value.into(),
                    ..Default::default()
                },
            );
        };
        owner.GetDocumentMut().SetImageResource(
            "first".into(),
            dom::ImageResourceMetadata {
                id: 100,
                natural_width: 12.,
                natural_height: 7.,
                ..Default::default()
            },
        );
        let space = browser::CreatePageHostEnvironment(320, 240);
        let mut images = Vec::new();
        for (id, width, height, color) in [
            (100, 12, 7, [255, 0, 0, 255]),
            (200, 52, 29, [0, 0, 255, 255]),
        ] {
            images.push(layout::values::PaintImage {
                    id,
                    width,
                    height,
                    content: image_resource::PaintImageContent::bitmap(
                        color.repeat((width * height) as usize),
                    ),
                    ..Default::default()
                });
        }
        let images: Arc<[PaintImage]> = images.into();
        let registry = browser::CreateLayoutRegistry();
        let mut engine = LayoutEngine::new(&registry);
        let mut extra = None;
        for step in 0..10 {
            match step {
                2 => owner
                    .GetDocumentMut()
                    .SetTextContent(text, "Changed text length".into()),
                3 => set(
                    &mut owner,
                    text,
                    "style",
                    "font-size:24px;font-family:serif;width:140px",
                ),
                4 => set(
                    &mut owner,
                    text,
                    "style",
                    "font-size:24px;font-family:serif;width:140px;color:blue;background:yellow",
                ),
                5 => {
                    set(&mut owner, control, "disabled", "");
                    owner
                        .GetDocumentMut()
                        .SetControlValue(control, "a longer input".into());
                }
                6 => {
                    owner.GetDocumentMut().SetImageResource(
                        "second".into(),
                        dom::ImageResourceMetadata {
                            id: 200,
                            natural_width: 52.,
                            natural_height: 29.,
                            ..Default::default()
                        },
                    );
                    set(&mut owner, image, "src", "second");
                }
                7 => owner.GetDocumentMut().InsertBefore(container, image, text),
                8 => {
                    let child = owner
                        .GetDocumentMut()
                        .CreateElementDefault(DOMNamespace::kHTML, "div".into());
                    owner.GetDocumentMut().AppendText(child, "new child");
                    owner.GetDocumentMut().AppendChild(other, child);
                    owner.GetDocumentMut().AppendChild(other, text);
                    extra = Some(child);
                }
                9 => owner.GetDocumentMut().Remove(extra.unwrap()),
                _ => {}
            }
            // An unchanged lifecycle can retain the tree without visiting its
            // objects. Check the output owners, not a full-walk reuse counter.
            let retained_clients = (step == 1).then(|| {
                let output = engine.Query().Output().unwrap();
                let document = owner.GetDocument();
                (0..document.NodeCount())
                    .filter_map(|index| {
                        let id = document.Node(index).Id();
                        output.Node(id).map(|node| (id, node.PaintClientId()))
                    })
                    .collect::<Vec<_>>()
            });
            let mut style_engine = style::StyleEngine::for_document(std::rc::Rc::new(icu_text::UnicodeProvider), &owner, Default::default(), Default::default());
            style_engine
                .RecalcStyleForDocument(&mut owner)
                .expect("style update");
            let actual = layout_persistent_document(
                &mut engine,
                &mut owner,
                &Default::default(),
                &space,
                Some(&images),
            );
            if let Some(retained_clients) = retained_clients {
                assert!(retained_clients.len() > 5);
                let output = engine.Query().Output().unwrap();
                for (id, client) in retained_clients {
                    assert_eq!(
                        output.Node(id).unwrap().PaintClientId(),
                        client,
                        "unchanged output owner {id}"
                    );
                }
            }
            let mut fresh_engine = LayoutEngine::new(&registry);
            let fresh = layout_persistent_document(
                &mut fresh_engine,
                &mut owner,
                &Default::default(),
                &space,
                Some(&images),
            );
            let mut actual_geometry = Vec::new();
            let mut fresh_geometry = Vec::new();
            geometry(&actual, &mut actual_geometry);
            geometry(&fresh, &mut fresh_geometry);
            assert_eq!(actual_geometry, fresh_geometry, "step {step}");
            assert_eq!(
                paint_pixels(&engine, &owner),
                paint_pixels(&fresh_engine, &owner),
                "paint step {step}"
            );
        }
    });
}

#[test]
fn dirty_subtree_updates_match_fresh_and_retain_clean_sibling_identity() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        fn branch(
            tree: &mut LayoutTreeBuilder<'_>,
            parent: &mut LayoutObject,
            ids: &[u64],
            width: f64,
        ) {
            let root = add_box(tree, parent, 2, box_style(Some(width), None));
            for &id in ids {
                add_box(tree, unsafe { &mut *root }, id, box_style(Some(20.), Some(id as f64)));
            }
        }
        fn complete(engine: &mut LayoutEngine, ids: &[u64], width: f64) {
            attach(engine, &mut |tree, parent| {
                branch(tree, parent, ids, width);
                add_box(tree, parent, 3, box_style(Some(150.), Some(20.)));
            });
        }
        fn reattach(
            engine: &mut LayoutEngine,
            parent_id: u64,
            attach: &mut dyn FnMut(&mut LayoutTreeBuilder<'_>, &mut LayoutObject),
        ) -> bool {
            !engine.UpdateTree(dom::DOM::new().GetDocument(), LayoutTreeUpdate::Rebuild {
                node_id: 2, parent_id, attach,
            }).is_empty()
        }
        let space = browser::CreatePageHostEnvironment(320, 240);
        let mut engine = new_engine(&space);
        assert!(layout::testing::ResidentLayoutTree(engine.Query()).is_none());
        complete(&mut engine, &[7, 8], 80.);
        let before = layout_geometry(&mut engine);
        assert!(layout::testing::ResidentLayoutTree(engine.Query()).is_some());
        let clean = engine.Query().Output().unwrap().Node(3).unwrap().PaintClientId();
        assert!(!reattach(&mut engine, 999, &mut |_, _| {
            panic!("invalid parent was admitted")
        }));
        let mut unchanged = Vec::new();
        engine.WithPaintInput(|input| geometry(input.Handle(), &mut unchanged)).unwrap();
        assert_eq!(before, unchanged);
        for (ids, width) in [
            (&[7, 8][..], 80.),
            (&[8], 95.),
            (&[], 100.),
            (&[9, 7], 70.),
            (&[7, 9], 85.),
        ] {
            assert!(reattach(&mut engine, 1, &mut |tree, parent| {
                branch(tree, parent, ids, width)
            }));
            let actual = layout_geometry(&mut engine);
            let mut fresh = new_engine(&space);
            complete(&mut fresh, ids, width);
            assert_eq!(actual, layout_geometry(&mut fresh));
            assert_eq!(
                engine.Query().Output().unwrap().Node(3).unwrap().PaintClientId(),
                clean
            );
        }
    });
}

#[test]
fn reattaching_a_parent_preserves_only_unchanged_child_font_requests() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let space = browser::CreatePageHostEnvironment(320, 240);
        let mut engine = new_engine(&space);
        let style = box_style(Some(100.), Some(30.));
        let mut child = std::ptr::null_mut();
        attach(&mut engine, &mut |tree, root| {
            let parent = add_box(tree, root, 2, style);
            child = add_box(tree, unsafe { &mut *parent }, 3, style);
            add_box(tree, unsafe { &mut *parent }, 4, style);
        });
        layout_geometry(&mut engine);
        let bound = unsafe { &*child }.StyleRef().FontBinding();
        assert!(bound.GetNonNull().is_some());
        assert!(style.BoundFont().is_none());

        let mut builder = ComputedStyleBuilder::from_style(style);
        let mut description = style.GetFontDescription().clone();
        description.SetComputedSize(27.);
        description.SetSpecifiedSize(27.);
        description.SetAdjustedSize(27.);
        builder.StageFontDescription(description);
        let changed = foundation::Persistent::from_ptr(builder.TakeStyle().cast_mut());
        let mut changed_child = std::ptr::null_mut();
        let update = engine.UpdateTree(dom::DOM::new().GetDocument(), LayoutTreeUpdate::Rebuild {
            node_id: 2,
            parent_id: 1,
            attach: &mut |tree, root| {
                tree.Reattach(&[2]);
                let parent = add_box(tree, root, 2, style);
                let same = add_box(tree, unsafe { &mut *parent }, 3, box_style(Some(90.), Some(30.)));
                changed_child = add_box(tree, unsafe { &mut *parent }, 4, unsafe { &*changed.Get() });
                // Check before PrepareTree can resolve the same font again.
                assert_ne!(same, child);
                assert!(unsafe { &*same }.StyleRef().FontBinding() == bound);
                assert!(unsafe { &*changed_child }.StyleRef().BoundFont().is_none());
            },
        });
        assert!(update.layout);
        layout_geometry(&mut engine);
        assert_eq!(unsafe { &*changed_child }.StyleRef().ComputedFontSize(), 27.);
    });
}

#[test]
fn animated_opacity_keeps_the_resolved_font_only_for_the_same_font_request() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let space = browser::CreatePageHostEnvironment(320, 240);
        let mut engine = new_engine(&space);
        let dom = dom::DOM::new();
        let mut builder = ComputedStyleBuilder::from_style(box_style(Some(100.), Some(30.)));
        builder.SetOpacity(0.9);
        let initial = foundation::Persistent::from_ptr(builder.TakeStyle().cast_mut());
        let style = unsafe { &*initial.Get() };
        let mut child = std::ptr::null_mut();
        attach(&mut engine, &mut |tree, root| {
            child = add_box(tree, root, 2, style);
        });
        layout_geometry(&mut engine);
        let bound = unsafe { &*child }.StyleRef().FontBinding();
        assert!(bound.GetNonNull().is_some());
        assert!(style.BoundFont().is_none());

        // Observe each sample before a subsequent layout can rebind the font.
        let resources = StyleResourceData::default();
        for (opacity, change_font) in [(0.6, false), (0.4, false), (0.5, true)] {
            let mut builder = ComputedStyleBuilder::from_style(style);
            builder.SetOpacity(opacity);
            if change_font {
                let mut description = style.GetFontDescription().clone();
                description.SetComputedSize(27.);
                description.SetSpecifiedSize(27.);
                description.SetAdjustedSize(27.);
                builder.StageFontDescription(description);
            }
            let sample = foundation::Persistent::from_ptr(builder.TakeStyle().cast_mut());
            let sample = unsafe { &*sample.Get() };
            engine.UpdateFrame(layout::mutation::FrameUpdate::Input(
                dom.GetDocument(),
                LayoutMutation::PaintStyle {
                    node_id: 2,
                    style: sample,
                    resources: &StyleResourceBindings::FromData(&resources),
                },
            ));
            let resident = unsafe { &*child }.StyleRef();
            assert_eq!(resident.Opacity(), opacity);
            if change_font {
                assert!(sample.BoundFont().is_none());
                assert!(resident.BoundFont().is_none());
                assert!(std::ptr::eq(resident.GetFontDescription(), sample.GetFontDescription()));
                assert_eq!(resident.ComputedFontSize(), 27.);
            } else {
                assert!(resident.FontBinding() == bound);
            }
        }
    });
}
