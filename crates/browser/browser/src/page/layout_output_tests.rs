use layout::lifecycle::PaintInputScope as _;
use layout::testing::ResidentLayoutTree;
use super::*;
mod document_assembly;
mod document_branches;
mod engine_lifecycle;
mod style_branches;
mod loader_assembly;
mod layout_geometry;
#[cfg(feature = "inline_layout")]
mod layout_svg;
mod layout_packages;
mod queries;
mod layout_paint;
mod pre_paint;
mod interaction_components;
use crate::page::{Page, WebViewClient, WebLocalFrameClient, PageState};
use dom::dom_mutation::{DOMMutation, DOMMutationType};
use layout::values::{Offset, PaintImage, Size};
use animation::{AnimationStyleSample, AnimationTick};
use document::ScrollMutation;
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
fn main_document(state: &PageState) -> DocumentEngines {
    state.MainFrame().CurrentDocument().expect("the main frame has a current Document")
}
pub(super) fn id(state: &PageState, name: &str) -> u64 {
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
    let _ = state.UpdateStyleAndLayoutForFrame(state.MainFrame().state.Identity());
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
    document.Lifecycle().GetState() >= dom::document_lifecycle::LifecycleState::StyleClean
        && !document.Query().HasStyleChanges()
}
fn geometry(state: &PageState, id: u64) -> Vec<PaintRect> {
    update_style_and_layout(state);
    main_document(state)
        .Layout()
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
    state.MainFrame().layout_revision.get()
}
#[test]
fn preview_paints_without_installing_input_on_document_replacement() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        assert!(context.script.is_none());
        let rendering = PageRendering::default_in(&context.memory_allocator, context.options.fonts.render, None);
        let mut config = PageConfig::new(&context, 320., 200., rendering);
        config.scripts = ScriptConfig::Enabled;
        assert!(matches!(Page::new(config), Err(e) if e.kind() == io::ErrorKind::InvalidInput));

        let matching = Rc::new(engine_lifecycle::FixtureMatching::default());
        let components = crate::StyleComponents {
            style_sheets: Rc::new(crate::StyleSheetEngine::default()),
            invalidation: Rc::new(crate::StyleInvalidationEngine::default()),
            recalc: Rc::new(crate::StyleRecalcEngine),
            resolver: Rc::new(crate::StyleResolverEngine::default()),
            container_query: Rc::new(crate::ContainerQueryEngine::default()),
            matching: matching.clone(),
        };
        let engines = DocumentEngines::default_in(&context.memory_allocator, components.clone());
        let frames = Rc::new(RefCell::new(Vec::new()));
        *engines.animation.borrow_mut() = engine_lifecycle::with_frame_log(frames.clone());
        let rendering = PageRendering::new(
            engines,
            std::rc::Rc::new(crate::DocumentParserEngine::default()),
            crate::page_resource_fetch_engine(),
            crate::page_decode_engine(Default::default()),
            None,
            None,
            Some(default_page_paint(&context.memory_allocator, components)),
            Some(Box::new(default_page_compositor(&context.memory_allocator, context.options.fonts.render))),
            None,
            None,
        );
        let mut preview = Page::new(PageConfig::new(&context, 320., 200., rendering)).unwrap();
        assert!(preview.state.InteractionEngine().is_none());
        assert!(preview.MainDocument().window_bindings.get().is_none());
        assert!(preview.MainFrame().GetEventHandlerRegistry().is_none());
        assert!(preview.TouchInput().is_none());
        assert!(preview.state.RootInteraction().is_none());
        let engine = Box::new(interaction::InteractionEngine::default());
        let identity = std::ptr::from_ref(engine.as_ref()).cast::<()>();
        let rendering = PageRendering::default_in(
            &context.memory_allocator,
            context.options.fonts.render,
            Some(InteractionModule::new(engine)),
        );
        let mut reference = Page::new(PageConfig::new(&context, 320., 200., rendering)).unwrap();
        assert_eq!(identity, std::ptr::from_ref(reference.state.InteractionEngine().unwrap()).cast::<()>());
        assert!(reference.TouchInput().is_some());

        let mut last_png = None;
        for (sequence, color) in [(1, "red"), (2, "blue")] {
            // An empty box distinguishes the selected matcher from the default
            // on both documents without changing the painted pixels.
            let html = format!("<!doctype html><style>#host{{height:13px}}</style>\
                <body style='margin:0'><div id=b style='width:80px;height:20px;background:{color}'></div>\
                <div id=host></div>\
                <img style='position:absolute;left:0;top:30px' width=8 height=8 src=\"data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='8' height='8'%3E\
                %3Cstyle%3E%23host%7Bfill:{color}%7Drect%7Banimation:hold%201s%20infinite%7D@keyframes%20hold%7Bfrom%7Bopacity:1%7Dto%7Bopacity:1%7D%7D%3C/style%3E\
                %3Crect id='host' width='8' height='8' fill='{color}'/%3E%3C/svg%3E\">");
            frames.borrow_mut().clear();
            matching.filtered.borrow_mut().clear();
            preview.ParseDocumentSource(&html).unwrap();
            reference.ParseDocumentSource(&html).unwrap();
            let now = std::time::Instant::now();
            let interval = std::time::Duration::from_millis(16);
            for page in [&mut preview, &mut reference] {
                page.RunTask().unwrap();
                for _ in 0..16 {
                    if !page.IsLoading() {
                        break;
                    }
                    page.RunTask().unwrap();
                }
                assert!(!page.IsLoading());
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
            for (page, filtered) in [(&preview, true), (&reference, false)] {
                let host = id(&page.state, "host");
                let owner = page.Document();
                let tree = owner.GetDocument();
                let host = tree.ResolvedStyleFor(tree.FindNodeById(host).unwrap()).unwrap();
                let height = host.ComputedStyle().unwrap().Height();
                if filtered {
                    assert!(height.IsAuto());
                } else {
                    assert_eq!(height.Pixels(), 13.);
                }
            }
            let wheel = interaction::input_events::InputEvent::Wheel(Default::default());
            assert_eq!(preview.Dispatch(&wheel).unwrap_err().kind(), io::ErrorKind::Unsupported);
            assert_eq!(preview.QueueFrameInput(wheel, std::time::Instant::now(), 1)
                .unwrap_err().kind(), io::ErrorKind::Unsupported);
            assert!(preview.TakeDispatchedFrameInputs().is_empty());
            let png = crate::RenderPagePng(&mut preview, 320, 200).unwrap();
            assert!(png == crate::RenderPagePng(&mut reference, 320, 200).unwrap());
            // Both the frame and its newly decoded SVG used the same service.
            let root = preview.Document().GetDocument().RootHandle();
            let matched = matching.filtered.borrow();
            assert!(matched.contains(&root));
            assert!(matched.iter().any(|&doc| doc != root), "SVG must use the selected matcher");
            assert!(frames.borrow().contains(&(0, 0)), "SVG must advance the selected clock");
            assert!(frames.borrow().contains(&(1, sequence)), "Page must advance the selected clock");
            assert!(super::web_animations::CreateFrameAnimationHost(&preview.MainDocument()).is_none());
            assert_ne!(last_png.as_ref(), Some(&png), "replacement Document must repaint");
            last_png = Some(png);
        }
    });
}

fn navigation_engines() -> PageRendering {
    PageRendering::new(
        DocumentEngines::new(
            Rc::new(DocumentEngine::default()), None, None,
            Box::new(crate::AnimationEngine::WithoutScript()),
        ),
        std::rc::Rc::new(crate::DocumentParserEngine::default()),
        crate::page_resource_fetch_engine(),
        crate::page_decode_engine(Default::default()),
        None,
        None,
        None, None, None,
        None,
    )
}

fn styled_engines() -> PageRendering {
    let mut rendering = navigation_engines();
    let style = crate::style_instances(rendering.initial.document.arena(), Default::default());
    rendering.initial.SetTestStyle(style);
    rendering
}

fn layout_engines() -> PageRendering {
    let mut rendering = styled_engines();
    rendering.initial.SetTestLayout(crate::layout_instances(crate::CreateLayoutRegistry(), Default::default()));
    rendering
}

#[test]
fn page_rendering_keeps_standalone_parsing_independent_and_checks_dependencies() {
    crate::test_thread::run(|| {
        let doc = parse_html("<title>standalone</title><p>body");
        assert_eq!(doc.borrow().GetDocument().Title(), "standalone");

        let context = crate::BrowserContext::with_script_provider(None);
        let mut without_style = PageRendering::default_in(&context.memory_allocator, context.options.fonts.render, None);
        without_style.initial.style = None;
        let mut without_layout = PageRendering::default_in(&context.memory_allocator, context.options.fonts.render, None);
        without_layout.initial.layout = None;
        let mut without_paint = PageRendering::default_in(&context.memory_allocator, context.options.fonts.render, None);
        without_paint.paint = None;
        let mut snapshot = PageRendering::default_in(&context.memory_allocator, context.options.fonts.render, None)
            .with_synchronous_engines(crate::SynchronousEngines::new(Default::default()));
        snapshot.compositor = Some(Box::new(crate::SnapshotCompositor));
        for rendering in [without_style, without_layout, without_paint, snapshot] {
            let config = PageConfig::new(&context, 320., 200., rendering);
            assert!(
                matches!(Page::new(config), Err(e) if e.kind() == io::ErrorKind::InvalidInput)
            );
        }
    });
}

#[test]
fn page_rejects_an_already_bound_fetcher_before_any_request() {
    crate::test_thread::run(|| {
        use loader::fetch::{decode::default_decode_engine, ResourceFetchContext};
        let context = crate::BrowserContext::with_script_provider(None);
        let transport = context.default_page_loader(&[], None).unwrap();
        let mut fetcher = crate::page_resource_fetch_engine();
        fetcher.BindContext(ResourceFetchContext::new(
            transport.clone(),
            default_decode_engine(Default::default()),
            "https://previous.invalid/".into(),
            Default::default(),
        )).unwrap();
        let rendering = PageRendering {
            fetcher,
            transport: Some(transport.clone()),
            ..navigation_engines()
        };
        let page = Page::new(PageConfig::new(&context, 320., 200., rendering));
        assert!(matches!(page, Err(e) if e.kind() == io::ErrorKind::InvalidInput
            && e.to_string().contains("one document")));
        assert_eq!(Rc::strong_count(&transport), 1);
    });
}

#[test]
fn navigation_shares_the_loader_dom_without_visual_services() {
    crate::test_thread::run(|| {
        struct MainRequestsOnly(loader::network::DefaultURLLoader, usize);
        impl URLLoader for MainRequestsOnly {
            fn Load(
                &mut self,
                req: &URLRequest,
            ) -> io::Result<Box<dyn loader::network::URLLoadOperation>> {
                assert!(
                    req.url.starts_with("data:text/html,"),
                    "unexpected request {}",
                    req.url
                );
                self.1 += 1;
                self.0.Load(req)
            }
        }
        let context = crate::BrowserContext::with_script_provider(None);
        let transport = Rc::new(RefCell::new(MainRequestsOnly(
            loader::network::DefaultURLLoader::new(context.network.clone()).unwrap(),
            0,
        )));
        let supplied: Rc<RefCell<dyn URLLoader>> = transport.clone();
        let rendering = PageRendering {
            transport: Some(supplied.clone()),
            ..navigation_engines()
        };
        assert!(Rc::ptr_eq(rendering.transport.as_ref().unwrap(), &supplied));
        drop(supplied);
        let mut page = Page::new(PageConfig::new(&context, 320., 200., rendering)).unwrap();
        assert!(page.MainDocument().style.is_none());
        assert!(!page.HasStyle() && !page.HasRendering());
        assert_eq!(
            page.UpdateStyle().unwrap_err().kind(),
            io::ErrorKind::Unsupported
        );
        for title in ["first", "second"] {
            let previous = page.MainDocument();
            let url = format!("data:text/html,%3Ctitle%3E{title}%3C/title%3E%3Clink%20rel=stylesheet%20href='https://example.invalid/a.css'%3E%3Cscript%3Eignored()%3C/script%3E%3Cdiv%20id=target%20style='width:30px'%3E%3C/div%3E");
            page.Navigate(&url).unwrap();
            for _ in 0..100 {
                page.RunTask().unwrap();
                if !page.IsLoading() {
                    break;
                }
            }
            assert!(page.HasCommittedDocument() && !page.IsLoading());
            assert!(!Rc::ptr_eq(&previous.clients, &page.MainDocument().clients));
            assert_eq!(page.Title(), title);
            page.ResizeViewport(480., 300., 1.).unwrap();
            assert!(page.MainDocument().FontEngine().is_none());
            assert!(page.MainDocument().style.is_none() && page.MainDocument().layout.is_none());
            assert!(!page.MemoryDiagnostics().styles_resolved);
            let handle = id(&page.state, "target");
            let doc = page.Document();
            let tree = doc.GetDocument();
            assert!(tree
                .ResolvedStyleFor(tree.FindNodeById(handle).unwrap())
                .is_none());
        }
        page.ParseDocument("<title>中</title><script>ignored()</script><img src='https://example.invalid/a.png'><p id=after>", 2, 1).unwrap();
        assert_eq!(page.Title(), "中");
        id(&page.state, "after");
        assert_eq!(transport.borrow().1, 2);
        drop(page);
        assert_eq!(Rc::strong_count(&transport), 1);
    });
}

#[test]
fn initial_engines_are_the_supplied_instances_and_commits_replace_them() {
    use document::engine::IDocumentEngine as _;
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let document = Rc::new(DocumentEngine::default());
        let (style, new_style, inputs) = crate::style_instances(document.arena(), Default::default());
        let (layout, create) = crate::layout_instances(crate::CreateLayoutRegistry(), Default::default());
        let animation: Box<dyn crate::IAnimationEngine> =
            Box::new(crate::AnimationEngine::WithoutScript());
        let initial = std::ptr::from_ref(animation.as_ref());
        let rendering = PageRendering::new(
            DocumentEngines::new(document.clone(), Some((style.clone(), new_style, inputs)), Some((layout.clone(), create)), animation),
            std::rc::Rc::new(crate::DocumentParserEngine::default()),
            crate::page_resource_fetch_engine(),
            crate::page_decode_engine(Default::default()),
            None,
            None,
            None, None, None,
            None,
        );
        let mut page = Page::new(PageConfig::new(&context, 320., 200., rendering)).unwrap();
        let first = page.MainDocument();
        assert!(std::ptr::addr_eq(first.document.as_ref(), document.as_ref()));
        assert!(std::ptr::addr_eq(first.Style(), style.as_ref()));
        assert!(std::ptr::addr_eq(first.Layout(), layout.as_ref()));
        assert!(std::ptr::addr_eq(first.animation.borrow().as_ref(), initial));
        assert!(first.FontEngine().is_some());
        for title in ["first", "second"] {
            let previous = page.MainDocument();
            page.state.MainFrame().ApplyAnimationTick(AnimationTick {
                monotonic_time: 42., ..Default::default()
            });
            page.ParseDocumentSource(&format!("<title>{title}</title>")).unwrap();
            assert_eq!(page.Title(), title);
            let current = page.MainDocument();
            assert!(!Rc::ptr_eq(&previous.document, &current.document));
            assert_eq!(previous.animation.borrow().LastTime(), 42.);
            assert_eq!(current.animation.borrow().LastTime(), 0.);
            assert!(!std::ptr::eq(previous.Style(), current.Style()));
            assert!(!Rc::ptr_eq(previous.layout.as_ref().unwrap(), current.layout.as_ref().unwrap()));
            assert!(current.Style().borrow().Query().BelongsTo(current.document.borrow().GetDocument()));
            assert!(previous.Style().borrow().Query().IsDetached());
            assert!(previous.FontEngine().is_none());
            assert!(matches!(previous.Style().borrow_mut().RecalcStyle(), Err(style::DocumentStyleError::DetachedDocument)));
        }
    });
}

#[test]
fn rejected_style_owner_is_not_silently_replaced() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut rendering = styled_engines();
        rendering.initial.document = Rc::new(DocumentEngine::default());
        let result = Page::new(PageConfig::new(&context, 320., 200., rendering));
        assert!(matches!(result, Err(e) if e.kind() == io::ErrorKind::InvalidInput));
    });
}

#[test]
fn stale_replacement_engines_leave_the_current_document_attached() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut stale_style = navigation_engines();
        let (style, _, inputs) = crate::style_instances(stale_style.initial.document.arena(), Default::default());
        stale_style.initial.SetTestStyle((style.clone(), Rc::new(move |_, _| style.clone()), inputs));
        let mut stale_layout = styled_engines();
        let (layout, _) = crate::layout_instances(crate::CreateLayoutRegistry(), Default::default());
        stale_layout.initial.SetTestLayout((layout.clone(), Rc::new(move |_| layout.clone())));
        for rendering in [stale_style, stale_layout] {
            let mut page = Page::new(PageConfig::new(&context, 320., 200., rendering)).unwrap();
            let previous = page.MainDocument();
            let error = page.ParseDocumentSource("<title>rejected</title>").unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
            assert!(Rc::ptr_eq(&previous.clients, &page.MainDocument().clients));
            assert!(!previous.Style().borrow().Query().IsDetached());
            page.UpdateStyle().unwrap();
        }
    });
}

#[test]
fn page_keeps_the_selected_xhr_across_windows() {
    use loader::fetch::xhr_transport::{
        XMLHttpRequestData, XMLHttpRequestOperation, XMLHttpRequestTransport, XMLHttpResponseData,
    };

    struct Selected(Rc<RefCell<Vec<String>>>);
    struct Reply(Option<XMLHttpResponseData>);

    impl XMLHttpRequestOperation for Reply {
        fn Poll(&mut self) -> io::Result<Option<XMLHttpResponseData>> {
            Ok(self.0.take())
        }
    }

    impl XMLHttpRequestTransport for Selected {
        fn Start(
            &mut self,
            request: &XMLHttpRequestData,
        ) -> io::Result<Box<dyn XMLHttpRequestOperation>> {
            let mut calls = self.0.borrow_mut();
            calls.push(request.url.clone());
            let response = XMLHttpResponseData {
                status: 200,
                final_url: request.url.clone(),
                mime_type: "text/plain".into(),
                body: format!("reply-{}", calls.len()).into_bytes(),
                ..Default::default()
            };
            Ok(Box::new(Reply(Some(response))))
        }
    }

    crate::test_thread::run(|| {
        let calls = Rc::new(RefCell::new(Vec::new()));
        let context = crate::BrowserContext::default();
        let allocator = context.memory_allocator.child("Page");
        let rendering = PageRendering {
            xhr: Some(Box::new(Selected(calls.clone()))),
            ..PageRendering::default_in(&allocator, context.options.fonts.render, Some(crate::InteractionModule::default()))
        };
        let mut config = PageConfig::new(&context, 320., 200., rendering);
        config.allocator = Some(allocator);
        config.scripts = crate::ScriptConfig::Enabled;
        let mut page = Page::new(config).unwrap();
        for turn in 1..=2 {
            page.Navigate(&format!(
                "data:text/html,%3Ctitle%3Epage-{turn}%3C/title%3E"
            ))
            .unwrap();
            for _ in 0..100 {
                page.RunTask().unwrap();
                if !page.IsLoading() {
                    break;
                }
            }
            assert_eq!(page.Title(), format!("page-{turn}"));
            let script = format!(
                "const req = new XMLHttpRequest();
                 req.open('GET', 'https://example.test/{turn}');
                 req.onload = () => {{ document.title = req.responseText }};
                 req.send()"
            );
            assert!(page.Evaluate(&script, "xhr").unwrap().Succeeded());
            let expected = format!("reply-{turn}");
            for _ in 0..100 {
                page.RunTask().unwrap();
                if page.Title() == expected {
                    break;
                }
            }
            assert_eq!(page.Title(), expected);
        }
        assert_eq!(
            &*calls.borrow(),
            &["https://example.test/1", "https://example.test/2"]
        );
        drop(page);
        assert_eq!(Rc::strong_count(&calls), 1);
    });
}

#[test]
fn committed_pipeline_drives_scripts_after_navigation() {
    crate::test_thread::run(|| {
        let loader = Rc::new(loader_assembly::ObservedLoader::default());
        let context = crate::BrowserContext::default();
        let allocator = context.memory_allocator.child("Page");
        let rendering = loader.install(PageRendering::default_in(
            &allocator, context.options.fonts.render, Some(crate::InteractionModule::default()),
        ));
        let mut config = PageConfig::new(&context, 320., 200., rendering);
        config.allocator = Some(allocator);
        config.scripts = crate::ScriptConfig::Enabled;
        config.client = Some(Rc::new(RefCell::new(loader_assembly::Client(loader.clone()))));
        let mut page = Page::new(config).unwrap();
        let main = loader.frames.borrow()[0].clone();
        for title in ["first", "second"] {
            let before = main.script_turns.get();
            page.Navigate(&format!(
                "data:text/html,%3Cscript%3Edocument.title='{title}'%3C/script%3E"
            ))
            .unwrap();
            for _ in 0..100 {
                page.RunTask().unwrap();
                if !page.IsLoading() && main.script_turns.get() > before {
                    break;
                }
            }
            assert!(!page.IsLoading());
            assert_eq!(page.Title(), title);
            assert!(main.script_turns.get() > before);
            assert!(main.owns_frame(page.state.MainFrameLoader()));
        }
        assert_eq!(&*main.pumped.borrow(), &[1, 2]);
        assert_eq!(main.pipeline_drops.get(), 1);
        drop(page);
        assert_eq!(main.pipeline_drops.get(), 2);
    });
}

#[test]
fn page_rejects_shared_frame_loader_before_binding() {
    crate::test_thread::run(|| {
        struct Client(Rc<dyn loader::IFrameLoaderEngine>);
        impl WebViewClient for Client {
            fn DidEventHandlerChromeEffect(&mut self, _: EventHandlerChromeEffect) {}
            fn TakeFrameLoader(&mut self, _: u64) -> Option<Rc<dyn loader::IFrameLoaderEngine>> {
                Some(self.0.clone())
            }
        }
        impl WebLocalFrameClient for Client {}
        let context = crate::BrowserContext::with_script_provider(None);
        let loader = Rc::new(loader::FrameLoader::default());
        let mut config = PageConfig::new(&context, 320., 200., navigation_engines());
        config.client = Some(Rc::new(RefCell::new(Client(loader.clone()))));
        assert!(matches!(Page::new(config), Err(e)
            if e.to_string().contains("InitialLocalFrameDocument")));
        assert_eq!(Rc::strong_count(&loader), 1);
    });
}

#[test]
fn navigation_reaches_child_frames() {
    crate::test_thread::run(|| {
        let loader = Rc::new(loader_assembly::ObservedLoader::default());
        let context = crate::BrowserContext::with_script_provider(None);
        let rendering = loader.install(navigation_engines());
        let mut config = PageConfig::new(&context, 320., 200., rendering);
        config.client = Some(Rc::new(RefCell::new(loader_assembly::Client(loader.clone()))));
        let mut page = Page::new(config).unwrap();
        // The browser asks for advertised formats before the initial fetch
        // context is bound. The installed bitmap handles both queries.
        assert!(loader.bitmap_queries.get() >= 2);
        assert_eq!(loader.frames.borrow().len(), 1);
        let main = loader.frames.borrow()[0].clone();
        let frame = page.state.MainFrameLoader().clone();
        assert!(main.owns_frame(&frame));
        let initial = frame.DocumentOwners();
        // A rejected open has to reach the frame's failure handler. Retrying
        // on the same instance must replace its owners and clear the failure.
        main.reject_open.set(true);
        assert!(page.Navigate("data:text/html,rejected").is_err());
        assert_eq!(page.LoadingFailure().as_deref(), Some("rejected open"));
        assert!(!page.IsLoading());
        assert_eq!(main.failures.get(), 1);
        assert_eq!(main.starts.get(), 1);
        assert_eq!(main.pumps.get(), 0);
        page.Navigate(
            "data:text/html,%3Ciframe%20srcdoc=%22%3Ctitle%3Echild%3C/title%3E%22%3E%3C/iframe%3E",
        )
        .unwrap();
        for _ in 0..100 {
            page.RunTask().unwrap();
            if !page.IsLoading() && page.state.MainFrame().FramesInTreeOrder().len() == 2 {
                break;
            }
        }
        let frames = page.state.MainFrame().FramesInTreeOrder();
        assert_eq!(frames.len(), 2);
        assert_eq!(loader.frames.borrow().len(), 2);
        // Main and child FrameFetchContexts select image types from the
        // same Page decoder. A child request reaches its injected codec.
        assert_eq!(loader.bitmap.borrow().strong_count(), 1);
        assert!(loader.bitmap_queries.get() > loader.fetches.created.get());
        let child_log = loader.frames.borrow()[1].clone();
        assert!(main.owns_frame(frames[0].Loader()));
        assert!(child_log.owns_frame(frames[1].Loader()));
        assert_eq!(main.admissions.get(), 0);
        assert!(child_log.admissions.get() > 0, "child admission must use its installed loader");
        assert!(!main.owns_frame(frames[1].Loader()));
        assert_eq!(&*main.pumped.borrow(), &[1]);
        assert_eq!(child_log.pumped.borrow().len(), 1);
        assert_eq!(&*main.selections.borrow(), &["text/html"]);
        let child_engine = frames[1].Loader().Query().Resources();
        let mut job = child_engine.Context().BeginImageDecode(
            vec![1].into(), "image/x-loader-observer",
            &image_resource::ContainerKey::new(1, 1, 1., 1.),
        ).unwrap();
        assert_eq!(job.poll().unwrap().err().unwrap().to_string(), "rejected bitmap");
        drop(child_engine);
        assert_eq!(main.initialized.get(), 0);
        assert_eq!(child_log.initialized.get(), 1);
        assert_eq!(child_log.frame_inits.get(), 1);
        assert_eq!(main.frame_inits.get(), 0);
        assert_eq!(child_log.supplied.get(), 0);
        assert!(child_log.resource_replies.get() > 0);
        assert_eq!(child_log.opens.get(), 0);
        assert_eq!(child_log.starts.get(), 0);
        assert_eq!(loader.fetches.streams.borrow().len(), 1);
        let child_context = frames[1].Loader().Query().Resources().Context().FetchContextDetachedState();
        let main_context = frame.Query().Resources().Context().FetchContextDetachedState();
        assert!(std::sync::Arc::ptr_eq(&main_context, &loader.fetches.streams.borrow()[0]));
        assert!(!std::sync::Arc::ptr_eq(&main_context, &child_context));
        assert!(!child_context.load(std::sync::atomic::Ordering::Acquire));
        assert_eq!(child_log.replacements.get(), 1);
        assert_eq!(&*child_log.about_bodies.borrow(), &["<title>child</title>"]);
        assert!(child_log.pumps.get() > 0);
        let pumps = main.pumps.get();
        let replacements = main.replacements.get();
        assert!(pumps > 0);
        assert_eq!(main.opens.get(), 2);
        assert!(main.advances.get() > 0 && main.resource_replies.get() > 0);
        assert!(page.LoadingFailure().is_none());
        assert!(!page.IsLoading());
        let committed = frame.DocumentOwners();
        assert!(!Rc::ptr_eq(&initial.navigation, &committed.navigation));
        assert!(Rc::ptr_eq(&committed.navigation, &frame.Query().DocumentOwners().navigation));
        assert!(!Rc::ptr_eq(&committed.navigation, &frames[1].Loader().GetDocumentLoader()));
        let child = frames[1].CurrentDocument().unwrap();
        assert!(child.style.is_none() && child.layout.is_none());
        assert_eq!(child.document.borrow().GetDocument().Title(), "child");
        // Initial blank and srcdoc each get their own resident parser.
        assert_eq!(child_log.parsers.borrow().len(), 2);
        assert_ne!(child_log.parsers.borrow()[0], child_log.parsers.borrow()[1]);
        assert_eq!(child_log.parsers.borrow()[1], child.document.borrow().GetDocument().RootHandle());
        assert_eq!(main.parsers.borrow().len(), 1);
        drop(child);
        drop(frames);

        // The main frame uses the split task-turn path. Request a stop
        // during Update, while the selected instance is already borrowed.
        main.stop_during_update.set(true);
        page.Navigate("data:text/html,stop").unwrap();
        page.RunTask().unwrap();
        assert_eq!(main.stops.get(), 1);
        assert_eq!(page.LoaderStatus(), loader::LoaderStatus::Stopped);
        // Fail one installed service at a time. Earlier failures must not
        // reach the selector, the HTML leaf or the document pump.
        for (reject, error, selections, parsers) in [
            (&main.reject_pipeline, "rejected pipeline", 1, 1),
            (&main.reject_selection, "rejected parser selection", 2, 1),
            (&main.reject_parser, "rejected parser", 3, 2),
        ] {
            reject.set(true);
            page.Navigate("data:text/html,denied").unwrap();
            for _ in 0..100 {
                if page.RunTask().is_err() || !page.IsLoading() {
                    break;
                }
            }
            assert_eq!(page.LoadingFailure().as_deref(), Some(error));
            assert!(!page.IsLoading());
            assert_eq!(main.selections.borrow().len(), selections);
            assert_eq!(main.parsers.borrow().len(), parsers);
            assert_eq!(main.pumps.get(), pumps);
            assert!(main.owns_frame(page.state.MainFrameLoader()));
        }
        page.Navigate("data:text/html,%3Ctitle%3Eagain%3C/title%3E").unwrap();
        for _ in 0..100 {
            page.RunTask().unwrap();
            if !page.IsLoading() {
                break;
            }
        }
        assert_eq!(page.Title(), "again");
        assert!(!page.IsLoading());
        assert_eq!(main.opens.get(), 7);
        assert_eq!(main.commits.get(), main.opens.get());
        assert!(main.owns_frame(page.state.MainFrameLoader()));
        // Only the first and final pipelines reached the document pump.
        assert_eq!(main.pipelines.get(), 5);
        assert_eq!(&*main.pumped.borrow(), &[1, main.pipelines.get()]);
        assert_eq!(main.pipeline_drops.get(), main.pipelines.get() - 1);
        assert_eq!(child_log.pipeline_drops.get(), child_log.pipelines.get());
        assert_eq!(main.starts.get(), main.opens.get());
        assert_eq!(main.replacements.get(), replacements + 5);
        assert_eq!(main.parsers.borrow().len(), 3);
        assert_eq!(main.parsers.borrow()[2], main_document(&page.state).document.borrow().GetDocument().RootHandle());
        assert!(main.pumps.get() > pumps);
        assert_eq!(main.stops.get(), 1);
        assert!(!Rc::ptr_eq(&committed.lifecycle, &frame.LifecycleState()));
        assert!(!committed.lifecycle.IsLoading());
        assert!(child_log.dropped.get() && child_log.document_dropped.get());
        assert!(child_context.load(std::sync::atomic::Ordering::Acquire));
        assert!(main_context.load(std::sync::atomic::Ordering::Acquire));
        assert!(frame.Query().Resources().Context().IsActive());
        drop(frame);
        drop(page);
        assert!(main.dropped.get() && main.document_dropped.get());
        assert_eq!(main.pipeline_drops.get(), main.pipelines.get());
        assert!(loader.bitmap.borrow().upgrade().is_none());
        assert_eq!(Rc::strong_count(&loader), 1);
        assert_eq!(loader.fetches.created.get(), loader.fetches.dropped.get());
    });
}

#[test]
fn layout_publishes_measurements_and_fragments_without_paint() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = Page::new(PageConfig::new(&context, 320., 200., layout_engines())).unwrap();
        assert!(page.HasStyle() && page.HasLayout());
        assert!(!page.HasPaint() && !page.HasRendering());
        for width in [43, 78] {
            page.ParseDocumentSource(&format!(
                "<!doctype html><div id=target style='width:{width}px;height:20px'></div>"
            ))
            .unwrap();
            let target = id(&page.state, "target");
            page.UpdateLayout(LayoutUpdateKind::Layout).unwrap();
            {
                let _lease = page.LeaseLayoutDocument().unwrap();
                let engine = page.TryGetLayoutEngine().unwrap();
                let query = engine.Query();
                let output = query.Output().unwrap();
                assert_eq!(
                    output.Node(target).unwrap().ClientRects()[0].width,
                    width as f64
                );
                assert!(engine.Fragments().is_none());
            }
            let count = page.FullLayoutLifecycleCount();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!(page.FullLayoutLifecycleCount(), count);
            assert!(page
                .TryGetLayoutEngine()
                .unwrap()
                .Fragments()
                .is_some());
            assert!(page.CurrentPaintArtifact().is_none());
            assert!(page.CurrentFrame().is_none());
            assert!(!page.RequestedMainFramePending());
        }
    });
}

#[test]
fn paint_records_without_a_compositor_and_reuses_the_page_engine() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        use paint::registry::{ITextPainter, PaintInfo, PaintObject};
        use std::sync::atomic::{AtomicUsize, Ordering};

        struct CountingTextPainter(Arc<AtomicUsize>, Box<dyn ITextPainter>);
        impl ITextPainter for CountingTextPainter {
            fn PaintText(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>) {
                self.0.fetch_add(1, Ordering::Relaxed);
                self.1.PaintText(node, info);
            }
            fn PaintTextCombine(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>) {
                self.1.PaintTextCombine(node, info);
            }
            fn PaintBackplate(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>) {
                self.1.PaintBackplate(node, info);
            }
        }

        let mut painters = paint::registry::PainterRegistry::default();
        paint::registry::RegisterBox(&mut painters);
        paint::registry::RegisterInline(&mut painters);
        paint::registry::RegisterText(&mut painters);
        let calls = Arc::new(AtomicUsize::new(0));
        let inner = painters.text.take().unwrap();
        painters.text = Some(Box::new(CountingTextPainter(calls.clone(), inner)));
        let paint = Rc::new(RefCell::new(paint::PaintEngine::new(
            Default::default(),
            Box::new(paint::registry::PrePaintEngine::default()),
            Box::new(paint::registry::PaintLayerPainter),
            painters,
        )));
        let rendering = PageRendering {
            paint: Some(paint.clone()),
            ..layout_engines()
        };
        let mut page = Page::new(PageConfig::new(&context, 320., 200., rendering)).unwrap();
        assert!(page.HasPaint() && !page.HasRendering());
        let mut previous = None;
        for color in ["red", "blue"] {
            let before = calls.load(Ordering::Relaxed);
            page.ParseDocumentSource(&format!(
                "<!doctype html><body style='background:{color}'><span style='text-decoration:underline'>Text</span>"
            )).unwrap();
            assert!(calls.load(Ordering::Relaxed) > before);
            assert!(std::ptr::addr_eq(page.state.PaintEngine(), paint.as_ref()));
            let artifact = Arc::clone(&page.CurrentPaintArtifact().unwrap());
            if let Some(old) = previous.replace(artifact.clone()) {
                assert!(!Arc::ptr_eq(&old, &artifact));
            }
            assert!(!page.HasPresentedFrame() && page.CurrentFrame().is_none());
            let mut pixels = [42];
            assert_eq!(
                page.PaintInto(1, 1, 1., &mut pixels, PixelFormat::Rgba8888, 1)
                    .err()
                    .unwrap()
                    .kind(),
                io::ErrorKind::Unsupported
            );
            assert_eq!(pixels, [42]);
        }
    });
}

#[test]
fn document_page_navigates_and_resolves_styles_without_rendering() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut active = PageConfig::new(&context, 320., 200., styled_engines());
        active.rendering.interaction = Some(InteractionModule::default());
        assert!(
            matches!(Page::new(active), Err(e) if e.kind() == io::ErrorKind::InvalidInput)
        );
        let loader = Rc::new(loader_assembly::ObservedLoader::default());
        let rendering = loader.install(styled_engines());
        let mut config = PageConfig::new(&context, 320., 200., rendering);
        config.client = Some(Rc::new(RefCell::new(loader_assembly::Client(loader.clone()))));
        let mut page = Page::new(config).unwrap();
        loader.fetches.reject.set(true);
        assert!(page.Navigate("data:text/html,denied").is_err());
        assert_eq!(page.LoadingFailure().as_deref(), Some("stream rejected"));
        assert!(!page.HasRendering());
        assert!(page.TryGetLayoutEngine().is_none());
        let width = |page: &Page| {
            let handle = id(&page.state, "target");
            let owner = page.Document();
            let tree = owner.GetDocument();
            let style = tree
                .ResolvedStyleFor(tree.FindNodeById(handle).unwrap())
                .and_then(|resolved| resolved.ComputedStyle())
                .unwrap();
            assert!(style.Width().IsFixed());
            style.Width().Pixels() as f64
        };
        for (title, px) in [("first", 42), ("second", 67)] {
            let url = format!("data:text/html,%3C!doctype%20html%3E%3Ctitle%3E{title}%3C/title%3E%3Clink%20rel=stylesheet%20href=%22data:text/css,div%257Bwidth:{px}px%257D%22%3E%3Cstyle%3E%40media(min-width:500px)%7Bdiv%7Bwidth:99px%7D%7D%3C/style%3E%3Cdiv%20id=target%3Etext%3C/div%3E");
            page.Navigate(&url).unwrap();
            for _ in 0..100 {
                page.RunTask().unwrap();
                if !page.IsLoading() {
                    break;
                }
            }
            assert!(page.HasCommittedDocument() && !page.IsLoading());
            assert_eq!(page.Title(), title);
            let engine = page.state.MainFrameLoader().Query().Resources();
            let current = engine.Context().FetchContextDetachedState();
            let streams = loader.fetches.streams.borrow();
            assert!(std::sync::Arc::ptr_eq(&current, streams.last().unwrap()));
            assert!(std::sync::Arc::ptr_eq(&current, loader.fetches.sheets.borrow().last().unwrap()));
            assert!(engine.Context().IsActive());
            if title == "second" {
                assert_eq!(streams.len(), 3);
                assert!(loader.fetches.detached.borrow().iter()
                    .any(|old| std::sync::Arc::ptr_eq(old, &streams[1])));
            }
            drop(streams);
            assert_eq!(width(&page), px as f64);
            page.ResizeViewport(640., 200., 1.).unwrap();
            page.UpdateStyle().unwrap();
            assert_eq!(width(&page), 99.);
            page.ResizeViewport(320., 200., 1.).unwrap();
            assert_eq!(width(&page), px as f64);
            assert!(frame_dom_host::HitTestPoint(&page.MainDocument(), 0., 0., false).is_none());
            #[cfg(feature = "inspector")]
            {
                let node = {
                    let handle = id(&page.state, "target");
                    let doc = page.Document();
                    let tree = doc.GetDocument();
                    tree.NodeHandle(tree.FindNodeById(handle).unwrap())
                };
                assert!(page
                    .InspectorComputedStyle(node)
                    .unwrap()
                    .iter()
                    .any(|(name, value)| *name == "width" && *value == format!("{px}px")));
                assert!(page.InspectorQuads(node).is_err());
                assert!(page.InspectorHitTest(0., 0.).is_none());
            }
            assert!(page.TryGetLayoutEngine().is_none());
            assert!(page.CurrentFrame().is_none() && page.CurrentPaintArtifact().is_none());
            assert!(!page.IsRenderingReady() && !page.RequestedMainFramePending());
            assert_eq!(page.FullLayoutLifecycleCount(), 0);
        }
        let now = std::time::Instant::now();
        let interval = std::time::Duration::from_millis(16);
        let args = foundation::begin_frame::BeginFrameArgs {
            source_id: 1,
            sequence_number: 1,
            frame_time: now,
            deadline: now + interval,
            interval,
        };
        assert_eq!(
            page.UpdateRendering(args).unwrap_err().kind(),
            io::ErrorKind::Unsupported
        );
        let mut pixels = [42];
        assert!(
            matches!(page.PaintInto(1, 1, 1., &mut pixels, PixelFormat::Rgba8888, 1),
            Err(e) if e.kind() == io::ErrorKind::Unsupported)
        );
        assert_eq!(pixels, [42]);
    });
}

#[test]
fn document_page_loads_linked_style_without_a_frame_clock() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = Page::new(PageConfig::new(&context, 320., 200., styled_engines())).unwrap();
        page.Navigate("data:text/html,%3C!doctype%20html%3E%3Clink%20rel=stylesheet%20href='data:text/css,div%257Bwidth:37px%257D'%3E%3Cdiv%20id=target%3E%3C/div%3E").unwrap();
        for _ in 0..100 {
            page.RunTask().unwrap();
            if !page.IsLoading() {
                break;
            }
        }
        assert!(!page.IsLoading());
        let handle = id(&page.state, "target");
        let doc = page.Document();
        let tree = doc.GetDocument();
        let style = tree
            .ResolvedStyleFor(tree.FindNodeById(handle).unwrap())
            .and_then(|resolved| resolved.ComputedStyle())
            .unwrap();
        assert!(style.Width().IsFixed());
        assert_eq!(style.Width().Pixels(), 37.);
    });
}

#[test]
fn main_frame_owns_nested_children_and_resets_document_work_at_commit() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = Page::new(PageConfig::new(&context, 320., 200., layout_engines())).unwrap();
        let root = page.state.MainFrame().clone();
        page.ParseDocumentSource(
            r#"<!doctype html><iframe srcdoc="<iframe srcdoc='inner'></iframe>"></iframe><iframe srcdoc="second"></iframe>"#,
        ).unwrap();
        for _ in 0..100 {
            page.RunTask().unwrap();
            if !page.IsLoading() && page.state.SubframeCount() == 3 {
                break;
            }
        }
        let frames = root.FramesInTreeOrder();
        assert_eq!(frames.len(), 4);
        assert!(Rc::ptr_eq(&root, &frames[0]));
        for (index, frame) in frames.iter().enumerate() {
            let current = frame.CurrentDocument().unwrap();
            assert!(current.Style().borrow().Query().BelongsTo(current.document.borrow().GetDocument()));
            for other in &frames[..index] {
                let sibling = other.CurrentDocument().unwrap();
                assert!(!Rc::ptr_eq(&current.document, &sibling.document));
                assert!(!std::ptr::addr_eq(current.Style(), sibling.Style()));
                assert!(!std::ptr::addr_eq(current.Layout(), sibling.Layout()));
                assert!(!Rc::ptr_eq(&current.animation, &sibling.animation));
                assert!(!Rc::ptr_eq(frame.Loader(), other.Loader()));
            }
            assert!(Rc::ptr_eq(&page.state.FindFrame(frame.state.Identity()).unwrap(), frame));
            assert!(Rc::ptr_eq(&frame.LocalFrameRoot().unwrap(), &root));
        }
        let children = root.Children();
        assert_eq!(children.len(), 2);
        assert!(Rc::ptr_eq(&children[0], &frames[1]));
        assert!(Rc::ptr_eq(&children[1], &frames[3]));
        assert!(Rc::ptr_eq(&frames[2].Parent().unwrap(), &frames[1]));
        assert!(Rc::ptr_eq(&frames[1].Children()[0], &frames[2]));
        assert!(!std::ptr::eq(root.View(), frames[1].View()));

        // Hold old frame handles across a new commit. None can be found
        // through the live tree or carry callbacks into the new document.
        let old = page.MainDocument();
        let old_callback = old.downgrade();
        assert!(old_callback.upgrade().is_some());
        let view = root.View();
        root.EnqueueStartOfLifecycleTask(Box::new(|| panic!("retired document task")));
        page.ParseDocumentSource("<!doctype html><p>replacement</p>").unwrap();
        assert!(Rc::ptr_eq(&root, page.state.MainFrame()));
        assert!(std::ptr::eq(view, root.View()));
        let current = page.MainDocument();
        assert!(!Rc::ptr_eq(&old.clients, &current.clients));
        assert!(!Rc::ptr_eq(&old.document, &current.document));
        assert!(!std::ptr::eq(old.Layout(), current.Layout()));
        // A late callback can still upgrade its weak handle while a caller
        // retains the old engines, but it cannot target the new document.
        assert!(old.CurrentFrame().is_none());
        assert!(old_callback.upgrade().is_none());
        let mut reused = layout_engines();
        reused.initial = old.clone();
        assert!(matches!(Page::new(PageConfig::new(&context, 320., 200., reused)),
            Err(error) if error.kind() == io::ErrorKind::InvalidInput));
        assert!(old_callback.upgrade().is_none());
        assert!(current.downgrade().upgrade().is_some());
        assert!(Rc::ptr_eq(root.document.borrow().as_ref().unwrap(), &current.document));
        assert!(Rc::ptr_eq(root.layout.borrow().as_ref().unwrap(), current.layout.as_ref().unwrap()));
        assert!(Rc::ptr_eq(root.style.borrow().as_ref().unwrap(), current.style.as_ref().unwrap()));
        assert!(Rc::ptr_eq(root.animation.borrow().as_ref().unwrap(), &current.animation));
        assert!(Rc::ptr_eq(&current.CurrentFrame().unwrap(), &root));
        assert!(root.TakeStartOfLifecycleTasks().is_empty());
        assert!(root.Children().is_empty());
        assert!(frames[1].Children().is_empty());
        assert_eq!(page.state.SubframeCount(), 0);
        for child in &frames[1..] {
            assert!(page.state.FindFrame(child.state.Identity()).is_none());
            assert!(child.LocalFrameRoot().is_none());
            assert!(child.Parent().is_none());
        }
    });
}

#[test]
fn child_engines_share_platform_font_bytes_but_own_their_selectors_and_trees() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let rendering = layout_engines();
        let clocks = Rc::new(RefCell::new(Vec::new()));
        *rendering.initial.animation.borrow_mut() = engine_lifecycle::with_frame_log(clocks.clone());
        let mut page = Page::new(PageConfig::new(&context, 320., 200., rendering)).unwrap();
        page.Navigate("data:text/html,%3Ciframe%20srcdoc=%22%3Cp%3Echild%3C/p%3E%22%3E%3C/iframe%3E").unwrap();
        for _ in 0..100 {
            page.RunTask().unwrap();
            if !page.IsLoading() && page.state.MainFrame().FramesInTreeOrder().len() == 2 {
                break;
            }
        }
        let frames = page.state.MainFrame().FramesInTreeOrder();
        assert_eq!(frames.len(), 2);
        let main = page.MainDocument();
        let child = frames[1].CurrentDocument().unwrap();
        assert!(!Rc::ptr_eq(&main.document, &child.document));
        assert!(!std::ptr::eq(main.Style(), child.Style()));
        assert!(!std::ptr::eq(main.Layout(), child.Layout()));
        frames[1].ApplyAnimationMutation(animation::AnimationMutation::BeginFrame {
            source_id: 8, begin_frame_sequence: 17, frame_time: std::time::Instant::now(),
        });
        assert_eq!(clocks.borrow().last(), Some(&(8, 17)));
        frames[1].ApplyAnimationTick(AnimationTick { monotonic_time: 3., ..Default::default() });
        assert_eq!(child.animation.borrow().LastTime(), 3.);
        assert_eq!(main.animation.borrow().LastTime(), 0.);
        let main_fonts = main.FontEngine().unwrap();
        let child_fonts = child.FontEngine().unwrap();
        assert!(!main_fonts.ptr_eq(&child_fonts));
        let main_queries = main_fonts.with_mut(|engine| engine.Query().QueryCollector().unwrap());
        let child_queries = child_fonts.with_mut(|engine| engine.Query().QueryCollector().unwrap());
        assert!(!main_queries.ptr_eq(&child_queries));
        // The emergency/platform faces are still the same immutable data.
        let main_faces = main_fonts.with_mut(|engine| engine.ResolvedFaces());
        let child_faces = child_fonts.with_mut(|engine| engine.ResolvedFaces());
        assert!(!page.state.platform_fonts.is_empty());
        for face in &page.state.platform_fonts {
            for catalog in [&main_faces, &child_faces] {
                assert!(catalog.iter().any(|other| {
                    font_engine::embedder::SharedFontBytes::ptr_eq(&face.bytes, &other.bytes)
                }));
            }
        }
        // A Page environment broadcast cannot rebind a child's fetcher
        // to the main Document's font demand queue.
        page.state.UpdateFrameEnvironment(|environment| environment.device_pixel_ratio = 2.);
        assert!(main.Resources().unwrap().FontQueries().unwrap().ptr_eq(&main_queries));
        assert!(child.Resources().unwrap().FontQueries().unwrap().ptr_eq(&child_queries));
        let previous = main_fonts.with_mut(|engine| engine.Query().ContextVersion());
        page.SystemFontsChanged();
        let current = main_fonts.with_mut(|engine| engine.Query().ContextVersion());
        assert_eq!(current.0, previous.0 + 1);
        assert_eq!(child_fonts.with_mut(|engine| engine.Query().ContextVersion()), current);
    });
}

#[test]
fn document_page_styles_child_frames_without_begin_frames() {
    // Exercise a complete replacement that never calls the built-in invalidator.
    #[derive(Default)]
    struct AllElements(RefCell<Vec<dom::Node>>);
    #[derive(Default)]
    struct FrameSheets {
        user_agent: crate::UserAgentStyleSheetEngine,
        sources: crate::StyleSheetSourceEngine,
        collections: RefCell<Vec<dom::Node>>,
        synchronized: RefCell<Vec<dom::Node>>,
    }
    // Replace the whole branch. Neither phase calls StyleSheetEngine.
    impl crate::IStyleSheetEngine for FrameSheets {
        fn Sources(&self) -> Option<&dyn crate::IStyleSheetSourceEngine> {
            Some(&self.sources)
        }

        fn ParseMediaQuerySet(&self, condition: &str) -> crate::SheetMediaQuerySet {
            use crate::IRuleSetSynchronizationEngine;
            crate::RuleSetSynchronizationEngine.ParseMediaQuerySet(condition)
        }

        fn UserAgentStyleSheets(
            &self,
            document: &dom::style_document::StyleDocument,
            mobile_controls: bool,
        ) -> &[Rc<cssom::CSSStyleSheet>] {
            use crate::IUserAgentStyleSheetEngine;
            self.user_agent.ForDocument(document, mobile_controls)
        }

        fn PrepareActiveStyleSheets<'a>(
            &self,
            request: crate::StyleSheetRequest<'a>,
        ) -> Result<crate::PreparedStyleSheets<'a>, crate::StyleSheetError> {
            request.Collect(self)
        }

        fn FinishActiveStyleSheets<'a>(
            &self,
            context: crate::RuleSetSynchronizationContext<'a>,
        ) -> crate::RuleSetUpdateResult<'a> {
            let root = context.GetDocument().NodeHandle(context.GetDocument().Root());
            assert!(self.collections.borrow().contains(&root));
            self.synchronized.borrow_mut().push(root);
            context.RebuildAll()
        }
    }
    impl crate::IActiveStyleSheetsEngine for FrameSheets {
        fn CollectActiveStyleSheets(
            &self,
            context: &mut crate::ActiveStyleSheetsContext<'_>,
        ) -> Result<(), crate::StyleSheetError> {
            self.collections.borrow_mut().push(context.GetDocument().NodeHandle(context.GetDocument().Root()));
            // Only inline styles should reach this fixture's child document.
            for entry in context.Candidates() {
                if entry.Sheet().owner_node_id == 0 {
                    context.Append(entry)?;
                }
            }
            Ok(())
        }
    }
    impl crate::IStyleInvalidationEngine for AllElements {
        fn InvalidateStyle(&self, context: &mut crate::StyleInvalidationContext<'_>) {
            self.0.borrow_mut().push(context.GetDocument().NodeHandle(context.GetDocument().Root()));
            context.InvalidateAll();
        }
    }

    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let sheets = Rc::new(FrameSheets::default());
        let invalidation = Rc::new(AllElements::default());
        let mut rendering = navigation_engines();
        let style = crate::style_instances(
            rendering.initial.document.arena(),
            crate::StyleComponents {
                style_sheets: sheets.clone(),
                invalidation: invalidation.clone(),
                ..Default::default()
            },
        );
        rendering.initial.SetTestStyle(style);
        let mut page = Page::new(PageConfig::new(&context, 320., 200., rendering)).unwrap();
        page.Navigate("data:text/html,%3C!doctype%20html%3E%3Ciframe%20srcdoc=%22%3Ctitle%3Echild%3C/title%3E%3Cstyle%3Ebody%7Bwidth:99px!important%7D%3C/style%3E%3Cbody%20style='width:48px'%3E%22%3E%3C/iframe%3E").unwrap();
        for _ in 0..100 {
            page.RunTask().unwrap();
            if !page.IsLoading() && page.state.MainFrame().FramesInTreeOrder().len() == 2 {
                break;
            }
        }
        assert!(!page.IsLoading());
        let frames = page.state.MainFrame().FramesInTreeOrder();
        assert_eq!(frames.len(), 2);
        let child = frames[1].CurrentDocument().unwrap();
        assert!(child.layout.is_none());
        let owner = child.document.borrow();
        let tree = owner.GetDocument();
        for calls in [&sheets.collections, &sheets.synchronized, &invalidation.0] {
            assert!(calls.borrow().contains(&page.Document().GetDocument().RootHandle()));
            assert!(calls.borrow().contains(&tree.RootHandle()));
        }
        assert_eq!(tree.Title(), "child");
        let body = (0..tree.NodeCount()).find(|&i| tree.Node(i).IsHTMLElement("body")).unwrap();
        let style = tree.ResolvedStyleFor(body).and_then(|s| s.ComputedStyle()).unwrap();
        assert!(style.Width().IsFixed());
        assert_eq!(style.Width().Pixels(), 48.);
    });
}

#[cfg(feature = "inline_layout")]
#[test]
fn snapshot_keeps_selected_layout_and_painters_across_documents() {
    crate::test_thread::run(|| {
        use paint::registry::{
            BackgroundBleedAvoidance, BoxDecorationData, DisplayItemIdType, IBoxPainter,
            IPaintLayerPainter, LocalFrameRoots, PaintContext, PaintFlag, PaintFlags,
            PaintFragmentCursor, PaintInfo, PaintLayerPainter, PaintObject, PaintPhase,
            PaintRect, PaintResult,
        };
        use std::sync::atomic::{AtomicUsize, Ordering};
        use paint::registry::pre_paint::{CullRect, PrePaintFragmentData};
        const DRAG_RECT: PaintRect = PaintRect { x: 1., y: 1., width: 11., height: 8. };
        fn cull_pair(cursor: PaintFragmentCursor<'_>) -> (CullRect, CullRect) {
            let data = cursor.PrePaintData::<PrePaintFragmentData>().unwrap();
            (data.GetCullRect(), data.GetContentsCullRect())
        }
        struct CountingLayerPainter(Rc<Cell<usize>>);
        impl IPaintLayerPainter for CountingLayerPainter {
            fn Paint(
                &self,
                root: PaintFragmentCursor<'_>,
                context: &RefCell<PaintContext<'_>>,
                frames: &dyn LocalFrameRoots,
                flags: PaintFlags,
            ) -> PaintResult {
                if flags != PaintFlag::kNoFlag {
                    assert_eq!(flags, PaintFlag::kSelectionDragImageOnly | PaintFlag::kOmitCompositingInfo);
                    assert_eq!(cull_pair(root).0, CullRect::FromRect(DRAG_RECT));
                }
                self.0.set(self.0.get() + 1);
                PaintLayerPainter.Paint(root, context, frames, flags)
            }
        }
        struct CountingBoxPainter {
            calls: Arc<AtomicUsize>,
            inner: Box<dyn IBoxPainter>,
        }
        impl IBoxPainter for CountingBoxPainter {
            fn PaintBoxFragment(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>) {
                self.calls.fetch_add(1, Ordering::Relaxed);
                self.inner.PaintBoxFragment(node, info)
            }
            fn PaintBoxFragmentAdmitted(
                &self,
                node: PaintObject<'_, '_>,
                info: &PaintInfo<'_, '_>,
            ) {
                self.inner.PaintBoxFragmentAdmitted(node, info)
            }
            fn ShouldPaintBoxFragment(
                &self,
                node: PaintObject<'_, '_>,
                info: &PaintInfo<'_, '_>,
            ) -> bool {
                self.inner.ShouldPaintBoxFragment(node, info)
            }
            fn PaintBoxFragmentBeforeChildren(
                &self,
                node: PaintObject<'_, '_>,
                info: &PaintInfo<'_, '_>,
            ) {
                self.inner.PaintBoxFragmentBeforeChildren(node, info)
            }
            fn PaintBoxFragmentAfterChildren(
                &self,
                node: PaintObject<'_, '_>,
                info: &PaintInfo<'_, '_>,
            ) {
                self.inner.PaintBoxFragmentAfterChildren(node, info)
            }
            fn SuppressesFragmentItemChildren(&self, node: PaintObject<'_, '_>) -> bool {
                self.inner.SuppressesFragmentItemChildren(node)
            }
            fn ChildIntersectsCullRect(
                &self,
                node: PaintObject<'_, '_>,
                info: &PaintInfo<'_, '_>,
            ) -> bool {
                self.inner.ChildIntersectsCullRect(node, info)
            }
            fn PaintSVGOutline(
                &self,
                node: PaintObject<'_, '_>,
                context: &RefCell<PaintContext<'_>>,
            ) {
                self.inner.PaintSVGOutline(node, context)
            }
            fn PaintOverflowControls(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>) {
                self.inner.PaintOverflowControls(node, info)
            }
            fn PaintBoxCSSDecoration(
                &self,
                node: PaintObject<'_, '_>,
                info: &PaintInfo<'_, '_>,
                decoration_data: &BoxDecorationData,
            ) {
                self.inner
                    .PaintBoxCSSDecoration(node, info, decoration_data)
            }
            fn RecordRegionCaptureAndTrackedElementData(
                &self,
                node: PaintObject<'_, '_>,
                context: &RefCell<PaintContext<'_>>,
            ) {
                self.inner
                    .RecordRegionCaptureAndTrackedElementData(node, context)
            }
            fn PaintBoxShadows(
                &self,
                node: PaintObject<'_, '_>,
                context: &RefCell<PaintContext<'_>>,
                phase: PaintPhase,
                inset: bool,
            ) {
                self.inner.PaintBoxShadows(node, context, phase, inset)
            }
            fn PaintBoxBackground(
                &self,
                node: PaintObject<'_, '_>,
                info: &PaintInfo<'_, '_>,
                bleed_avoidance: BackgroundBleedAvoidance,
            ) {
                self.inner.PaintBoxBackground(node, info, bleed_avoidance)
            }
            fn PaintBoxBorder(
                &self,
                node: PaintObject<'_, '_>,
                context: &RefCell<PaintContext<'_>>,
                phase: PaintPhase,
                bleed_avoidance: BackgroundBleedAvoidance,
            ) {
                self.inner
                    .PaintBoxBorder(node, context, phase, bleed_avoidance)
            }
            fn PaintBoxMaskImages(
                &self,
                node: PaintObject<'_, '_>,
                context: &RefCell<PaintContext<'_>>,
                item_type: DisplayItemIdType,
                reference_rect: Option<PaintRect>,
            ) {
                self.inner
                    .PaintBoxMaskImages(node, context, item_type, reference_rect)
            }
        }
        struct CustomSnapshot(Rc<Cell<usize>>);
        impl SnapshotFrameBuilder for CustomSnapshot {
            fn build_frame(
                &self,
                artifact: &Arc<PaintArtifact>,
                width: u32,
                height: u32,
                scale: f64,
            ) -> io::Result<SnapshotFrame> {
                assert_eq!((width, height, scale), (96, 64, 1.));
                self.0.set(self.0.get() + 1);
                SnapshotCompositor.build_frame(artifact, width, height, scale)
            }
        }

        let context = crate::BrowserContext::with_script_provider(None);
        pre_paint::verify_independent_replacements(&context);
        let frames = Rc::new(Cell::new(0));
        let mut layout = layout::LayoutRegistry {
            paint: Some(Arc::new(layout::registry::LayoutPaintEngine::default())),
            ..Default::default()
        };
        use layout::registry::{BlockLayoutEngine, InlineLayoutEngine, TableLayoutEngine};
        layout::registry::RegisterBlock(&mut layout, Arc::new(BlockLayoutEngine::default()));
        layout::registry::RegisterInline(&mut layout, Arc::new(InlineLayoutEngine::default()));
        layout::registry::RegisterTable(&mut layout, Arc::new(TableLayoutEngine::default()));
        let mut painters = paint::registry::PainterRegistry::default();
        paint::registry::RegisterBox(&mut painters);
        paint::registry::RegisterTable(&mut painters);
        paint::registry::RegisterForms(&mut painters);
        let calls = Arc::new(AtomicUsize::new(0));
        let inner = painters.box_painter.take().unwrap();
        painters.box_painter = Some(Box::new(CountingBoxPainter {
            calls: calls.clone(),
            inner,
        }));
        let probes: [Rc<pre_paint::Calls>; 6] = Default::default();
        let roots = Rc::new(Cell::new(0));
        let paint = paint::PaintEngine::new(
            Default::default(),
            Box::new(pre_paint::assemble(probes.each_ref().map(Some))),
            Box::new(CountingLayerPainter(roots.clone())),
            painters,
        );
        let mut rendering = styled_engines();
        rendering.initial.SetTestLayout(crate::layout_instances(layout.clone(), Default::default()));
        let paint = Rc::new(RefCell::new(paint));
        rendering.paint = Some(paint.clone());
        rendering.compositor = Some(Box::new(CustomSnapshot(frames.clone())));
        let mut page = Page::new(PageConfig::new(&context, 96., 64., rendering)).unwrap();
        for (color, expected) in [("red", 0xff0000ff), ("blue", 0xffff0000)] {
            let before_roots = roots.get();
            let boxes = calls.load(Ordering::Relaxed);
            let before = probes.each_ref().map(|probe| probe.updates.get());
            let html = format!(
                "<!doctype html><body style='margin:0;background:{color}'>\
                 <div id=scroller style='overflow:auto;height:24px'>\
                 <table><tbody><tr><td style='width:12px;height:80px'></td></tr></tbody></table></div>"
            );
            page.ParseDocumentSource(&html).unwrap();
            let mut pixels = vec![0u32; 96 * 64];
            page.PaintInto(96, 64, 1., &mut pixels, PixelFormat::Rgba8888, 96)
                .unwrap();
            assert_eq!(pixels[0], expected);
            pre_paint::assert_dispatched(&probes);
            // A cell change propagates through row and section, stopping at the table.
            assert_eq!(probes[5].propagation.take(), [true, true, false]);
            assert_eq!(probes[3].ancestor_clients.take(), 1);
            let doc = page.MainDocument();
            let scroll = layout::values::PendingScrollUpdate {
                node_id: id(&page.state, "scroller"),
                before: Default::default(),
            };
            let checks = probes[2].scroll_checks.get();
            let admission = paint
                .borrow()
                .ScrollCullRectAdmission(
                    &*doc.Layout().borrow(),
                    doc.document.borrow().GetDocument(),
                    &[scroll],
                )
                .unwrap();
            assert!(admission.refresh_cull_rect);
            assert_eq!(probes[2].scroll_checks.get(), checks + 1);
            assert_eq!(roots.get(), before_roots + 1);
            assert!(calls.load(Ordering::Relaxed) > boxes);

            // Special paint uses the same updater without expansion. On return
            // both layer rects must match the committed document again.
            let _lease = page.LeaseLayoutDocument().unwrap();
            let root_culls = || doc.Layout().borrow().WithPaintInput(|input| cull_pair(input.PaintCursor())).unwrap();
            let original = root_culls();
            assert_ne!(original.0, CullRect::FromRect(DRAG_RECT));
            let editing = doc.editing.PaintState(doc.document.borrow().GetDocument());
            paint.borrow_mut().RecordSelectionDragImage(
                DRAG_RECT,
                editing,
                &PagePaintLifecycle(page.state.DocumentLifecycle()),
            ).expect("selection drag recording");
            probes[2].assert_culling(0.0);
            assert_eq!(roots.get(), before_roots + 2);
            assert_eq!(root_culls(), original);
            for (index, probe) in probes.iter().enumerate() {
                assert!(probe.updates.get() > before[index], "PrePaint component {index} skipped");
                if color == "blue" {
                    assert!(probe.resets.get() > 0, "PrePaint component {index} retained document state");
                }
            }
        }
        assert_eq!(frames.get(), 2);

        // Scroll the second document. Each rebuilt node classifies once.
        // Additional calls must come from parents reusing their property slots.
        let checks = probes[2].scroll_checks.get();
        page.state.MainFrame().SetScrollOffset(ScrollMutation {
            target_node_id: id(&page.state, "scroller"),
            offset: Offset { x: 0., y: 8. },
            scroll_type: layout_style::style::scroll_enums::mojom::blink::ScrollType::kProgrammatic,
        });
        let frame_time = std::time::Instant::now();
        let interval = std::time::Duration::from_millis(16);
        page.UpdateRendering(foundation::begin_frame::BeginFrameArgs {
            source_id: 1,
            sequence_number: 1,
            frame_time,
            deadline: frame_time + interval,
            interval,
        }).unwrap();
        assert!(probes[2].scroll_checks.get() > checks);
        let stats = paint.borrow().GetPrePaintUpdateStats();
        assert!(stats.clean_visits > 0, "{stats:?}");
        probes[0].assert_classified_beyond(stats.computed_nodes);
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
        let rendering = PageRendering::default_in(
            &context.memory_allocator,
            context.options.fonts.render,
            Some(InteractionModule::default()),
        );
        let config = PageConfig::new(&context, 320., 200., rendering);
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
            .ControllerLivenessForTesting(page.state.MainFrame().state.Identity())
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
        state.ResizeLayoutViewport(Size {
            width: 400.,
            height: 200.,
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
        assert!(main_document(&state).document.borrow().GetDocument().Query().StyleImpact().layout);
        assert!(
            !main_document(&state)
                .document
                .borrow()
                .GetDocument()
                .GetUpdate().RequiresTree(),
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
        assert!(main_document(&page.state).Layout().borrow().Query().Output().is_some());
        let node = id(&page.state, "b");
        assert_eq!(geometry(&page.state, node)[0].width, 40.);
        // An effective CSSOM change must still invalidate the shared frame.
        page.state
            .MainFrame()
            .AddParsedStyleSheet(document_resources::CSSOMMutation {
                style_sheet: style::ParseCSS(std::rc::Rc::new(weborigin::URLProvider), "#b {width:42px!important}"),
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
        for _ in 0..3 {
            assert_eq!(geometry(&page.state, node)[0].width, 80.);
            assert_eq!(measured, held(&page.state));
        }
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
fn desktop_zoom_limits_follow_the_context_and_leave_mobile_limits_alone() {
    crate::test_thread::run(|| {
        let create = |limit, mobile| {
            let mut context = crate::BrowserContext::with_script_provider(None);
            context.options.desktop_maximum_page_scale = limit;
            let mut config = PageConfig::new(&context, 320., 200., navigation_engines());
            config.preferences.viewport_enabled = mobile;
            Page::new(config)
        };
        let first = create(3., false).unwrap();
        let second = create(4., false).unwrap();
        let mobile = create(3., true).unwrap();
        let limit = |page: &Page| page.state.visual_viewport.zoom.borrow().Settings().maximum_scale;
        assert_eq!((limit(&first), limit(&second), limit(&mobile)), (3., 4., 5.));
        assert!(matches!(create(f32::NAN, false), Err(e) if e.kind() == io::ErrorKind::InvalidInput));
    });
}

#[test]
fn page_scale_limit_comes_from_the_embedding_context() {
    crate::test_thread::run(|| {
        let make_page = |limit: f32, viewport, pinch| {
            let mut context = crate::BrowserContext::with_script_provider(None);
            context.options.desktop_maximum_page_scale = limit;
            let mut config = PageConfig::new(
                &context,
                320.,
                200.,
                PageRendering::default_in(&context.memory_allocator, context.options.fonts.render, None),
            );
            config.preferences.viewport_enabled = viewport;
            config.preferences.touch_zoom = pinch;
            Page::new(config)
        };
        let maximum = |page: &Page| {
            page.state
                .visual_viewport
                .zoom
                .borrow()
                .Settings()
                .maximum_scale
        };
        let first = make_page(3.0, false, true).unwrap();
        let other = make_page(4.0, false, true).unwrap();
        assert_eq!(maximum(&first), 3.0);
        assert_eq!(maximum(&other), 4.0);
        assert_eq!(maximum(&make_page(3.0, true, true).unwrap()), 5.0);
        assert_eq!(maximum(&make_page(3.0, false, false).unwrap()), 1.0);
        assert!(matches!(
            make_page(f32::NAN, false, true),
            Err(error) if error.kind() == std::io::ErrorKind::InvalidInput
        ));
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
        page.visual_viewport.constraints.borrow_mut().EnableViewport(
            Size { width: 320., height: 200. }, true, true,
        );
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
        assert_eq!(page.MainFrame().View().LayoutSize().width, 320.);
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
