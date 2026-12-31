//! A fieldset is a DOM form control, but it can lay out ordinary content
//! without a text control service. Exercise both choices through the Page.
use super::*;
use layout::registry::{
    ComputedStyle, ComputedStyleBuilder, FieldsetLayoutEngine, FormLayoutEngine,
    IFieldsetLayoutEngine, IFormLayoutEngine, IInnerEditorLayout, ILayoutObjectFactory,
    LayoutBlockFlow, LayoutBox, LayoutObject, LayoutObjectCreation, LayoutUnit, StyleChangeContext,
    StyleDifference,
};
use std::sync::{
    atomic::{AtomicUsize, Ordering::Relaxed},
    Arc,
};

#[derive(Default)]
struct Controls {
    created: AtomicUsize,
    measured: AtomicUsize,
    edited: AtomicUsize,
}

impl ILayoutObjectFactory for Controls {
    fn Create(
        &self,
        creation: &LayoutObjectCreation<'_>,
        style: &ComputedStyle,
    ) -> *mut LayoutObject {
        self.created.fetch_add(1, Relaxed);
        FormLayoutEngine.Create(creation, style)
    }
}

impl IFormLayoutEngine for Controls {
    fn PerformanceOwner(&self) -> &'static str {
        FormLayoutEngine.PerformanceOwner()
    }

    fn IntrinsicInlineSize(&self, control: &LayoutBox) -> LayoutUnit {
        if control.IsTextField() {
            self.measured.fetch_add(1, Relaxed);
            return LayoutUnit::from_signed(67);
        }
        FormLayoutEngine.IntrinsicInlineSize(control)
    }

    fn IntrinsicBlockSize(&self, control: &LayoutBox, has_geometry: bool) -> LayoutUnit {
        FormLayoutEngine.IntrinsicBlockSize(control, has_geometry)
    }
}

impl IInnerEditorLayout for Controls {
    fn RemoveInnerEditorChild(&self, editor: &mut LayoutBlockFlow, child: &mut LayoutObject) {
        FormLayoutEngine.RemoveInnerEditorChild(editor, child);
    }

    fn InnerEditorAllowsInlineChildren(&self, editor: &LayoutBlockFlow) -> bool {
        FormLayoutEngine.InnerEditorAllowsInlineChildren(editor)
    }

    fn InnerEditorAddChild(
        &self,
        editor: &mut LayoutBlockFlow,
        child: *mut LayoutObject,
        before: *mut LayoutObject,
    ) {
        self.edited.fetch_add(1, Relaxed);
        FormLayoutEngine.InnerEditorAddChild(editor, child, before);
    }

    fn InnerEditorStyleDidChange(
        &self,
        editor: &mut LayoutBlockFlow,
        difference: StyleDifference,
        old_style: *const ComputedStyle,
        new_style: &ComputedStyle,
        context: &StyleChangeContext,
    ) {
        FormLayoutEngine
            .InnerEditorStyleDidChange(editor, difference, old_style, new_style, context);
    }
}

impl IFieldsetLayoutEngine for PackageProbe<FieldsetLayoutEngine, FieldsetLayoutEngine> {
    fn FieldsetAddChild(
        &self,
        fieldset: &mut LayoutBlockFlow,
        child: *mut LayoutObject,
        before: *mut LayoutObject,
    ) {
        self.updates.fetch_add(1, Relaxed);
        self.factory.FieldsetAddChild(fieldset, child, before);
    }

    fn FieldsetInsertedIntoTree(&self, fieldset: &mut LayoutBlockFlow) {
        self.factory.FieldsetInsertedIntoTree(fieldset);
    }

    fn FieldsetUpdateAnonymousChildStyle(
        &self,
        fieldset: &LayoutBlockFlow,
        child: *const LayoutObject,
        builder: &mut ComputedStyleBuilder,
    ) {
        self.factory
            .FieldsetUpdateAnonymousChildStyle(fieldset, child, builder);
    }

    fn FieldsetContentLayoutBox(&self, fieldset: &LayoutBlockFlow) -> *mut LayoutBox {
        self.factory.FieldsetContentLayoutBox(fieldset)
    }

    fn FieldsetScrollWidth(&self, fieldset: &LayoutBlockFlow) -> LayoutUnit {
        self.reads.fetch_add(1, Relaxed);
        self.factory.FieldsetScrollWidth(fieldset)
    }

    fn FieldsetScrollHeight(&self, fieldset: &LayoutBlockFlow) -> LayoutUnit {
        self.factory.FieldsetScrollHeight(fieldset)
    }
}

#[test]
fn controls_and_fieldsets_are_independent_across_document_replacement() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        for (use_controls, use_fieldset) in
            [(false, false), (false, true), (true, false), (true, true)]
        {
            let controls = Arc::new(Controls::default());
            let fieldset = PackageProbe::observe(FieldsetLayoutEngine);
            let registry = layout::CreateLayoutRegistry(layout::LayoutOptions {
                forms: use_controls.then(|| controls.clone() as Arc<_>),
                fieldset: use_fieldset.then(|| fieldset.clone() as Arc<_>),
                ..Default::default()
            });
            let mut rendering = styled_engines();
            rendering.initial.layout =
                Some(Rc::new(RefCell::new(layout::LayoutEngine::new(&registry))));
            drop(registry);
            let mut page = Page::new(PageConfig::new(&context, 320., 200., rendering)).unwrap();
            for width in [32, 44] {
                let before = fieldset.counts();
                let created = controls.created.load(Relaxed);
                let measurements = controls.measured.load(Relaxed);
                let edits = controls.edited.load(Relaxed);
                let child = if use_controls {
                    r#"<input value="abc" id="child" style="appearance:none;box-sizing:content-box;border:0;padding:0;width:max-content;height:18px">"#
                } else {
                    r#"<div id="child" style="width:67px;height:18px"></div>"#
                };
                let html = if use_fieldset {
                    format!(
                        r#"<!doctype html><fieldset id="box" style="border:2px solid;padding:6px 8px;margin:0;width:max-content"><legend id="legend" style="padding:0;width:{width}px;height:12px"></legend>{child}</fieldset>"#
                    )
                } else {
                    format!("<!doctype html>{child}")
                };
                page.ParseDocumentSource(&html).unwrap();
                page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
                let width_of = |name| geometry(&page.state, id(&page.state, name))[0].width;
                assert_eq!(width_of("child"), 67.);
                if use_controls {
                    assert!(controls.created.load(Relaxed) > created);
                    assert!(controls.measured.load(Relaxed) > measurements);
                    assert!(controls.edited.load(Relaxed) > edits);
                } else {
                    assert_eq!(controls.created.load(Relaxed), 0);
                }
                if use_fieldset {
                    assert_eq!(width_of("box"), 87.);
                    assert_eq!(width_of("legend"), width as f64);
                    let first = fieldset.counts();
                    assert!(before.into_iter().zip(first).all(|(a, b)| b > a));
                    assert!(fieldset.updates.load(Relaxed) > 0);
                    page.ApplyDOMMutation(DOMMutation {
                        mutation_type: DOMMutationType::kSetAttribute,
                        target_node_id: id(&page.state, "legend"),
                        name: "style".into(),
                        value: "padding:0;width:96px;height:12px".into(),
                        ..Default::default()
                    })
                    .unwrap();
                    page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
                    assert_eq!(geometry(&page.state, id(&page.state, "box"))[0].width, 116.);
                    let next = fieldset.counts();
                    assert_eq!(next[0], first[0]);
                    assert!(next[1] > first[1] && next[2] > first[2]);

                    // Query the retained box after the algorithm invocation has ended.
                    let reads = fieldset.reads.load(Relaxed);
                    let _lease = page.LeaseLayoutDocument().unwrap();
                    let engine = page.TryGetLayoutEngine().unwrap();
                    let query = engine.Query();
                    let output = query.Output().unwrap();
                    let node = output.Node(id(&page.state, "box")).unwrap();
                    assert_eq!(
                        node.Metric(layout::result::LayoutMetric::ScrollWidth),
                        Some(112.)
                    );
                    assert!(fieldset.reads.load(Relaxed) > reads);
                } else {
                    assert_eq!(fieldset.counts(), [0; 3]);
                }
                let clean = (fieldset.counts(), controls.measured.load(Relaxed));
                page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
                assert_eq!(clean, (fieldset.counts(), controls.measured.load(Relaxed)));
                assert_eq!(
                    Arc::strong_count(&fieldset),
                    if use_fieldset { 3 } else { 1 }
                );
                assert_eq!(
                    Arc::strong_count(&controls),
                    if use_controls { 2 } else { 1 }
                );
            }
            drop(page);
            assert_eq!(Arc::strong_count(&controls), 1);
            assert_eq!(Arc::strong_count(&fieldset), 1);
        }
    });
}
