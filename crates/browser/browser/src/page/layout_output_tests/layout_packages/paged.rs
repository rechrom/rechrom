use super::*;
use layout::registry::{
    BlockLayoutParams, BlockMeasureParams, EmptyPageParams, IPagedLayoutEngine,
    LayoutAlgorithmParams, PageAreaEngine, PagedLayoutEngine,
};
use std::sync::atomic::Ordering::Relaxed;

fn printed_page(
    context: &crate::BrowserContext,
    paged: Option<Arc<dyn IPagedLayoutEngine>>,
) -> Page {
    let registry = layout::CreateLayoutRegistry(layout::LayoutOptions {
        paged,
        ..Default::default()
    });
    let mut rendering = styled_engines();
    rendering.initial.layout = Some(Rc::new(RefCell::new(layout::LayoutEngine::new(&registry))));
    Page::new(PageConfig::new(context, 320., 200., rendering)).unwrap()
}

const FLOW: &str = r#"<!doctype html><style>
    body{margin:0}#flow{height:145px}
</style><div id=flow></div>"#;

#[test]
fn page_area_size_changes_resume_the_document_flow() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = printed_page(&context, Some(Arc::new(PagedLayoutEngine::default())));
        page.ParseDocumentSource(FLOW).unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        for height in [60., 90., 200., 60.] {
            page.SetPrintPageArea(Some(Size {
                width: 120.,
                height,
            }))
            .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            foundation::CollectLayoutHeapForTesting();
            let expected: Vec<_> = (0..(145. / height).ceil() as i32)
                .map(|n| vec![[0, 0, 120, (145 - n * height as i32).min(height as i32)]])
                .collect();
            assert_eq!(printed_rects(&page, "flow"), expected);
            let doc = page.MainDocument();
            let layout = doc.Layout().borrow();
            let result = layout.GetLayoutResult().unwrap();
            let root = result.PaintCursor();
            assert!(root.PaintData().IsPaginatedRoot());
            for container in root.Children() {
                assert!(container.PaintData().IsPageContainer());
                let border = container.Children().next().unwrap();
                assert!(border.PaintData().IsPageBorderBox());
                let area = border.Children().next().unwrap().Cursor();
                assert!(area.PhysicalFragment().unwrap().IsFragmentainerBox());
                assert_eq!(area.Size().height.ToDouble(), height);
            }
        }
        page.ResizeViewport(360., 210., 1.).unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(printed_rects(&page, "flow").len(), 3);
        page.SetPrintPageArea(None).unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(
            geometry(&page.state, id(&page.state, "flow"))[0].width,
            360.
        );
    });
}

fn printed_rects(page: &Page, name: &str) -> Vec<Vec<[i32; 4]>> {
    let source = id(&page.state, name);
    let doc = page.MainDocument();
    let layout = doc.Layout().borrow();
    let result = layout.GetLayoutResult().unwrap();
    let root = result.FragmentCursor();
    let mut pages = Vec::new();
    for container in root.Children() {
        let mut rects = Vec::new();
        // Page-local coordinates start at the container. Additional
        // page links advance in stitched space (fragmentation_utils.cc
        // GetFragmentainerProgression, out_of_flow_layout_part.cc:2891).
        let mut walk: Vec<_> = container.Children().map(|c| (c, 0, 0)).collect();
        while let Some((cursor, left, top)) = walk.pop() {
            let x = left + cursor.Offset().left.ToInt();
            let y = top + cursor.Offset().top.ToInt();
            if unsafe { cursor.GetLayoutObject().as_ref() }.and_then(|obj| obj.SourceId())
                == Some(source)
            {
                rects.push([
                    x,
                    y,
                    cursor.Size().width.ToInt(),
                    cursor.Size().height.ToInt(),
                ]);
            }
            walk.extend(cursor.Children().map(|child| (child, x, y)));
        }
        pages.push(rects);
    }
    pages
}

fn print_flow(body: &str, width: f64, height: f64) -> Vec<Vec<[i32; 4]>> {
    let context = crate::BrowserContext::with_script_provider(None);
    let mut page = printed_page(&context, Some(Arc::new(PagedLayoutEngine::default())));
    page.ParseDocumentSource(&format!(
        "<!doctype html><style>body{{margin:0}}</style>{body}"
    ))
    .unwrap();
    page.SetPrintPageArea(Some(Size { width, height })).unwrap();
    page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
    printed_rects(&page, "flow")
}

#[test]
fn forced_breaks_resume_at_the_next_page_origin() {
    crate::test_thread::run(|| {
        let rects = print_flow("<div style='height:20px'></div><div id=flow style='break-before:page;height:15px'></div>",120.,60.);
        assert_eq!(rects, [vec![], vec![[0, 0, 120, 15]]]);
    });
}

#[test]
fn absolute_positioning_creates_extra_pages() {
    crate::test_thread::run(|| {
        let rects = print_flow("<div style='height:20px'></div><div id=flow style='position:absolute;top:130px;width:8px;height:10px'></div>",120.,60.);
        assert_eq!(rects, [vec![], vec![], vec![[0, 10, 8, 10]]]);
    });
}

#[test]
fn fixed_positioning_repeats_on_each_page() {
    crate::test_thread::run(|| {
        let rects = print_flow("<div id=flow style='position:fixed;left:4px;top:5px;width:8px;height:7px'></div><div style='height:145px'></div>",120.,60.);
        assert_eq!(rects, vec![vec![[4, 5, 8, 7]]; 3]);
    });
}

#[test]
fn pages_follow_vertical_flow() {
    crate::test_thread::run(|| {
        let vertical =
            "<style>html{writing-mode:vertical-rl}</style><div id=flow style='width:145px'></div>";
        let rects = print_flow(vertical, 60., 120.);
        assert_eq!(
            print_flow(vertical, 90., 120.),
            [vec![[0, 0, 90, 120]], vec![[35, 0, 55, 120]]]
        );
        assert_eq!(print_flow(vertical, 200., 120.), [vec![[55, 0, 145, 120]]]);
        assert_eq!(
            rects,
            [
                vec![[0, 0, 60, 120]],
                vec![[0, 0, 60, 120]],
                vec![[35, 0, 25, 120]]
            ]
        );
    });
}

#[test]
fn print_media_uses_the_page_area() {
    crate::test_thread::run(|| {
        let rects = print_flow("<style>div{height:5px}@media print and (max-width:120px){div{height:80px}}</style><div id=flow></div>",120.,60.);
        assert_eq!(rects, [vec![[0, 0, 120, 60]], vec![[0, 0, 120, 20]]]);
    });
}

impl IPagedLayoutEngine for PackageProbe<PagedLayoutEngine, PagedLayoutEngine> {
    fn EmptyPage(&self, params: EmptyPageParams<'_>) -> *const PhysicalBoxFragment {
        self.reads.fetch_add(1, Relaxed);
        assert!(params.index > 0);
        assert!(params.previous.IsFragmentainerBox());
        let page = self.algorithm.EmptyPage(params);
        assert!(!page.is_null());
        page
    }
}

struct NarrowArea(Arc<AtomicUsize>);

impl<'a> ILayoutAlgorithmEngine<BlockLayoutParams<'a>, BlockMeasureParams<'a>> for NarrowArea {
    fn PerformanceOwner(&self) -> &'static str {
        PageAreaEngine.PerformanceOwner()
    }

    fn Measure(&self, input: BlockMeasureParams<'a>) -> MinMaxSizesResult {
        PageAreaEngine.Measure(input)
    }

    fn Layout(&self, params: BlockLayoutParams<'a>) -> *const LayoutResult {
        self.0.fetch_add(1, Relaxed);
        assert!(params.space.IsAnonymous() && params.space.IsPaginated());
        assert_eq!(
            params.space.AvailableSize(),
            params.space.PercentageResolutionSize()
        );
        assert_eq!(
            params.space.FragmentainerBlockSize(),
            params.space.AvailableSize().block_size
        );
        let mut geometry = unsafe { (*params.fragment_geometry).clone() };
        geometry.border_box_size.inline_size -= LayoutUnit::from_signed(7);
        let mut adjusted = LayoutAlgorithmParams::new(params.node.clone(), &geometry, params.space);
        adjusted.break_token = params.break_token;
        PageAreaEngine.Layout(&adjusted)
    }
}

#[test]
fn the_supplied_root_owns_its_area_and_extra_pages_across_documents() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let calls = Arc::new(AtomicUsize::new(0));
        let root =
            PackageProbe::observe(PagedLayoutEngine::new(Box::new(NarrowArea(calls.clone()))));
        let mut page = printed_page(&context, Some(root.clone()));
        page.ParseDocumentSource(FLOW).unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(root.counts(), [0, 0, 0]);
        let area = Some(Size {
            width: 120.,
            height: 60.,
        });
        page.SetPrintPageArea(area).unwrap();
        for turn in 0..2 {
            // ParseDocumentSource itself can request the first layout.
            let before = calls.load(Relaxed);
            let roots = root.counts()[2];
            if turn > 0 {
                page.ParseDocumentSource(FLOW).unwrap();
            }
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!(
                printed_rects(&page, "flow"),
                [
                    vec![[0, 0, 113, 60]],
                    vec![[0, 0, 113, 60]],
                    vec![[0, 0, 113, 25]]
                ]
            );
            let clean = root.counts();
            assert!(clean[2] > roots && calls.load(Relaxed) >= before + 3);
            let areas = calls.load(Relaxed);
            page.SetPrintPageArea(area).unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!(clean, root.counts());
            assert_eq!(areas, calls.load(Relaxed));

            let extra = root.reads.load(Relaxed);
            page.ApplyDOMMutation(DOMMutation {
                mutation_type: DOMMutationType::kSetAttribute,
                target_node_id: id(&page.state, "flow"),
                name: "style".into(),
                value: "position:absolute;top:130px;width:8px;height:10px".into(),
                ..Default::default()
            })
            .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!(
                printed_rects(&page, "flow"),
                [vec![], vec![], vec![[0, 10, 8, 10]]]
            );
            assert!(root.reads.load(Relaxed) >= extra + 2);
        }
        drop(page);
        assert_eq!(Arc::strong_count(&root), 1);
        drop(root);
        assert_eq!(Arc::strong_count(&calls), 1);
    });
}

#[test]
fn missing_pagination_is_reported_only_for_paged_printing() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = printed_page(&context, None);
        page.ParseDocumentSource(FLOW).unwrap();
        page.state.UpdateFrameEnvironment(|env| env.printing = true);
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(
            geometry(&page.state, id(&page.state, "flow"))[0].width,
            320.
        );
        let error = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            page.SetPrintPageArea(Some(Size {
                width: 320.,
                height: 200.,
            }))
            .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        }))
        .unwrap_err();
        let unsupported = error
            .downcast_ref::<foundation::UnsupportedLayout>()
            .unwrap();
        assert!(unsupported.to_string().contains("paged layout module"));
    });
}

#[test]
fn a_blank_page_survives_rejected_sizes_and_screen_transitions() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = printed_page(&context, layout::LayoutOptions::default().paged);
        page.ParseDocumentSource("<!doctype html><body>").unwrap();
        for area in [
            Some(Size {
                width: 320.,
                height: 200.,
            }),
            None,
            Some(Size {
                width: 119.5,
                height: 59.5,
            }),
        ] {
            page.SetPrintPageArea(area).unwrap();
            for height in [0., -1., f64::NAN, f64::INFINITY] {
                assert!(page
                    .SetPrintPageArea(Some(Size {
                        width: 120.,
                        height
                    }))
                    .is_err());
            }
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            let doc = page.MainDocument();
            let engine = doc.Layout().borrow();
            let result = engine.GetLayoutResult().unwrap();
            let root = result.PaintCursor();
            assert_eq!(root.PaintData().IsPaginatedRoot(), area.is_some());
            if let Some(size) = area {
                assert_eq!(root.Children().count(), 1);
                let container = root.Children().next().unwrap();
                assert!(container.PaintData().IsPageContainer());
                assert_eq!(
                    container.Cursor().Size().width.ToDouble(),
                    size.width.ceil()
                );
                assert_eq!(
                    container.Cursor().Size().height.ToDouble(),
                    size.height.ceil()
                );
            }
        }
    });
}

#[test]
fn subframes_use_print_media_without_a_page_sequence() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = Page::new(PageConfig::new(&context, 320., 200., layout_engines())).unwrap();
        page.Navigate(concat!(
            "data:text/html,%3C!doctype%20html%3E%3Cbody%20style='margin:0'%3E",
            "%3Ciframe%20style='display:block;border:0;width:80px;height:40px'%20",
            "srcdoc=%22%3C!doctype%20html%3E%3Cbody%20style='margin:0;height:120px'%3E%22%3E%3C/iframe%3E",
        )).unwrap();
        for _ in 0..100 {
            page.RunTask().unwrap();
            if !page.IsLoading() && page.state.FrameTree().FramesInTreeOrder().len() == 2 {
                break;
            }
        }
        let frames = page.state.FrameTree().FramesInTreeOrder();
        assert_eq!(frames.len(), 2);
        let child = frames[1].CurrentDocument().unwrap();
        for area in [
            None,
            Some(Size {
                width: 120.,
                height: 60.,
            }),
            None,
        ] {
            page.SetPrintPageArea(area).unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            let facts = child.MediaFacts(&page.state);
            assert_eq!(facts.printing, area.is_some());
            assert_eq!((facts.viewport_width, facts.viewport_height), (80., 40.));
            for (doc, paginated) in [
                (page.MainDocument(), area.is_some()),
                (child.clone(), false),
            ] {
                let engine = doc.Layout().borrow();
                let result = engine.GetLayoutResult().unwrap();
                assert_eq!(
                    result.PaintCursor().PaintData().IsPaginatedRoot(),
                    paginated
                );
            }
        }
    });
}
