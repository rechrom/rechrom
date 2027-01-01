//! Scrolling publishes one coherent native sticky/property/paint snapshot.
mod support;
use support::test_thread;

use browser::page::Page;
use layout::values::FontFace;
use layout::result::PaintFragmentCursor;
use std::{cell::RefCell, io, rc::Rc};
use loader::network::{URLLoadOperation, URLLoader, URLRequest, URLResponse};

struct Operation(Option<URLResponse>);
impl URLLoadOperation for Operation {
    fn Poll(&mut self) -> io::Result<Option<URLResponse>> {
        Ok(self.0.take())
    }
}
struct FixtureLoader(Vec<u8>);
impl URLLoader for FixtureLoader {
    fn Load(&mut self, request: &URLRequest) -> io::Result<Box<dyn URLLoadOperation>> {
        Ok(Box::new(Operation(Some(URLResponse {
            final_url: request.url.clone(),
            status_code: 200,
            mime_type: "text/html".into(),
            body: self.0.clone(),
            ..Default::default()
        }))))
    }
}
struct XHR;
impl loader::fetch::xhr_transport::XMLHttpRequestTransport for XHR {
    fn Start(
        &mut self,
        _: &loader::fetch::xhr_transport::XMLHttpRequestData,
    ) -> io::Result<Box<dyn loader::fetch::xhr_transport::XMLHttpRequestOperation>> {
        Err(io::Error::other("unexpected fixture XHR"))
    }
}

fn fixture(css: &str, children: &str, overlay: bool) -> Page {
    fixture_with_theme(css, children, overlay, 15, 7, 1.0)
}
fn fixture_with_theme(
    css: &str,
    children: &str,
    overlay: bool,
    auto: i32,
    thin: i32,
    zoom: f32,
) -> Page {
    let html = format!(
        "<!doctype html><style>html{{font-size:16px}}body{{margin:0}}{css}</style>{children}"
    );
    let registry = browser::CreateLayoutRegistry();
    let mut space = browser::CreatePageHostEnvironment(300, 200);
    let theme = space.environment.scrollbar_theme.as_mut().unwrap();
    theme.uses_overlay_scrollbars = overlay;
    theme.auto_thickness = auto;
    theme.thin_thickness = thin;
    space.environment.layout_zoom_factor = zoom as f64;
    space.fonts = vec![FontFace {
        family: "ButtonFixture".into(),
        bytes: include_bytes!("../../../../assets/fonts/Roboto-Regular.ttf")
            .as_slice()
            .into(),
        ..Default::default()
    }]
    .into();
    let mut page = Page::Create(
        Rc::new(RefCell::new(FixtureLoader(html.into_bytes()))),
        Rc::new(RefCell::new(
            image_decoders::skia_image_decoder::SkiaImageDecoder,
        )),
        Rc::new(RefCell::new(browser::CreateSVGImageDecoder(&registry))),
        space,
        Some(browser::page::ScriptEnvironment {
            runtime: Box::new(
                javascript::quickjs_javascript_runtime::QuickJsJavaScriptRuntime::with_max_stack_size(
                    4 * 1024 * 1024,
                ),
            ),
            xhr: Box::new(XHR),
            user_agent: "button-fixture".into(),
            user_agent_metadata: Default::default(),
        }),
        None,
    );
    page.Open("https://page.test/rows.html", 16384, 4096)
        .unwrap();
    for _ in 0..100 {
        page.RunTask().unwrap();
        if !page.IsLoading() {
            break;
        }
    }
    assert!(!page.IsLoading());
    page
}

fn check(page: &mut Page, expression: &str) {
    let result = page.Evaluate(expression, "window-scroll-fixture").unwrap();
    assert!(result.Succeeded(), "{:?}", result.exception);
}

fn pixels(page: &mut Page) -> Vec<u32> {
    let mut pixels = vec![0; 300 * 200];
    page.PaintInto(
        300,
        200,
        1.0,
        &mut pixels,
        software_renderer::PixelFormat::Rgba8888,
        300,
    )
    .unwrap();
    pixels
}

#[test]
fn positioned_grid_child_follows_scroll_translation_and_clip_changes() {
    test_thread::run(|| {
        // The child fits entirely inside the clip. A changed cull rect
        // alone will not invalidate its cached painting layer.
        let mut page = fixture(
            "#grid{display:grid;position:relative;width:117px;height:81px;\
             grid-template-columns:198px;overflow:hidden}\
             #child{position:absolute;top:0;left:61px;width:40px;height:49px;background:blue}",
            "<div id=grid><div id=child></div></div>",
            true,
        );
        let blue = |page: &mut Page| {
            let image = pixels(page);
            (0..117)
                .filter(|&x| image[10 * 300 + x].to_ne_bytes() == [0, 0, 255, 255])
                .collect::<Vec<_>>()
        };
        // Add a translation, update it in place, remove it, then repeat.
        for offset in [0, 1, 7, 0, 20, 0] {
            check(&mut page, &format!("document.getElementById('grid').scrollLeft={offset}"));
            assert_eq!(blue(&mut page), (61 - offset..101 - offset).collect::<Vec<_>>());
        }
        // Change the value on the same clip node.
        for inset in [39, 32] {
            check(&mut page, &format!(
                "document.getElementById('grid').style.clipPath='inset(0 {inset}px 0 0)'"
            ));
            assert_eq!(blue(&mut page), (61..117 - inset).collect::<Vec<_>>());
        }
    });
}

#[test]
fn scroll_origin_change_keeps_the_translation_until_the_offset_moves() {
    test_thread::run(|| {
        let scroller = |style: &str| {
            fixture(
                &format!(
                    "#box{{display:flex;flex-direction:row-reverse;width:100px;height:60px;{style}}}\
                     #box>div{{flex:none;width:60px;height:50px}}\
                     #first{{background:blue}}#second{{background:red}}#third{{background:green}}"
                ),
                "<section id=box><div id=first></div><div id=second></div><div id=third></div></section>",
                true,
            )
        };
        let blue = [0, 0, 255, 255];
        let red = [255, 0, 0, 255];
        let green = [0, 128, 0, 255];
        let flip = "document.getElementById('box').style.direction='rtl'";
        for dx in [0, 5] {
            let mut page = scroller(if dx == 0 {
                "overflow:hidden"
            } else {
                "overflow:hidden;transform:translateX(5px)"
            });
            let sample = |page: &mut Page| {
                let image = pixels(page);
                [10, 55, 59].map(|x| image[20 * 300 + dx + x].to_ne_bytes())
            };
            assert_eq!(sample(&mut page), [red, blue, blue]);
            // Layout sees the new origin, but the existing ScrollTranslation
            // still contributes -80px (paint_property_tree_builder.cc:3516-3561).
            check(&mut page, flip);
            check(
                &mut page,
                &format!(
                    "if(document.getElementById('box').scrollLeft!==0 || \
                     document.getElementById('first').getBoundingClientRect().x!=={dx}) throw Error('geometry')"
                ),
            );
            assert_eq!(sample(&mut page), [red, green, green]);
            check(&mut page, "document.getElementById('box').scrollLeft=0");
            assert_eq!(sample(&mut page), [red, green, green]);
            check(&mut page, "document.getElementById('box').scrollLeft=1");
            assert_eq!(sample(&mut page), [blue, blue, red]);
            check(&mut page, "document.getElementById('box').scrollLeft=0");
            assert_eq!(sample(&mut page), [blue, blue, blue]);
        }

        // A style change on a layer that scrolls overflow also invalidates
        // compositing inputs (paint_layer.cc:2455-2461).
        let mut page = scroller("overflow:auto");
        assert_eq!(pixels(&mut page)[20 * 300 + 10].to_ne_bytes(), red);
        check(&mut page, flip);
        assert_eq!(pixels(&mut page)[20 * 300 + 10].to_ne_bytes(), blue);
    });
}

/// The scroll offset and last cull-rect scroll position of the first
/// scrolling fragment, read under the Document lease. Scroll and border-box
/// sizes are the resident box's (`ViewScrollSize` / `ViewSize`); the slot's
/// raw `scroll_size` / `size` fields are fixture-only.
fn root_scroll_state(
    page: &Page,
) -> Option<(
    layout::values::Offset,
    Option<layout::values::Offset>,
)> {
    let _lease = page.LeaseLayoutDocument();
    let fragments = page.CurrentFrame().unwrap().fragments.clone();
    root_scroll_state_of(&fragments)
}
fn root_scroll_state_of(
    fragments: &layout::result::LayoutResultHandle,
) -> Option<(
    layout::values::Offset,
    Option<layout::values::Offset>,
)> {
    fn find(
        node: PaintFragmentCursor<'_>,
    ) -> Option<(
        layout::values::Offset,
        Option<layout::values::Offset>,
    )> {
        if node.ViewScrollSize().height > node.ViewSize().height
            && node.paint.LastCullRectUpdateScrollPosition().is_some()
        {
            return Some((
                node.paint.ScrollOffset(),
                node.paint.LastCullRectUpdateScrollPosition(),
            ));
        }
        node.Children().find_map(find)
    }
    find(PaintFragmentCursor::FromHandle(fragments))
}

#[test]
fn phased_wheel_refreshes_cull_projection_during_scroll() {
    test_thread::run(|| {
        use interaction::input_events::{Offset, WheelEvent, WheelPhase};

        // The contents must extend past the root scroller's expanded cull
        // rect (kPixelDistanceToExpand = 4000, clamped to the scroll range):
        // CullRect::HasScrolledEnough (cull_rect.cc:507-530) never refreshes
        // a cull rect that already contains the whole contents rect, so a
        // 3000px page would keep its first cull rect in Chromium too.
        let mut page = fixture("body{height:10000px}", "<div></div>", true);
        let initial = root_scroll_state(&page)
            .expect("root scroll fragment");
        // The host presents the committed tree before it routes wheel input
        // to the compositor's InputHandlerProxy.
        pixels(&mut page);
        page.Dispatch(&interaction::input_events::InputEvent::Wheel(WheelEvent {
            phase: WheelPhase::kBegan,
            delta: Offset { x: 0.0, y: 700.0 },
            position: Offset { x: 40.0, y: 40.0 },
            ..Default::default()
        }))
        .unwrap();
        let active = root_scroll_state(&page).unwrap();
        assert!(active.0.y >= 700.0);
        assert_eq!(
            active.1,
            Some(active.0),
            "active PrePaint refreshes cull projection at the hysteresis boundary"
        );
        assert_ne!(active.1, initial.1);

        page.Dispatch(&interaction::input_events::InputEvent::Wheel(WheelEvent {
            phase: WheelPhase::kEnded,
            position: Offset { x: 40.0, y: 40.0 },
            ..Default::default()
        }))
        .unwrap();
        let ended = root_scroll_state(&page).unwrap();
        assert_eq!(ended.0, active.0);
        assert_eq!(
            ended.1, active.1,
            "wheel end does not introduce a separate cull refresh path"
        );
    });
}

#[test]
fn cached_box_decoration_includes_the_edge_outside_the_initial_cull_rect() {
    test_thread::run(|| {
        // One DrawingDisplayItem spans both viewports. Its bottom edge is
        // outside the initial expanded cull rect (cull_rect.cc:507-530).
        let mut page = fixture(
            "body{height:10000px}div{box-sizing:border-box;width:180px;height:8000px;\
             background:lime;border:16px solid red;border-bottom-color:blue}",
            "<div></div>",
            true,
        );
        let top = pixels(&mut page);
        assert_eq!(top[8 * 300 + 90].to_ne_bytes(), [255, 0, 0, 255]);
        check(&mut page, "scrollTo(0,7900)");
        for _ in 0..3 {
            page.RunTask().unwrap();
        }
        let bottom = pixels(&mut page);
        assert_eq!(bottom[70 * 300 + 90].to_ne_bytes(), [0, 255, 0, 255]);
        assert_eq!(bottom[92 * 300 + 90].to_ne_bytes(), [0, 0, 255, 255]);
    });
}

#[test]
fn root_sticky_fixed_and_clipped_pixels_follow_scroll_and_return() {
    test_thread::run(|| {
        let mut page = fixture(
            "body{height:1800px}#sticky{position:sticky;top:0;width:100px;height:20px;background:yellow}#fixed{position:fixed;top:7px;right:20px;width:23px;height:23px;background:black}#fixedparent{position:fixed;top:50px;right:20px;width:40px;height:60px}#fixedsticky{position:sticky;top:0;height:15px;background:black}.section{height:300px}#clip{width:40px;height:30px;overflow:hidden;border-radius:8px}#layer{width:70px;height:60px;background:magenta;opacity:.8}",
            "<div id=sticky></div><div id=fixed></div><div id=fixedparent><div id=fixedsticky></div></div><div class=section style='background:red'></div><div class=section style='background:lime'><div id=clip><div id=layer></div></div></div><div class=section style='background:blue'></div><div class=section style='background:cyan'></div><div class=section style='background:magenta'></div><div class=section style='background:yellow'></div>", true);
        let original = pixels(&mut page);
        for y in [180, 360, 700, 1250, 180, 0] {
            check(
                &mut page,
                &format!("scrollTo(0,{y}); if(scrollY!=={y})throw Error('scroll');"),
            );
            for _ in 0..3 {
                page.RunTask().unwrap();
            }
            check(&mut page, "if(document.getElementById('sticky').getBoundingClientRect().y!==0)throw Error('root sticky');if(document.getElementById('fixed').getBoundingClientRect().y!==7)throw Error('fixed');if(document.getElementById('fixedsticky').getBoundingClientRect().y!==50)throw Error('fixed ancestor sticky');");
            let tree = &page.CurrentFrame().unwrap().fragments;
            fn sticky(node: PaintFragmentCursor<'_>) {
                if let Some(constraint) = node.paint.StickyConstraint() {
                    if let Some(axis) = constraint.vertical {
                        assert_eq!(axis.current_sticky_offset, node.paint.StickyOffset().y,
                            "native matrix and compositor recorded basis must be published together");
                    }
                }
                for child in node.Children() {
                    sticky(child);
                }
            }
            sticky(PaintFragmentCursor::FromHandle(tree));
            // Validate the sticky basis published in Paint property state.
            let artifact_ref = page.CurrentPaintArtifact().unwrap();
            let artifact = &artifact_ref;
            let mut transforms = std::collections::HashMap::new();
            for chunk in artifact.chunks.get(&paint::artifact::artifact_access()) {
                let mut node = Some(chunk.properties.transform.clone());
                while let Some(transform) = node {
                    transforms.insert(transform.id, transform.clone());
                    node = paint::artifact::property_cell::with_access(|access| {
                        transform.state(access).parent.clone()
                    });
                }
            }
            let mut checked = 0;
            for transform in transforms.values() {
                let (sticky, ty) = paint::artifact::property_cell::with_access(|access| {
                    let state = transform.state(access);
                    (state.sticky_constraint, state.matrix.values[13])
                });
                if let Some(axis) = sticky.and_then(|constraint| constraint.vertical) {
                    assert_eq!(ty, axis.current_sticky_offset);
                    checked += 1;
                }
            }
            // CompositingReasonFinder gives kStickyPosition only for a
            // scroll-dependent offset (compositing_reason_finder.cc:325-333;
            // StickyPositionScrollingConstraints::HasScrollDependentOffset);
            // the sticky inside the fixed parent is fixed to the view, so
            // only the root sticky publishes a constraint.
            assert_eq!(checked, 1, "only the root sticky transform has a scroll-dependent constraint");
            drop(artifact_ref);
            let output = pixels(&mut page);
            assert_eq!(output[10 * 300 + 50].to_ne_bytes(), [255, 255, 0, 255]);
            let colors = [
                [255, 0, 0, 255],
                [0, 255, 0, 255],
                [0, 0, 255, 255],
                [0, 255, 255, 255],
                [255, 0, 255, 255],
                [255, 255, 0, 255],
            ];
            let section = ((y + 100 - 20) / 300) as usize;
            assert_eq!(output[100 * 300 + 150].to_ne_bytes(), colors[section]);
            if y == 0 {
                // A scroll shows the overlay scrollbar thumb, which fades out
                // only after its delay (cc ScrollbarAnimationController::
                // DidScrollUpdate); the content must match the original
                // frame, the overlay scrollbar strip may still show the thumb.
                const OVERLAY_SCROLLBAR: usize = 15;
                let content = |pixels: &[u32]| -> Vec<u32> {
                    pixels
                        .chunks(300)
                        .flat_map(|row| row[..300 - OVERLAY_SCROLLBAR].to_vec())
                        .collect()
                };
                assert_eq!(content(&output), content(&original));
            }
        }
        check(&mut page, "document.body.style.height='2400px';document.getElementById('sticky').style.background='cyan';scrollTo(0,500)");
        for _ in 0..3 {
            page.RunTask().unwrap();
        }
        check(&mut page, "if(document.getElementById('sticky').getBoundingClientRect().y!==0)throw Error('changed-layout sticky');");
        assert_eq!(
            pixels(&mut page)[10 * 300 + 50].to_ne_bytes(),
            [0, 255, 255, 255]
        );
    });
}


#[test]
fn post_layout_clamp_updates_dom_sticky_and_does_not_restore_on_expansion() {
    test_thread::run(|| {
        let mut page = fixture(
            "#sticky{position:sticky;top:0;height:20px;background:yellow}#content{height:1800px;background:blue}#nested{width:100px;height:100px;overflow:auto}#inner{height:500px;background:red}",
            "<div id=sticky></div><div id=content></div><div id=nested><div id=inner></div></div>", true);
        check(&mut page, "window.clamps=0;document.addEventListener('scroll',()=>clamps++);scrollTo(0,700);document.getElementById('nested').scrollTop=300;");
        for _ in 0..3 {
            page.RunTask().unwrap();
        }
        check(&mut page, "clamps=0;document.getElementById('content').style.height='100px';document.getElementById('inner').style.height='10px';if(document.getElementById('nested').scrollTop!==0)throw Error('nested clamp');if(scrollY!==20)throw Error('root clamp '+scrollY);if(document.getElementById('sticky').getBoundingClientRect().y!==0)throw Error('sticky after clamp');");
        for _ in 0..3 {
            page.RunTask().unwrap();
        }
        check(&mut page, "if(clamps!==1)throw Error('clamp event '+clamps);document.getElementById('content').style.height='1800px';document.getElementById('inner').style.height='500px';if(scrollY!==20)throw Error('old offset resurrected');if(document.getElementById('nested').scrollTop!==0)throw Error('old nested offset resurrected');");
        // A synchronous query must not leave an older pending request behind.
        check(&mut page, "scrollTo(0,700);document.getElementById('content').style.height='100px';if(scrollY!==20)throw Error('synchronous clamp');");
        for _ in 0..3 {
            page.RunTask().unwrap();
        }
        check(
            &mut page,
            "if(scrollY!==20)throw Error('pending request restored old offset');scrollTo(0,0);",
        );
    });
}

#[test]
fn owner_memory_diagnostics_are_read_only_and_do_not_advance_the_frame() {
    test_thread::run(|| {
        let mut page = fixture(
            "#box{height:500px;background:blue}",
            "<div id=box></div>",
            true,
        );
        let before = pixels(&mut page);
        let sequence = page.CurrentFrame().unwrap().sequence;
        let first = page.MemoryDiagnostics();
        let second = page.MemoryDiagnostics();
        assert_eq!(page.CurrentFrame().unwrap().sequence, sequence);
        assert!(first.javascript.unwrap().used_bytes > 0);
        assert_eq!(
            first.javascript.unwrap().used_bytes,
            second.javascript.unwrap().used_bytes
        );
        assert_eq!(first.dom.arena_nodes, second.dom.arena_nodes);
        assert_eq!(before, pixels(&mut page));
    });
}

fn enable_begin_frames(page: &mut Page) {
    use browser::page::PageHostInput;
    use foundation::begin_frame::BeginFrameSource;
    use std::sync::Arc;

    struct Source;
    impl BeginFrameSource for Source {
        fn request_begin_frame(&self) {}
    }
    page.Apply(PageHostInput::BeginFrameSource(Some(Arc::new(Source))))
        .unwrap();
}

#[test]
fn element_scroll_requests_preserve_behavior_until_the_animation_frame() {
    test_thread::run(|| {
        let mut page = fixture(
            "#box{height:100px;overflow:auto;scroll-behavior:smooth}",
            "<div id=box><div style='height:1600px'></div></div>",
            true,
        );
        pixels(&mut page);
        enable_begin_frames(&mut page);
        check(
            &mut page,
            r#"var box = document.getElementById('box');
               box.scrollTo({top: 200, behavior: 'instant'});
               if (box.scrollTop !== 200) throw Error('instant');
               box.scrollBy({top: 500});
               if (box.scrollTop !== 200) throw Error('CSS smooth');
               box.scrollTo({top: 300, behavior: 'instant'});
               box.style.scrollBehavior = 'auto';
               box.scrollTo({top: 900, behavior: 'smooth'});
               if (box.scrollTop !== 300) throw Error('explicit smooth');
               box.scrollBy({top: 50, behavior: 'instant'});
               if (box.scrollTop !== 350) throw Error('relative instant');"#,
        );
    });
}

#[test]
fn smooth_scroll_to_the_current_offset_does_not_undo_a_wheel_delta() {
    test_thread::run(|| {
        use foundation::begin_frame::BeginFrameArgs;
        use interaction::input_events::{InputEvent, Offset, WheelEvent, WheelPhase};
        use std::time::{Duration, Instant};

        let mut page = fixture("body{height:4000px}", "<div></div>", true);
        pixels(&mut page);
        enable_begin_frames(&mut page);
        // ScrollableArea::InitiateScrollAnimation cancels the old curve when
        // asked to scroll to the current position. It must leave no curve
        // to write the old position back on the next BeginMainFrame.
        check(
            &mut page,
            "scrollTo({top: 700, behavior: 'smooth'});
             scrollTo({top: 0, behavior: 'smooth'})",
        );
        page.Dispatch(&InputEvent::Wheel(WheelEvent {
            phase: WheelPhase::kBegan,
            position: Offset { x: 50.0, y: 50.0 },
            delta: Offset { x: 0.0, y: 90.0 },
            ..Default::default()
        }))
        .unwrap();
        check(&mut page, "if (scrollY !== 90) throw Error('wheel ' + scrollY)");
        let start = Instant::now();
        for (sequence_number, ms) in [(1, 0), (2, 1200)] {
            let frame_time = start + Duration::from_millis(ms);
            let interval = Duration::from_millis(16);
            page.UpdateRendering(BeginFrameArgs {
                source_id: 1,
                sequence_number,
                frame_time,
                deadline: frame_time + interval,
                interval,
            })
            .unwrap();
        }
        check(&mut page, "if (scrollY !== 90) throw Error('reverted to ' + scrollY)");
    });
}

#[test]
fn scroll_timelines_follow_root_and_nearest_scrollers_through_layout() {
    test_thread::run(|| {
        let mut page = fixture(
            r#"
            /* Keep the sampled offset fixed as the sticky bar grows. */
            html { overflow-anchor: none }
            body { height: 1500px }
            @keyframes grow {
                from { padding: var(--small) 6px }
                to { padding: var(--large) 6px }
            }
            @keyframes shift {
                from { margin-left: 0px }
                to { margin-left: 100px }
            }
            #bar { --small: 4px; --large: 12px; position: sticky; top: 0;
                animation: grow linear forwards;
                animation-timeline: scroll(block root); animation-range: 0px 100px }
            #box { height: 100px; overflow: auto }
            #inner { height: 500px; animation: shift linear;
                animation-timeline: scroll(nearest y) }
            "#,
            "<div id=bar></div><div id=box><div id=inner></div></div>",
            true,
        );
        check(
            &mut page,
            r#"
            var bar = document.getElementById('bar');
            var box = document.getElementById('box');
            var inner = document.getElementById('inner');
            function sample(padding, margin) {
                var style = getComputedStyle(bar);
                if (style.getPropertyValue('animation-timeline') !== 'scroll(root)' ||
                    style.getPropertyValue('animation-range-end') !== '100px')
                    throw Error('computed timeline or range');
                if (style.paddingTop !== padding || bar.offsetHeight !== 2 * parseFloat(padding))
                    throw Error('root ' + style.paddingTop + ' at ' + scrollY);
                if (getComputedStyle(inner).marginLeft !== margin)
                    throw Error('nearest ' + getComputedStyle(inner).marginLeft);
            }
            "#,
        );
        for (change, expected) in [
            ("", "sample('4px','0px')"),
            ("scrollTo(0,50); box.scrollTop=100", "sample('8px','25px')"),
            (
                "bar.style.setProperty('--large','20px')",
                "sample('12px','25px')",
            ),
            (
                "scrollTo(0,150); box.scrollTop=400",
                "sample('20px','100px')",
            ),
            ("scrollTo(0,0); box.scrollTop=0", "sample('4px','0px')"),
        ] {
            check(&mut page, change);
            pixels(&mut page);
            check(&mut page, expected);
        }
    });
}

#[test]
fn scroll_timeline_resamples_after_scroll_anchoring_changes_the_offset() {
    test_thread::run(|| {
        let mut page = fixture(
            r#"
            body { height: 1500px }
            @keyframes grow {
                from { padding: 4px 6px }
                to { padding: var(--large) 6px }
            }
            #bar { --large: 12px; position: sticky; top: 0;
                animation: grow linear forwards;
                animation-timeline: scroll(root); animation-range: 0px 100px }
            #box { height: 100px; overflow: auto }
            #inner { height: 500px }
            "#,
            "<div id=bar></div><div id=box><div id=inner></div></div>",
            true,
        );
        use foundation::begin_frame::BeginFrameArgs;
        use std::time::{Duration, Instant};
        enable_begin_frames(&mut page);
        let interval = Duration::from_millis(16);
        let mut frame_time = Instant::now();
        let mut sequence_number = 0;
        let mut settle = |page: &mut Page| {
            for _ in 0..5 {
                if !page.RequestedMainFramePending() {
                    break;
                }
                sequence_number += 1;
                frame_time += interval;
                page.UpdateRendering(BeginFrameArgs {
                    source_id: 1,
                    sequence_number,
                    frame_time,
                    deadline: frame_time + interval,
                    interval,
                })
                .unwrap();
            }
        };
        check(
            &mut page,
            "var bar = document.getElementById('bar'); scrollTo(0,50); document.getElementById('box').scrollTop=100",
        );
        settle(&mut page);
        check(
            &mut page,
            r#"
            if (scrollY !== 59 || getComputedStyle(bar).paddingTop !== '8.72px')
                throw Error(scrollY + ' ' + getComputedStyle(bar).paddingTop);
            "#,
        );
        check(&mut page, "bar.style.setProperty('--large','20px')");
        // Blink samples once per lifecycle. Each layout can move the
        // anchor again. Permit successive frames to reach the stable time.
        settle(&mut page);
        check(
            &mut page,
            r#"
            if (scrollY !== 73 || getComputedStyle(bar).paddingTop !== '15.68px')
                throw Error(scrollY + ' ' + getComputedStyle(bar).paddingTop);
            "#,
        );
    });
}
