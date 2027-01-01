//! The host supplies both optional block families. Exercise their real
//! selection through the style and layout passes with distinct intrinsic sizes.
use super::*;
use layout::object::LayoutObjectClass;
use layout::registry::{
    BlockFlowEngine, BlockLayoutParams, BlockMeasureParams, GridItems,
    GridLanesSizingSubtreeRequest, GridLanesSubgriddedItemsRequest, IGridLanesLayoutEngine,
    IMathMLLayoutEngine, LayoutBlock,
};
use layout::result::FragmentCursor;
use layout_style::style::computed_style::ComputedStyleBuilder;
use std::sync::atomic::Ordering::Relaxed;
use style_values::EDisplay;

struct HostBlock {
    class: LayoutObjectClass,
    width: i32,
    creates: AtomicUsize,
    measures: AtomicUsize,
    layouts: AtomicUsize,
}

impl HostBlock {
    fn new(class: LayoutObjectClass, width: i32) -> Arc<Self> {
        Arc::new(Self {
            class,
            width,
            creates: AtomicUsize::new(0),
            measures: AtomicUsize::new(0),
            layouts: AtomicUsize::new(0),
        })
    }

    fn allocate(&self, block: LayoutBlock) -> *mut LayoutBlock {
        self.creates.fetch_add(1, Relaxed);
        block.SetRuntimeClass(self.class);
        foundation::MakeGarbageCollected(block)
    }

    fn calls(&self) -> [usize; 3] {
        [
            self.creates.load(Relaxed),
            self.measures.load(Relaxed),
            self.layouts.load(Relaxed),
        ]
    }
}

impl ILayoutObjectFactory for HostBlock {
    fn Create(&self, creation: &LayoutObjectCreation<'_>, _: &ComputedStyle) -> *mut LayoutObject {
        self.allocate(LayoutBlock::new(creation.node)).cast()
    }
}

impl IAnonymousLayoutBlockFactory for HostBlock {
    fn CreateAnonymous(&self) -> *mut LayoutBlock {
        self.allocate(LayoutBlock::new(None))
    }
}

impl<'a> ILayoutAlgorithmEngine<BlockLayoutParams<'a>, BlockMeasureParams<'a>> for HostBlock {
    fn PerformanceOwner(&self) -> &'static str {
        "layout_algo_host_block"
    }

    fn Measure(&self, _: BlockMeasureParams<'a>) -> MinMaxSizesResult {
        self.measures.fetch_add(1, Relaxed);
        let mut sizes = MinMaxSizesResult::default();
        sizes.sizes.min_size = LayoutUnit::from_signed(self.width);
        sizes.sizes.max_size = sizes.sizes.min_size;
        sizes
    }

    fn Layout(&self, params: BlockLayoutParams<'a>) -> *const LayoutResult {
        self.layouts.fetch_add(1, Relaxed);
        assert_eq!(
            params.node.IsMathML(),
            self.class == LayoutObjectClass::MathMLBlock
        );
        assert_eq!(
            params.node.IsGridLanes(),
            self.class == LayoutObjectClass::GridLanes
        );
        assert!(!params.node.IsGrid());
        assert_eq!(params.node.IsMathRoot(), params.node.IsMathML());
        BlockFlowEngine.Layout(params)
    }
}

impl IGridLanesLayoutEngine for HostBlock {
    fn BuildSizingSubtree(&self, _: *const GridLanesSizingSubtreeRequest) {
        unreachable!()
    }

    fn ConstructSubgriddedItems(
        &self,
        _: *const GridLanesSubgriddedItemsRequest,
    ) -> *mut GridItems {
        unreachable!()
    }
}

impl IMathMLLayoutEngine for HostBlock {
    fn AxisHeight(&self, _: &ComputedStyle) -> LayoutUnit {
        LayoutUnit::from_signed(self.width / 3)
    }

    fn FractionRuleThickness(&self, _: &ComputedStyle) -> LayoutUnit {
        unreachable!()
    }

    fn RadicalMetrics(&self, _: &ComputedStyle, _: bool) -> (LayoutUnit, LayoutUnit) {
        unreachable!()
    }

    fn TableBaseline(&self, _: &ComputedStyle, _: LayoutUnit) -> LayoutUnit {
        unreachable!()
    }
}

pub(super) fn host_page(context: &crate::BrowserContext, options: layout::LayoutOptions) -> Page {
    let registry = layout::CreateLayoutRegistry(options);
    let mut rendering = styled_engines();
    rendering.initial.layout = Some(Rc::new(RefCell::new(layout::LayoutEngine::new(&registry))));
    Page::new(PageConfig::new(context, 320., 200., rendering)).unwrap()
}

// CSSGridLanesLayout is experimental. Supply its computed values at
// the style boundary without changing author CSS exposure.
pub(super) fn enable_grid_lanes(page: &mut Page, configure: impl FnOnce(&mut ComputedStyleBuilder)) {
    page.UpdateStyle().unwrap();
    let _heap = foundation::LayoutHeapScope::new();
    let node = id(&page.state, "lanes");
    let main = page.MainDocument();
    let mut owner = main.engines.document.borrow_mut();
    let document = owner.GetDocumentMut();
    let index = document.FindNodeById(node).unwrap();
    let mut style = document.ResolvedStyleFor(index).unwrap().clone();
    let mut builder =
        ComputedStyleBuilder::from_style(unsafe { &*style.computed_style_owner.Get() });
    builder.SetDisplay(EDisplay::kGridLanes);
    configure(&mut builder);
    style.SetComputedStyleOwner(foundation::Persistent::from_ptr(
        builder.TakeStyle().cast_mut(),
    ));
    document.SetResolvedStyle(index, style);
}

fn axis_height(cursor: FragmentCursor<'_>) -> Option<LayoutUnit> {
    if unsafe { cursor.GetLayoutObject().as_ref() }.is_some_and(|o| o.IsMathMLRoot()) {
        let fragment = cursor.PhysicalFragment()?;
        let math = foundation::DynamicTo::<PhysicalBoxFragment>(fragment as *const _);
        return unsafe { math.as_ref() }.map(PhysicalBoxFragment::MathMLAxisHeight);
    }
    cursor.Children().find_map(axis_height)
}

fn with_root(page: &Page, check: impl FnOnce(FragmentCursor<'_>)) {
    let mut heap = foundation::LayoutHeapScope::new();
    heap.DeferCollection();
    let _lease = page.LeaseLayoutDocument().unwrap();
    let engine = page.TryGetLayoutEngine().unwrap();
    let query = engine.Query();
    check(query.Output().unwrap().FragmentRoot().unwrap());
}

#[test]
fn host_blocks_select_their_own_factory_measure_and_layout() {
    crate::test_thread::run(|| {
        let lanes = HostBlock::new(LayoutObjectClass::GridLanes, 43);
        let math = HostBlock::new(LayoutObjectClass::MathMLBlock, 61);
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = host_page(
            &context,
            layout::LayoutOptions {
                grid_lanes: Some(lanes.clone()),
                mathml: Some(math.clone()),
                ..Default::default()
            },
        );
        page.ParseDocumentSource(
            r#"<!doctype html><style>body{margin:0} #lanes,#math{width:max-content;height:10px}
            #math{display:math}</style>
            <div id="lanes"></div><math id="math"></math>"#,
        )
        .unwrap();
        enable_grid_lanes(&mut page, |_| {});
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        for (name, engine) in [("lanes", &lanes), ("math", &math)] {
            assert!(
                engine.calls().into_iter().all(|n| n > 0),
                "{name}: {:?}",
                engine.calls()
            );
            assert_eq!(
                geometry(&page.state, id(&page.state, name))[0].width,
                f64::from(engine.width)
            );
        }
        let before = [lanes.calls(), math.calls()];
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!([lanes.calls(), math.calls()], before);
        // The parent's frozen registry also serves anonymous wrappers after
        // the attachment pass (and the temporary registry) have gone away.
        with_root(&page, |root| {
            assert_eq!(axis_height(root), Some(LayoutUnit::from_signed(20)));
            for (display, host) in [
                (EDisplay::kInlineGridLanes, &lanes),
                (EDisplay::kBlockMath, &math),
            ] {
                let calls = host.calls();
                let ptr = LayoutBlock::CreateAnonymousWithParentAndDisplay(
                    root.GetLayoutObject(),
                    display,
                );
                let block = unsafe { &mut *ptr };
                let identity = (
                    block.RuntimeClass(),
                    block.IsMathMLRoot(),
                    block.IsMonolithic(),
                );
                // This fixture does not attach the anonymous child to the tree.
                block.Destroy();
                assert_eq!(
                    identity,
                    (
                        host.class,
                        false,
                        host.class == LayoutObjectClass::MathMLBlock
                    )
                );
                assert_eq!(host.calls(), [calls[0] + 1, calls[1], calls[2]]);
            }
        });
        drop(page);
        assert_eq!(Arc::strong_count(&lanes), 1);
        assert_eq!(Arc::strong_count(&math), 1);
    });
}

#[test]
#[should_panic(expected = "grid-lanes algorithms and objects must share the same engine")]
fn grid_lanes_rejects_a_factory_without_its_algorithm() {
    let mut registry = layout::CreateLayoutRegistry(Default::default());
    registry.objects.grid_lanes = Some(HostBlock::new(LayoutObjectClass::GridLanes, 43));
    let _ = layout::LayoutEngine::new(&registry);
}

#[test]
#[should_panic(expected = "mathml algorithms and objects must share the same engine")]
fn mathml_rejects_a_factory_from_another_instance() {
    let mut registry = layout::CreateLayoutRegistry(layout::LayoutOptions {
        mathml: Some(HostBlock::new(LayoutObjectClass::MathMLBlock, 61)),
        ..Default::default()
    });
    registry.objects.mathml = Some(HostBlock::new(LayoutObjectClass::MathMLBlock, 61));
    let _ = layout::LayoutEngine::new(&registry);
}

#[test]
fn omitted_block_families_fail_only_on_demand() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = host_page(&context, Default::default());
        page.ParseDocumentSource("<!doctype html><div style='display:grid'></div>")
            .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        with_root(&page, |root| {
            for (display, family) in [
                (EDisplay::kGridLanes, "grid-lanes"),
                (EDisplay::kBlockMath, "mathml"),
            ] {
                let failure = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    LayoutBlock::CreateAnonymousWithParentAndDisplay(
                        root.GetLayoutObject(),
                        display,
                    );
                }))
                .unwrap_err();
                let error = failure
                    .downcast_ref::<foundation::UnsupportedLayout>()
                    .unwrap();
                assert!(error.to_string().contains(family), "{error}");
            }
        });
    });
}

fn fraction_rule(cursor: FragmentCursor<'_>) -> Option<LayoutUnit> {
    if let Some(fragment) = cursor.PhysicalFragment().filter(|f| f.IsMathMLFraction()) {
        let fraction = foundation::DynamicTo::<PhysicalBoxFragment>(fragment as *const _);
        return unsafe { fraction.as_ref() }.map(PhysicalBoxFragment::MathMLFractionLineThickness);
    }
    cursor.Children().find_map(fraction_rule)
}

fn set(page: &mut Page, target: &str, name: &str, value: &str) {
    page.ApplyDOMMutation(DOMMutation {
        mutation_type: DOMMutationType::kSetAttribute,
        target_node_id: id(&page.state, target),
        name: name.into(),
        value: value.into(),
        ..Default::default()
    })
    .unwrap();
    page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
}

#[test]
fn math_operator_form_and_text_update_both_row_width_and_spacing() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let math = Arc::new(layout::registry::MathMLLayoutEngine);
        let mut page = host_page(
            &context,
            layout::LayoutOptions {
                mathml: Some(math.clone()),
                ..Default::default()
            },
        );
        page.ParseDocumentSource(
            r#"<!doctype html><math id="row" display="block" style="font-size:18px;width:max-content">
            <mn id="x">3</mn><mo id="op">+</mo><mn id="y">4</mn></math>"#,
        ).unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        let check = |page: &Page, leading: f64, trailing: f64| {
            let rect = |name| geometry(&page.state, id(&page.state, name))[0].clone();
            let (x, op, y) = (rect("x"), rect("op"), rect("y"));
            assert_eq!(op.x - x.x - x.width, leading);
            assert_eq!(y.x - op.x - op.width, trailing);
            assert_eq!(
                rect("row").width,
                x.width + op.width + y.width + leading + trailing
            );
        };
        check(&page, 4., 4.);
        set(&mut page, "op", "form", "pReFiX");
        check(&page, 0., 0.);
        set(&mut page, "op", "form", "postfix");
        check(&page, 5., 5.);
        set(&mut page, "op", "form", "infix");
        check(&page, 4., 4.);
        let text = inline::text_id(&page, "+");
        inline::edit(&mut page, text, 0, 1, ",");
        check(&page, 0., 3.);
        set(&mut page, "op", "lspace", "7px");
        set(&mut page, "op", "rspace", "150%");
        check(&page, 7., 4.5);
        set(&mut page, "op", "lspace", "-2px");
        check(&page, 0., 4.5);
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        check(&page, 0., 4.5);
        drop(page);
        assert_eq!(Arc::strong_count(&math), 1);
    });
}

#[test]
fn math_embellished_operator_spacing_belongs_to_the_outermost_group() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = host_page(
            &context,
            layout::LayoutOptions {
                mathml: Some(Arc::new(layout::registry::MathMLLayoutEngine)),
                ..Default::default()
            },
        );
        page.ParseDocumentSource(
            r#"<!doctype html><math id="root" display="block" style="font-size:18px;width:max-content">
            <mn id="x">1</mn><mrow id="group"><mrow><mspace width="3px"/>
            <mo id="op">+</mo><mtext id="tail">z</mtext></mrow></mrow><mn id="y">2</mn></math>"#,
        ).unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        let check = |page: &Page, leading: f64, trailing: f64| {
            let rect = |name| geometry(&page.state, id(&page.state, name))[0].clone();
            let (x, group, y) = (rect("x"), rect("group"), rect("y"));
            assert_eq!(group.x - x.x - x.width, leading);
            assert_eq!(rect("op").x - group.x, 3.);
            assert_eq!(group.width, 3. + rect("op").width + rect("tail").width);
            assert_eq!(y.x - group.x - group.width, trailing);
            assert_eq!(
                rect("root").width,
                x.width + group.width + y.width + leading + trailing
            );
        };
        check(&page, 4., 4.);
        set(&mut page, "op", "lspace", "6px");
        set(&mut page, "op", "rspace", "1em");
        check(&page, 6., 18.);
    });
}

#[test]
fn math_rows_and_fractions_remeasure_when_the_in_flow_pair_changes() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let math = Arc::new(layout::registry::MathMLLayoutEngine);
        let mut page = host_page(
            &context,
            layout::LayoutOptions {
                mathml: Some(math.clone()),
                ..Default::default()
            },
        );
        page.ParseDocumentSource(
            r#"<!doctype html><style>body{margin:0}math{width:max-content;font-size:20px}#b{font-size:11px}</style>
            <math id="root" display="block"><mspace width="5px" height="2px"/>
            <mfrac id="frac" linethickness="3px"><mspace id="a" width="20px" height="7px" depth="2px"/>
            <mspace id="b" width="12px" height="4px" depth="1px"/></mfrac></math>"#,
        )
        .unwrap();
        let rect = |page: &Page, name| geometry(&page.state, id(&page.state, name))[0].clone();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(rect(&page, "root").width, 27.);
        assert_eq!(rect(&page, "frac").width, 22.);
        let a = rect(&page, "a");
        let b = rect(&page, "b");
        assert_eq!((a.x, a.height, b.x, b.height), (6., 9., 10., 5.));
        assert!(b.y >= a.y + a.height + 3.);
        with_root(&page, |root| {
            assert_eq!(fraction_rule(root), Some(LayoutUnit::from_signed(3)))
        });
        // math-depth: auto-add changes the numerator's font-size: math.
        // A fixed author size on the denominator must survive the same change.
        let font_size = |page: &Page, target| {
            let handle = id(&page.state, target);
            let owner = page.Document();
            let doc = owner.GetDocument();
            doc.ResolvedStyleFor(doc.FindNodeById(handle).unwrap())
                .unwrap()
                .ComputedStyle()
                .unwrap()
                .ComputedFontSize()
        };
        assert_eq!(font_size(&page, "a"), 20.);
        set(&mut page, "root", "displaystyle", "false");
        assert!(font_size(&page, "a") < 20.);
        assert_eq!(font_size(&page, "b"), 11.);
        assert!(rect(&page, "b").y < b.y);
        set(&mut page, "root", "displaystyle", "true");
        assert_eq!(font_size(&page, "a"), 20.);
        assert_eq!(rect(&page, "b").y, b.y);
        set(&mut page, "frac", "linethickness", "0");
        with_root(&page, |root| {
            assert_eq!(fraction_rule(root), Some(LayoutUnit::new()))
        });
        set(&mut page, "b", "width", "30px");
        assert_eq!(rect(&page, "root").width, 37.);
        assert_eq!(rect(&page, "a").x, 11.);
        set(&mut page, "b", "style", "display:none");
        with_root(&page, |root| assert_eq!(fraction_rule(root), None));
        assert_eq!(rect(&page, "root").width, 27.);
        set(&mut page, "b", "style", "");
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(rect(&page, "root").width, 37.);
        with_root(&page, |root| {
            assert_eq!(fraction_rule(root), Some(LayoutUnit::new()))
        });
        drop(page);
        assert_eq!(Arc::strong_count(&math), 1);
    });
}

// These two paths used to report UnsupportedLayout before the inline
// line could publish its operator glyphs. Attribute-only changes must
// also withdraw that paint payload when ordinary text becomes sufficient.
#[test]
fn math_operator_paint_tracks_stretch_and_display_style() {
    fn operators(cursor: FragmentCursor<'_>, found: &mut Vec<u16>) {
        if let Some(fragment) = cursor.PhysicalFragment().filter(|f| f.IsMathMLOperator()) {
            let ptr =
                foundation::DynamicTo::<layout::result::PhysicalBoxFragment>(fragment as *const _);
            let operator = unsafe { ptr.as_ref() }.expect("operator box fragment");
            let info = operator.GetMathMLPaintInfo();
            let view = unsafe { info.operator_shape_result_view.Get().as_ref() }.unwrap();
            assert!(view.NumGlyphs() > 0);
            assert!(!info.IsRadicalOperator());
            found.push(info.operator_character);
        }
        for child in cursor.Children() {
            operators(child, found);
        }
    }
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let math = Arc::new(layout::registry::MathMLLayoutEngine);
        let mut page = host_page(
            &context,
            layout::LayoutOptions {
                mathml: Some(math.clone()),
                ..Default::default()
            },
        );
        page.ParseDocumentSource(
            r#"<!doctype html><math id="row" display="block" style="font:20px sans-serif;width:max-content">
            <mo id="left">(</mo><mspace height="40px" width="8px" depth="4px"/>
            <mo id="plus" largeop="true">+</mo></math>"#,
        ).unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        let check = |page: &Page, expected: &str| {
            let mut found = Vec::new();
            with_root(page, |root| operators(root, &mut found));
            assert_eq!(String::from_utf16(&found).unwrap(), expected);
        };
        check(&page, "(+");
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        check(&page, "(+");
        // A displaystyle-only change can keep the published fragment.
        // The next operator change selects using the current math style.
        set(&mut page, "row", "displaystyle", "false");
        check(&page, "(+");
        set(&mut page, "plus", "largeop", "false");
        check(&page, "(");
        set(&mut page, "plus", "largeop", "true");
        check(&page, "(");
        set(&mut page, "left", "stretchy", "false");
        check(&page, "");
        set(&mut page, "row", "displaystyle", "true");
        check(&page, "");
        set(&mut page, "plus", "largeop", "false");
        set(&mut page, "plus", "largeop", "true");
        check(&page, "+");
        set(&mut page, "left", "stretchy", "true");
        check(&page, "(+");
        drop(page);
        assert_eq!(Arc::strong_count(&math), 1);
    });
}

// Both root types previously failed with UnsupportedLayout. The bundled
// test font may lack U+221A. The row and degree must still be laid out.
#[test]
fn math_radicals_keep_the_row_and_reselect_after_degree_changes() {
    fn radicals(cursor: FragmentCursor<'_>, children: &mut Vec<usize>) {
        if let Some(object) = unsafe { cursor.GetLayoutObject().as_ref() }.filter(|o| o.IsMathML())
        {
            let node = object.GetNode();
            let name = node.as_ref().map(|n| n.LocalName());
            if matches!(name, Some("msqrt" | "mroot")) {
                let count = cursor.Children().count();
                if name == Some("msqrt") {
                    let row = cursor.Children().next().unwrap();
                    let child = unsafe { row.GetLayoutObject().as_ref() }.unwrap();
                    assert!(child.IsAnonymous() && child.IsMathML());
                    assert_eq!(row.Children().count(), 2);
                }
                let fragment = cursor.PhysicalFragment().unwrap();
                let ptr = foundation::DynamicTo::<PhysicalBoxFragment>(fragment as *const _);
                let root = unsafe { ptr.as_ref() }.unwrap();
                let has_glyph = unsafe { root.Style().GetFont().as_ref() }
                    .and_then(|f| unsafe { f.PrimaryFont().as_ref() })
                    .is_some_and(|f| f.GlyphForCharacter('√' as u32) != 0);
                let valid = name == Some("msqrt") || count == 2;
                assert_eq!(root.HasExtraMathMLPainting(), valid && has_glyph);
                if root.HasExtraMathMLPainting() {
                    let info = root.GetMathMLPaintInfo();
                    assert!(info.IsRadicalOperator());
                    assert_eq!(info.operator_character, '√' as u16);
                }
                children.push(count);
            }
        }
        for child in cursor.Children() {
            radicals(child, children);
        }
    }
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let math = Arc::new(layout::registry::MathMLLayoutEngine);
        let mut page = host_page(
            &context,
            layout::LayoutOptions {
                mathml: Some(math.clone()),
                ..Default::default()
            },
        );
        page.ParseDocumentSource(
            r#"<!doctype html><math display="block" style="font:20px sans-serif;width:max-content">
            <msqrt id="s"><mspace id="a" width="7px" height="10px"/><mspace width="3px"/></msqrt>
            <mroot id="indexed"><mspace width="9px" height="12px"/><mspace id="degree" width="5px"/></mroot></math>"#,
        ).unwrap();
        let check = |page: &Page, expected: &[usize]| {
            let mut found = Vec::new();
            with_root(page, |root| radicals(root, &mut found));
            assert_eq!(found, expected);
        };
        let width = |page: &Page, name| geometry(&page.state, id(&page.state, name))[0].width;
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        check(&page, &[1, 2]);
        let original = width(&page, "s");
        let indexed = width(&page, "indexed");
        set(&mut page, "a", "width", "18px");
        assert_eq!(width(&page, "s"), original + 11.);
        set(&mut page, "degree", "style", "display:none");
        check(&page, &[1, 1]);
        assert_eq!(width(&page, "indexed"), 9.);
        assert!(indexed > 9.);
        set(&mut page, "degree", "style", "");
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        check(&page, &[1, 2]);
        assert_eq!(width(&page, "indexed"), indexed);
        drop(page);
        assert_eq!(Arc::strong_count(&math), 1);
    });
}

#[test]
fn math_multiscripts_share_baselines_and_recover_after_a_missing_slot() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = host_page(
            &context,
            layout::LayoutOptions {
                mathml: Some(Arc::new(layout::registry::MathMLLayoutEngine)),
                ..Default::default()
            },
        );
        page.ParseDocumentSource(
            r#"<!doctype html><math display="block" style="width:max-content;font-size:20px">
            <mmultiscripts id="box"><mspace id="base" width="12px" height="8px"/>
            <mspace id="sub" width="4px" height="6px"/><mspace id="sup" width="7px" height="3px"/>
            <mprescripts/><mspace id="pre" width="9px" height="13px"/><none id="slot"/>
            </mmultiscripts></math>"#,
        )
        .unwrap();
        let rect = |page: &Page, name| geometry(&page.state, id(&page.state, name))[0].clone();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        let base = rect(&page, "base");
        let pre = rect(&page, "pre");
        let sub = rect(&page, "sub");
        let sup = rect(&page, "sup");
        assert_eq!(pre.x + pre.width, base.x);
        assert_eq!(sub.x, base.x + base.width);
        assert_eq!(sup.x, sub.x);
        assert_eq!(pre.y + pre.height, sub.y + sub.height);
        assert!(sup.y + sup.height <= sub.y);
        let width = rect(&page, "box").width;
        set(&mut page, "slot", "style", "display:none");
        assert_eq!(rect(&page, "box").width, 32.);
        assert!(rect(&page, "pre").x > rect(&page, "sup").x);
        set(&mut page, "slot", "style", "");
        assert_eq!(rect(&page, "box").width, width);
        assert_eq!(rect(&page, "pre").x, pre.x);
    });
}

#[test]
fn math_movable_limits_reselect_on_an_inherited_math_style_change() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = host_page(
            &context,
            layout::LayoutOptions {
                mathml: Some(Arc::new(layout::registry::MathMLLayoutEngine)),
                ..Default::default()
            },
        );
        page.ParseDocumentSource(
            r#"<!doctype html><math id="root" display="block" style="width:max-content;font-size:20px">
            <munderover id="box"><mrow><mo id="op" movablelimits="true">+</mo></mrow>
            <mspace id="under" width="30px" height="5px"/><mspace id="over" width="10px" height="4px"/>
            </munderover></math>"#,
        ).unwrap();
        let rect = |page: &Page, name| geometry(&page.state, id(&page.state, name))[0].clone();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        let width = rect(&page, "root").width;
        assert_eq!(rect(&page, "box").width, 30.);
        assert_eq!(rect(&page, "over").x, rect(&page, "under").x + 10.);
        set(&mut page, "root", "displaystyle", "false");
        assert!(rect(&page, "root").width > width);
        assert_eq!(rect(&page, "over").x, rect(&page, "under").x);
        set(&mut page, "op", "movablelimits", "false");
        assert_eq!(rect(&page, "root").width, width);
        set(&mut page, "op", "movablelimits", "TRUE");
        assert!(rect(&page, "root").width > width);
        set(&mut page, "root", "displaystyle", "true");
        assert_eq!(rect(&page, "root").width, width);
    });
}

// The old selector reported UnsupportedLayout even with the engine installed.
#[test]
fn math_padded_content_moves_independently_of_its_box_and_baseline() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = host_page(
            &context,
            layout::LayoutOptions {
                mathml: Some(Arc::new(layout::registry::MathMLLayoutEngine)),
                ..Default::default()
            },
        );
        page.ParseDocumentSource(
            r#"<!doctype html><math id="root" display="block" style="width:max-content">
            <mspace id="lead" width="5px" height="4px" depth="2px"/>
            <mpadded id="box" height="14px" depth="5px" lspace="3px" voffset="-2px">
              <mspace id="a" width="12px" height="8px" depth="1px"/>
              <mspace id="b" width="10px" height="4px" depth="3px"/>
            </mpadded></math>"#,
        )
        .unwrap();
        let rect = |page: &Page, name| geometry(&page.state, id(&page.state, name))[0].clone();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        let padded = rect(&page, "box");
        assert_eq!((padded.width, padded.height), (22., 19.));
        assert_eq!(rect(&page, "lead").y, padded.y + 10.);
        assert_eq!(rect(&page, "a").x, padded.x + 3.);
        assert_eq!(rect(&page, "b").x, padded.x + 15.);
        assert_eq!(rect(&page, "a").y, padded.y + 8.);
        assert_eq!(rect(&page, "b").y, padded.y + 12.);
        set(&mut page, "box", "voffset", "4px");
        assert_eq!(rect(&page, "a").y, padded.y + 2.);
        assert_eq!(rect(&page, "lead").y, padded.y + 10.);
        set(&mut page, "box", "lspace", "-4px");
        assert_eq!(rect(&page, "b").x, padded.x + 12.);
        assert_eq!(rect(&page, "root").width, 27.);
        set(&mut page, "box", "width", "11px");
        assert_eq!(rect(&page, "root").width, 16.);
        assert_eq!(rect(&page, "a").width, 12.);
        set(&mut page, "box", "width", "50%");
        set(&mut page, "box", "height", "auto");
        set(&mut page, "box", "depth", "auto");
        assert_eq!(rect(&page, "root").width, 27.);
        // Only a local style recalc reads the new height/depth. Changing
        // the children alone still uses the old box metrics.
        set(&mut page, "b", "style", "display:none");
        assert_eq!(rect(&page, "box").height, 19.);
        assert_eq!(rect(&page, "root").width, 17.);
        set(&mut page, "b", "style", "");
        assert_eq!(rect(&page, "root").width, 27.);
        assert_eq!(rect(&page, "box").height, 19.);
        set(&mut page, "box", "voffset", "1px");
        assert_eq!(rect(&page, "box").height, 11.);
    });
}

#[test]
fn math_padded_metric_selectors_recalculate_without_direct_geometry_updates() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = host_page(
            &context,
            layout::LayoutOptions {
                mathml: Some(Arc::new(layout::registry::MathMLLayoutEngine)),
                ..Default::default()
            },
        );
        page.ParseDocumentSource(
            r#"<!doctype html><style>#box[height="25px"]{border:2px solid green}</style>
            <math display="block" style="width:max-content">
            <mpadded id="box" height="14px" depth="5px">
              <mspace width="12px" height="8px" depth="3px"/>
            </mpadded></math>"#,
        )
        .unwrap();
        let height = |page: &Page| geometry(&page.state, id(&page.state, "box"))[0].height;
        let remove = |page: &mut Page, name: &str| {
            page.ApplyDOMMutation(DOMMutation {
                mutation_type: DOMMutationType::kRemoveAttribute,
                target_node_id: id(&page.state, "box"),
                name: name.into(),
                ..Default::default()
            })
            .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        };
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        set(&mut page, "box", "depth", "12px");
        assert_eq!(height(&page), 19.);
        set(&mut page, "box", "height", "25px");
        assert_eq!(height(&page), 41.);
        set(&mut page, "box", "depth", "10px");
        set(&mut page, "box", "height", "18px");
        assert_eq!(height(&page), 28.);
        remove(&mut page, "height");
        remove(&mut page, "depth");
        assert_eq!(height(&page), 28.);
        set(&mut page, "box", "voffset", "1px");
        assert_eq!(height(&page), 11.);
    });
}
