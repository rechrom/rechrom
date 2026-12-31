//! SVG children follow the document's installed object engine through inline
//! collection, fragment writeback, incremental updates and document replacement.
use super::*;
use layout::registry::{
    FragmentItemWithOffset, ISvgTextAttributesEngine, ISvgTextLayoutEngine, SvgLayoutEngine,
    SvgShapeData, SvgTextAttributesBuildRequest, SvgTextAttributesBuildResult,
    SvgTextAttributesEngine, SvgTextLayoutEngine, SvgTextLayoutInput,
};
use std::sync::{
    atomic::{AtomicUsize, Ordering::Relaxed},
    Arc,
};

#[derive(Default)]
struct Observations {
    single: AtomicUsize,
    chunks: AtomicUsize,
    characters: AtomicUsize,
    layouts: AtomicUsize,
    path: AtomicUsize,
}

struct Attributes(Arc<Observations>);

impl ISvgTextAttributesEngine for Attributes {
    fn Build(&self, request: &SvgTextAttributesBuildRequest<'_>) -> SvgTextAttributesBuildResult {
        let mut result = SvgTextAttributesEngine.Build(request);
        if request.include_ifc_offsets {
            self.0.chunks.fetch_add(1, Relaxed);
            assert_eq!(result.ifc_text_content_offsets.first(), Some(&0));
        } else {
            self.0.single.fetch_add(1, Relaxed);
            assert!(result.ifc_text_content_offsets.is_empty());
        }
        // A changed coordinate and the same allocation must reach writeback.
        let characters = &mut result.data.character_data_list;
        characters[0].1.x += 13.;
        self.0
            .characters
            .store(characters.as_ptr() as usize, Relaxed);
        result
    }
}

struct Text(Arc<Observations>);

impl ISvgTextLayoutEngine for Text {
    fn Layout(
        &self,
        input: SvgTextLayoutInput<'_>,
        items: &mut [FragmentItemWithOffset],
    ) -> foundation::PhysicalSize {
        let characters = input.node.SvgCharacterDataList();
        assert_eq!(
            characters.as_ptr() as usize,
            self.0.characters.load(Relaxed)
        );
        let x = characters[0].1.x;
        let size = SvgTextLayoutEngine.Layout(input, items);
        let first = items.iter().find(|entry| entry.item.IsSvgText()).unwrap();
        assert_eq!(first.item.OffsetInContainerFragment().left.ToFloat(), x);
        self.0.layouts.fetch_add(1, Relaxed);
        size
    }
}

#[test]
fn svg_children_share_live_inputs_across_updates_and_documents() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let observed = Arc::new(Observations::default());
        let paths = observed.clone();
        let svg = SvgLayoutEngine::new(
            Box::new(move |shape: &SvgShapeData| {
                let path = paint_skia::svg_shape_path::CreateSvgShapePath(shape);
                paths
                    .path
                    .store(Arc::as_ptr(&path) as *const () as usize, Relaxed);
                path
            }),
            Box::new(Attributes(observed.clone())),
            Box::new(Text(observed.clone())),
        );
        let registry = layout::CreateLayoutRegistry(layout::LayoutOptions {
            svg: Some(Arc::new(svg)),
            ..Default::default()
        });
        let rendering = PageRendering {
            layout: Some(Rc::new(RefCell::new(layout::LayoutEngine::new(&registry)))),
            ..styled_engines()
        };
        drop(registry);
        let mut host = constraints();
        host.fonts = vec![layout::values::FontFace {
            family: "SvgFixture".into(),
            bytes: include_bytes!("../../../../../../assets/fonts/Roboto-Regular.ttf")
                .as_slice()
                .into(),
            ..Default::default()
        }]
        .into();
        let mut page = context
            .assemble_page(host, None, None, None, rendering)
            .unwrap();
        for (text, builds) in [("H", &observed.single), ("Hello", &observed.chunks)] {
            let before = builds.load(Relaxed);
            observed.path.store(0, Relaxed);
            page.ParseDocumentSource(&format!(
                r#"<!doctype html><svg width="240" height="100">
                <rect id="rect" width="10" height="20"/>
                <text id="label" x="20" y="40" style="font:16px SvgFixture">{text}</text></svg>"#
            ))
            .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert!(builds.load(Relaxed) > before);
            let label = id(&page.state, "label");
            let rect = id(&page.state, "rect");
            let check = |page: &Page, x: f32| {
                let _lease = page.LeaseLayoutDocument().unwrap();
                let engine = page.TryGetLayoutEngine().unwrap();
                let tree = engine.Pointer().ResidentLayoutTree().unwrap();
                let object = tree.GetLayoutObjectForNode(rect).unwrap();
                let path = object.RequireSvgLayout().Shape(object).GetPath().unwrap();
                assert_eq!(
                    std::ptr::from_ref(path).cast::<()>() as usize,
                    observed.path.load(Relaxed)
                );
                let bounds = tree
                    .GetLayoutObjectForNode(label)
                    .unwrap()
                    .ObjectBoundingBox();
                assert_eq!(bounds.x(), x + 13.);
            };
            check(&page, 20.);
            let calls = observed.layouts.load(Relaxed);
            assert!(calls > 0);
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!(observed.layouts.load(Relaxed), calls);
            page.ApplyDOMMutation(DOMMutation {
                mutation_type: DOMMutationType::kSetAttribute,
                target_node_id: label,
                name: "x".into(),
                value: "50".into(),
                ..Default::default()
            })
            .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert!(observed.layouts.load(Relaxed) > calls);
            check(&page, 50.);
        }
        drop(page);
        assert_eq!(Arc::strong_count(&observed), 1);
    });
}
