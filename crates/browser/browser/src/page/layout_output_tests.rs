use super::*;
use crate::page::{Page, WebViewClient, WebLocalFrameClient, PageState};
use dom::dom_mutation::{DOMMutation, DOMMutationType};
use layout::values::{Offset, PaintImage, Size};
use animation::{AnimationStyleSample, AnimationTick};
use document::{ScrollMutation, ViewportMutation};
use dom::InteractionStateMutation;
use paint::artifact::PaintRect;
use std::cell::RefCell;

#[derive(Default)]
struct Client(crate::page::PageChromeState);
impl WebViewClient for Client {
    fn DidEventHandlerChromeEffect(&mut self, effect: crate::page::EventHandlerChromeEffect) {
        self.0.Apply(effect);
    }
}
impl WebLocalFrameClient for Client {}
fn constraints() -> crate::PageHostEnvironment {
    // Match the live browser's viewport, themes, font catalog and native backend.
    crate::CreatePageHostEnvironment(320, 200)
}
/// A scriptless Page whose main frame committed `html` as its supplied
/// Document (FrameLoader::ParseSuppliedDocument), so the Document's
/// StyleEngine, Layout and LocalFrameView are the ones the commit bound to
/// it. Reads go to the Page's state.
struct Fixture(Page);
impl std::ops::Deref for Fixture {
    type Target = PageState;
    fn deref(&self) -> &PageState {
        &self.0.state
    }
}
fn page_for(html: &str, client: Option<Rc<RefCell<dyn crate::page::PageClient>>>) -> Page {
    let registry = crate::CreateLayoutRegistry();
    let mut page = Page::Create(
        Rc::new(RefCell::new(NoNetwork)),
        Rc::new(RefCell::new(
            image_decoders::skia_image_decoder::SkiaImageDecoder,
        )),
        Rc::new(RefCell::new(crate::CreateSVGImageDecoder(&registry))),
        constraints(),
        None,
        client,
    );
    page.ParseDocumentSource(html)
        .expect("supplied fixture document commits");
    page
}
fn state(html: &str) -> Fixture {
    Fixture(page_for(html, Some(Rc::new(RefCell::new(Client::default())))))
}
/// The main frame's current Document (Page::MainFrame()->GetDocument()).
fn main_document(state: &PageState) -> Rc<FrameDocument> {
    state.MainFrame().CurrentDocument().expect("the main frame has a current Document")
}
fn id(state: &PageState, name: &str) -> u64 {
    let current_main = main_document(&state);
    let owner = current_main.document.borrow();
    let document = owner.GetDocument();
    (0..document.NodeCount())
        .find_map(|i| {
            document
                .Node(i)
                .FindAttribute("id")
                .filter(|a| a.value == name)
                .map(|_| document.Node(i).Id())
        })
        .unwrap()
}
/// Document::UpdateStyleAndLayout for the main frame's Document.
fn update_style_and_layout(state: &PageState) {
    let _ = state.UpdateStyleAndLayoutForFrame(state.FrameTree().root);
}
/// The main Document's lifecycle was rewound below kLayoutClean (a layout
/// input arrived since the last layout).
fn layout_invalidated(state: &PageState) -> bool {
    state.DocumentLifecycle().GetState() < dom::document_lifecycle::LifecycleState::LayoutClean
}
/// Document::NeedsLayoutTreeUpdate's style half is clean.
fn styles_resolved(state: &PageState) -> bool {
    let main = main_document(&state);
    let owner = main.document.borrow();
    let document = owner.GetDocument();
    let pending = document.StyleState();
    document.Lifecycle().GetState() >= dom::document_lifecycle::LifecycleState::StyleClean
        && !pending.all_dirty
        && pending.changes.is_empty()
}
fn geometry(state: &PageState, id: u64) -> Vec<PaintRect> {
    update_style_and_layout(state);
    main_document(state)
        .layout
        .borrow()
        .Query().Output()
        .unwrap()
        .Node(id)
        .unwrap()
        .ClientRects()
        .into_iter()
        .map(|r| PaintRect {
            x: r.x,
            y: r.y,
            width: r.width,
            height: r.height,
        })
        .collect()
}
/// The main frame's layout count (LocalFrameView's revision, advanced by
/// every layout that ran): equal values mean the resident result was kept.
fn held(state: &PageState) -> u64 {
    update_style_and_layout(state);
    main_document(&state).view.revision.get()
}
#[test]
fn preview_paints_without_installing_input_on_document_replacement() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        assert!(context.script.is_none());
        let mut config = PageConfig::preview(&context, 320., 200.);
        config.scripts = ScriptConfig::Enabled;
        assert!(matches!(Page::new(config), Err(e) if e.kind() == io::ErrorKind::InvalidInput));

        let mut preview = Page::new(PageConfig::preview(&context, 320., 200.)).unwrap();
        assert!(preview.state.InteractionEngine().is_none());
        assert!(preview.MainDocument().window_bindings.get().is_none());
        assert!(preview.MainFrame().GetEventHandlerRegistry().is_none());
        assert!(preview.TouchInput().is_none());
        assert!(preview.state.RootInteraction().is_none());
        let mut ordinary = PageConfig::standalone(&context, 320., 200.);
        ordinary.scripts = ScriptConfig::Disabled;
        let mut reference = Page::new(ordinary).unwrap();
        assert!(reference.TouchInput().is_some());

        let mut last_png = None;
        for (sequence, color) in [(1, "red"), (2, "blue")] {
            let html = format!("<!doctype html><body style='margin:0'><div id=b style='width:80px;height:20px;background:{color}'></div>");
            preview.ParseDocumentSource(&html).unwrap();
            reference.ParseDocumentSource(&html).unwrap();
            let now = std::time::Instant::now();
            let interval = std::time::Duration::from_millis(16);
            for page in [&mut preview, &mut reference] {
                page.RunTask().unwrap();
                page.UpdateRendering(foundation::begin_frame::BeginFrameArgs {
                    source_id: 1,
                    sequence_number: sequence,
                    frame_time: now,
                    deadline: now + interval,
                    interval,
                }).unwrap();
            }
            assert!(preview.MainWindow().is_none());
            assert!(preview.MainDocument().window_bindings.get().is_none());
            assert!(reference.MainDocument().window_bindings.get().is_none());
            assert!(preview.state.RootInteraction().is_none());
            assert!(preview.MainDocument().form_controller.get().is_none());
            assert!(reference.state.RootInteraction().is_some());
            assert_eq!(geometry(&preview.state, id(&preview.state, "b"))[0].width, 80.);
            let wheel = interaction::input_events::InputEvent::Wheel(Default::default());
            assert_eq!(preview.Dispatch(&wheel).unwrap_err().kind(), io::ErrorKind::Unsupported);
            assert_eq!(preview.QueueFrameInput(wheel, std::time::Instant::now(), 1)
                .unwrap_err().kind(), io::ErrorKind::Unsupported);
            assert!(preview.TakeDispatchedFrameInputs().is_empty());
            let png = crate::RenderPagePng(&mut preview, 320, 200).unwrap();
            assert!(png == crate::RenderPagePng(&mut reference, 320, 200).unwrap());
            assert_ne!(last_png.as_ref(), Some(&png), "replacement Document must repaint");
            last_png = Some(png);
        }
    });
}

#[test]
fn scriptless_page_dispatches_registered_input_on_frame_or_task() {
    use foundation::begin_frame::{BeginFrameArgs, BeginFrameSource};
    use interaction::input_events::{InputEvent, MouseEvent, MouseEventType};
    use std::time::{Duration, Instant};

    struct ManualFrames;
    impl BeginFrameSource for ManualFrames {
        fn request_begin_frame(&self) {}
    }

    crate::test_thread::run(|| {
        let context = crate::BrowserContext::default();
        let mut config = PageConfig::preview(&context, 320., 200.);
        config.interaction = Some(InteractionModule::FULL);
        let mut page = Page::new(config).unwrap();
        page.SetSystemCursorSize(0., 0.).unwrap();
        crate::test_thread::InstallInteractionTextSettings(&mut page);
        page.ParseDocumentSource("<!doctype html><body>input").unwrap();
        page.SetBeginFrameSource(Some(Arc::new(ManualFrames)));
        let interval = Duration::from_millis(16);
        let render = |page: &mut Page, sequence_number| {
            let frame_time = Instant::now();
            page.UpdateRendering(BeginFrameArgs {
                source_id: 1,
                sequence_number,
                frame_time,
                deadline: frame_time + interval,
                interval,
            }).unwrap();
        };
        render(&mut page, 1);
        let queue_move = |page: &mut Page| {
            let input = InputEvent::Mouse(MouseEvent {
                r#type: MouseEventType::kMove,
                position: interaction::input_events::Offset { x: 12., y: 12. },
                ..Default::default()
            });
            page.QueueFrameInput(input, Instant::now(), 1).unwrap();
            assert!(page.TakeDispatchedFrameInputs().is_empty());
        };
        queue_move(&mut page);
        page.RunTask().unwrap();
        assert!(page.TakeDispatchedFrameInputs().is_empty());
        render(&mut page, 2);
        assert_eq!(page.TakeDispatchedFrameInputs().len(), 1);

        // Losing the frame source transfers the queued move to the task pump.
        queue_move(&mut page);
        page.SetBeginFrameSource(None);
        page.RunTask().unwrap();
        assert_eq!(page.TakeDispatchedFrameInputs().len(), 1);
    });
}

#[test]
fn closing_page_releases_initial_document_and_scroll_controllers() {
    crate::test_thread::run(|| {
        let mut page = Page::ForTesting(constraints());
        let initial_dom = Rc::downgrade(&main_document(&page.state).document.Handle());
        page.ParseDocumentSource("<!doctype html><div style='height:2000px'></div>")
            .unwrap();
        page.EnsureInteractionScrollOwners();
        let interaction = page.state.InteractionEngine().unwrap();
        let alive = interaction.Query()
            .ControllerLivenessForTesting(page.state.FrameTree().root)
            .expect("the scrollable document has a layout viewport");
        assert_eq!(alive(), (true, true));

        drop(page);
        assert!(initial_dom.upgrade().is_none(), "select callbacks retained the initial DOM");
        let (inputs, animators) = alive();
        assert!(!inputs, "autoscroll retained the page inputs");
        assert!(!animators, "the root viewport retained the scroll owner");
    });
}

#[test]
fn empty_animation_tick_same_scroll_same_interaction_and_failed_resource_keep_layout() {
    crate::test_thread::run(|| {
        let state =
            state("<html><body><div id=b style='width:40px;height:20px'></div></body></html>");
        let node = id(&state, "b");
        let expected = geometry(&state, node);
        let before = held(&state);
        state.ApplyDOMMutation(
            &DOMMutation {
                mutation_type: DOMMutationType::kSetTextContent,
                target_node_id: node,
                value: String::new(),
                ..Default::default()
            },
            &mut |_, _| panic!("unexpected image callback"),
        );
        let (document_id, next_id) = {
            let current_main = main_document(&state);
            let owner = current_main.document.borrow();
            (
                owner.GetDocument().Node(owner.GetDocument().Root()).Id(),
                owner.GetDocument().NextNodeId(),
            )
        };
        state.ApplyDOMMutation(
            &DOMMutation {
                mutation_type: DOMMutationType::kCreateElement,
                target_node_id: document_id,
                child_node_id: next_id,
                name: "div".into(),
                ..Default::default()
            },
            &mut |_, _| panic!("unexpected image callback"),
        );
        assert_eq!(before, held(&state));
        state.MainFrame().ApplyAnimationTick(AnimationTick {
            monotonic_time: 1.,
            ..Default::default()
        });
        state.MainFrame().SetScrollOffset(ScrollMutation {
            target_node_id: node,
            offset: Offset::default(),
            scroll_type:
                layout_style::style::scroll_enums::mojom::blink::ScrollType::kProgrammatic,
        });
        state.MainFrame().ApplyUserInteractionState(
            InteractionStateMutation::default(),
        );
        document_resources::DocumentResourceHost::DidFailResource(
            &super::frame_resources::FrameResourceHost::For(&state.MainFrame().CurrentDocument().unwrap()),
            "",
            "",
        );
        assert_eq!(before, held(&state));
        assert_eq!(geometry(&state, node), expected);
    });
}
#[test]
fn actual_dom_change_flushes_style_before_synchronous_notification_reads_geometry() {
    crate::test_thread::run(|| {
        let state =
            state("<html><body><div id=b style='width:40px;height:20px'></div></body></html>");
        let node = id(&state, "b");
        assert_eq!(geometry(&state, node)[0].width, 40.);
        let before = held(&state);
        state.ApplyDOMMutation(
            &DOMMutation {
                mutation_type: DOMMutationType::kSetAttribute,
                target_node_id: node,
                name: "style".into(),
                value: "width:80px;height:20px".into(),
                ..Default::default()
            },
            // The mutation's synchronous notification callback is gone
            // (ApplyDOMMutation takes only the image dispatch); the geometry
            // read right after the mutation is the synchronous reader.
            &mut |_, _| panic!("unexpected image callback"),
        );
        assert_ne!(before, held(&state));
        assert_eq!(geometry(&state, node)[0].width, 80.);
    });
}

#[test]
fn paint_selector_attribute_mutations_preserve_resident_layout_geometry() {
    crate::test_thread::run(|| {
        let state = state(
            "<html><body><div id=b class=stable style='width:40px;height:20px'></div></body></html>",
        );
        let node = id(&state, "b");
        let expected = geometry(&state, node);
        let before = held(&state);
        state.ApplyDOMMutation(
            &DOMMutation {
                mutation_type: DOMMutationType::kSetAttribute,
                target_node_id: node,
                name: "class".into(),
                value: "stable".into(),
                ..Default::default()
            },
            &mut |_, _| panic!("unexpected image callback"),
        );
        assert_eq!(before, held(&state));
        assert_eq!(geometry(&state, node), expected);
        state.ApplyDOMMutation(
            &DOMMutation {
                mutation_type: DOMMutationType::kSetAttribute,
                target_node_id: node,
                name: "data-active".into(),
                value: "true".into(),
                ..Default::default()
            },
            &mut |_, _| panic!("unexpected image callback"),
        );
        assert_eq!(before, held(&state));
        assert_eq!(geometry(&state, node), expected);
    });
}

#[test]
fn changed_scroll_animation_viewport_font_and_image_invalidate_layout() {
    crate::test_thread::run(|| {
        let state = state(
            "<html><body><div id=s style='width:80px;height:20px;overflow:hidden'><div id=b style='width:40px;height:100px'></div></div></body></html>",
        );
        let scroller = id(&state, "s");
        let node = id(&state, "b");
        let y = geometry(&state, node)[0].y;
        state.MainFrame().SetScrollOffset(ScrollMutation {
            target_node_id: scroller,
            offset: Offset { x: 0., y: 10. },
            scroll_type:
                layout_style::style::scroll_enums::mojom::blink::ScrollType::kProgrammatic,
        });
        assert!(layout_invalidated(&state));
        assert_eq!(geometry(&state, node)[0].y, y - 10.);
        state.MainFrame().ApplyAnimationTick(AnimationTick {
            monotonic_time: 1.,
            samples: vec![AnimationStyleSample {
                node_id: node,
                effect_id: 1,
                declarations: style::ParseCSSDeclarationList("width:70px"),
                ..Default::default()
            }],
            ..Default::default()
        });
        assert!(layout_invalidated(&state));
        let _ = geometry(&state, node);
        state.ResizeLayoutViewport(ViewportMutation {
            size: Size {
                width: 400.,
                height: 200.,
            },
        });
        assert!(layout_invalidated(&state));
        let _ = geometry(&state, node);
        // FontFaceCache::Add of a loaded face, as the fetcher applies it.
        {
            let engine = main_document(&state).FontEngine().expect("main Document FontCache");
            let font = engine.with_mut(|engine| engine.ResolvedFaces())[0].clone();
            engine.with_mut(|engine| {
                use font_engine::mutation::{FontFaceState, FontMutation, FontRule};
                engine
                    .Apply(FontMutation::UpsertRule(FontRule {
                        id: 1,
                        family: font.family.clone(),
                        state: FontFaceState::Ready(font),
                    }))
                    .expect("source FontFaceCache mutation");
            });
        }
        let invalidation = main_document(&state).document.borrow_mut().FontsNeedUpdate();
        state.MainFrame().ApplyInvalidation(invalidation);
        assert!(layout_invalidated(&state));
        assert!(
            !styles_resolved(&state),
            "web-font completion must recompute font-relative ch/ex/cap/ic lengths"
        );
        assert!(main_document(&state).document.borrow().GetStyleImpact().layout);
        assert!(
            !main_document(&state)
                .document
                .borrow()
                .GetDocument()
                .StyleState()
                .layout_inputs_require_tree,
            "font completion invalidates text geometry without rebuilding the resident tree"
        );
        let _ = geometry(&state, node);
        assert!(styles_resolved(&state));
        let invalidation = dom::image_resource::ImageNotifyFinished(
            &mut main_document(&state).document.borrow_mut(),
            &mut Default::default(),
            "fixture.png".into(),
            PaintImage {
                id: 800,
                width: 2,
                height: 3,
                resolution_scale: 1.,
                content: image_resource::PaintImageContent::bitmap(vec![255; 24]),
                ..Default::default()
            },
            None,
        );
        state.MainFrame().ApplyInvalidation(invalidation);
        assert!(layout_invalidated(&state));
    });
}
struct NoNetwork;
impl loader::network::URLLoader for NoNetwork {
    fn Load(
        &mut self,
        _: &loader::network::URLRequest,
    ) -> std::io::Result<Box<dyn loader::network::URLLoadOperation>> {
        Err(std::io::Error::other("unexpected fixture network request"))
    }
}
#[test]
fn completed_frame_retains_layout_output_without_a_second_measurement_layout() {
    crate::test_thread::run(|| {
        let mut page = page_for(
            "<html><body><div id=b style='width:40px;height:20px'></div></body></html>",
            None,
        );
        assert!(page.HasPresentedFrame(), "completed frame");
        assert!(main_document(&page.state).layout.borrow().Query().Output().is_some());
        let node = id(&page.state, "b");
        assert_eq!(geometry(&page.state, node)[0].width, 40.);
        // An effective CSSOM change must still invalidate the shared frame.
        page.state
            .MainFrame()
            .AddParsedStyleSheet(document_resources::CSSOMMutation {
                style_sheet: style::ParseCSS("#b {width:42px!important}"),
                base_url: "https://fixture.test/".into(),
            });
        assert!(!styles_resolved(&page.state));
        assert_eq!(geometry(&page.state, node)[0].width, 42.);
    });
}
#[test]
fn style_write_geometry_and_frame_share_source_layout_and_match_fresh_pixels() {
    crate::test_thread::run(|| {
        let mut page = page_for(
            "<html><body style='margin:0'><div id=b style='width:40px;height:20px;background:red'></div></body></html>",
            None,
        );
        assert_eq!(main_document(&page.state).full_layout_lifecycles.get(), 1);
        let node = id(&page.state, "b");
        page.state.ApplyDOMMutation(
            &DOMMutation {
                mutation_type: DOMMutationType::kSetAttribute,
                target_node_id: node,
                name: "style".into(),
                value: "width:80px;height:20px;background:blue".into(),
                ..Default::default()
            },
            &mut |_, _| {},
        );
        assert_eq!(geometry(&page.state, node)[0].width, 80.);
        let measured = held(&page.state);
        assert_eq!(main_document(&page.state).full_layout_lifecycles.get(), 2);
        page.Lifecycle().UpdateFrameIfNeeded().unwrap();
        assert_eq!(
            main_document(&page.state).full_layout_lifecycles.get(),
            2,
            "the CSSOM query already updated native layout"
        );
        assert_eq!(measured, held(&page.state));
        let actual = crate::paint_artifact_raster::RasterizePaintArtifactTransparent(
            &page.CurrentPaintArtifact().unwrap(),
            320,
            200,
        );
        // Obtain the comparison from a fresh resident native tree, not a second
        // paint of the reused fragment snapshot.
        let mut owner = html_parser::html_parser::ParseHTML(
            "<html><body style='margin:0'><div id=b style='width:80px;height:20px;background:blue'></div></body></html>",
        );
        crate::page::lifecycle::test_support::ResolveLayoutStyles(&mut owner, &constraints());
        let mut layout_engine = crate::LayoutEngine::new(&crate::CreateLayoutRegistry());
        crate::page::lifecycle::test_support::LayoutPersistentDocument(
            &mut layout_engine,
            &mut owner,
            &dom::UserInteractionState::default(),
            &constraints(),
        );
        let expected = crate::page::lifecycle::test_support::RasterizeCurrentLayout(
            &layout_engine,
            owner.GetDocument(),
            320,
            200,
        );
        assert_eq!(
            actual, expected,
            "geometry-to-frame reuse must render the fresh updated document"
        );
    });
}

#[test]
fn opacity_queries_retain_geometry_but_frame_exports_current_paint() {
    crate::test_thread::run(|| {
        let mut page = page_for(
            "<html><body style='margin:0'><div id=b style='width:40px;height:20px;background:red;opacity:.3'></div></body></html>",
            None,
        );
        let node = id(&page.state, "b");
        let before = geometry(&page.state, node);
        let original = held(&page.state);
        for opacity in [".4", ".5", ".6"] {
            page.state.ApplyDOMMutation(
                &DOMMutation {
                    mutation_type: DOMMutationType::kSetAttribute,
                    target_node_id: node,
                    name: "style".into(),
                    value: format!("width:40px;height:20px;background:blue;opacity:{opacity}"),
                    ..Default::default()
                },
                &mut |_, _| {},
            );
            assert_eq!(geometry(&page.state, node), before);
            assert_eq!(original, held(&page.state));
            assert_eq!(
                main_document(&page.state).full_layout_lifecycles.get(),
                1,
                "paint-only writes must not rebuild query geometry"
            );
        }
        page.Lifecycle().UpdateFrameIfNeeded().unwrap();
        assert_eq!(
            main_document(&page.state).full_layout_lifecycles.get(),
            1,
            "paint-only style must export current paint without rerunning layout"
        );
        let actual = crate::paint_artifact_raster::RasterizePaintArtifactTransparent(
            &page.CurrentPaintArtifact().unwrap(),
            320,
            200,
        );
        let mut owner = html_parser::html_parser::ParseHTML(
            "<html><body style='margin:0'><div id=b style='width:40px;height:20px;background:blue;opacity:.6'></div></body></html>",
        );
        crate::page::lifecycle::test_support::ResolveLayoutStyles(&mut owner, &constraints());
        let mut layout_engine = crate::LayoutEngine::new(&crate::CreateLayoutRegistry());
        crate::page::lifecycle::test_support::LayoutPersistentDocument(
            &mut layout_engine,
            &mut owner,
            &dom::UserInteractionState::default(),
            &constraints(),
        );
        assert_eq!(
            actual,
            crate::page::lifecycle::test_support::RasterizeCurrentLayout(
            &layout_engine,
            owner.GetDocument(),
            320,
            200,
        )
        );
    });
}

#[test]
fn page_scale_constraints_resize_fixed_objects_without_resizing_css_layout() {
    crate::test_thread::run(|| {
        let page = state(r#"<!doctype html>
            <meta name="viewport" content="width=device-width,initial-scale=1">
            <body style="margin:0">
            <div id="wide" style="width:640px;height:1000px"></div>
            <div id="fixed" style="position:fixed;inset:0 0 auto;height:30px"></div>"#);
        page.visual_viewport.constraints.borrow_mut().Resize(Size { width: 320., height: 200. });
        let fixed = id(&page, "fixed");
        assert_eq!(geometry(&page, fixed)[0].width, 640.);
        assert_eq!(page.visual_viewport.zoom.borrow().Scale(), 1.);
        assert_eq!(page.visual_viewport.zoom.borrow().Settings().minimum_scale, 0.5);

        page.ApplyDOMMutation(
            &DOMMutation {
                mutation_type: DOMMutationType::kSetAttribute,
                target_node_id: id(&page, "wide"),
                name: "style".into(),
                value: "width:800px;height:1000px".into(),
                ..Default::default()
            },
            &mut |_, _| panic!("unexpected image callback"),
        );
        assert_eq!(geometry(&page, fixed)[0].width, 800.);
        assert_eq!(page.MainFrame().View().layout_size.get().width, 320.);
        assert_eq!(page.visual_viewport.zoom.borrow().Settings().minimum_scale, 0.4);
    });
}

#[test]
fn scroll_target_follows_the_visual_viewport_over_a_short_horizontal_scroller() {
    crate::test_thread::run(|| {
        let page = state(r#"<!doctype html><body style="margin:0;height:800px">
            <pre id="code" style="margin:40px 0 0 80px;width:120px;height:32px;overflow:auto"><span style="display:block;width:600px">code</span></pre>"#);
        let root = frame_view_host::FrameViewHost::Binding(page.MainFrame()).unwrap();
        let hit = |x, y| page.InteractionEngine().unwrap().Query()
            .ScrollableContainerAt(&root, gfx::PointF::new(x, y)).unwrap();
        let outer = hit(100., 110.);
        let code = hit(100., 56.);
        assert!(code.is_some() && code != outer);

        page.0.SetViewportInsets(ViewportInsets { top: 62, ..Default::default() });
        assert_eq!(hit(100., 118.), code);
        assert_eq!(hit(100., 144.), outer);

        // At 2x with visual offset (70, 20), frame point (100, 56)
        // appears at widget point (60, 134), below the same top inset.
        {
            let mut zoom = page.visual_viewport.zoom.borrow_mut();
            let mut settings = zoom.Settings();
            settings.maximum_scale = 2.;
            zoom.SetScaleAndSettings(2., settings);
            zoom.ApplyVisualOffsetDelta(gfx::Vector2dF::new(70., 20.));
        }
        assert_eq!(hit(60., 134.), code);
        assert_eq!(hit(60., 178.), outer);
    });
}
