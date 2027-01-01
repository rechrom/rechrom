mod support;
use support::test_thread;

use browser::page::Page;
use image_decoders::skia_image_decoder::SkiaImageDecoder;
use interaction::input_events::Offset;
use interaction::input_events::{
    InputEvent, MouseButton, MouseEvent, MouseEventType, WheelEvent, WheelPhase,
};
use paint::artifact::display_item_id::DisplayItemIdType;
use paint::artifact::{DisplayItemType, PaintHitTestOpaqueness};
use std::{cell::RefCell, io, rc::Rc};
use loader::network::{URLLoadOperation, URLLoader, URLRequest, URLResponse};

struct Operation(Option<URLResponse>);
impl URLLoadOperation for Operation {
    fn Poll(&mut self) -> io::Result<Option<URLResponse>> {
        Ok(self.0.take())
    }
}

struct FixtureLoader(&'static [u8]);
impl URLLoader for FixtureLoader {
    fn Load(&mut self, request: &URLRequest) -> io::Result<Box<dyn URLLoadOperation>> {
        Ok(Box::new(Operation(Some(URLResponse {
            final_url: request.url.clone(),
            status_code: 200,
            mime_type: "text/html".into(),
            body: self.0.to_vec(),
            ..Default::default()
        }))))
    }
}

fn fixture_with_options(body: &'static [u8], device_scale: f64, printing: bool) -> Page {
    let registry = browser::CreateLayoutRegistry();
    let mut constraints = browser::CreatePageHostEnvironment(320, 200);
    constraints.environment.device_pixel_ratio = device_scale;
    constraints.environment.printing = printing;
    let mut page = Page::Create(
        Rc::new(RefCell::new(FixtureLoader(body))),
        Rc::new(RefCell::new(SkiaImageDecoder)),
        Rc::new(RefCell::new(browser::CreateSVGImageDecoder(&registry))),
        constraints,
        None,
        None,
    );
    let editing_behavior = if cfg!(target_os = "macos") {
        interaction::embedder::editing::EditingBehaviorType::Mac
    } else if cfg!(target_os = "windows") {
        interaction::embedder::editing::EditingBehaviorType::Windows
    } else if cfg!(target_os = "android") {
        interaction::embedder::editing::EditingBehaviorType::Android
    } else {
        interaction::embedder::editing::EditingBehaviorType::Unix
    };
    page.Apply(browser::page::PageHostInput::InteractionTextSettings {
        editing_behavior,
        ui_locale: c"en-US".to_owned(),
        smart_insert_delete_enabled: cfg!(target_os = "macos"),
    })
    .unwrap();
    page.Open("https://page.test/", 16384, 4096).unwrap();
    for _ in 0..100 {
        page.RunTask().unwrap();
        if !page.IsLoading() {
            break;
        }
    }
    assert!(!page.IsLoading());
    if !printing {
        let width = (320.0 * device_scale).round() as u32;
        let height = (200.0 * device_scale).round() as u32;
        let mut pixels = vec![0; width as usize * height as usize];
        page.PaintInto(
            width,
            height,
            device_scale,
            &mut pixels,
            software_renderer::PixelFormat::Rgba8888,
            width as usize,
        )
        .unwrap();
    }
    page
}

fn fixture_with_scale(body: &'static [u8], device_scale: f64) -> Page {
    fixture_with_options(body, device_scale, false)
}

fn fixture(body: &'static [u8]) -> Page {
    fixture_with_scale(body, 1.0)
}
trait PointerClickFixture {
    fn DispatchPointerClick(
        &mut self,
        input: &InputEvent,
    ) -> io::Result<interaction::output::InteractionResult>;
}
impl PointerClickFixture for Page {
    fn DispatchPointerClick(
        &mut self,
        input: &InputEvent,
    ) -> io::Result<interaction::output::InteractionResult> {
        let InputEvent::Mouse(mouse) = input else {
            panic!("mouse fixture")
        };
        assert_eq!(mouse.r#type, MouseEventType::kDown);
        let mut down = mouse.clone();
        down.click_count = 1;
        down.buttons = down.button.ButtonsMask();
        self.Dispatch(&InputEvent::Mouse(down.clone()))?;
        down.r#type = MouseEventType::kUp;
        down.buttons = 0;
        self.Dispatch(&InputEvent::Mouse(down))
    }
}

fn id(page: &Page, value: &str) -> u64 {
    let owner = page.Document();
    let document = owner.GetDocument();
    (0..document.NodeCount())
        .find_map(|index| {
            document
                .Node(index)
                .FindAttribute("id")
                .filter(|attribute| attribute.value == value)
                .map(|_| document.Node(index).Id())
        })
        .unwrap()
}

/// The scroll offset of `id`'s box, read from its PaintLayerScrollableArea
/// (the offset's only owner) through the presented frame's fragments.
fn scroll_offset_y(page: &Page, id: u64) -> f64 {
    use layout::result::PaintFragmentCursor;
    fn visit(node: PaintFragmentCursor<'_>, id: u64) -> Option<PaintFragmentCursor<'_>> {
        if node.ViewNodeId() == id {
            Some(node)
        } else {
            node.Children()
                .into_iter()
                .find_map(|child| visit(child, id))
        }
    }
    let frame = page.CurrentFrame().unwrap();
    visit(PaintFragmentCursor::FromHandle(&frame.fragments), id)
        .unwrap()
        .PaintData()
        .paint
        .ScrollOffset()
        .y
}

#[test]
fn root_scroll_hit_tests_visible_descendants() {
    test_thread::run(|| {
        let mut page = fixture(
            br#"<!doctype html><style>
            html, body { margin: 0; }
            #spacer { height: 1000px; }
            #bottom { display: block; width: 200px; height: 40px; }
        </style><body><div id=spacer></div><a id=bottom href='https://target.test/'>Bottom</a>"#,
        );
        let bottom = id(&page, "bottom");
        page.Dispatch(&interaction::input_events::InputEvent::Wheel(WheelEvent {
            phase: WheelPhase::kEnded,
            position: Offset { x: 20.0, y: 100.0 },
            delta: Offset { x: 0.0, y: 1000.0 },
            ..Default::default()
        }))
        .unwrap();
        let result = page
            .DispatchPointerClick(&InputEvent::Mouse(MouseEvent {
                r#type: MouseEventType::kDown,
                button: MouseButton::kPrimary,
                position: Offset { x: 20.0, y: 180.0 },
                ..Default::default()
            }))
            .unwrap();
        assert_eq!(result.target_node_id, Some(bottom));
    });
}

#[test]
fn root_scroll_hit_tests_fixed_descendants_in_viewport_space() {
    test_thread::run(|| {
        let mut page = fixture(
            br#"<!doctype html><style>
            html, body { margin: 0; }
            #fixed { position: fixed; top: 80px; display: block; width: 200px; height: 40px; }
            #spacer { height: 1000px; }
        </style><body>
            <a id=fixed href='https://fixed.test/'>Fixed</a>
            <div id=spacer></div>
        "#,
        );
        let fixed = id(&page, "fixed");
        page.Dispatch(&interaction::input_events::InputEvent::Wheel(WheelEvent {
            phase: WheelPhase::kEnded,
            position: Offset { x: 250.0, y: 100.0 },
            delta: Offset { x: 0.0, y: 600.0 },
            ..Default::default()
        }))
        .unwrap();
        let result = page
            .DispatchPointerClick(&InputEvent::Mouse(MouseEvent {
                r#type: MouseEventType::kDown,
                button: MouseButton::kPrimary,
                position: Offset { x: 20.0, y: 100.0 },
                ..Default::default()
            }))
            .unwrap();
        assert_eq!(result.target_node_id, Some(fixed));
    });
}

#[test]
fn overflow_scroll_hit_tests_sticky_descendants_at_painted_offset() {
    test_thread::run(|| {
        let mut page = fixture(
            br#"<!doctype html><style>
            html, body { margin: 0; }
            #scroller { width: 300px; height: 180px; overflow: auto; }
            #sticky { position: sticky; top: 0; display: block; width: 200px; height: 40px; }
            #spacer { height: 1000px; }
        </style><body><div id=scroller>
            <a id=sticky href='https://sticky.test/'>Sticky</a>
            <div id=spacer></div>
        </div>"#,
        );
        let scroller = id(&page, "scroller");
        let sticky = id(&page, "sticky");
        page.Dispatch(&interaction::input_events::InputEvent::Wheel(WheelEvent {
            phase: WheelPhase::kEnded,
            position: Offset { x: 250.0, y: 100.0 },
            delta: Offset { x: 0.0, y: 600.0 },
            ..Default::default()
        }))
        .unwrap();
        assert_eq!(scroll_offset_y(&page, scroller), 600.0);
        let result = page
            .DispatchPointerClick(&InputEvent::Mouse(MouseEvent {
                r#type: MouseEventType::kDown,
                button: MouseButton::kPrimary,
                position: Offset { x: 20.0, y: 20.0 },
                ..Default::default()
            }))
            .unwrap();
        assert_eq!(result.target_node_id, Some(sticky));
    });
}

#[test]
fn overflow_scroll_hit_test_scales_css_position_for_the_compositor() {
    test_thread::run(|| {
        let mut page = fixture_with_scale(
            br#"<!doctype html><style>
            html, body { margin: 0; }
            #above { height: 120px; }
            #scroller { width: 200px; height: 80px; overflow: auto; }
            #content { height: 600px; }
            #below { height: 1000px; }
        </style><body><div id=above></div><div id=scroller>
            <div id=content></div>
        </div><div id=below></div>"#,
            2.0,
        );
        let scroller = id(&page, "scroller");
        page.Dispatch(&interaction::input_events::InputEvent::Wheel(WheelEvent {
            phase: WheelPhase::kEnded,
            position: Offset { x: 20.0, y: 150.0 },
            delta: Offset { x: 0.0, y: 100.0 },
            ..Default::default()
        }))
        .unwrap();
        assert_eq!(scroll_offset_y(&page, scroller), 100.0);
    });
}

#[test]
fn sticky_constraint_reaches_the_paint_property_scroll_owner() {
    test_thread::run(|| {
        let page = fixture(
            br#"<!doctype html><style>
            html, body { margin: 0; }
            #scroller { width: 300px; height: 180px; overflow: auto; }
            #sticky { position: sticky; top: 0; left: 0; width: 200px; height: 40px; background: red; }
            #spacer { width: 900px; height: 1000px; }
        </style><body><div id=scroller><div id=sticky></div><div id=spacer></div></div>"#,
        );
        let artifact = &page.CurrentPaintArtifact().unwrap();
        let artifact_access = paint::artifact::artifact_access();
        let chunks = artifact.chunks.get(&artifact_access);
        let (found_vertical, found_horizontal) =
            paint::artifact::property_cell::with_access(|access| {
                let sticky = chunks
                    .iter()
                    .find_map(|chunk| {
                        let mut transform = Some(&chunk.properties.transform);
                        while let Some(node) = transform {
                            if node.state(access).sticky_constraint.is_some() {
                                return Some(node.clone());
                            }
                            transform = node.state(access).parent.as_ref();
                        }
                        None
                    })
                    .expect("sticky translation property");
                let constraint = sticky.state(access).sticky_constraint.unwrap();
                let vertical_owner = constraint.vertical.unwrap().scroll_container_client_id;
                let horizontal_owner = constraint.horizontal.unwrap().scroll_container_client_id;
                let mut found_vertical = false;
                let mut found_horizontal = false;
                let mut transform = sticky.state(access).parent.clone();
                while let Some(node) = transform {
                    if let Some(scroll) = &node.state(access).scroll {
                        let owner = scroll.state(access).owner_client_id;
                        found_vertical |= owner == vertical_owner;
                        found_horizontal |= owner == horizontal_owner;
                    }
                    transform = node.state(access).parent.clone();
                }
                (found_vertical, found_horizontal)
            });
        assert!(found_vertical && found_horizontal);
    });
}

#[test]
fn transformed_link_hit_test_applies_the_owner_transform_once() {
    test_thread::run(|| {
        let mut page = fixture(
            br#"<!doctype html><style>
            html, body { margin: 0; }
            #link { display: block; width: 200px; height: 40px; transform: translateY(100px); }
        </style><body><a id=link href='https://transform.test/'>Transformed text</a>"#,
        );
        let link = id(&page, "link");
        let result = page
            .DispatchPointerClick(&InputEvent::Mouse(MouseEvent {
                r#type: MouseEventType::kDown,
                button: MouseButton::kPrimary,
                position: Offset { x: 20.0, y: 120.0 },
                ..Default::default()
            }))
            .unwrap();
        assert_eq!(result.target_node_id, Some(link));
    });
}

#[test]
fn replaced_border_radius_excludes_the_outer_corner_from_self_hit_testing() {
    test_thread::run(|| {
        let mut page = fixture(
            br#"<!doctype html><style>
            html, body { margin: 0; width: 320px; height: 200px; }
            #rounded { display: block; box-sizing: border-box; width: 100px; height: 100px;
                       border: 5px solid; border-radius: 40px; overflow: hidden; }
        </style><body id=body><img id=rounded>"#,
        );
        let body = id(&page, "body");
        let rounded = id(&page, "rounded");
        let click = |page: &mut Page, x, y| {
            page.DispatchPointerClick(&InputEvent::Mouse(MouseEvent {
                r#type: MouseEventType::kDown,
                button: MouseButton::kPrimary,
                position: Offset { x, y },
                ..Default::default()
            }))
            .unwrap()
            .target_node_id
        };
        assert_eq!(click(&mut page, 1.0, 1.0), Some(body));
        assert_eq!(click(&mut page, 3.0, 40.0), Some(rounded));
        assert_eq!(click(&mut page, 50.0, 50.0), Some(rounded));
    });
}

#[test]
fn overlapping_positioned_links_follow_stable_z_index_order() {
    test_thread::run(|| {
        let mut page = fixture(
            br#"<!doctype html><style>
            html, body { margin: 0; }
            a { position: absolute; inset: 20px auto auto 20px; width: 160px; height: 80px; }
            #front { z-index: 10; }
            #back { z-index: 1; }
        </style><body>
            <a id=front href='https://front.test/'>Front</a>
            <a id=back href='https://back.test/'>Back</a>
        "#,
        );
        let front = id(&page, "front");
        let result = page
            .DispatchPointerClick(&InputEvent::Mouse(MouseEvent {
                r#type: MouseEventType::kDown,
                button: MouseButton::kPrimary,
                position: Offset { x: 40.0, y: 40.0 },
                ..Default::default()
            }))
            .unwrap();
        assert_eq!(result.target_node_id, Some(front));
    });
}

#[test]
fn overlapping_flex_items_follow_z_index_order() {
    test_thread::run(|| {
        let mut page = fixture(
            br#"<!doctype html><style>
            html, body { margin: 0; }
            #stack { display: flex; width: 160px; height: 80px; margin: 20px; }
            a { flex: 0 0 160px; height: 80px; }
            #front { z-index: 10; }
            #back { z-index: 1; margin-left: -160px; }
        </style><body><div id=stack>
            <a id=front href='https://front.test/'>Front</a>
            <a id=back href='https://back.test/'>Back</a>
        </div>"#,
        );
        let front = id(&page, "front");
        let result = page
            .DispatchPointerClick(&InputEvent::Mouse(MouseEvent {
                r#type: MouseEventType::kDown,
                button: MouseButton::kPrimary,
                position: Offset { x: 40.0, y: 40.0 },
                ..Default::default()
            }))
            .unwrap();
        assert_eq!(result.target_node_id, Some(front));
    });
}

#[test]
fn resizer_records_the_expanded_touch_hit_test_chunk() {
    test_thread::run(|| {
        let page = fixture(
            br#"<!doctype html><style>
            html, body { margin: 0; }
            #resizable { margin: 20px; width: 100px; height: 60px;
                         overflow: scroll; resize: both; }
        </style><body><div id=resizable></div>"#,
        );
        let artifact = page.CurrentPaintArtifact().unwrap();
        let access = paint::artifact::artifact_access();
        let chunks = artifact.chunks.get(&access);
        // The box has a resizer but no overflowing contents. Do not
        // attribute the viewport's scroll translation to this box.
        assert!(!chunks.iter().any(|chunk| {
            chunk.id.r#type == DisplayItemIdType::kScrollHitTest
                && (chunk.bounds.width, chunk.bounds.height) == (100.0, 60.0)
        }));
        let chunk = chunks
            .iter()
            .find(|chunk| chunk.id.r#type == DisplayItemIdType::kResizerScrollHitTest)
            .cloned()
            .expect("resizer touch hit-test chunk");
        let compositor = chunk.compositor.as_deref().expect("compositor metadata");
        let hit_test = compositor
            .hit_test_data
            .as_deref()
            .expect("resizer hit-test data");
        assert_eq!(
            compositor.hit_test_opaqueness,
            PaintHitTestOpaqueness::Mixed
        );
        assert_eq!(hit_test.scroll_hit_test_rect, chunk.bounds);
        assert!(hit_test.scroll_translation.is_none());
        assert_eq!(chunk.bounds.width, 30.0);
        assert_eq!(chunk.bounds.height, 30.0);

        let drawing = artifact
            .display_items.get(&access)
            .iter()
            .find(|item| item.id.r#type == DisplayItemIdType::kResizer)
            .expect("platform resizer drawing");
        let record = drawing.RecordOps(&artifact);
        assert_eq!(
            record
                .iter()
                .filter(|item| item.r#type == DisplayItemType::kStrokePath)
                .count(),
            2
        );
        assert_eq!(drawing.visual_rect.width, 15.0);
        assert_eq!(drawing.visual_rect.height, 15.0);
    });
}

#[test]
fn transparent_scroll_hit_test_omits_the_resizer_chunk() {
    test_thread::run(|| {
        let page = fixture(
            br#"<!doctype html><style>
            html, body { margin: 0; }
            #resizable { width: 100px; height: 60px; overflow: scroll;
                         resize: both; pointer-events: none; }
        </style><body><div id=resizable></div>"#,
        );
        assert!(!page
            .CurrentPaintArtifact()
            .unwrap()
            .chunks.get(&paint::artifact::artifact_access())
            .iter()
            .any(|chunk| chunk.id.r#type == DisplayItemIdType::kResizerScrollHitTest));
    });
}

#[test]
fn printing_suppresses_overlay_scrollbars_but_not_the_resizer() {
    test_thread::run(|| {
        let page = fixture_with_options(
            br#"<!doctype html><style>
            html, body { margin: 0; }
            #resizable { width: 100px; height: 60px; overflow: scroll; resize: both; }
        </style><body><div id=resizable></div>"#,
            1.0,
            true,
        );
        let artifact = &page.CurrentPaintArtifact().unwrap();
        assert!(!artifact.display_items.get(&paint::artifact::artifact_access()).iter().any(|item| matches!(
            item.id.r#type,
            DisplayItemIdType::kScrollbarHorizontal | DisplayItemIdType::kScrollbarVertical
        )));
        assert!(artifact
            .display_items.get(&paint::artifact::artifact_access())
            .iter()
            .any(|item| item.id.r#type == DisplayItemIdType::kResizer));
    });
}

#[test]
fn resizer_geometry_scales_from_dip() {
    test_thread::run(|| {
        let page = fixture_with_scale(
            br#"<!doctype html><style>
            html, body { margin: 0; }
            #resizable { width: 100px; height: 60px; overflow: scroll; resize: both; }
        </style><body><div id=resizable></div>"#,
            2.0,
        );
        let artifact = &page.CurrentPaintArtifact().unwrap();
        let access = paint::artifact::artifact_access();
        let touch = artifact
            .chunks.get(&access)
            .iter()
            .find(|chunk| chunk.id.r#type == DisplayItemIdType::kResizerScrollHitTest)
            .expect("scaled resizer touch metadata");
        assert_eq!((touch.bounds.width, touch.bounds.height), (60.0, 60.0));
        let access = paint::artifact::artifact_access();
        let drawing = artifact
            .display_items.get(&access)
            .iter()
            .find(|item| item.id.r#type == DisplayItemIdType::kResizer)
            .expect("scaled platform resizer drawing");
        assert_eq!(
            (drawing.visual_rect.width, drawing.visual_rect.height),
            (30.0, 30.0)
        );
        assert!(drawing.RecordOps(&artifact)
            .iter()
            .filter(|item| item.r#type == DisplayItemType::kStrokePath)
            .all(|item| item.stroke_width == 2.0));
    });
}
