//! Multi-layer sprite geometry must reach native style and document-image replay.
mod support;
use support::test_thread;

use browser::page::{Page, PreferredColorScheme};
use dom::dom_mutation::{DOMMutation, DOMMutationType};
use layout::values::FontFace;
use paint::artifact::{DisplayItemType, PaintRect};
use std::sync::Arc;
use std::{cell::RefCell, io, rc::Rc};
use loader::network::{URLLoadOperation, URLLoader, URLRequest, URLResponse};

struct Response(Option<URLResponse>);
impl URLLoadOperation for Response {
    fn Poll(&mut self) -> io::Result<Option<URLResponse>> {
        Ok(self.0.take())
    }
}

struct Loader {
    html: Vec<u8>,
    image: Option<Vec<u8>>,
}
impl URLLoader for Loader {
    fn Load(&mut self, request: &URLRequest) -> io::Result<Box<dyn URLLoadOperation>> {
        let (mime_type, body) = if request.url.ends_with("fixture.svg") {
            (
                "image/svg+xml",
                self.image.as_ref().expect("fixture SVG").clone(),
            )
        } else {
            ("text/html", self.html.clone())
        };
        Ok(Box::new(Response(Some(URLResponse {
            final_url: request.url.clone(),
            status_code: 200,
            mime_type: mime_type.into(),
            body,
            ..Default::default()
        }))))
    }
}

fn page_fixture(markup: &str, image: Option<&str>) -> Page {
    page_fixture_with_preference(markup, image, 0)
}
fn page_fixture_with_preference(
    markup: &str,
    image: Option<&str>,
    preferred_color_scheme: u8,
) -> Page {
    fn fixture_image_ready(page: &Page) -> bool {
        let document = page.Document();
        let document = document.GetDocument();
        document.ImageResourceFor("fixture.svg").is_some()
            || document
                .ImageResourceFor("https://nested-svg.test/fixture.svg")
                .is_some()
    }

    let html =
        format!("<!doctype html><style>body{{margin:0}}svg,img{{display:block}}</style>{markup}");
    let registry = browser::CreateLayoutRegistry();
    let mut constraints = browser::CreatePageHostEnvironment(320, 240);
    constraints.environment.preferred_color_scheme = preferred_color_scheme;
    constraints.fonts = vec![FontFace {
        family: "NestedSVGFixture".into(),
        bytes: include_bytes!("../../../../assets/fonts/Roboto-Regular.ttf")
            .as_slice()
            .into(),
        ..Default::default()
    }]
    .into();
    let decoder = browser::CreateSVGImageDecoderWithEnvironment(&registry, &constraints);
    let mut page = Page::Create(
        Rc::new(RefCell::new(Loader {
            html: html.into_bytes(),
            image: image.map(|svg| svg.as_bytes().to_vec()),
        })),
        Rc::new(RefCell::new(
            image_decoders::skia_image_decoder::SkiaImageDecoder,
        )),
        Rc::new(RefCell::new(decoder)),
        constraints,
        None,
        None,
    );
    page.Open("https://nested-svg.test/", 16384, 4096).unwrap();
    for _ in 0..100 {
        page.RunTask().unwrap();
        let image_ready = image.is_none() || fixture_image_ready(&page);
        if !page.IsLoading() && page.CurrentFrame().is_some() && image_ready {
            break;
        }
    }
    assert!(!page.IsLoading());
    assert!(page.CurrentFrame().is_some());
    assert!(
        image.is_none() || fixture_image_ready(&page),
        "fixture image completed"
    );
    page
}

const SPRITE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="40" viewBox="0 0 20 40"><svg width="20" height="20"><rect width="20" height="20" fill="red"/></svg><svg y="20" width="20" height="20"><rect width="20" height="20" fill="blue"/></svg></svg>"#;

fn sprite_page(layers: &str, extra: &str) -> Page {
    page_fixture(
        &format!(
            r#"<style>body{{background:white}}
      #tile{{position:absolute;left:40px;top:40px;width:20px;height:20px;
        background-image:{layers};background-repeat:no-repeat;
        background-position:0 -20px;{extra}}}</style><div id=tile></div>"#
        ),
        Some(SPRITE),
    )
}
fn tile_id(page: &Page) -> u64 {
    let owner = page.Document();
    let doc = owner.GetDocument();
    (0..doc.NodeCount())
        .find_map(|index| {
            doc.Node(index)
                .FindAttribute("id")
                .filter(|a| a.value == "tile")
                .map(|_| doc.Node(index).Id())
        })
        .unwrap()
}
fn image_draw(page: &Page) -> paint::artifact::DisplayItem {
    let wanted = tile_id(page);
    page.CurrentPaintArtifact()
        .unwrap()
        .items
        .iter()
        .find(|item| item.node_id == wanted && item.r#type == DisplayItemType::kDrawImageRect)
        .expect("non-repeated SVG draw")
        .clone()
}
fn pixels(page: &Page) -> Vec<u32> {
    let mut pixels = vec![0; 320 * 240];
    page.PaintArtifactInto(
        &page.CurrentPaintArtifact().unwrap(),
        320,
        240,
        1.0,
        &mut pixels,
        software_renderer::PixelFormat::Rgba8888,
        320,
    )
    .unwrap();
    pixels
}
/// The no-repeat tile is `size` x `2 * size` at (40, y). Blink's single-tile
/// background draw (box_painter_base.cc DrawTiledBackground /
/// PaintFastBottomLayer with ComputeSubsetForBackground) draws only the part
/// of that tile inside the 20x20 box at (40, 40) and maps the same subset of
/// the 20x40 image as its source rectangle.
fn assert_geometry(page: &Page, size: f64, y: f64) {
    let item = image_draw(page);
    let top = y.max(40.0);
    let bottom = (y + 2.0 * size).min(60.0);
    let right = (40.0 + size).min(60.0);
    let expected_rect = PaintRect {
        x: 40.0,
        y: top,
        width: right - 40.0,
        height: bottom - top,
    };
    let scale = 20.0 / size;
    let expected_source = PaintRect {
        x: 0.0,
        y: (top - y) * scale,
        width: expected_rect.width * scale,
        height: expected_rect.height * scale,
    };
    for (label, actual, expected) in [
        ("rect", item.rect, expected_rect),
        ("source_rect", item.source_rect, expected_source),
    ] {
        assert!(
            (actual.x - expected.x).abs() < 1e-6
                && (actual.y - expected.y).abs() < 1e-6
                && (actual.width - expected.width).abs() < 1e-6
                && (actual.height - expected.height).abs() < 1e-6,
            "{label}: {actual:?}, expected {expected:?}"
        );
    }
}
fn assert_tile(page: &Page, size: f64, y: f64) {
    assert_geometry(page, size, y);
    let pixels = pixels(page);
    for y in 40..60 {
        for x in 40..60 {
            assert_eq!(
                pixels[y * 320 + x].to_ne_bytes(),
                [0, 0, 255, 255],
                "blue sprite pixel ({x},{y})"
            );
        }
    }
    assert_eq!(pixels[40 * 320 + 39].to_ne_bytes(), [255, 255, 255, 255]);
    assert_eq!(pixels[60 * 320 + 40].to_ne_bytes(), [255, 255, 255, 255]);
}
#[test]
fn one_layer_sprite_crop_control() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let page = sprite_page("url(fixture.svg)", "");
        assert_tile(&page, 20.0, 20.0);
    });
}
#[test]
fn multilayer_svg_sprite_repeats_position_and_repeat_before_paint() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let page = sprite_page(
            "linear-gradient(transparent,transparent),url(fixture.svg)",
            "",
        );
        assert_tile(&page, 20.0, 20.0);
        let control = sprite_page("url(fixture.svg)", "");
        assert_eq!(
            pixels(&page),
            pixels(&control),
            "transparent first layer preserves every RGBA pixel"
        );
    });
}
#[test]
fn multilayer_svg_sprite_repeats_background_size_in_paint_geometry() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let page = sprite_page(
            "linear-gradient(transparent,transparent),url(fixture.svg)",
            "background-size:40px 80px;background-position:0 -40px",
        );
        assert_geometry(&page, 40.0, 0.0);
        let key = image_draw(&page)
            .document_image_container_key
            .expect("document image container key");
        assert_eq!(key.width, 40);
        assert_eq!(key.height, 80);
        assert_tile(&page, 40.0, 0.0);
    });
}

#[test]
fn scaled_single_layer_svg_publishes_the_exact_requested_container() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let page = sprite_page(
            "url(fixture.svg)",
            "background-size:40px 80px;background-position:0 -40px",
        );
        let artifact = &page.CurrentPaintArtifact().unwrap();
        for (id, key) in artifact.DocumentImageContainerRequirements() {
            let resource = artifact
                .resources
                .as_ref()
                .unwrap()
                .images
                .iter()
                .find(|image| image.id == id)
                .unwrap();
            let image_resource::PaintImageContent::Document(content) = &resource.content else {
                panic!("SVG image keeps its document recording");
            };
            assert!(
                content.exact_record_for(&key).is_some(),
                "requested {key:?}; published {:?}",
                content
                    .variants()
                    .iter()
                    .map(|variant| &variant.container_key)
                    .collect::<Vec<_>>()
            );
        }
        assert_tile(&page, 40.0, 0.0);
    });
}

fn assert_fulfilled(artifact: &paint::artifact::PaintArtifact) {
    let requirements = artifact.DocumentImageContainerRequirements();
    assert!(
        !requirements.is_empty(),
        "fixture has a document image request"
    );
    for (id, key) in requirements {
        assert!(
            key.preferred_color_scheme_is_explicit,
            "published identity is resolved"
        );
        let resource = artifact
            .resources
            .as_ref()
            .unwrap()
            .images
            .iter()
            .find(|image| image.id == id)
            .unwrap();
        let image_resource::PaintImageContent::Document(content) = &resource.content else {
            panic!("SVG recording");
        };
        assert!(
            content.exact_record_for(&key).is_some(),
            "unfulfilled {key:?}"
        );
    }
}

fn set_tile_style(page: &mut Page, value: &str) {
    page.ApplyDOMMutation(DOMMutation {
        mutation_type: DOMMutationType::kSetAttribute,
        target_node_id: tile_id(page),
        name: "style".into(),
        value: value.into(),
        ..Default::default()
    })
    .unwrap();
}

fn artifact_pixels(page: &Page, artifact: &Arc<paint::artifact::PaintArtifact>) -> Vec<u32> {
    let mut pixels = vec![0; 320 * 240];
    page.PaintArtifactInto(
        artifact,
        320,
        240,
        1.0,
        &mut pixels,
        software_renderer::PixelFormat::Rgba8888,
        320,
    )
    .unwrap();
    pixels
}

#[test]
fn resized_svg_keeps_old_artifacts_and_reuses_exact_container_variants() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let mut page = sprite_page(
            "url(fixture.svg)",
            "background-size:40px 80px;background-position:0 -40px",
        );
        assert_tile(&page, 40.0, 0.0);
        let old = page.CurrentPaintArtifact().unwrap().clone();
        let old_pixels = artifact_pixels(&page, &old);
        let old_resources = old.resources.as_ref().unwrap().clone();
        for (size, y) in [(60.0, -20.0), (10.0, 30.0), (40.0, 0.0)] {
            set_tile_style(
                &mut page,
                &format!(
                    "background-size:{size}px {}px;background-position:0 -{size}px",
                    size * 2.0
                ),
            );
            assert_geometry(&page, size, y);
            assert_fulfilled(&page.CurrentPaintArtifact().unwrap());
            let actual = pixels(&page);
            assert_eq!(actual[45 * 320 + 45].to_ne_bytes(), [0, 0, 255, 255]);
            assert_eq!(
                artifact_pixels(&page, &old),
                old_pixels,
                "retained frame pixels stay immutable"
            );
            assert!(Arc::ptr_eq(old.resources.as_ref().unwrap(), &old_resources));
        }
        assert_tile(&page, 40.0, 0.0);
        let key = image_draw(&page)
            .document_image_container_key
            .expect("document image container key");
        let id = image_draw(&page).resource_id;
        let record = |artifact: &paint::artifact::PaintArtifact| {
            let resource = artifact
                .resources
                .as_ref()
                .unwrap()
                .images
                .iter()
                .find(|image| image.id == id)
                .unwrap();
            let image_resource::PaintImageContent::Document(content) = &resource.content else {
                panic!()
            };
            content.exact_record_for(&key).unwrap().clone()
        };
        assert!(
            Arc::ptr_eq(
                &record(&old),
                &record(&page.CurrentPaintArtifact().unwrap())
            ),
            "returning to a published container reuses its immutable recording"
        );
    });
}

#[test]
fn one_svg_resource_supports_simultaneous_image_and_background_containers() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let page = page_fixture(
            r#"<img src=fixture.svg style="position:absolute;left:0;top:0;width:20px;height:40px">
          <div style="position:absolute;left:40px;top:0;width:40px;height:80px;background:url(fixture.svg) no-repeat;background-size:40px 80px"></div>
          <div style="position:absolute;left:100px;top:0;width:60px;height:120px;background:url(fixture.svg) no-repeat;background-size:60px 120px"></div>"#,
            Some(SPRITE),
        );
        let artifact = &page.CurrentPaintArtifact().unwrap();
        assert_fulfilled(artifact);
        let required = artifact.DocumentImageContainerRequirements();
        let ids: std::collections::HashSet<_> = required.iter().map(|(id, _)| *id).collect();
        assert_eq!(
            ids.len(),
            1,
            "all clients share one fetched resource identity"
        );
        for size in [(20, 40), (40, 80), (60, 120)] {
            assert!(required
                .iter()
                .any(|(_, key)| (key.width, key.height) == size));
        }
        let actual = pixels(&page);
        for (x, size) in [(5, 20), (45, 40), (105, 60)] {
            assert_eq!(actual[5 * 320 + x].to_ne_bytes(), [255, 0, 0, 255]);
            assert_eq!(actual[(size + 5) * 320 + x].to_ne_bytes(), [0, 0, 255, 255]);
        }
    });
}

#[test]
fn missing_image_records_placeholder_without_treating_canvas_as_image() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let page = page_fixture(
            r#"<img id=missing style="position:absolute;left:10px;top:20px;width:30px;height:40px">
          <canvas id=canvas style="position:absolute;left:60px;top:20px;width:30px;height:40px"></canvas>"#,
            None,
        );
        let doc = page.Document();
        let doc = doc.GetDocument();
        let id = |wanted: &str| {
            (0..doc.NodeCount())
                .find_map(|index| {
                    let node = doc.Node(index);
                    node.FindAttribute("id")
                        .filter(|attribute| attribute.value == wanted)
                        .map(|_| node.Id())
                })
                .unwrap()
        };
        // A drawing reused from the PaintController cache keeps its ops in
        // its record source; DisplayItemOps walks every item's own ops.
        let items: Vec<_> = {
            let artifact = page.CurrentPaintArtifact().unwrap();
            let access = paint::artifact::artifact_access();
            artifact.DisplayItemOps(&access).cloned().collect()
        };
        let placeholder = items
            .iter()
            .find(|item| {
                item.node_id == id("missing") && item.r#type == DisplayItemType::kStrokeRect
            })
            .expect("missing LayoutImage placeholder");
        assert_eq!(
            placeholder.rect,
            PaintRect {
                x: 10.5,
                y: 20.5,
                width: 29.0,
                height: 39.0,
            }
        );
        assert_eq!(placeholder.stroke_width, 1.0);
        assert_eq!(placeholder.color.red, 211.0 / 255.0);
        assert_eq!(placeholder.color.green, 211.0 / 255.0);
        assert_eq!(placeholder.color.blue, 211.0 / 255.0);
        assert_eq!(placeholder.color.alpha, 1.0);
        assert!(!items.iter().any(
            |item| item.node_id == id("canvas") && item.r#type == DisplayItemType::kStrokeRect
        ));
    });
}

#[test]
fn svg_container_identity_resolves_host_preference_per_embedding_and_mutation() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="40" viewBox="0 0 20 40"><style>rect{fill:red}@media(prefers-color-scheme:dark){rect{fill:blue}}</style><rect width="20" height="40"/></svg>"#;
        let mut page = page_fixture(
            r#"<style>.tile{position:absolute;top:0;width:40px;height:80px;background:url(fixture.svg) no-repeat;background-size:40px 80px}</style>
          <div class=tile style="left:0"></div><div class=tile style="left:50px;color-scheme:light"></div><div class=tile style="left:100px;color-scheme:dark"></div>"#,
            Some(svg),
        );
        for dark in [false, true, false] {
            page.Apply(browser::page::PageHostInput::PreferredColorScheme(if dark {
                PreferredColorScheme::kDark
            } else {
                PreferredColorScheme::kLight
            })).unwrap();
            page.RunTask().unwrap();
            assert_fulfilled(&page.CurrentPaintArtifact().unwrap());
            let actual = pixels(&page);
            let red = [255, 0, 0, 255];
            let blue = [0, 0, 255, 255];
            for (x, color) in [(5, if dark { blue } else { red }), (55, red), (105, blue)] {
                assert_eq!(
                    actual[5 * 320 + x].to_ne_bytes(),
                    color,
                    "dark={dark},x={x}"
                );
            }
        }
    });
}

#[test]
fn scaled_tiled_svg_background_uses_container_pixels() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let page = page_fixture(
            r#"<div style="width:100px;height:170px;background:url(fixture.svg);background-size:40px 80px"></div>"#,
            Some(SPRITE),
        );
        assert_fulfilled(&page.CurrentPaintArtifact().unwrap());
        let actual = pixels(&page);
        for y in [5, 45, 85, 125, 165] {
            let color = if y % 80 < 40 {
                [255, 0, 0, 255]
            } else {
                [0, 0, 255, 255]
            };
            for x in [5, 45, 85] {
                assert_eq!(actual[y * 320 + x].to_ne_bytes(), color);
            }
        }
    });
}

#[test]
fn svg_reflection_mask_container_is_requested_before_resource_snapshot() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let page = page_fixture(
            r#"<div style="width:40px;height:80px;background:red;-webkit-box-reflect:below 0 url(fixture.svg) 0 fill stretch"></div>"#,
            Some(SPRITE),
        );
        assert_fulfilled(&page.CurrentPaintArtifact().unwrap());
        // Reflection's downstream property clip is independently unsupported;
        // this regression covers its resource request and exact publication.
        let artifact = &page.CurrentPaintArtifact().unwrap();
        for chunk in artifact.chunks.get(&paint::artifact::artifact_access()) {
            paint::artifact::property_cell::with_access(|access| {
                let effect = chunk.properties.effect.state(access);
                for layer in effect.filters.reflection_mask_layers() {
                    if let (Some(image), Some(key)) =
                        (&layer.image, &layer.document_image_container_key)
                    {
                        let image_resource::PaintImageContent::Document(content) =
                            &image.content
                        else {
                            panic!()
                        };
                        assert!(
                            content.exact_record_for(key).is_some(),
                            "reflection retains the fulfilled snapshot"
                        );
                    }
                }
            });
        }
    });
}

#[test]
fn svg_container_resize_without_viewbox_preserves_fixed_units_and_resolves_percentages() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let page = page_fixture(
            r#"<div style="width:40px;height:80px;background:url(fixture.svg) no-repeat;background-size:40px 80px"></div>"#,
            Some(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="40"><rect width="10" height="10" fill="red"/><svg x="50%" y="50%" width="50%" height="50%"><rect width="20" height="40" fill="blue"/></svg></svg>"#,
            ),
        );
        assert_fulfilled(&page.CurrentPaintArtifact().unwrap());
        let actual = pixels(&page);
        assert_eq!(actual[5 * 320 + 5].to_ne_bytes(), [255, 0, 0, 255]);
        // SVGSVGElement::ShouldSynthesizeViewBox (svg_svg_element.cc:619-645):
        // an SVG image root without a viewBox gets one from its width and
        // height, so its content scales with the 2x container.
        assert_eq!(
            actual[5 * 320 + 15].to_ne_bytes(),
            [255, 0, 0, 255],
            "the synthesized viewBox scales user units with the container"
        );
        assert_eq!(actual[5 * 320 + 25].to_ne_bytes(), [255, 255, 255, 255]);
        assert_eq!(
            actual[45 * 320 + 25].to_ne_bytes(),
            [0, 0, 255, 255],
            "percentages resolve against the new SVG viewport"
        );
        assert_eq!(actual[35 * 320 + 25].to_ne_bytes(), [255, 255, 255, 255]);
    });
}

#[test]
fn initial_host_scheme_agrees_with_later_preference_mutations() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let mut page = page_fixture_with_preference(
            r#"<div style="width:40px;height:80px;background:url(fixture.svg) no-repeat;background-size:40px 80px"></div>"#,
            Some(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="40" viewBox="0 0 20 40"><style>rect{fill:red}@media(prefers-color-scheme:dark){rect{fill:blue}}</style><rect width="20" height="40"/></svg>"#,
            ),
            1,
        );
        assert_fulfilled(&page.CurrentPaintArtifact().unwrap());
        assert_eq!(pixels(&page)[5 * 320 + 5].to_ne_bytes(), [0, 0, 255, 255]);
        page.Apply(browser::page::PageHostInput::PreferredColorScheme(PreferredColorScheme::kLight)).unwrap();
        page.RunTask().unwrap();
        assert_fulfilled(&page.CurrentPaintArtifact().unwrap());
        assert_eq!(pixels(&page)[5 * 320 + 5].to_ne_bytes(), [255, 0, 0, 255]);
    });
}

#[test]
fn transferred_root_background_tracks_host_preference_mutations() {
    test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let mut page = page_fixture_with_preference(
            r#"<style>html{background:url(fixture.svg) no-repeat;background-size:40px 80px}</style><div style="width:1px;height:1px"></div>"#,
            Some(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="40" viewBox="0 0 20 40"><style>rect{fill:red}@media(prefers-color-scheme:dark){rect{fill:blue}}</style><rect width="20" height="40"/></svg>"#,
            ),
            1,
        );
        assert_eq!(pixels(&page)[5 * 320 + 5].to_ne_bytes(), [0, 0, 255, 255]);
        page.Apply(browser::page::PageHostInput::PreferredColorScheme(PreferredColorScheme::kLight)).unwrap();
        page.RunTask().unwrap();
        assert_eq!(pixels(&page)[5 * 320 + 5].to_ne_bytes(), [255, 0, 0, 255]);
    });
}
