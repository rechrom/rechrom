use super::*;
use layout::registry::{
    BlockNode, FragmentRepeaterEngine, IFragmentRepeaterEngine, RepeatableRootParams,
};
use std::sync::atomic::Ordering::Relaxed;

#[derive(Default)]
struct Repeats {
    originals: AtomicUsize,
    copies: AtomicUsize,
    last: AtomicUsize,
}

impl IFragmentRepeaterEngine for Repeats {
    fn PerformanceOwner(&self) -> &'static str {
        FragmentRepeaterEngine.PerformanceOwner()
    }

    fn LayoutRepeatableRoot(&self, params: RepeatableRootParams<'_>) -> *const LayoutResult {
        let node = params.node;
        let token = params.token;
        let will_repeat = params.ShouldRepeat();
        let index = if let Some(incoming) = token.filter(|token| token.IsRepeated()) {
            self.copies.fetch_add(1, Relaxed);
            incoming.SequenceNumber() + 1
        } else {
            self.originals.fetch_add(1, Relaxed);
            0
        };
        let result = FragmentRepeaterEngine.LayoutRepeatableRoot(params);
        let owner = unsafe { &*node.GetLayoutBox() };
        assert_eq!(owner.GetLayoutResult(index as usize), result);
        let fragment = unsafe { &*owner.GetPhysicalFragment(index as usize) };
        assert_eq!(fragment.IsFirstForNode(), index == 0);
        if will_repeat {
            let outgoing = unsafe { fragment.GetBreakToken().as_ref() }.unwrap();
            assert!(outgoing.IsRepeated());
            assert_eq!(outgoing.SequenceNumber(), index);
        } else {
            self.last.fetch_add(1, Relaxed);
            assert!(fragment.GetBreakToken().is_null());
            assert_eq!(owner.PhysicalFragmentCount(), index as usize + 1);
            // The last pass replaces every shallow row link with a distinct
            // row. Earlier trial layouts of the last section must not leak.
            for i in 1..owner.PhysicalFragmentCount() {
                let first = unsafe { &*owner.GetPhysicalFragment(0) };
                let copy = unsafe { &*owner.GetPhysicalFragment(i) };
                assert_ne!(first.Children()[0].get(), copy.Children()[0].get());
            }
        }
        result
    }

    fn FinishRepeatableRoot(&self, node: &BlockNode) {
        FragmentRepeaterEngine.FinishRepeatableRoot(node);
    }
}

const TABLE: &str = r#"<!doctype html><style>
body{margin:0}
#columns{width:300px;column-count:3;column-gap:12px;height:64px;column-fill:auto}
table{border-spacing:0;width:100%}td{padding:0}
thead{height:10px;break-inside:avoid} #inner{height:6px}#inner>div{height:2px}
tbody td{height:20px}
</style><div id=columns><table id=table>
<thead id=head><tr id=row><td id=cell><div id=inner><div id=chip></div><div></div></div></td></tr></thead>
<tbody><tr><td></td></tr><tr><td></td></tr><tr><td></td></tr>
<tr><td></td></tr><tr><td></td></tr><tr><td id=end></td></tr></tbody>
</table></div>"#;

fn table_page(
    context: &crate::BrowserContext,
    repeater: Option<Arc<dyn IFragmentRepeaterEngine>>,
) -> Page {
    let registry = layout::CreateLayoutRegistry(layout::LayoutOptions {
        repeater,
        paged: None,
        ..Default::default()
    });
    assert!(registry.algorithms.paged.is_none());
    let mut rendering = styled_engines();
    rendering.initial.SetTestLayout(crate::layout_instances(registry.clone(), Default::default()));
    Page::new(PageConfig::new(context, 320., 200., rendering)).unwrap()
}

#[test]
fn a_repeated_header_owns_one_subtree_per_column_without_a_paged_root() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let repeats = Arc::new(Repeats::default());
        let mut page = table_page(&context, Some(repeats.clone()));
        for _ in 0..2 {
            let before = repeats.originals.load(Relaxed);
            page.ParseDocumentSource(TABLE).unwrap();
            for (height, count) in [(64, 3), (96, 2), (200, 1), (50, 3), (64, 3)] {
                page.ApplyDOMMutation(DOMMutation {
                    mutation_type: DOMMutationType::kSetAttribute,
                    target_node_id: id(&page.state, "columns"),
                    name: "style".into(),
                    value: format!("height:{height}px").into(),
                    ..Default::default()
                })
                .unwrap();
                page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
                let clean = repeats.copies.load(Relaxed);
                for name in ["head", "row", "cell", "inner"] {
                    let node_id = id(&page.state, name);
                    let rects = geometry(&page.state, node_id);
                    assert_eq!(rects.len(), count, "{height} {name}");
                    let (top, size) = if name == "inner" { (2., 6.) } else { (0., 10.) };
                    for (i, rect) in rects.iter().enumerate() {
                        assert_eq!(
                            (rect.x, rect.y, rect.width, rect.height),
                            (104. * i as f64, top, 92., size)
                        );
                    }
                    let dom = main_document(&page.state)
                        .Layout()
                        .borrow()
                        .Query()
                        .Output()
                        .unwrap()
                        .Node(node_id)
                        .unwrap()
                        .HTMLClientRectsForDocument(1., true);
                    assert_eq!(dom.len(), count);
                    assert!(dom
                        .iter()
                        .all(|r| (r.x, r.y, r.width, r.height) == (0., top, 92., size)));
                }
                page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
                assert_eq!(clean, repeats.copies.load(Relaxed));
            }
            assert!(repeats.originals.load(Relaxed) > before);
            assert!(repeats.copies.load(Relaxed) >= 2);
            assert!(repeats.last.load(Relaxed) > 0);
        }
        drop(page);
        assert_eq!(Arc::strong_count(&repeats), 1);
    });
}

#[test]
fn header_repetition_is_required_only_when_the_table_requests_it() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = table_page(&context, None);
        page.ParseDocumentSource(&TABLE.replace("break-inside:avoid", "break-inside:auto"))
            .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(geometry(&page.state, id(&page.state, "head")).len(), 1);
        let error = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            page.ParseDocumentSource(TABLE).unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        }))
        .unwrap_err();
        let unsupported = error
            .downcast_ref::<foundation::UnsupportedLayout>()
            .unwrap();
        assert!(unsupported.to_string().contains("fragment repetition"));
    });
}

#[test]
fn enabling_and_disabling_columns_in_a_repeated_header_changes_every_copy() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = table_page(&context, Some(Arc::new(FragmentRepeaterEngine)));
        page.ParseDocumentSource(TABLE).unwrap();
        // The 4px of content balances over three columns at 1/64px
        // precision. The first 2px child then spans two inner columns.
        let whole = [(0., 2.)];
        let split = [(0., 1.34375), (32., 0.65625)];
        for (style, width, pieces) in [
            ("", 92., whole.as_slice()),
            ("column-count:2;column-gap:4px", 44., whole.as_slice()),
            ("column-count:3;column-gap:4px", 28., split.as_slice()),
            ("", 92., whole.as_slice()),
        ] {
            page.ApplyDOMMutation(DOMMutation {
                mutation_type: DOMMutationType::kSetAttribute,
                target_node_id: id(&page.state, "inner"),
                name: "style".into(),
                value: style.into(),
                ..Default::default()
            })
            .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            let chip = id(&page.state, "chip");
            let chips = geometry(&page.state, chip);
            let dom = main_document(&page.state)
                .Layout()
                .borrow()
                .Query()
                .Output()
                .unwrap()
                .Node(chip)
                .unwrap()
                .HTMLClientRectsForDocument(1., true);
            assert_eq!(chips.len(), 3 * pieces.len(), "{style}");
            assert_eq!(dom.len(), chips.len());
            for (i, (fragment, rect)) in chips.iter().zip(dom).enumerate() {
                let column = (i / pieces.len()) as f64;
                let (x, height) = pieces[i % pieces.len()];
                assert_eq!(
                    (fragment.x, fragment.y, fragment.width, fragment.height),
                    (104. * column + x, 2., width, height),
                    "{style}"
                );
                assert_eq!(
                    (rect.x, rect.y, rect.width, rect.height),
                    (x, 2., width, height),
                    "{style}"
                );
            }
        }
    });
}
