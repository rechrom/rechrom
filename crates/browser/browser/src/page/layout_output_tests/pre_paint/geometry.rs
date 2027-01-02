//! Check the property slots on the actual LayoutObject occurrence. A detached
//! fragment cannot supply sticky constraints, SVG geometry or mask overflow.
use super::super::{id, layout_engines, page_for, Page, PageConfig, PageRendering};
use layout::lifecycle::PaintInputScope as _;
use paint::registry::pre_paint::{PaintFragmentCursor, PaintRect, PrePaintFragmentData};
use std::cell::RefCell;
use std::rc::Rc;

fn inspect(
    page: &Page,
    target: Option<&str>,
    read: impl FnOnce(PaintFragmentCursor<'_>, &PrePaintFragmentData),
) {
    let node = target.map(|name| (id(&page.state, "parent"), id(&page.state, name)));
    page.TryGetLayoutEngine()
        .unwrap()
        .WithPaintInput(|input| {
            let cursor = match node {
                // The offset lives on the child link. A direct cursor on the
                // child would start a new traversal at the origin.
                Some((parent, id)) => input
                    .NodePaintCursor(parent)
                    .unwrap()
                    .Children()
                    .find(|child| child.PaintData().ViewNodeId() == id)
                    .unwrap(),
                None => input.PaintCursor(),
            };
            let data = cursor.PrePaintData::<PrePaintFragmentData>().unwrap();
            read(cursor, data);
        })
        .unwrap();
}

#[test]
fn layout_view_gets_a_paint_offset_translation_slot_at_zero_offset() {
    crate::test_thread::run(|| {
        let page = page_for("<!doctype html><body>", None);
        inspect(&page, None, |root, data| {
            assert!(root.PaintData().GetLayoutObject().unwrap().IsLayoutView());
            let node = data
                .PaintProperties()
                .unwrap()
                .PaintOffsetTranslation()
                .unwrap();
            paint::artifact::property_cell::with_access(|access| {
                assert_eq!(node.state(access).matrix, Default::default());
            });
        });
    });
}

#[test]
fn paint_offset_translation_rounds_in_css_pixels_at_high_dpr() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let rendering = PageRendering {
            paint: Some(Rc::new(RefCell::new(paint::PaintEngine::default()))),
            ..layout_engines()
        };
        let mut config = PageConfig::new(&context, 320., 200., rendering);
        config.scale = 2.;
        let mut page = Page::new(config).unwrap();
        page.ParseDocumentSource(
            "<!doctype html><body id=parent style='margin:0'><div id=x style='margin-left:.15px;transform:translateX(1px);height:5px'></div>",
        ).unwrap();
        inspect(&page, Some("x"), |cursor, data| {
            assert_eq!(cursor.DocumentResources().unwrap().device_pixel_ratio, 2.);
            // The initial zoom projects .15 CSS px into 19/64 layout pixels.
            // Applying the device scale again would round the translation up.
            assert_eq!(cursor.ViewOffsetInContainer().x, 19. / 64.);
            let node = data
                .PaintProperties()
                .unwrap()
                .PaintOffsetTranslation()
                .unwrap();
            paint::artifact::property_cell::with_access(|access| {
                assert_eq!(node.state(access).matrix.values[12], 0.);
            });
            assert_eq!(data.PaintOffset().left.ToDouble(), 19. / 64.);
        });
    });
}

#[test]
fn sticky_translation_rounds_total_and_retains_local_remainder() {
    crate::test_thread::run(|| {
        let page = page_for(
            "<!doctype html><style>body{margin:0;width:600px}div{position:sticky;width:23px;height:20px}</style>
             <body id=parent><div id=moved style='left:.75px;margin-left:.25px'></div>
             <div id=origin style='left:-1px;margin-left:-.5px'></div>
             <div id=auto></div>",
            None,
        );
        for (name, offset, movement, rounded, residual) in [
            ("moved", 0.25, 0.5, 1., -0.25),
            ("origin", -0.5, 0., 0., -0.5),
        ] {
            inspect(&page, Some(name), |cursor, data| {
                let object = cursor.PaintData().GetLayoutObject().unwrap();
                assert!(object.HasStickyPaintConstraint());
                assert_eq!(object.StickyPaintOffset().x, movement);
                assert_eq!(cursor.ViewOffsetInContainer().x, offset);
                let properties = data.PaintProperties().unwrap();
                let translation = properties.PaintOffsetTranslation().unwrap();
                let sticky = properties.StickyTranslation().unwrap();
                paint::artifact::property_cell::with_access(|access| {
                    let state = sticky.state(access);
                    assert!(std::sync::Arc::ptr_eq(
                        state.parent.as_ref().unwrap(),
                        translation
                    ));
                    assert_eq!(state.matrix.values[12], rounded);
                    // Blink nudges an exact negative half only for the
                    // compositor (paint_property_tree_builder.cc:991-1007).
                    let snap = state
                        .compositor
                        .sticky_constraint
                        .as_ref()
                        .unwrap()
                        .pixel_snap_offset;
                    assert_eq!(snap[0], if offset == -0.5 { -0.499 } else { 0.25 });
                });
                assert_eq!(data.PaintOffset().left.ToDouble(), residual);
            });
        }
        inspect(&page, Some("auto"), |_, data| {
            assert!(data
                .PaintProperties()
                .and_then(|p| p.StickyTranslation())
                .is_none());
        });
    });
}

#[test]
fn svg_root_overflow_clip_follows_computed_overflow() {
    crate::test_thread::run(|| {
        let page = page_for(
            "<!doctype html><style>svg{display:block;width:70px;height:20px}</style>
             <body id=parent><svg id=open style='overflow:visible'></svg>
             <svg id=closed style='overflow:hidden'></svg>",
            None,
        );
        for (name, clips) in [("open", false), ("closed", true)] {
            inspect(&page, Some(name), |_, data| {
                let properties = data.PaintProperties().unwrap();
                assert!(properties.ReplacedContentTransform().is_some());
                assert_eq!(properties.OverflowClip().is_some(), clips);
            });
        }
    });
}

fn assert_mask(data: &PrePaintFragmentData, x: f64, y: f64) {
    let expected = PaintRect {
        x,
        y,
        width: 140.,
        height: 120.,
    };
    let rare = data.RechromPaint().Rare().unwrap();
    assert_eq!(rare.mask_clip_rect, Some(expected));
    let layers = rare.mask_layers.as_ref().unwrap();
    assert_eq!(layers.len(), 1);
    assert!(!layers[0].has_clip);
    assert_eq!(layers[0].clip_rect, expected);
}

#[test]
fn css_no_clip_mask_uses_source_maximum_region_without_clipping() {
    crate::test_thread::run(|| {
        let page = page_for(
            "<!doctype html><body id=parent style='margin:0;padding:30px 20px'>
             <div id=mask style='width:100px;height:80px;mask-image:linear-gradient(black,black);mask-clip:no-clip;mask-origin:content-box'>
             <div style='position:relative;left:-7px;top:-9px;width:140px;height:120px;background:red'></div></div>",
            None,
        );
        inspect(&page, Some("mask"), |_, data| assert_mask(data, 13., 21.));
    });
}

#[test]
fn svg_foreign_object_mask_clip_uses_css_descendant_overflow_bounds() {
    crate::test_thread::run(|| {
        use dom::dom_mutation::{DOMMutation, DOMMutationType};
        use layout::lifecycle::LayoutUpdateKind;
        let mut page = page_for(
            "<!doctype html><body style='margin:0'><svg id=parent style='display:block' width='300' height='150' viewBox='0 0 150 75'>
             <foreignObject id=mask x='20' y='30' width='100' height='80' transform='scale(2)'
               style='overflow:visible;mask-image:linear-gradient(black,black);mask-clip:no-clip'>
             <div id=child style='position:relative;left:-8px;top:-6px;width:140px;height:120px;background:red'></div>
             </foreignObject></svg>",
            None,
        );
        let check = |page: &Page, x| {
            inspect(page, Some("mask"), |cursor, data| {
                // LayoutSVGForeignObject::PhysicalLocation supplies x/y once.
                // The paint offset survives without an HTML translation node.
                assert!(data
                    .PaintProperties()
                    .unwrap()
                    .PaintOffsetTranslation()
                    .is_none());
                let size = cursor.ViewSize();
                assert_eq!((size.width, size.height), (100., 80.));
                let origin = cursor.ViewOffsetInContainer();
                assert_eq!((origin.x, origin.y), (x, 30.));
                assert_eq!(data.PaintOffset().left.ToDouble(), x);
                assert_eq!(data.PaintOffset().top.ToDouble(), 30.);
                assert_mask(data, x - 8., 24.);
                let transform = data.PaintProperties().unwrap().SvgLocalTransform().unwrap();
                paint::artifact::property_cell::with_access(|access| {
                    assert_eq!(transform.state(access).matrix.values[0], 2.);
                });
            });

            // The viewBox and the local scale each double the position.
            // The inverse must undo both before subtracting the box location.
            let layout = page.TryGetLayoutEngine().unwrap();
            let query = layout.Query();
            let output = query.Output().unwrap();
            for (name, left, top) in [("mask", x, 30.), ("child", x - 8., 24.)] {
                let node = output.Node(id(&page.state, name)).unwrap();
                let bounds = node.HTMLBoundingClientRectNoLifecycleUpdate(1.);
                assert_eq!(
                    (bounds.x() as f64, bounds.y() as f64),
                    (4. * left, 4. * top)
                );
                let rect = node.ClientRects()[0];
                assert_eq!((rect.x, rect.y), (4. * left, 4. * top));
                let point = foundation::PhysicalOffset::FromPointFRound(&gfx::PointF::new(
                    bounds.x() + 12.,
                    bounds.y() + 20.,
                ));
                let local = node.AbsoluteToLocalPoint(&point);
                assert_eq!((local.left.ToDouble(), local.top.ToDouble()), (3., 5.));
            }
        };
        check(&page, 20.);
        page.ApplyDOMMutation(DOMMutation {
            mutation_type: DOMMutationType::kSetAttribute,
            target_node_id: id(&page.state, "mask"),
            name: "x".into(),
            value: "50".into(),
            ..Default::default()
        })
        .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        check(&page, 50.);
    });
}
