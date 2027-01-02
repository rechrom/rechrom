//! Exercise the selected positioned child through both fragmentainer owners.
use super::*;
use layout::registry::{
    BlockMeasureParams, OutOfFlowLayoutEngine, SimplifiedOofEngine, SimplifiedOofLayoutParams,
    SimplifiedOofWork,
};
use std::sync::atomic::Ordering::Relaxed;

#[derive(Default)]
struct Calls {
    columns: AtomicUsize,
    pages: AtomicUsize,
    appended: AtomicUsize,
}

struct Shift(Arc<Calls>);

impl<'a> ILayoutAlgorithmEngine<SimplifiedOofLayoutParams<'a>, BlockMeasureParams<'a>> for Shift {
    fn PerformanceOwner(&self) -> &'static str {
        SimplifiedOofEngine.PerformanceOwner()
    }

    fn Measure(&self, _: BlockMeasureParams<'a>) -> MinMaxSizesResult {
        panic!("positioning received an unsized fragmentainer")
    }

    fn Layout(&self, input: SimplifiedOofLayoutParams<'a>) -> *const LayoutResult {
        let SimplifiedOofWork::Append {
            has_subsequent_children,
            layout,
        } = input.work
        else {
            assert_eq!(
                input.params.break_token,
                input.fragmentainer.GetBreakToken()
            );
            if input.fragmentainer.IsColumnBox() {
                self.0.columns.fetch_add(1, Relaxed);
            } else {
                self.0.pages.fetch_add(1, Relaxed);
            }
            return SimplifiedOofEngine.Layout(input);
        };
        SimplifiedOofEngine.Layout(SimplifiedOofLayoutParams {
            params: input.params,
            fragmentainer: input.fragmentainer,
            work: SimplifiedOofWork::Append {
                has_subsequent_children,
                layout: &mut |append| {
                    layout(&mut |result| {
                        let mut offset = result.OutOfFlowPositionedOffset();
                        offset.inline_offset += LayoutUnit::from_signed(3);
                        result
                            .GetMutableForOutOfFlow()
                            .SetOutOfFlowPositionedOffset(&offset);
                        self.0.appended.fetch_add(1, Relaxed);
                        append(result);
                    })
                },
            },
        })
    }
}

fn page_with(context: &crate::BrowserContext, engine: OutOfFlowLayoutEngine) -> Page {
    let registry = layout::CreateLayoutRegistry(layout::LayoutOptions {
        out_of_flow: Some(Arc::new(engine)),
        ..Default::default()
    });
    let mut rendering = styled_engines();
    rendering
        .initial
        .SetTestLayout(crate::layout_instances(registry, Default::default()));
    Page::new(PageConfig::new(context, 320., 200., rendering)).unwrap()
}

const ABSOLUTE: &str = r#"<!doctype html><style>
    body{margin:0}#cb{height:20px;position:relative}
    #abs{position:absolute;top:145px;left:4px;width:12px;height:10px}
    </style><div id=cb><div id=abs></div></div>"#;

#[test]
fn one_selected_child_extends_columns_and_pages_across_documents() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let calls = Arc::new(Calls::default());
        let engine = OutOfFlowLayoutEngine::new(Some(Box::new(Shift(calls.clone()))));
        let mut page = page_with(&context, engine);
        page.ParseDocumentSource(&format!(
            "{ABSOLUTE}<style>body{{width:210px;height:60px;column-count:2;column-gap:10px;column-fill:auto}}</style>"
        )).unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        let rect = geometry(&page.state, id(&page.state, "abs"))[0];
        assert_eq!((rect.x, rect.y), (227., 25.));
        assert!(calls.columns.load(Relaxed) >= 2);
        assert_eq!(calls.pages.load(Relaxed), 0);
        let appended = calls.appended.load(Relaxed);
        assert!(appended > 0);

        page.ParseDocumentSource(ABSOLUTE).unwrap();
        page.SetPrintPageArea(Some(Size {
            width: 120.,
            height: 60.,
        }))
        .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(
            paged::printed_rects(&page, "abs"),
            [vec![], vec![], vec![[7, 25, 12, 10]]]
        );
        assert!(calls.pages.load(Relaxed) >= 2);
        assert!(calls.appended.load(Relaxed) > appended);
        let appended = calls.appended.load(Relaxed);
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(calls.appended.load(Relaxed), appended);
        drop(page);
        assert_eq!(Arc::strong_count(&calls), 1);
    });
}

#[test]
#[cfg(panic = "unwind")]
fn omitted_child_is_required_only_for_fragmented_positioning() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = page_with(&context, OutOfFlowLayoutEngine::new(None));
        page.ParseDocumentSource(ABSOLUTE).unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        let rect = geometry(&page.state, id(&page.state, "abs"))[0];
        assert_eq!((rect.x, rect.y), (4., 145.));

        page.ParseDocumentSource("<!doctype html><div style='height:150px'></div>")
            .unwrap();
        page.SetPrintPageArea(Some(Size {
            width: 120.,
            height: 60.,
        }))
        .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        let error = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            page.ParseDocumentSource(ABSOLUTE).unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        }))
        .unwrap_err();
        let unsupported = error
            .downcast_ref::<foundation::UnsupportedLayout>()
            .unwrap();
        assert!(unsupported.to_string().contains("simplified_oof"));
    });
}
