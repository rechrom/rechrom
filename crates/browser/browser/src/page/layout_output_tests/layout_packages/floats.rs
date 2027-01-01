//! A float with unchanged dimensions used to leave the old exclusion behind
//! when its shape changed. Test the real line breaker and shape cache.
use super::*;
use layout::registry::{
    ExclusionSpace, FloatPlacementEngine, FloatShapeUpdate, IFloatPlacementEngine,
    IShapeOutsideEngine, LogicalSize, PositionedFloat, Shape, ShapeOutsideEngine,
    UnpositionedFloat,
};
use std::sync::atomic::Ordering::Relaxed;

#[derive(Default)]
struct Counts {
    creates: AtomicUsize,
    updates: AtomicUsize,
}

struct Contours(Arc<Counts>);

impl IShapeOutsideEngine for Contours {
    fn PerformanceOwner(&self) -> &'static str {
        ShapeOutsideEngine.PerformanceOwner()
    }
    fn Create(
        &self,
        object: &LayoutBox,
        mut size: LogicalSize,
        basis: LayoutUnit,
    ) -> Box<dyn Shape> {
        self.0.creates.fetch_add(1, Relaxed);
        size.inline_size -= LayoutUnit::from_signed(3);
        ShapeOutsideEngine.Create(object, size, basis)
    }
    fn Update(&self, update: FloatShapeUpdate<'_>) {
        self.0.updates.fetch_add(1, Relaxed);
        ShapeOutsideEngine.Update(update);
    }
}

struct Placement {
    widths: AtomicUsize,
    positions: AtomicUsize,
    engine: FloatPlacementEngine,
}

impl IFloatPlacementEngine for Placement {
    fn PerformanceOwner(&self) -> &'static str {
        self.engine.PerformanceOwner()
    }
    fn MarginBoxInlineSize(&self, float: &mut UnpositionedFloat<'_>) -> LayoutUnit {
        self.widths.fetch_add(1, Relaxed);
        self.engine.MarginBoxInlineSize(float)
    }
    fn Position(
        &self,
        float: &mut UnpositionedFloat<'_>,
        space: &mut ExclusionSpace,
    ) -> PositionedFloat {
        self.positions.fetch_add(1, Relaxed);
        let mut result = self.engine.Position(float, space);
        result.bfc_offset.line_offset += LayoutUnit::from_signed(2);
        result
    }
    fn ShapePerformanceOwner(&self) -> Option<&'static str> {
        self.engine.ShapePerformanceOwner()
    }

    fn UpdateShape(&self, update: FloatShapeUpdate<'_>) {
        self.engine.UpdateShape(update);
    }

    fn CreateShape(
        &self,
        object: &LayoutBox,
        size: LogicalSize,
        basis: LayoutUnit,
    ) -> Box<dyn Shape> {
        self.engine.CreateShape(object, size, basis)
    }
}

#[test]
fn supplied_float_and_shape_services_follow_style_and_document_changes() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let counts = Arc::new(Counts::default());
        let probe = Arc::new(Placement {
            widths: AtomicUsize::new(0),
            positions: AtomicUsize::new(0),
            engine: FloatPlacementEngine::new(Some(Box::new(Contours(counts.clone())))),
        });
        let registry = layout::CreateLayoutRegistry(layout::LayoutOptions {
            floats: Some(probe.clone()),
            ..Default::default()
        });
        let mut rendering = styled_engines();
        rendering.initial.layout =
            Some(Rc::new(RefCell::new(layout::LayoutEngine::new(&registry))));
        drop(registry);
        let mut page = Page::new(PageConfig::new(&context, 320., 200., rendering)).unwrap();
        let calls = || {
            [
                probe.widths.load(Relaxed),
                probe.positions.load(Relaxed),
                counts.creates.load(Relaxed),
                counts.updates.load(Relaxed),
            ]
        };
        let x = |page: &Page, name| geometry(&page.state, id(&page.state, name))[0].x;
        for width in [48, 70] {
            let before = calls();
            page.ParseDocumentSource(&format!(r#"<!doctype html><style>
                body{{margin:0;font:0/0 sans-serif}}
                #a{{float:left;width:{width}px;height:30px;shape-outside:inset(0 12px 0 0)}}
                </style><div style="width:160px"><span id="a"></span><span id="one" style="display:inline-block;vertical-align:top;width:20px;height:10px"></span><span style="float:right;width:12px;height:8px"></span></div>"#)).unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!(x(&page, "a"), 2.);
            assert_eq!(x(&page, "one"), f64::from(width - 12 - 3));
            let clean = calls();
            assert!(
                before.into_iter().zip(clean).all(|(a, b)| a < b),
                "{before:?} -> {clean:?}"
            );
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!(calls(), clean);
            for (style, expected) in [
                ("shape-outside:inset(0 20px 0 0)", width - 20 - 3),
                ("shape-outside:none", width),
                ("shape-outside:inset(0 12px 0 0)", width - 12 - 3),
            ] {
                let created = counts.creates.load(Relaxed);
                page.ApplyDOMMutation(DOMMutation {
                    mutation_type: DOMMutationType::kSetAttribute,
                    target_node_id: id(&page.state, "a"),
                    name: "style".into(),
                    value: style.into(),
                    ..Default::default()
                })
                .unwrap();
                page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
                assert_eq!(x(&page, "one"), f64::from(expected), "{style}");
                assert_eq!(counts.creates.load(Relaxed) > created, expected != width);
            }
            assert_eq!(Arc::strong_count(&probe), 2);
        }
        drop(page);
        assert_eq!(Arc::strong_count(&probe), 1);
        drop(probe);
        assert_eq!(Arc::strong_count(&counts), 1);
    });
}
