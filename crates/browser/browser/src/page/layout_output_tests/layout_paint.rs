//! Drive the selected publication, retained restyle and scroll engines through
//! a Page and its document's Layout doors.
use layout::lifecycle::PaintInputScope as _;
use super::*;
use dom::DOMLayoutMutations;
use layout::lifecycle::{ScrollLayoutFallback, ScrollLayoutResult};
use layout::registry::{
    AnimatedPaintInputs, ComputedStyle, ILayoutPublicationEngine, IRetainedPaintEngine, IScrollPaintPropertyEngine,
    LayoutObject, LayoutObjectTree, LayoutPaintEngine, LayoutPublication, LayoutPublicationEngine,
    PaintInputUpdate, RetainedPaintEngine, RetainedPaintInputs, ScrollPaintPropertyEngine,
    ScrollPaintUpdate,
};
use layout::result::{LayoutResultHandle, PaintResources};
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Calls {
    events: Vec<&'static str>,
    animation_bindings: Vec<usize>,
    reject_style: bool,
    miss_index: bool,
}

#[derive(Clone, Default)]
struct Probe(Arc<Mutex<Calls>>);

impl Probe {
    fn events(&self) -> Vec<&'static str> {
        std::mem::take(&mut self.0.lock().unwrap().events)
    }

    fn page(&self, context: &crate::BrowserContext) -> Page {
        let paint = LayoutPaintEngine::new(
            Box::new(self.clone()),
            Box::new(self.clone()),
            Box::new(self.clone()),
        );
        let registry = layout::CreateLayoutRegistry(layout::LayoutOptions {
            paint: Some(Arc::new(paint)),
            ..Default::default()
        });
        let mut rendering = styled_engines();
        rendering.initial.SetTestLayout(crate::layout_instances(registry.clone(), Default::default()));
        Page::new(PageConfig::new(context, 320., 200., rendering)).unwrap()
    }
}

impl ILayoutPublicationEngine for Probe {
    fn BuildResources(&self, input: LayoutPublication<'_>) -> PaintResources {
        assert!(!input.IsDocumentImage());
        self.0.lock().unwrap().events.push("resources");
        input.ResourcesWithBackground(layout::values::BaseBackgroundFacts {
            color: foundation::PaintColor {
                red: 0.25,
                green: 0.,
                blue: 0.,
                alpha: 1.,
            },
            paints_opaque: true,
            clear: true,
        })
    }

    fn UpdateDescendantDependentFlags(&self, root: &LayoutObject) {
        self.0.lock().unwrap().events.push("layers");
        LayoutPublicationEngine.UpdateDescendantDependentFlags(root)
    }
}

impl IRetainedPaintEngine for Probe {
    fn UpdateStyle(
        &self,
        tree: &mut LayoutObjectTree,
        node_id: u64,
        style: &ComputedStyle,
        resources: &layout::values::StyleResourceBindings<'_>,
    ) -> Option<PaintInputUpdate> {
        self.0.lock().unwrap().events.push("bind");
        RetainedPaintEngine.UpdateStyle(tree, node_id, style, resources)
    }

    fn Refresh(&self, inputs: RetainedPaintInputs<'_>) -> bool {
        assert!(!inputs.changed.is_empty());
        let mut calls = self.0.lock().unwrap();
        calls.events.push("style");
        if std::mem::take(&mut calls.reject_style) {
            return false;
        }
        drop(calls);
        RetainedPaintEngine.Refresh(inputs)
    }

    fn UpdateAnimatedStyle(&self, inputs: AnimatedPaintInputs<'_>) -> Option<usize> {
        let rebound = RetainedPaintEngine.UpdateAnimatedStyle(inputs)?;
        let mut calls = self.0.lock().unwrap();
        calls.events.push("animation");
        calls.animation_bindings.push(rebound);
        Some(rebound)
    }
}

impl IScrollPaintPropertyEngine for Probe {
    fn RefreshIndexed(&self, update: ScrollPaintUpdate<'_>) -> bool {
        assert_eq!(update.changed.len(), 1);
        let mut calls = self.0.lock().unwrap();
        calls.events.push("index");
        if std::mem::take(&mut calls.miss_index) {
            return false;
        }
        drop(calls);
        ScrollPaintPropertyEngine.RefreshIndexed(update)
    }

    fn RefreshAll(&self, update: ScrollPaintUpdate<'_>, reuse_sticky_constraints: bool) {
        self.0
            .lock()
            .unwrap()
            .events
            .push(if reuse_sticky_constraints {
                "walk"
            } else {
                "mixed"
            });
        // Exercise a changed LayoutResult on the next mixed update.
        if !reuse_sticky_constraints {
            update.root.SetNeedsLayout(c"mixed scroll fixture".as_ptr());
        }
        ScrollPaintPropertyEngine.RefreshAll(update, reuse_sticky_constraints)
    }

    fn CommitCullOrigins(&self, fragments: &LayoutResultHandle, changed: &HashSet<u64>) -> usize {
        self.0.lock().unwrap().events.push(if changed.is_empty() {
            "coverage"
        } else {
            "cull"
        });
        ScrollPaintPropertyEngine.CommitCullOrigins(fragments, changed)
    }
}

fn current(page: &Page) -> LayoutResultHandle {
    let _lease = page.LeaseLayoutDocument().unwrap();
    let engine = page.TryGetLayoutEngine().unwrap();
    engine.WithPaintInput(|output| {
        assert_eq!(
            output
                .DocumentResources()
                .unwrap()
                .base_background_color
                .red,
            0.25
        );
        output.Handle().clone()
    }).unwrap()
}

#[test]
fn publication_and_restyle_follow_the_document_engine() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let probe = Probe::default();
        let mut page = probe.page(&context);
        for _ in 0..2 {
            page.ParseDocumentSource(
                "<!doctype html><div id=b style='height:20px;background:red;opacity:.3'></div>",
            )
            .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!(probe.events(), ["resources", "layers"]);
            let node = id(&page.state, "b");
            let first = current(&page);
            for (reject, opacity) in [(false, ".4"), (true, ".5")] {
                probe.0.lock().unwrap().reject_style = reject;
                page.state.ApplyDOMMutation(
                    &DOMMutation {
                        mutation_type: DOMMutationType::kSetAttribute,
                        target_node_id: node,
                        name: "style".into(),
                        value: format!("height:20px;background:blue;opacity:{opacity}"),
                        ..Default::default()
                    },
                    &mut |_, _| {},
                );
                page.UpdateStyle().unwrap();
                let frame = main_document(&page.state);
                {
                    let mut heap = foundation::LayoutHeapScope::new();
                    heap.DeferCollection();
                    let owner = frame.document.borrow();
                    let mut layout = frame.Layout().borrow_mut();
                    {
                        let _lease = layout::lifecycle::DocumentLease::new(owner.GetDocument());
                        // A cursor binds this object's sidecar lazily on the first visit.
                        assert!(layout.WithPaintInput(|input| input.NodePaintCursor(node).is_some()).unwrap());
                    }
                    assert!(owner.EmitPaintInputs(
                        node,
                        &frame.interaction_state.borrow(),
                        |doc, mutation| { !layout.UpdateTree(doc, mutation).is_empty() }
                    ));
                    let _lease = layout::lifecycle::DocumentLease::new(owner.GetDocument());
                    assert!(!layout.Layout().laid_out);
                    assert!(layout.UpdateFrame(layout::mutation::FrameUpdate::PreparePaint).paint);
                }
                if reject {
                    assert_eq!(probe.events(), ["bind", "style", "resources", "layers"]);
                    current(&page);
                } else {
                    assert_eq!(probe.events(), ["bind", "style"]);
                    assert!(first.PtrEq(&current(&page)));
                }
            }
            let frame = main_document(&page.state);
            let owner = frame.document.borrow();
            let mut layout = frame.Layout().borrow_mut();
            let retained = layout.WithPaintInput(|input| input.Handle().clone()).unwrap();
            let _heap = foundation::LayoutHeapScope::new();
            assert!(owner.UpdateAnimatedPaintInputs(&mut *layout, &[node]));
            assert_eq!(probe.events(), ["animation"]);
            assert!(layout.WithPaintInput(|input| retained.PtrEq(input.Handle())).unwrap());
        }
        drop(page);
        assert_eq!(Arc::strong_count(&probe.0), 1);
    });
}

#[test]
#[cfg(feature = "inline_layout")]
fn animated_style_only_rebinds_published_occurrences_of_the_source() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let probe = Probe::default();
        let mut page = probe.page(&context);
        page.ParseDocumentSource(
            "<!doctype html><div><span id=a style='background:red;opacity:.6'>one<br>two<br>three</span></div>
             <div id=b style='background:blue;height:20px;opacity:.3'></div>
             <div style='height:60px;column-count:2;column-fill:auto'>
               <div id=c style='height:90px;background:green;opacity:.5'></div>
             </div>",
        )
        .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        let inline = id(&page.state, "a");
        let sibling = id(&page.state, "b");
        let columns = id(&page.state, "c");
        let frame = main_document(&page.state);
        let owner = frame.document.borrow();
        let mut layout = frame.Layout().borrow_mut();
        let _heap = foundation::LayoutHeapScope::new();
        let retained = layout.WithPaintInput(|input| input.Handle().clone()).unwrap();
        // An update before the first paint must neither require an existing
        // sidecar nor bind the other element as a side effect.
        assert!(owner.UpdateAnimatedPaintInputs(&mut *layout, &[sibling, inline]));
        assert_eq!(probe.0.lock().unwrap().animation_bindings, [0, 0]);
        let (lines, boxes) = {
            let _lease = layout::lifecycle::DocumentLease::new(owner.GetDocument());
            let tree = layout.Fragments().unwrap();
            let count = |id| tree.Iter().unwrap().filter(|item| item.NodeId() == id).count();
            (count(inline), count(columns))
        };
        assert!(lines >= 3);
        assert_eq!(boxes, 2);
        assert!(owner.UpdateAnimatedPaintInputs(&mut *layout, &[inline, sibling, columns]));
        assert_eq!(probe.0.lock().unwrap().animation_bindings, [0, 0, lines, 1, boxes]);
        assert!(layout.WithPaintInput(|input| retained.PtrEq(input.Handle())).unwrap());
    });
}

#[test]
fn viewport_scroll_preserves_unvisited_fragment_bindings() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let probe = Probe::default();
        let mut page = probe.page(&context);
        page.ParseDocumentSource(
            "<!doctype html><html id=viewport><body style='margin:0'>
             <div style='height:4000px'></div>
             <div id=unrelated style='height:20px;opacity:.5'></div></body></html>",
        )
        .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        let viewport = id(&page.state, "viewport");
        let unrelated = id(&page.state, "unrelated");
        let frame = main_document(&page.state);
        let owner = frame.document.borrow();
        let mut layout = frame.Layout().borrow_mut();
        let mut heap = foundation::LayoutHeapScope::new();
        heap.DeferCollection();
        assert!(owner.UpdateAnimatedPaintInputs(&mut *layout, &[unrelated]));
        assert_eq!(probe.0.lock().unwrap().animation_bindings, [0]);
        probe.events();
        let doc = owner.GetDocument();
        layout.UpdateScroll(layout::mutation::ScrollUpdate::Offset(
            viewport, Offset { x: 0., y: 40. },
            layout_style::style::scroll_enums::mojom::blink::ScrollType::kProgrammatic,
        ));
        let mut result = ScrollLayoutResult::Refused(ScrollLayoutFallback::NoResidentResult);
        layout.UpdateFrame(layout::mutation::FrameUpdate::ScrollPaint {
            document: doc, offset_only: true, refresh_cull_rect: false, result: &mut result,
        });
        assert_eq!(result, ScrollLayoutResult::Retained());
        assert_eq!(probe.events(), ["index"]);
        // A viewport offset change updates the LayoutView. It must not
        // materialize an occurrence of an unrelated, unpainted object.
        assert!(owner.UpdateAnimatedPaintInputs(&mut *layout, &[unrelated]));
        assert_eq!(probe.0.lock().unwrap().animation_bindings, [0, 0]);
    });
}

#[test]
fn scroll_dispatches_miss_rebuild_coverage_and_mixed_input_in_order() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let probe = Probe::default();
        let mut page = probe.page(&context);
        page.ParseDocumentSource(
            "<!doctype html><div id=s style='width:80px;height:20px;overflow:hidden'>
             <div id=sticky style='position:sticky;top:0;height:10px'></div>
             <div style='height:200px'></div></div>",
        )
        .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        let first = current(&page);
        assert_eq!(probe.events(), ["resources", "layers"]);
        let scroller = id(&page.state, "s");
        let sticky = id(&page.state, "sticky");
        let frame = main_document(&page.state);
        let owner = frame.document.borrow();
        let doc = owner.GetDocument();
        let old_id = {
            let _lease = layout::lifecycle::DocumentLease::new(doc);
            layout::result::PaintFragmentCursor::FromHandle(&first).AsView().Id()
        };
        let scroll = |offset: Option<f64>, offset_only, refresh_cull_rect| {
            let mut heap = foundation::LayoutHeapScope::new();
            heap.DeferCollection();
            let mut layout = frame.Layout().borrow_mut();
            if let Some(y) = offset {
                layout.UpdateScroll(layout::mutation::ScrollUpdate::Offset(
                    scroller, Offset { x: 0., y },
                    layout_style::style::scroll_enums::mojom::blink::ScrollType::kProgrammatic,
                ));
                if offset_only {
                    // Geometry queries can run before the next PrePaint pass.
                    let _lease = layout::lifecycle::DocumentLease::new(doc);
                    layout.WithPaintInput(|input| {
                        let cursor = input.NodePaintCursor(sticky).unwrap();
                        assert_eq!(cursor.paint.StickyOffset().y, y);
                    }).unwrap();
                }
            }
            let mut result = ScrollLayoutResult::Refused(ScrollLayoutFallback::NoResidentResult);
            layout.UpdateFrame(layout::mutation::FrameUpdate::ScrollPaint {
                document: doc, offset_only, refresh_cull_rect, result: &mut result,
            });
            result
        };
        probe.0.lock().unwrap().miss_index = true;
        assert_eq!(
            scroll(Some(10.), true, false),
            ScrollLayoutResult::Retained()
        );
        assert_eq!(probe.events(), ["index", "walk"]);
        assert_eq!(
            scroll(Some(20.), true, false),
            ScrollLayoutResult::Retained()
        );
        assert_eq!(probe.events(), ["index"]);
        let culled = ScrollLayoutResult::Refreshed(ScrollLayoutFallback::CullRectRefresh);
        assert_eq!(scroll(None, true, true), culled);
        assert_eq!(probe.events(), ["coverage"]);
        probe.0.lock().unwrap().miss_index = true;
        assert_eq!(scroll(Some(30.), true, true), culled);
        assert_eq!(probe.events(), ["index", "walk", "cull"]);
        assert!(frame.Layout().borrow().WithPaintInput(|input| first.PtrEq(input.Handle())).unwrap());
        assert_eq!(
            scroll(Some(40.), false, false),
            ScrollLayoutResult::Refreshed(ScrollLayoutFallback::MixedInput)
        );
        assert_eq!(probe.events(), ["mixed"]);
        assert_eq!(
            scroll(Some(50.), false, false),
            ScrollLayoutResult::Refused(ScrollLayoutFallback::NeedsLayout)
        );
        assert!(probe.events().is_empty());
        {
            let _heap = foundation::LayoutHeapScope::new();
            let _lease = layout::lifecycle::DocumentLease::new(doc);
            let mut layout = frame.Layout().borrow_mut();
            assert!(!layout.UpdateFrame(layout::mutation::FrameUpdate::PreparePaint).paint);
            assert!(layout.Layout().laid_out);
            assert!(layout.UpdateFrame(layout::mutation::FrameUpdate::PreparePaint).paint);
        }
        assert_eq!(probe.events(), ["resources", "layers"]);
        assert!(!frame.Layout().borrow().WithPaintInput(|input| first.PtrEq(input.Handle())).unwrap());
        // The old lease still pins its slot. Its publication may no longer write.
        {
            let _lease = layout::lifecycle::DocumentLease::new(doc);
            let layout = frame.Layout().borrow();
            assert!(layout.Fragments().unwrap().Query(old_id).is_none());
            let rejected = unsafe { layout.WriteFragmentPaintData(old_id, |_| ()) };
            assert!(rejected.is_none());
        }
        assert_eq!(
            scroll(Some(60.), true, false),
            ScrollLayoutResult::Retained()
        );
        assert_eq!(probe.events(), ["index"]);
    });
}

#[test]
fn omitting_publication_keeps_layout_clean_geometry_across_documents() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let registry = layout::CreateLayoutRegistry(layout::LayoutOptions {
            paint: None,
            ..Default::default()
        });
        assert!(registry.paint.is_none());
        let mut rendering = styled_engines();
        rendering.initial.SetTestLayout(crate::layout_instances(registry.clone(), Default::default()));
        let mut page = Page::new(PageConfig::new(&context, 320., 200., rendering)).unwrap();
        for width in [37, 58] {
            page.ParseDocumentSource(&format!(
                "<!doctype html><div id=target style='width:{width}px;height:20px'></div>"
            ))
            .unwrap();
            let target = id(&page.state, "target");
            page.UpdateLayout(LayoutUpdateKind::Layout).unwrap();
            assert_eq!(geometry(&page.state, target)[0].width, width as f64);
            let frame = main_document(&page.state);
            let owner = frame.document.borrow();
            let mut layout = frame.Layout().borrow_mut();
            let publish = layout::lifecycle::PrePaintInputUpdate::Document;
            assert!(!layout.UpdateFrame(layout::mutation::FrameUpdate::PaintInputs(owner.GetDocument(), publish)).paint);
            assert!(layout.Fragments().is_none());
            assert!(layout.Query().Output().is_some());
        }
    });
}
