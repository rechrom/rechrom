use layout::lifecycle::PaintInputScope as _;
use super::*;
use layout::registry::{
    BlockLayoutParams, BlockMeasureParams, EmptyPageParams, IPagedLayoutEngine,
    LayoutAlgorithmParams, PageAreaEngine, PageContainerEngine, PageContainerLayoutParams,
    PageContainerMeasureParams, PageContent, PageGeometry, PagedLayoutEngine,
};
use std::sync::atomic::Ordering::Relaxed;

fn printed_page(
    context: &crate::BrowserContext,
    paged: Option<Arc<dyn IPagedLayoutEngine>>,
) -> Page {
    let registry = layout::CreateLayoutRegistry(layout::LayoutOptions {
        paged,
        ..Default::default()
    });
    let mut rendering = styled_engines();
    rendering.initial.SetTestLayout(crate::layout_instances(registry.clone(), Default::default()));
    Page::new(PageConfig::new(context, 320., 200., rendering)).unwrap()
}

const FLOW: &str = r#"<!doctype html><style>
    body{margin:0}#flow{height:145px}
</style><div id=flow></div>"#;

#[test]
fn page_backgrounds_follow_the_document_canvas_and_current_border_box() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = printed_page(&context, layout::LayoutOptions::default().paged);
        page.ParseDocumentSource(
            r#"<!doctype html><style>
            html { border:2px solid; padding:6px 10px }
            body { margin:0; background:#357a49 }
            @page { margin:20px 24px; border:4px solid; padding:8px 12px;
                    @top-left { content:counter(pages) } }
            div { height:598px }
        </style><div></div>"#,
        )
        .unwrap();
        for height in [320., 480., 320.] {
            page.SetPrintPageArea(Some(Size {
                width: 400.,
                height,
            }))
            .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            foundation::CollectLayoutHeapForTesting();
            let doc = page.MainDocument();
            let layout = doc.Layout().borrow();
            layout
                .WithPaintInput(|result| {
                    let root = result.PaintCursor();
                    let view = root.GetLayoutObject().unwrap();
                    let element = root.DocumentElementStyle().unwrap();
                    let area_height = height - 64.;
                    assert_eq!(
                        root.Children().count(),
                        (614. / area_height).ceil() as usize
                    );
                    for (i, container) in root.Children().enumerate() {
                        let border = container
                            .Children()
                            .find(|child| child.PaintData().IsPageBorderBox())
                            .unwrap();
                        let canvas = border.PaintData().PageCanvasStyle().unwrap();
                        assert!(std::ptr::eq(canvas, view.StyleRef()));
                        assert_eq!(canvas.BackgroundColor().GetColor().Rgb(), 0xff357a49);
                        assert!(std::ptr::eq(
                            container.DocumentElementStyle().unwrap(),
                            element
                        ));
                        assert!(std::ptr::eq(
                            border.DocumentElementStyle().unwrap(),
                            element
                        ));
                        let sheet = container
                            .PaintData()
                            .PageContainerBackgroundGeometry()
                            .unwrap();
                        let paper = border.PaintData().PageDocumentBackgroundGeometry().unwrap();
                        assert_eq!(sheet.positioning_size, paper.positioning_size);
                        assert_eq!(
                            (paper.positioning_size.width, paper.positioning_size.height),
                            (320., 614.)
                        );
                        assert_eq!(
                            (
                                sheet.positioning_box_offset.x,
                                sheet.positioning_box_offset.y
                            ),
                            (24., 20.)
                        );
                        assert_eq!(
                            (
                                paper.positioning_area_offset.x,
                                paper.positioning_area_offset.y
                            ),
                            (0., i as f64 * area_height)
                        );
                        assert_eq!(sheet.border, paper.border);
                        assert_eq!(sheet.padding, paper.padding);
                        assert_eq!((paper.border.left, paper.border.top), (4., 4.));
                        assert_eq!((paper.padding.left, paper.padding.top), (12., 8.));
                    }
                })
                .unwrap();
        }
    });
}

#[test]
fn cloned_root_decorations_contribute_to_the_continuous_page_background() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = printed_page(&context, layout::LayoutOptions::default().paged);
        page.ParseDocumentSource(
            r#"<!doctype html><style>
            @page { margin:20px 24px }
            html { background:#235faa; box-decoration-break:clone; border:2px solid; padding:4px }
            body { margin:0; background:#357a49; height:743px }
        </style><body></body>"#,
        )
        .unwrap();
        for (height, count) in [(320., 3), (240., 4), (480., 2)] {
            page.SetPrintPageArea(Some(Size {
                width: 400.,
                height,
            }))
            .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            let doc = page.MainDocument();
            let layout = doc.Layout().borrow();
            layout
                .WithPaintInput(|result| {
                    let root = result.PaintCursor();
                    assert!(root.PaintData().PageCanvasStyle().is_none());
                    assert_eq!(root.Children().count(), count);
                    for sheet in root.Children() {
                        let border = sheet.Children().next().unwrap();
                        let style = border.PaintData().PageCanvasStyle().unwrap();
                        assert_eq!(style.BackgroundColor().GetColor().Rgb(), 0xff235faa);
                        let paper = border.PaintData().PageDocumentBackgroundGeometry().unwrap();
                        // Each fragment contributes both 2px borders and both 4px paddings.
                        assert_eq!(paper.positioning_size.height, 743. + 12. * count as f64);
                    }
                })
                .unwrap();
        }
    });
}

fn printable_document(context: &crate::BrowserContext, html: &str) -> Page {
    let mut rendering = layout_engines();
    rendering.paint = Some(std::rc::Rc::new(std::cell::RefCell::new(
        paint::PaintEngine::default(),
    )));
    let mut page = Page::new(PageConfig::new(context, 320., 200., rendering)).unwrap();
    page.ParseDocumentSource(html).unwrap();
    page.SetPrintPageArea(Some(Size {
        width: 320.,
        height: 200.,
    }))
    .unwrap();
    page
}

#[test]
fn print_page_uses_one_sheet_and_keeps_previous_recordings() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = printable_document(
            &context,
            r#"<!doctype html><style>
            html { print-color-adjust:exact }
            body { margin:0 }
            @page { margin:20px 24px; background:#ffeecc }
            @page :left { background:#ccffff }
            div { width:80px; height:160px; background:red }
            div+div { width:60px; background:lime }
            div+div+div { width:40px; background:blue }
        </style><div></div><div></div><div></div>"#,
        );
        page.Lifecycle().UpdateFrameIfNeeded().unwrap();
        let screen = Arc::clone(&page.CurrentPaintArtifact().unwrap());
        let layout_count = main_document(&page.state).full_layout_lifecycles.get();
        let raster = |record: &paint::artifact::PaintArtifact| {
            crate::paint_artifact_raster::RasterizePaintArtifact(record, 320, 200)
        };
        let mut saved = Vec::new();
        let original = raster(&screen);
        for index in [2, 0, 1, 2] {
            let record = page.PrintPage(index).unwrap();
            let image = raster(&record);
            let pixel = |x: usize, y: usize| {
                let i = 4 * (320 * y + x);
                &image[i..i + 4]
            };
            let paper = if index == 1 {
                [204, 255, 255, 255]
            } else {
                [255, 238, 204, 255]
            };
            let color = [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]][index];
            // A page clip alone would hide the other two fills at replay
            // time. Only the visible block belongs in the recording.
            let fills: Vec<_> = record
                .items
                .iter()
                .filter(|op| {
                    op.r#type == paint::artifact::DisplayItemType::kDrawRect
                        && op.rect.height == 160.
                })
                .map(|op| op.rect.width)
                .collect();
            assert_eq!(fills, [[80., 60., 40.][index]]);
            let end = 24 + [80, 60, 40][index];
            assert_eq!(pixel(2, 2), paper);
            assert_eq!(pixel(24, 20), color);
            assert_eq!(pixel(end - 1, 179), color);
            assert_eq!(pixel(end, 100), paper);
            assert_eq!(pixel(28, 180), paper);
            saved.push((record, image));
        }
        assert!(page.PrintPage(usize::MAX).is_err());
        assert!(Arc::ptr_eq(&screen, &page.CurrentPaintArtifact().unwrap()));
        assert_eq!(
            main_document(&page.state).full_layout_lifecycles.get(),
            layout_count
        );
        foundation::CollectLayoutHeapForTesting();
        assert!(raster(&screen) == original);
        for (record, image) in saved {
            assert!(raster(&record) == image);
        }
        page.SetPrintPageArea(None).unwrap();
        assert!(page.PrintPage(0).is_err());
    });
}

fn sheet_pixels(page: &mut Page, index: usize) -> impl Fn(usize, usize) -> [u8; 4] {
    let record = page.PrintPage(index).unwrap();
    let pixels = crate::paint_artifact_raster::RasterizePaintArtifact(&record, 320, 200);
    move |x, y| {
        let i = 4 * (320 * y + x);
        pixels[i..i + 4].try_into().unwrap()
    }
}

fn replay_sheet(sheet: &crate::PrintedSheet, dpi: u32) -> Vec<u8> {
    let scale = f64::from(dpi) / 72.;
    let size = sheet.size_in_points;
    raster::RasterizePaintOpsWithScale(
        sheet.record.ops(),
        sheet.record.resources().map(|r| &**r),
        (f64::from(size.width()) * scale).ceil() as u32,
        (f64::from(size.height()) * scale).ceil() as u32,
        scale,
    )
}

#[test]
fn nup_uses_the_oriented_document_grid_and_leaves_the_last_sheet_open() {
    use layout::values::PrintParams;
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let blocks = (1..=17)
            .map(|i| format!(r#"<div style="background:rgb({},0,0)"></div>"#, i * 12))
            .collect::<String>();
        for (orientation, two, six, square) in [
            ("upright", (1, 2), (2, 3), (320, 200)),
            ("rotate-right", (2, 1), (3, 2), (200, 320)),
        ] {
            let mut page = printable_document(
                &context,
                &format!(
                    r#"<!doctype html><style>
                html{{print-color-adjust:exact}}body{{margin:0}}
                @page{{size:320px 200px;page-orientation:{orientation};margin:0}}
                div{{height:200px}}
                </style>{blocks}"#
                ),
            );
            for (columns, rows) in [two, (2, 2), six, (3, 3), (4, 4)] {
                let per_sheet = columns * rows;
                let (w, h) = if columns == rows {
                    square
                } else {
                    (square.1, square.0)
                };
                page.SetPrintParams(Some(PrintParams {
                    pages_per_sheet: per_sheet as u32,
                    ..PrintParams::new(Size {
                        width: 320.,
                        height: 200.,
                    })
                }))
                .unwrap();
                let count = page.PrintSheetCount().unwrap();
                assert_eq!(count, 17usize.div_ceil(per_sheet));
                assert_eq!(stitched_pages(&page).len(), 17);
                for sheet_index in (0..count).rev() {
                    let sheet = page.PrintSheet(sheet_index).unwrap();
                    assert_eq!(
                        sheet.size_in_points,
                        gfx::geometry::Size::new((w * 3 / 4) as i32, (h * 3 / 4) as i32)
                    );
                    let pixels = replay_sheet(&sheet, 96);
                    for slot in 0..per_sheet {
                        let x = (2 * (slot % columns) + 1) * w / (2 * columns);
                        let y = (2 * (slot / columns) + 1) * h / (2 * rows);
                        let i = (y * w + x) * 4;
                        let number = sheet_index * per_sheet + slot + 1;
                        let color = if number <= 17 {
                            [number as u8 * 12, 0, 0, 255]
                        } else {
                            [255; 4]
                        };
                        assert_eq!(
                            pixels[i..i + 4],
                            color,
                            "{orientation} {per_sheet}-up {sheet_index}/{slot}"
                        );
                    }
                }
                assert!(page.PrintSheet(count).is_err());
                assert!(page.PrintSheet(usize::MAX).is_err());
            }
        }
    });
}

#[test]
fn nup_centers_the_assembled_sheet_once_and_preserves_logical_pages() {
    use layout::values::PrintParams;
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let rules = r#"html{print-color-adjust:exact}body{margin:0}
            @page{size:320px 200px;margin:0;background:lime}
            @page:first{page-orientation:rotate-left}
            div{width:80px;height:200px;background:red}
            div+div{background:blue}div+div+div{background:black}"#;
        let mut page = printable_document(
            &context,
            &format!(
                "<!doctype html><style id=rules>{rules}</style><div></div><div></div><div></div>"
            ),
        );
        let params = PrintParams {
            pages_per_sheet: 2,
            printable_area: gfx::RectF::new(gfx::PointF::new(8., 4.), gfx::SizeF::new(288., 176.)),
            ..PrintParams::new(Size {
                width: 320.,
                height: 200.,
            })
        };
        page.SetPrintParams(Some(params)).unwrap();
        page.Lifecycle().UpdateFrameIfNeeded().unwrap();
        let screen = Arc::clone(&page.CurrentPaintArtifact().unwrap());
        let layouts = main_document(&page.state).full_layout_lifecycles.get();
        assert_eq!(page.PrintSheetCount().unwrap(), 2);
        // 240 x 150 pt, opposing margins 18 and 15, so the entire grid
        // fits at 80%. The third page is landscape but stays in column 1.
        let last = page.PrintSheet(1).unwrap();
        let first = page.PrintSheet(0).unwrap();
        let saved = replay_sheet(&first, 72);
        for sheet in [&first, &last] {
            assert_eq!(sheet.size_in_points, gfx::geometry::Size::new(240, 150));
        }
        let white = [255; 4];
        let green = [0, 255, 0, 255];
        let sample = |pixels: &[u8], x: usize, y: usize| -> [u8; 4] {
            let i = 4 * (y * 240 + x);
            pixels[i..i + 4].try_into().unwrap()
        };
        for (x, y, color) in [
            (33, 75, white),
            (36, 75, green),
            (60, 14, white),
            (60, 15, green),
            (60, 120, [255, 0, 0, 255]),
            (110, 75, white),
            (119, 60, white),
            (120, 44, white),
            (120, 45, [0, 0, 255, 255]),
            (144, 60, green),
            (215, 104, green),
            (216, 104, white),
            (160, 105, white),
        ] {
            assert_eq!(sample(&saved, x, y), color, "at ({x},{y})");
        }
        let pixels = replay_sheet(&last, 72);
        assert_eq!(sample(&pixels, 24, 45), [0, 0, 0, 255]);
        assert_eq!(sample(&pixels, 119, 104), green);
        assert_eq!(sample(&pixels, 120, 75), white);
        assert_eq!(sheet_pixels(&mut page, 2)(10, 10), [0, 0, 0, 255]);
        assert!(Arc::ptr_eq(&screen, &page.CurrentPaintArtifact().unwrap()));
        assert_eq!(
            main_document(&page.state).full_layout_lifecycles.get(),
            layouts
        );
        // Printable, but the symmetric part collapses to zero in points.
        let off_center = gfx::RectF::new(gfx::PointF::new(160., 0.), gfx::SizeF::new(160., 200.));
        assert!(page
            .SetPrintParams(Some(PrintParams {
                printable_area: off_center,
                ..params
            }))
            .is_err());
        for count in [0, 3, 5, 8, 17, u32::MAX] {
            assert!(page
                .SetPrintParams(Some(PrintParams {
                    pages_per_sheet: count,
                    ..params
                }))
                .is_err());
        }
        assert_eq!(page.PrintSheetCount().unwrap(), 2);
        page.ApplyDOMMutation(DOMMutation {
            mutation_type: DOMMutationType::kSetTextContent,
            target_node_id: id(&page.state, "rules"),
            value: rules
                .replace("rotate-left", "upright")
                .replace("height:200px", "height:100px")
                .into(),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(page.PrintSheetCount().unwrap(), 1);
        assert!(page.PrintSheet(1).is_err());
        assert_eq!(
            page.PrintSheet(0).unwrap().size_in_points,
            gfx::geometry::Size::new(150, 240)
        );
        page.SetPrintPageArea(None).unwrap();
        assert!(page.PrintSheetCount().is_err());
        drop(page);
        foundation::CollectLayoutHeapForTesting();
        assert!(replay_sheet(&first, 72) == saved);
    });
}

#[test]
fn print_sheet_keeps_adjacent_page_colors_out_of_fractional_edges() {
    use layout::values::PrintParams;
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let print = |top: &str, bottom: &str| {
            let mut page = printable_document(
                &context,
                &format!(
                    r#"<!doctype html><style>
                html{{print-color-adjust:exact}}body{{margin:0}}
                @page{{size:320px 200px;margin:0}}
                div{{height:200px;background:{top}}}div+div{{background:{bottom}}}
                </style><div></div><div></div>"#
                ),
            );
            page.SetPrintParams(Some(PrintParams {
                pages_per_sheet: 2,
                ..PrintParams::new(Size {
                    width: 320.,
                    height: 200.,
                })
            }))
            .unwrap();
            assert_eq!(page.PrintSheetCount().unwrap(), 1);
            page.PrintSheet(0).unwrap()
        };
        // At 96 dpi the first page ends at y=142.5. An extra fill
        // beginning at that edge can tint the partially covered row
        // even though the destination clip excludes the rest of it.
        let both = print("red", "blue");
        let top = print("red", "transparent");
        let bottom = print("transparent", "blue");
        for dpi in [72, 96, 144] {
            let pixels = replay_sheet(&both, dpi);
            let mid = pixels.len() / 2;
            let red = replay_sheet(&top, dpi);
            let blue = replay_sheet(&bottom, dpi);
            assert!(red[..mid].chunks_exact(4).any(|p| p == [255, 0, 0, 255]));
            assert!(blue[mid..].chunks_exact(4).any(|p| p == [0, 0, 255, 255]));
            assert!(pixels[..mid] == red[..mid], "top slot at {dpi} dpi");
            assert!(pixels[mid..] == blue[mid..], "bottom slot at {dpi} dpi");
        }
    });
}

#[test]
fn print_sheet_rotates_the_entire_page_after_layout() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let rules = r#"html{print-color-adjust:exact} body{margin:0}
            @page{margin:20px 24px; background:lime;
                @top-left{content:""; width:60px; height:12px; background:blue}}
            @page:first{page-orientation:rotate-left}
            @page:left{page-orientation:rotate-right}
            div{width:68px; height:385px; background:red}"#;
        let mut page = printable_document(
            &context,
            &format!("<!doctype html><style id=sheet>{rules}</style><div></div>"),
        );
        let areas = [[0, 0, 272, 160], [0, 160, 272, 160], [0, 320, 272, 160]];
        let first = page.PrintSheet(0).unwrap();
        let saved = replay_sheet(&first, 96);
        assert_eq!(stitched_pages(&page), areas);
        let count = main_document(&page.state).full_layout_lifecycles.get();
        for index in [2, 1, 0] {
            let source = sheet_pixels(&mut page, index);
            let sheet = page.PrintSheet(index).unwrap();
            let (width, height) = if index == 2 { (320, 200) } else { (200, 320) };
            let size = sheet.size_in_points;
            assert_eq!(
                (size.width(), size.height()),
                (width * 3 / 4, height * 3 / 4)
            );
            let pixels = replay_sheet(&sheet, 96);
            for y in 0..200 {
                for x in 0..320 {
                    let (u, v) = match index {
                        0 => (y, 319 - x),
                        1 => (199 - y, x),
                        _ => (x, y),
                    };
                    let i = 4 * (v * width as usize + u);
                    assert_eq!(pixels[i..i + 4], source(x, y), "page {index}, ({x},{y})");
                }
            }
        }
        assert!(page.PrintSheet(3).is_err());
        assert_eq!(
            main_document(&page.state).full_layout_lifecycles.get(),
            count
        );
        page.ApplyDOMMutation(DOMMutation {
            mutation_type: DOMMutationType::kSetTextContent,
            target_node_id: id(&page.state, "sheet"),
            value: rules.replace("rotate-left", "upright").into(),
            ..Default::default()
        })
        .unwrap();
        // The caller does not need to force a style/layout update first.
        let revised = page.PrintSheet(0).unwrap();
        assert_eq!(revised.size_in_points, gfx::geometry::Size::new(240, 150));
        assert_eq!(stitched_pages(&page), areas);
        page.SetPrintPageArea(None).unwrap();
        assert!(page.PrintSheet(0).is_err());
        drop(page);
        foundation::CollectLayoutHeapForTesting();
        assert!(saved == replay_sheet(&first, 96));
    });
}

#[test]
fn print_sheet_turns_about_the_rounded_point_bounds() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        for (size, turn, points, red) in [
            ("211px 137px", "rotate-left", (103, 158), (15, 104, 21, 36)),
            (
                "222.5px 155.25px",
                "rotate-right",
                (116, 167),
                (80, 18, 21, 36),
            ),
        ] {
            let mut page = printable_document(
                &context,
                &format!(
                    r#"<!doctype html><style>
                    html {{ print-color-adjust:exact }}
                    body {{ margin:0 }}
                    @page {{ size:{size}; margin:20px 24px; page-orientation:{turn} }}
                    div {{ width:48px; height:28px; background:red }}
                    </style><div></div>"#,
                ),
            );
            let sheet = page.PrintSheet(0).unwrap();
            let bounds = sheet.size_in_points;
            assert_eq!((bounds.width(), bounds.height()), points);
            let (left, top, width, height) = red;
            let rgba = replay_sheet(&sheet, 72);
            for (i, pixel) in rgba.chunks_exact(4).enumerate() {
                let x = i as i32 % points.0;
                let y = i as i32 / points.0;
                let inside = (left..left + width).contains(&x) && (top..top + height).contains(&y);
                let expected = if inside { [255, 0, 0, 255] } else { [255; 4] };
                assert_eq!(pixel, expected, "{turn} at ({x},{y})");
            }
        }
    });
}

#[test]
fn print_sheet_scales_from_css_pixels_to_points_once_after_paper_fitting() {
    use layout::values::{PrintParams, PrintScalingOption};
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = printable_document(
            &context,
            r#"<!doctype html><style>
            html { print-color-adjust:exact }
            body { margin:0 }
            @page { size:640px 400px; margin:40px 48px; page-orientation:rotate-right }
            div { width:32px; height:16px; background:red }
            </style><div></div>"#,
        );
        let mut print = PrintParams::new(Size {
            width: 320.,
            height: 200.,
        });
        print.print_scaling_option = PrintScalingOption::kCenterShrinkToFitPaper;
        page.SetPrintParams(Some(print)).unwrap();
        let sheet = page.PrintSheet(0).unwrap();
        assert_eq!(sheet.size_in_points, gfx::geometry::Size::new(150, 240));
        assert_eq!(print_descriptions(&page)[0].target_scale, 0.5);
        // The fitted 16 by 8 px rectangle starts at (24,20) on the sheet.
        // In points it covers [129,135) by [18,30) after clockwise rotation.
        for (dpi, factor) in [(72, 1), (144, 2)] {
            let rgba = replay_sheet(&sheet, dpi);
            let pixel = |x: usize, y: usize| {
                let i = 4 * (y * 150 * factor + x);
                &rgba[i..i + 4]
            };
            assert_eq!(pixel(129 * factor, 18 * factor), [255, 0, 0, 255]);
            assert_eq!(pixel(135 * factor - 1, 30 * factor - 1), [255, 0, 0, 255]);
            assert_eq!(pixel(129 * factor - 1, 18 * factor), [255; 4]);
            assert_eq!(pixel(135 * factor, 30 * factor), [255; 4]);
        }
    });
}

#[test]
fn print_page_clips_overflow_from_adjacent_areas_and_repeats_fixed_content() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = printable_document(
            &context,
            r#"<!doctype html><style>
            html { print-color-adjust:exact }
            body { margin:0 }
            @page { margin:20px 24px }
            div { position:relative; top:140px; height:40px; width:50px; background:blue }
            main { height:310px }
            aside { position:fixed; right:8px; top:17px; width:12px; height:24px; background:red }
            </style><div></div><main></main><aside></aside>"#,
        );
        let blue = [0, 0, 255, 255];
        let white = [255; 4];
        let first = sheet_pixels(&mut page, 0);
        let next = sheet_pixels(&mut page, 1);
        assert_eq!(first(24, 159), white);
        assert_eq!(first(24, 160), blue);
        assert_eq!(first(24, 179), blue);
        assert_eq!(first(24, 180), white);
        assert_eq!(next(24, 19), white);
        assert_eq!(next(24, 20), blue);
        assert_eq!(next(24, 39), blue);
        assert_eq!(next(24, 40), white);
        for pixel in [first, next, sheet_pixels(&mut page, 2)] {
            assert_eq!(pixel(252, 17), white);
            assert_eq!(pixel(276, 37), [255, 0, 0, 255]);
            assert_eq!(pixel(287, 60), [255, 0, 0, 255]);
            assert_eq!(pixel(288, 60), white);
        }
    });
}

#[test]
fn print_page_origin_is_local_even_when_positioning_appends_sheets() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = printable_document(
            &context,
            r#"<!doctype html><style>
            html { print-color-adjust:exact }
            body { margin:0 }
            @page { margin:20px 24px; background:lime }
            @page :left { background:blue }
            div { position:absolute; left:40px; top:350px; width:88px; height:30px; background:red }
            </style><div></div>"#,
        );
        let second = sheet_pixels(&mut page, 1);
        let third = sheet_pixels(&mut page, 2);
        assert_eq!(second(0, 0), [0, 0, 255, 255]);
        assert_eq!(second(64, 50), [0, 0, 255, 255]);
        assert_eq!(third(0, 0), [0, 255, 0, 255]);
        assert_eq!(third(64, 50), [255, 0, 0, 255]);
        assert_eq!(third(319, 199), [0, 255, 0, 255]);
    });
}

#[test]
fn print_page_keeps_sheet_decorations_outside_the_scaled_content_clip() {
    use layout::values::{PrintParams, PrintScalingOption};
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = printable_document(
            &context,
            r#"<!doctype html><style>
            html { print-color-adjust:exact }
            body { margin:0 }
            @page { size:640px 400px; margin:40px 48px; border:8px solid blue;
                    padding:16px 24px; background:lime }
            div { position:absolute; width:32px; height:16px; background:red }
            </style><div></div>"#,
        );
        let mut print = PrintParams::new(Size { width: 320., height: 200. });
        print.print_scaling_option = PrintScalingOption::kCenterShrinkToFitPaper;
        page.SetPrintParams(Some(print)).unwrap();
        let pixel = sheet_pixels(&mut page, 0);
        let paper = [0, 255, 0, 255];
        assert_eq!(pixel(0, 0), paper);
        assert_eq!(pixel(24, 20), [0, 0, 255, 255]);
        assert_eq!(pixel(295, 179), [0, 0, 255, 255]);
        assert_eq!(pixel(296, 180), paper);
        assert_eq!(pixel(39, 32), paper);
        assert_eq!(pixel(40, 32), [255, 0, 0, 255]);
        assert_eq!(pixel(55, 39), [255, 0, 0, 255]);
        assert_eq!(pixel(56, 40), paper);
    });
}

#[test]
fn print_page_orders_overlapping_margin_and_border_boxes_by_z_index() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let red = [255, 0, 0, 255];
        let blue = [0, 0, 255, 255];
        for (z, overlap) in [(-1, blue), (0, red), (1, red)] {
            let mut page = printable_document(
                &context,
                &format!(
                    r#"<!doctype html><style>
                    html {{ print-color-adjust:exact }}
                    body {{ margin:0 }}
                    @page {{ margin:20px 24px; border:4px solid blue;
                        @top-left {{ content:""; width:60px; height:24px;
                            margin:0 0 -4px; background:red; z-index:{z} }}
                    }}
                    </style>"#,
                ),
            );
            let pixel = sheet_pixels(&mut page, 0);
            assert_eq!(pixel(24, 19), red);
            assert_eq!(pixel(24, 20), overlap, "margin box z-index {z}");
            assert_eq!(pixel(83, 23), overlap);
            assert_eq!(pixel(84, 23), blue);
        }
    });
}

#[test]
fn the_page_print_policy_controls_the_propagated_canvas_color() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        for (policy, expected) in [
            ("economy", [255, 255, 255, 255]),
            ("exact", [53, 122, 73, 255]),
        ] {
            let mut page = printable_document(
                &context,
                &format!(
                    r#"<!doctype html><style>
                    @page {{ margin:20px 24px }}
                    html {{ print-color-adjust:{policy} }}
                    body {{ margin:0; background:#357a49 }}
                    div {{ width:20px; height:20px; background:red; print-color-adjust:exact }}
                </style><div></div>"#,
                ),
            );
            page.Lifecycle().UpdateFrameIfNeeded().unwrap();
            let pixels = crate::paint_artifact_raster::RasterizePaintArtifact(
                &page.CurrentPaintArtifact().unwrap(),
                320,
                200,
            );
            let pixel = |x: usize, y: usize| {
                let offset = 4 * (y * 320 + x);
                &pixels[offset..offset + 4]
            };
            assert_eq!(pixel(10, 10), [255, 255, 255, 255], "sheet margin");
            assert_eq!(pixel(32, 28), [255, 0, 0, 255], "print content");
            assert_eq!(pixel(150, 80), expected, "page background for {policy}");
            // The page content viewport is 272 x 160, but its origin on
            // the sheet is (24, 20). Check both sides of the far edges.
            assert_eq!(pixel(295, 179), expected, "bottom right of the canvas");
            assert_eq!(pixel(296, 179), [255, 255, 255, 255]);
            assert_eq!(pixel(295, 180), [255, 255, 255, 255]);
        }
    });
}

#[test]
fn page_area_size_changes_resume_the_document_flow() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = printed_page(&context, Some(Arc::new(PagedLayoutEngine::default())));
        page.ParseDocumentSource(FLOW).unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        for height in [60., 90., 200., 60.] {
            page.SetPrintPageArea(Some(Size {
                width: 120.,
                height,
            }))
            .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            foundation::CollectLayoutHeapForTesting();
            let expected: Vec<_> = (0..(145. / height).ceil() as i32)
                .map(|n| vec![[0, 0, 120, (145 - n * height as i32).min(height as i32)]])
                .collect();
            assert_eq!(printed_rects(&page, "flow"), expected);
            let doc = page.MainDocument();
            let layout = doc.Layout().borrow();
            layout.WithPaintInput(|result| {
                let root = result.PaintCursor();
                assert!(root.PaintData().IsPaginatedRoot());
                for container in root.Children() {
                    assert!(container.PaintData().IsPageContainer());
                    let border = container.Children().next().unwrap();
                    assert!(border.PaintData().IsPageBorderBox());
                    let area = border.Children().next().unwrap().Cursor();
                    assert!(area.PhysicalFragment().unwrap().IsFragmentainerBox());
                    assert_eq!(area.Size().height.ToDouble(), height);
                }
            }).unwrap();
        }
        page.ResizeViewport(360., 210., 1.).unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(printed_rects(&page, "flow").len(), 3);
        page.SetPrintPageArea(None).unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(
            geometry(&page.state, id(&page.state, "flow"))[0].width,
            360.
        );
    });
}

pub(super) fn printed_rects(page: &Page, name: &str) -> Vec<Vec<[i32; 4]>> {
    let source = id(&page.state, name);
    let doc = page.MainDocument();
    let layout = doc.Layout().borrow();
    layout.WithPaintInput(|result| {
        let root = result.PaintCursor();
        let mut pages = Vec::new();
        for container in root.Children() {
            let mut rects = Vec::new();
            // Page-local coordinates start at the container. Additional
            // page links advance in stitched space (fragmentation_utils.cc
            // GetFragmentainerProgression, out_of_flow_layout_part.cc:2891).
            // As in Blink, the stitched area link has zero physical offset.
            // Apply the print translation at the border box exactly once.
            let mut walk: Vec<_> = container
                .Children()
                .map(|c| {
                    let border = c.PaintData().Borders();
                    let padding = c.PaintData().Padding();
                    (
                        c.Cursor(),
                        (border.left + padding.left) as i32,
                        (border.top + padding.top) as i32,
                    )
                })
                .collect();
            while let Some((cursor, left, top)) = walk.pop() {
                let x = left + cursor.Offset().left.ToInt();
                let y = top + cursor.Offset().top.ToInt();
                if unsafe { cursor.GetLayoutObject().as_ref() }.and_then(|obj| obj.SourceId())
                    == Some(source)
                {
                    rects.push([
                        x,
                        y,
                        cursor.Size().width.ToInt(),
                        cursor.Size().height.ToInt(),
                    ]);
                }
                walk.extend(cursor.Children().map(|child| (child, x, y)));
            }
            pages.push(rects);
        }
        pages
    }).unwrap()
}

fn print_flow(body: &str, width: f64, height: f64) -> Vec<Vec<[i32; 4]>> {
    let context = crate::BrowserContext::with_script_provider(None);
    let mut page = printed_page(&context, Some(Arc::new(PagedLayoutEngine::default())));
    page.ParseDocumentSource(&format!(
        "<!doctype html><style>body{{margin:0}}</style>{body}"
    ))
    .unwrap();
    page.SetPrintPageArea(Some(Size { width, height })).unwrap();
    page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
    printed_rects(&page, "flow")
}

#[test]
fn forced_breaks_resume_at_the_next_page_origin() {
    crate::test_thread::run(|| {
        let rects = print_flow("<div style='height:20px'></div><div id=flow style='break-before:page;height:15px'></div>",120.,60.);
        assert_eq!(rects, [vec![], vec![[0, 0, 120, 15]]]);
    });
}

#[test]
fn absolute_positioning_creates_extra_pages() {
    crate::test_thread::run(|| {
        let rects = print_flow("<div style='height:20px'></div><div id=flow style='position:absolute;top:130px;width:8px;height:10px'></div>",120.,60.);
        assert_eq!(rects, [vec![], vec![], vec![[0, 10, 8, 10]]]);
    });
}

#[test]
fn fixed_positioning_repeats_on_each_page() {
    crate::test_thread::run(|| {
        let rects = print_flow("<div id=flow style='position:fixed;left:4px;top:5px;width:8px;height:7px'></div><div style='height:145px'></div>",120.,60.);
        assert_eq!(rects, vec![vec![[4, 5, 8, 7]]; 3]);
    });
}

#[test]
fn pages_follow_vertical_flow() {
    crate::test_thread::run(|| {
        let vertical =
            "<style>html{writing-mode:vertical-rl}</style><div id=flow style='width:145px'></div>";
        let rects = print_flow(vertical, 60., 120.);
        assert_eq!(
            print_flow(vertical, 90., 120.),
            [vec![[0, 0, 90, 120]], vec![[35, 0, 55, 120]]]
        );
        assert_eq!(print_flow(vertical, 200., 120.), [vec![[55, 0, 145, 120]]]);
        assert_eq!(
            rects,
            [
                vec![[0, 0, 60, 120]],
                vec![[0, 0, 60, 120]],
                vec![[35, 0, 25, 120]]
            ]
        );
    });
}

#[test]
fn print_media_uses_the_page_area() {
    crate::test_thread::run(|| {
        let rects = print_flow("<style>div{height:5px}@media print and (max-width:120px){div{height:80px}}</style><div id=flow></div>",120.,60.);
        assert_eq!(rects, [vec![[0, 0, 120, 60]], vec![[0, 0, 120, 20]]]);
    });
}

impl IPagedLayoutEngine for PackageProbe<PagedLayoutEngine, PagedLayoutEngine> {
    fn EmptyPage(&self, params: EmptyPageParams<'_>) -> *const PhysicalBoxFragment {
        self.reads.fetch_add(1, Relaxed);
        assert!(params.index > 0);
        assert!(params.previous.IsFragmentainerBox());
        let page = self.algorithm.EmptyPage(params);
        assert!(!page.is_null());
        page
    }
}

// Exercise both sides of the page contract. Reserve five pixels before
// content layout and move the finished border box into the resulting slot.
struct InsetContainer(Arc<std::sync::Mutex<Vec<(usize, &'static str)>>>);

impl<'a>
    ILayoutAlgorithmEngine<
        PageContainerLayoutParams<'a>,
        PageContainerMeasureParams<'a>,
        *const LayoutResult,
        PageGeometry,
    > for InsetContainer
{
    fn PerformanceOwner(&self) -> &'static str {
        PageContainerEngine.PerformanceOwner()
    }

    fn Measure(&self, input: PageContainerMeasureParams<'a>) -> PageGeometry {
        self.0.lock().unwrap().push((input.index, "measure"));
        let mut geometry = PageContainerEngine.Measure(input);
        let inset = LayoutUnit::from_signed(5);
        geometry.area.inline_size -= inset;
        geometry.border.border_box_size.inline_size -= inset;
        geometry.margins.left += inset;
        geometry
    }

    fn Layout(&self, mut input: PageContainerLayoutParams<'a>) -> *const LayoutResult {
        let phase = match input.content {
            PageContent::Area(_) => "area",
            PageContent::ExistingBorder(_) => "reuse",
        };
        self.0.lock().unwrap().push((input.index, phase));
        input.geometry.offset.inline_offset += LayoutUnit::from_signed(5);
        PageContainerEngine.Layout(input)
    }
}

#[test]
fn the_selected_page_container_measures_retries_and_wraps_only_accepted_areas() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let calls = Arc::new(std::sync::Mutex::new(Vec::new()));
        let root = PackageProbe::observe(PagedLayoutEngine::new(
            Box::new(InsetContainer(calls.clone())),
            Box::new(PageAreaEngine),
        ));
        let mut page = printed_page(&context, Some(root.clone()));
        page.ParseDocumentSource(
            r#"<!doctype html><style>body{margin:0}
            @page Cover{margin:10px; font:8px/10px sans-serif;
                        @top-center{content:counter(page) '/' counter(pages)}}
            </style><div id=flow style="page:Cover;height:55px"></div>"#,
        )
        .unwrap();
        let area = Some(Size {
            width: 120.,
            height: 60.,
        });
        page.SetPrintPageArea(area).unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        foundation::CollectLayoutHeapForTesting();
        assert_eq!(page_names(&page), ["Cover", "Cover"]);
        assert_eq!(margin_texts(&page), ["1/2", "2/2"]);
        assert_eq!(
            printed_rects(&page, "flow"),
            [vec![[15, 10, 95, 40]], vec![[15, 10, 95, 15]]]
        );
        let expected = [
            (0, "measure"),
            (0, "measure"),
            (0, "area"),
            (1, "measure"),
            (1, "area"),
            (0, "measure"),
            (0, "reuse"),
            (1, "measure"),
            (1, "reuse"),
        ];
        let passes = root.counts()[2];
        assert!(passes > 0);
        assert_eq!(*calls.lock().unwrap(), expected.repeat(passes));
        calls.lock().unwrap().clear();
        page.SetPrintPageArea(area).unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert!(calls.lock().unwrap().is_empty());

        // A new document retains the same container. Positioning supplies
        // page areas two and three. The count pass reuses all three borders.
        page.ParseDocumentSource(
            r#"<!doctype html><style>body{margin:0}</style>
            <div id=flow style="position:absolute;top:130px;left:0;width:8px;height:10px"></div>"#,
        )
        .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        foundation::CollectLayoutHeapForTesting();
        assert_eq!(
            printed_rects(&page, "flow"),
            [vec![], vec![], vec![[5, 10, 8, 10]]]
        );
        let extra = [
            (0, "measure"),
            (0, "area"),
            (1, "measure"),
            (1, "area"),
            (2, "measure"),
            (2, "area"),
            (0, "measure"),
            (0, "reuse"),
            (1, "measure"),
            (1, "reuse"),
            (2, "measure"),
            (2, "reuse"),
        ];
        assert_eq!(
            *calls.lock().unwrap(),
            extra.repeat(root.counts()[2] - passes)
        );
        drop(page);
        drop(root);
        assert_eq!(Arc::strong_count(&calls), 1);
    });
}

struct NarrowArea(Arc<AtomicUsize>);

impl<'a> ILayoutAlgorithmEngine<BlockLayoutParams<'a>, BlockMeasureParams<'a>> for NarrowArea {
    fn PerformanceOwner(&self) -> &'static str {
        PageAreaEngine.PerformanceOwner()
    }

    fn Measure(&self, input: BlockMeasureParams<'a>) -> MinMaxSizesResult {
        PageAreaEngine.Measure(input)
    }

    fn Layout(&self, params: BlockLayoutParams<'a>) -> *const LayoutResult {
        self.0.fetch_add(1, Relaxed);
        assert!(params.space.IsAnonymous() && params.space.IsPaginated());
        assert_eq!(
            params.space.AvailableSize(),
            params.space.PercentageResolutionSize()
        );
        assert_eq!(
            params.space.FragmentainerBlockSize(),
            params.space.AvailableSize().block_size
        );
        let mut geometry = unsafe { (*params.fragment_geometry).clone() };
        geometry.border_box_size.inline_size -= LayoutUnit::from_signed(7);
        let mut adjusted = LayoutAlgorithmParams::new(params.node.clone(), &geometry, params.space);
        adjusted.break_token = params.break_token;
        PageAreaEngine.Layout(&adjusted)
    }
}

#[test]
fn the_supplied_root_owns_its_area_and_extra_pages_across_documents() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let calls = Arc::new(AtomicUsize::new(0));
        let root =
            PackageProbe::observe(PagedLayoutEngine::new(
                Box::new(PageContainerEngine),
                Box::new(NarrowArea(calls.clone())),
            ));
        let mut page = printed_page(&context, Some(root.clone()));
        page.ParseDocumentSource(FLOW).unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(root.counts(), [0, 0, 0]);
        let area = Some(Size {
            width: 120.,
            height: 60.,
        });
        page.SetPrintPageArea(area).unwrap();
        for turn in 0..2 {
            // ParseDocumentSource itself can request the first layout.
            let before = calls.load(Relaxed);
            let roots = root.counts()[2];
            if turn > 0 {
                page.ParseDocumentSource(FLOW).unwrap();
            }
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!(
                printed_rects(&page, "flow"),
                [
                    vec![[0, 0, 113, 60]],
                    vec![[0, 0, 113, 60]],
                    vec![[0, 0, 113, 25]]
                ]
            );
            let clean = root.counts();
            assert!(clean[2] > roots && calls.load(Relaxed) >= before + 3);
            let areas = calls.load(Relaxed);
            page.SetPrintPageArea(area).unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!(clean, root.counts());
            assert_eq!(areas, calls.load(Relaxed));

            let extra = root.reads.load(Relaxed);
            page.ApplyDOMMutation(DOMMutation {
                mutation_type: DOMMutationType::kSetAttribute,
                target_node_id: id(&page.state, "flow"),
                name: "style".into(),
                value: "position:absolute;top:130px;width:8px;height:10px".into(),
                ..Default::default()
            })
            .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!(
                printed_rects(&page, "flow"),
                [vec![], vec![], vec![[0, 10, 8, 10]]]
            );
            assert!(root.reads.load(Relaxed) >= extra + 2);
        }
        drop(page);
        assert_eq!(Arc::strong_count(&root), 1);
        drop(root);
        assert_eq!(Arc::strong_count(&calls), 1);
    });
}

#[test]
fn missing_pagination_is_reported_only_for_paged_printing() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = printed_page(&context, None);
        page.ParseDocumentSource(FLOW).unwrap();
        page.state.UpdateFrameEnvironment(|env| env.printing = true);
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(
            geometry(&page.state, id(&page.state, "flow"))[0].width,
            320.
        );
        let error = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            page.SetPrintPageArea(Some(Size {
                width: 320.,
                height: 200.,
            }))
            .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        }))
        .unwrap_err();
        let unsupported = error
            .downcast_ref::<foundation::UnsupportedLayout>()
            .unwrap();
        assert!(unsupported.to_string().contains("paged layout module"));
    });
}

#[test]
#[cfg(panic = "unwind")]
fn modal_focus_preserves_the_missing_positioning_error_through_script_teardown() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::default();
        let registry = layout::CreateLayoutRegistry(layout::LayoutOptions {
            out_of_flow: None,
            ..Default::default()
        });
        let mut rendering = PageRendering::default_in(
            &context.memory_allocator,
            context.options.fonts.render,
            Some(crate::InteractionModule::default()),
        );
        rendering.initial.SetTestLayout(crate::layout_instances(registry.clone(), Default::default()));
        let mut config = PageConfig::new(&context, 320., 200., rendering);
        config.scripts = crate::ScriptConfig::Enabled;
        let mut page = Page::new(config).unwrap();
        page.Navigate("data:text/html,%3C!doctype%20html%3E%3Cdialog%20id=box%3E%3C/dialog%3E")
            .unwrap();
        for _ in 0..100 {
            page.RunTask().unwrap();
            if !page.IsLoading() {
                break;
            }
        }
        assert!(!page.IsLoading());
        page.SetPrintPageArea(Some(Size {
            width: 160.,
            height: 96.,
        }))
        .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();

        // Dialog focus requests synchronous layout inside a JS host callback.
        let failure = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = page.Evaluate("document.getElementById('box').showModal()", "modal");
        }))
        .unwrap_err();
        let error = failure
            .downcast_ref::<foundation::UnsupportedLayout>()
            .unwrap();
        assert!(error.to_string().contains("out-of-flow package"));
        // Before the callback unwound the VM frames, teardown panicked again.
        drop(page);
    });
}

#[test]
fn a_blank_page_survives_rejected_sizes_and_screen_transitions() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = printed_page(&context, layout::LayoutOptions::default().paged);
        page.ParseDocumentSource("<!doctype html><body>").unwrap();
        for area in [
            Some(Size {
                width: 320.,
                height: 200.,
            }),
            None,
            Some(Size {
                width: 119.5,
                height: 59.5,
            }),
        ] {
            page.SetPrintPageArea(area).unwrap();
            for height in [0., -1., f64::NAN, f64::INFINITY] {
                assert!(page
                    .SetPrintPageArea(Some(Size {
                        width: 120.,
                        height
                    }))
                    .is_err());
            }
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            let doc = page.MainDocument();
            let engine = doc.Layout().borrow();
            engine.WithPaintInput(|result| {
                let root = result.PaintCursor();
                assert_eq!(root.PaintData().IsPaginatedRoot(), area.is_some());
                if let Some(size) = area {
                    assert_eq!(root.Children().count(), 1);
                    let container = root.Children().next().unwrap();
                    assert!(container.PaintData().IsPageContainer());
                    // Keep fractional sheet dimensions. Only the page area
                    // rounds up to avoid clipping at a break.
                    let sheet = container.Cursor().Size();
                    assert_eq!(sheet.width.ToDouble(), size.width);
                    assert_eq!(sheet.height.ToDouble(), size.height);
                }
            }).unwrap();
            if let Some(size) = area {
                let area = engine
                    .Query()
                    .Output()
                    .unwrap()
                    .StitchedPageContentRect(0)
                    .unwrap();
                assert_eq!(area.size.width.ToDouble(), size.width.ceil());
                assert_eq!(area.size.height.ToDouble(), size.height.ceil());
            }
        }
    });
}

#[test]
fn subframes_use_print_media_without_a_page_sequence() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = Page::new(PageConfig::new(&context, 320., 200., layout_engines())).unwrap();
        page.Navigate(concat!(
            "data:text/html,%3C!doctype%20html%3E",
            "%3Cstyle%3E%40page%7Bmargin:5px%2010px%7D%3C/style%3E%3Cbody%20style='margin:0'%3E",
            "%3Ciframe%20style='display:block;border:0;width:80px;height:40px'%20",
            "srcdoc=%22%3C!doctype%20html%3E%3Cbody%20style='margin:0;height:120px'%3E%22%3E%3C/iframe%3E",
        )).unwrap();
        for _ in 0..100 {
            page.RunTask().unwrap();
            if !page.IsLoading() && page.state.MainFrame().FramesInTreeOrder().len() == 2 {
                break;
            }
        }
        let frames = page.state.MainFrame().FramesInTreeOrder();
        assert_eq!(frames.len(), 2);
        let child = frames[1].CurrentDocument().unwrap();
        for area in [
            None,
            Some(Size {
                width: 120.,
                height: 60.,
            }),
            None,
        ] {
            page.SetPrintPageArea(area).unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            let facts = frames[1].MediaFacts(&page.state);
            assert_eq!(facts.printing, area.is_some());
            assert_eq!(facts.print_initial_containing_block, None);
            assert_eq!(
                page.state.MainFrame()
                    .MediaFacts(&page.state)
                    .print_initial_containing_block,
                area.map(|_| Size {
                    width: 100.,
                    height: 50.
                })
            );
            assert_eq!((facts.viewport_width, facts.viewport_height), (80., 40.));
            for (doc, paginated) in [
                (page.MainDocument(), area.is_some()),
                (child.clone(), false),
            ] {
                let engine = doc.Layout().borrow();
                engine.WithPaintInput(|result| {
                    assert_eq!(
                        result.PaintCursor().PaintData().IsPaginatedRoot(),
                        paginated
                    );
                }).unwrap();
            }
        }
    });
}

fn page_names(page: &Page) -> Vec<String> {
    let doc = page.MainDocument();
    let layout = doc.Layout().borrow();
    let output = layout.Query().Output().unwrap();
    assert!(output.NamedPageAtIndex(output.PageCount()).IsNull());
    assert!(output.NamedPageAtIndex(usize::MAX).IsNull());
    (0..output.PageCount())
        .map(|index| output.NamedPageAtIndex(index).Utf8())
        .collect()
}

#[test]
fn named_pages_follow_the_first_in_flow_fragment_and_relayout() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = printed_page(&context, layout::LayoutOptions::default().paged);
        page.ParseDocumentSource(
            r#"<!doctype html><style>body{margin:0}div{height:12px}
            #lead,#second{page:Cover}#third{page:chapter}</style>
            <div id=lead></div><div id=second></div><div id=third></div><div id=last></div>"#,
        )
        .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Layout).unwrap();
        assert!(page_names(&page).is_empty());
        page.SetPrintPageArea(Some(Size {
            width: 120.,
            height: 60.,
        }))
        .unwrap();
        for (name, names) in [
            ("chapter", vec!["Cover", "chapter", ""]),
            ("Cover", vec!["Cover", ""]),
            ("auto", vec!["Cover", ""]),
            ("cover", vec!["Cover", "cover", ""]),
            ("chapter", vec!["Cover", "chapter", ""]),
        ] {
            page.ApplyDOMMutation(DOMMutation {
                mutation_type: DOMMutationType::kSetAttribute,
                target_node_id: id(&page.state, "third"),
                name: "style".into(),
                value: format!("page:{name}").into(),
                ..Default::default()
            })
            .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Layout).unwrap();
            assert_eq!(page_names(&page), names);
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            let third = printed_rects(&page, "third");
            let (sheet, top) = if name == "Cover" { (0, 24) } else { (1, 0) };
            assert_eq!(third[sheet], vec![[0, top, 120, 12]]);
            let last = printed_rects(&page, "last");
            assert_eq!(last.len(), names.len());
            assert_eq!(
                *last.last().unwrap(),
                vec![[0, if name == "auto" { 12 } else { 0 }, 120, 12]]
            );
            foundation::CollectLayoutHeapForTesting();
            assert_eq!(page_names(&page), names);
        }
        page.SetPrintPageArea(None).unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert!(page_names(&page).is_empty());
        let before = held(&page.state);
        page.ApplyDOMMutation(DOMMutation {
            mutation_type: DOMMutationType::kSetAttribute,
            target_node_id: id(&page.state, "third"),
            name: "style".into(),
            value: "page:Cover".into(),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(held(&page.state), before);
        assert!(page_names(&page).is_empty());
    });
}

#[test]
fn a_named_ancestor_supplies_the_page_name_on_all_continuations() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = printed_page(&context, layout::LayoutOptions::default().paged);
        page.ParseDocumentSource(
            r#"<!doctype html><style>body{margin:0}</style>
            <section style="page:chapter"><div style="height:145px"></div></section>
            <div style="page:appendix;height:10px"></div>"#,
        )
        .unwrap();
        page.SetPrintPageArea(Some(Size {
            width: 120.,
            height: 60.,
        }))
        .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(
            page_names(&page),
            ["chapter", "chapter", "chapter", "appendix"]
        );
        page.ParseDocumentSource("<!doctype html><body>").unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(page_names(&page), [""]);
    });
}

fn stitched_pages(page: &Page) -> Vec<[i32; 4]> {
    let doc = page.MainDocument();
    let layout = doc.Layout().borrow();
    let output = layout.Query().Output().unwrap();
    assert!(output.StitchedPageContentRect(output.PageCount()).is_none());
    assert!(output.StitchedPageContentRect(usize::MAX).is_none());
    (0..output.PageCount())
        .map(|index| {
            let rect = output.StitchedPageContentRect(index).unwrap();
            [
                rect.offset.left.ToInt(),
                rect.offset.top.ToInt(),
                rect.size.width.ToInt(),
                rect.size.height.ToInt(),
            ]
        })
        .collect()
}

#[test]
fn positioned_content_keeps_the_previous_page_name_across_empty_areas() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = printed_page(&context, layout::LayoutOptions::default().paged);
        page.ParseDocumentSource(
            r#"<!doctype html><style>body{margin:0}</style>
            <div style="page:report;height:20px"></div>
            <div id=abs style="page:other;position:absolute;top:130px;width:8px;height:10px"></div>"#,
        )
        .unwrap();
        page.SetPrintPageArea(Some(Size {
            width: 120.,
            height: 60.,
        }))
        .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(page_names(&page), ["report", "report", "report"]);
        assert_eq!(
            printed_rects(&page, "abs"),
            [vec![], vec![], vec![[0, 10, 8, 10]]]
        );
        assert_eq!(
            stitched_pages(&page),
            [[0, 0, 120, 60], [0, 60, 120, 60], [0, 120, 120, 60]]
        );
    });
}

#[test]
fn vertical_pages_advance_in_the_block_direction_in_stitched_space() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = printed_page(&context, layout::LayoutOptions::default().paged);
        page.SetPrintPageArea(Some(Size {
            width: 60.,
            height: 120.,
        }))
        .unwrap();
        for (mode, step) in [("vertical-rl", -60), ("vertical-lr", 60)] {
            page.ParseDocumentSource(&format!(
                "<!doctype html><style>html{{writing-mode:{mode}}}body{{margin:0}}</style><div style='page:chapter;width:145px'></div>"
            )).unwrap();
            page.UpdateLayout(LayoutUpdateKind::Layout).unwrap();
            assert_eq!(page_names(&page), ["chapter"; 3]);
            assert_eq!(
                stitched_pages(&page),
                [[0, 0, 60, 120], [step, 0, 60, 120], [2 * step, 0, 60, 120]]
            );
        }
        page.SetPrintPageArea(None).unwrap();
        page.UpdateLayout(LayoutUpdateKind::Layout).unwrap();
        assert!(stitched_pages(&page).is_empty());
    });
}

// Chromium 156, 120 by 60 CSS px, zero printer margins. Each rectangle
// is local to the sheet. The content length stays constant across breaks.
#[test]
fn page_margins_use_the_sheet_axes_and_the_current_page_selector() {
    crate::test_thread::run(|| {
        for (css, size, expected) in [
            (
                "@page{size:120px 60px;--inset:5px;margin:var(--inset) 10px}",
                "height:56px",
                vec![[0, 0, 120, 56]],
            ),
            (
                "@media print{@page{margin:4px!important}}@page :first{margin:9px}",
                "height:54px",
                vec![[4, 4, 112, 52], [4, 4, 112, 2]],
            ),
            (
                "@page Other{margin:10px}",
                "page:report;height:61px",
                vec![[0, 0, 120, 60], [0, 0, 120, 1]],
            ),
            (
                "@page{margin:5px 10px}",
                "height:130px",
                vec![[10, 5, 100, 50], [10, 5, 100, 50], [10, 5, 100, 30]],
            ),
            (
                "@page :first{margin:10px 15px}@page :left{margin:0 20px}@page :right{margin:5px 3px}",
                "height:125px",
                vec![[15, 10, 90, 40], [20, 0, 80, 60], [3, 5, 114, 25]],
            ),
            (
                "html{direction:rtl}@page :left{margin:10px 20px}@page :right{margin:5px 3px}",
                "height:80px",
                vec![[20, 10, 80, 40], [3, 5, 114, 40]],
            ),
            (
                "@page{margin:10%}",
                "height:51px",
                vec![[12, 6, 96, 48], [12, 6, 96, 3]],
            ),
            (
                "@page{margin:60px}",
                "height:61px",
                vec![[0, 0, 120, 60], [0, 0, 120, 1]],
            ),
            (
                "html{writing-mode:vertical-rl}@page{margin:5px 10px}",
                "width:130px",
                vec![[10, 5, 100, 50], [80, 5, 30, 50]],
            ),
        ] {
            let body = format!("<style>{css}</style><div id=flow style='{size}'></div>");
            assert_eq!(
                print_flow(&body, 120., 60.),
                expected.into_iter().map(|r| vec![r]).collect::<Vec<_>>(),
                "{css}"
            );
        }
    });
}

#[test]
fn named_page_style_restarts_the_current_area_from_the_incoming_token() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = printed_page(&context, layout::LayoutOptions::default().paged);
        page.ParseDocumentSource(
            r#"<!doctype html><style>body{margin:0}
          @page Cover{margin:10px 20px}
          @page chapter:left{margin:0 9px}
          @page chapter{margin:5px 3px}
          @page cover{margin:18px}
          </style><div id=title style="page:Cover;height:55px"></div>
          <div id=text style="page:chapter;height:55px"></div>"#,
        )
        .unwrap();
        page.SetPrintPageArea(Some(Size {
            width: 120.,
            height: 60.,
        }))
        .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        foundation::CollectLayoutHeapForTesting();
        assert_eq!(page_names(&page), ["Cover", "Cover", "chapter", "chapter"]);
        assert_eq!(
            printed_rects(&page, "title"),
            [
                vec![[20, 10, 80, 40]],
                vec![[20, 10, 80, 15]],
                vec![],
                vec![]
            ]
        );
        assert_eq!(
            printed_rects(&page, "text"),
            [vec![], vec![], vec![[3, 5, 114, 50]], vec![[9, 0, 102, 5]]]
        );
        assert_eq!(
            stitched_pages(&page),
            [
                [0, 0, 80, 40],
                [0, 40, 80, 40],
                [0, 80, 114, 50],
                [0, 130, 102, 60]
            ]
        );
    });
}

#[test]
fn page_cascade_uses_the_document_layers_media_and_inherited_variables() {
    crate::test_thread::run(|| {
        let body = r#"<style>html{--pad:8px}@layer low,high;
            @layer high{@page{margin-left:var(--pad)}}
            @layer low{@page{margin:4px}}
            @media screen{@page{margin:30px}}</style>
            <div id=flow style="height:58px"></div>"#;
        assert_eq!(
            print_flow(body, 120., 60.),
            [vec![[8, 4, 108, 52]], vec![[8, 4, 108, 6]]]
        );
    });
}

#[test]
fn positioned_continuations_use_the_printable_area() {
    crate::test_thread::run(|| {
        let body = r#"<style>@page{margin:5px 10px}</style>
            <div id=flow style="position:absolute;top:110px;left:0;width:8px;height:10px"></div>"#;
        assert_eq!(
            print_flow(body, 120., 60.),
            [vec![], vec![], vec![[10, 15, 8, 10]]]
        );
    });
}

#[test]
fn page_only_sheet_edits_rebuild_existing_pages_and_remove_margins() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = printed_page(&context, layout::LayoutOptions::default().paged);
        page.ParseDocumentSource("<!doctype html><style>body{margin:0}</style><style id=sheet>@page{margin:10px}</style><div id=flow style='height:55px'></div>").unwrap();
        page.SetPrintPageArea(Some(Size {
            width: 120.,
            height: 60.,
        }))
        .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(
            printed_rects(&page, "flow"),
            [vec![[10, 10, 100, 40]], vec![[10, 10, 100, 15]]]
        );
        for (css, expected) in [
            ("@page{margin:2px 5px}", vec![vec![[5, 2, 110, 55]]]),
            ("", vec![vec![[0, 0, 120, 55]]]),
            (
                "@page{margin:4px}",
                vec![vec![[4, 4, 112, 52]], vec![[4, 4, 112, 3]]],
            ),
        ] {
            page.ApplyDOMMutation(DOMMutation {
                mutation_type: DOMMutationType::kSetTextContent,
                target_node_id: id(&page.state, "sheet"),
                value: css.into(),
                ..Default::default()
            })
            .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!(printed_rects(&page, "flow"), expected, "{css}");
        }
        page.ParseDocumentSource(FLOW).unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(stitched_pages(&page)[0], [0, 0, 120, 60]);
    });
}

#[test]
fn the_selected_page_resolver_handles_named_retries_and_releases_its_inputs() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let resolver = Rc::new(super::super::engine_lifecycle::FixtureResolver::default());
        let mut rendering = navigation_engines();
        let style = crate::style_instances(
            &rendering.initial.document.borrow(),
            crate::StyleComponents {
                resolver: resolver.clone(),
                ..Default::default()
            },
        );
        rendering.initial.SetTestStyle(style);
        rendering.initial.SetTestLayout(crate::layout_instances(crate::CreateLayoutRegistry(), Default::default()));
        let mut page = Page::new(PageConfig::new(&context, 320., 200., rendering)).unwrap();
        let html = "<!doctype html><style>body{margin:0}@page Inset{margin:4px}</style><div id=flow style='page:Inset;height:18px'></div>";
        page.ParseDocumentSource(html).unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert!(resolver.pages.borrow().is_empty());
        page.SetPrintPageArea(Some(Size {
            width: 120.,
            height: 60.,
        }))
        .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(printed_rects(&page, "flow"), [vec![[13, 4, 103, 18]]]);
        let calls = resolver.pages.borrow().clone();
        assert!(
            calls.ends_with(&[(0, "".into()), (0, "Inset".into())]),
            "{calls:?}"
        );
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(*resolver.pages.borrow(), calls);
        page.ParseDocumentSource(
            r#"<!doctype html><style>body{margin:0}
            @page Inset{margin:12px; font:8px/10px sans-serif;
                @top-center{content:'I'; width:20px}}
            </style><div id=flow style="page:Inset;height:8px"></div>"#,
        )
        .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(margin_rects(&page), [vec![[45, 0, 31, 12]]]);
        assert_eq!(margin_texts(&page), ["I"]);
        let calls = resolver.pages.borrow().clone();
        assert!(
            calls.ends_with(&[(0, "".into()), (0, "Inset".into()), (0, "Inset".into())]),
            "{calls:?}"
        );
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(*resolver.pages.borrow(), calls);
        page.ParseDocumentSource(FLOW).unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(stitched_pages(&page)[0], [0, 0, 120, 60]);
        assert_eq!(*resolver.pages.borrow(), calls);
        page.ParseDocumentSource(html).unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(printed_rects(&page, "flow"), [vec![[13, 4, 103, 18]]]);
        assert!(resolver.pages.borrow().len() > calls.len());
        drop(page);
        assert_eq!(Rc::strong_count(&resolver), 1);
    });
}

// Chromium 156, 120 by 60 CSS px. Document viewport lengths use the
// first page area. Media queries and @page lengths use the sheet.
#[test]
fn print_viewport_units_follow_the_first_page_area_across_breaks() {
    crate::test_thread::run(|| {
        for (css, style, expected) in [
            (
                "@page{margin:5px 10px}",
                "width:50vw;height:50vh",
                vec![[10, 5, 50, 25]],
            ),
            (
                "@page Cover{margin:10px 20px}",
                "page:Cover;width:50vw;height:50vh",
                vec![[20, 10, 40, 20]],
            ),
            (
                "@page :first{margin:10px 20px}@page :left{margin:2px 10px}",
                "width:50vw;height:150vh",
                vec![[20, 10, 40, 40], [10, 2, 40, 20]],
            ),
            (
                "html{writing-mode:vertical-rl}@page{margin:5px 10px}",
                "width:50vw;height:50vh",
                vec![[60, 5, 50, 25]],
            ),
            (
                "@page{margin:5px 10px}html,body,div{height:100%}",
                "",
                vec![[10, 5, 100, 50]],
            ),
        ] {
            let body = format!("<style>{css}</style><div id=flow style='{style}'></div>");
            assert_eq!(
                print_flow(&body, 120., 60.),
                expected.into_iter().map(|r| vec![r]).collect::<Vec<_>>(),
                "{css}"
            );
        }
    });
}

#[test]
fn print_media_and_viewport_relative_margins_keep_the_sheet_size() {
    crate::test_thread::run(|| {
        let body = r#"<style>@page{margin:10vh 10vw}</style>
            <div id=flow style="width:50vw;height:50vh"></div>"#;
        assert_eq!(print_flow(body, 120., 60.), [vec![[12, 6, 48, 24]]]);
        for (rule, name, threshold, expected) in [
            ("@page{margin:5px 10px}", "auto", 100, [10, 5, 100, 6]),
            (
                "@page Cover{margin:10px 20px}",
                "Cover",
                80,
                [20, 10, 80, 6],
            ),
        ] {
            let body = format!(
                "<style>{rule}div{{height:6px}}@media print and (max-width:{threshold}px){{div{{height:12px}}}}</style><div id=flow style='page:{name}'></div>"
            );
            assert_eq!(print_flow(&body, 120., 60.), [vec![expected]], "{rule}");
        }
    });
}

#[test]
fn print_unit_families_share_the_first_page_content_size() {
    crate::test_thread::run(|| {
        for (width, height) in [
            ("svw", "svh"),
            ("lvw", "lvh"),
            ("dvw", "dvh"),
            ("vmax", "vmin"),
            ("svmax", "svmin"),
            ("lvmax", "lvmin"),
            ("dvmax", "dvmin"),
        ] {
            let body = format!(
                "<style>@page{{margin:5px 10px}}</style><div id=flow style='width:50{width};height:50{height}'></div>"
            );
            assert_eq!(
                print_flow(&body, 120., 60.),
                [vec![[10, 5, 50, 25]]],
                "{width}"
            );
        }
        for prefix in ["", "s", "l", "d"] {
            let body = format!(
                "<style>html{{writing-mode:vertical-rl}}@page{{margin:5px 10px}}</style>\
                <div id=flow style='width:50{prefix}vb;height:50{prefix}vi'></div>"
            );
            assert_eq!(
                print_flow(&body, 120., 60.),
                [vec![[60, 5, 50, 25]]],
                "{prefix}"
            );
        }
    });
}

#[test]
fn print_viewport_reacts_to_page_edits_and_resets_on_navigation_and_screen() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = printed_page(&context, layout::LayoutOptions::default().paged);
        let body = r#"<!doctype html><style>body{margin:0}div{width:50vw;height:50vh}</style>
            <style id=rules>@page{margin:5px 10px}@page Cover{margin:10px 20px}</style><div id=flow></div>"#;
        page.ParseDocumentSource(body).unwrap();
        page.SetPrintPageArea(Some(Size {
            width: 120.,
            height: 60.,
        }))
        .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Layout).unwrap();
        assert_eq!(stitched_pages(&page), [[0, 0, 100, 50]]);
        let rect = &geometry(&page.state, id(&page.state, "flow"))[0];
        assert_eq!((rect.width, rect.height), (50., 25.));
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(printed_rects(&page, "flow"), [vec![[10, 5, 50, 25]]]);
        for (name, rect) in [
            ("Cover", [20, 10, 40, 20]),
            ("auto", [10, 5, 50, 25]),
            ("Cover", [20, 10, 40, 20]),
        ] {
            page.ApplyDOMMutation(DOMMutation {
                mutation_type: DOMMutationType::kSetAttribute,
                target_node_id: id(&page.state, "flow"),
                name: "style".into(),
                value: format!("page:{name}").into(),
                ..Default::default()
            })
            .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!(printed_rects(&page, "flow"), [vec![rect]]);
        }
        page.SetPrintPageArea(Some(Size {
            width: 160.,
            height: 100.,
        }))
        .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(printed_rects(&page, "flow"), [vec![[20, 10, 60, 40]]]);
        for (css, rect) in [
            ("@page Cover{margin:12px 15px}", [15, 12, 65, 38]),
            ("", [0, 0, 80, 50]),
            ("@page{margin:10px}", [10, 10, 70, 40]),
        ] {
            page.ApplyDOMMutation(DOMMutation {
                mutation_type: DOMMutationType::kSetTextContent,
                target_node_id: id(&page.state, "rules"),
                value: css.into(),
                ..Default::default()
            })
            .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!(printed_rects(&page, "flow"), [vec![rect]], "{css}");
        }
        page.ParseDocumentSource(
            r#"<!doctype html><style>body{margin:0}</style>
            <div id=flow style="width:50vw;height:50vh"></div>"#,
        )
        .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(printed_rects(&page, "flow"), [vec![[0, 0, 80, 50]]]);
        page.ParseDocumentSource(body).unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(printed_rects(&page, "flow"), [vec![[10, 5, 70, 45]]]);
        page.SetPrintPageArea(None).unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        let rect = &geometry(&page.state, id(&page.state, "flow"))[0];
        assert_eq!((rect.width, rect.height), (160., 100.));
    });
}

#[test]
fn print_viewport_uses_the_area_returned_by_the_selected_child() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let calls = Arc::new(AtomicUsize::new(0));
        let root = Arc::new(PagedLayoutEngine::new(
            Box::new(PageContainerEngine),
            Box::new(NarrowArea(calls.clone())),
        ));
        let mut page = printed_page(&context, Some(root));
        page.ParseDocumentSource(
            r#"<!doctype html><style>body{margin:0}@page{margin:5px 10px}</style>
            <div id=flow style="width:100vw;height:50vh"></div>
            <div id=cover style="position:fixed;inset:0"></div>
            <div id=badge style="position:absolute;right:4px;bottom:3px;width:8px;height:5px"></div>"#,
        )
        .unwrap();
        page.SetPrintPageArea(Some(Size {
            width: 120.,
            height: 60.,
        }))
        .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(stitched_pages(&page), [[0, 0, 93, 50]]);
        assert_eq!(printed_rects(&page, "flow"), [vec![[10, 5, 93, 25]]]);
        // The injected area shrinks the 100px content width to 93px.
        // Both viewport-relative units and positioned boxes must use it.
        assert_eq!(printed_rects(&page, "cover"), [vec![[10, 5, 93, 50]]]);
        assert_eq!(printed_rects(&page, "badge"), [vec![[91, 47, 8, 5]]]);
        let count = calls.load(Relaxed);
        assert!(count >= 2);
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(calls.load(Relaxed), count);
    });
}

fn root_client_size(page: &Page) -> (f64, f64) {
    use layout::result::LayoutMetric;
    let _lease = page.LeaseLayoutDocument().unwrap();
    let engine = page.TryGetLayoutEngine().unwrap();
    let output = engine.Query().Output().unwrap();
    let root = output.Node(id(&page.state, "root")).unwrap();
    (
        root.Metric(LayoutMetric::ClientWidth).unwrap(),
        root.Metric(LayoutMetric::ClientHeight).unwrap(),
    )
}

#[test]
fn root_client_dimensions_follow_the_first_area_including_named_retries() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = printed_page(&context, layout::LayoutOptions::default().paged);
        page.ParseDocumentSource(
            r#"<!doctype html><html id=root><style>
            body{margin:0}@page Cover{margin:10px 20px}@page {margin:5px 10px}
            </style><div id=flow style="page:Cover;height:90px"></div>
            <div style="page:chapter;height:55px"></div></html>"#,
        )
        .unwrap();
        let sheet = Some(Size {
            width: 120.,
            height: 60.,
        });
        for (area, expected) in [
            (sheet, (80., 40.)),
            (None, (320., 200.)),
            (sheet, (80., 40.)),
        ] {
            page.SetPrintPageArea(area).unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!(root_client_size(&page), expected);
        }
    });
}

#[test]
fn logical_viewport_axes_follow_writing_mode_before_and_after_printing() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = printed_page(&context, layout::LayoutOptions::default().paged);
        page.ParseDocumentSource(
            r#"<!doctype html><style>
            body{margin:0}@page{margin:5px 10px}
            #flow{width:50vi;height:25vb}
            #vertical{writing-mode:vertical-rl;width:50vi;height:25vb}
            </style><div id=flow></div><div id=vertical></div>"#,
        )
        .unwrap();
        for area in [
            None,
            Some(Size {
                width: 120.,
                height: 60.,
            }),
            None,
        ] {
            page.SetPrintPageArea(area).unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            let (width, height) = if area.is_some() {
                (100., 50.)
            } else {
                (320., 200.)
            };
            for (name, expected) in [
                ("flow", (width / 2., height / 4.)),
                ("vertical", (height / 2., width / 4.)),
            ] {
                let rect = &geometry(&page.state, id(&page.state, name))[0];
                assert_eq!((rect.width, rect.height), expected, "{name} on {area:?}");
            }
        }
    });
}

#[test]
fn page_size_uses_physical_paper_axes_before_fragmentation() {
    crate::test_thread::run(|| {
        for (css, style, expected) in [
            (
                "@page{size:96px 48px;margin:4px 8px}",
                "height:50px",
                vec![[8, 4, 80, 40], [8, 4, 80, 10]],
            ),
            (
                "@page{size:72px}",
                "height:75px",
                vec![[0, 0, 72, 72], [0, 0, 72, 3]],
            ),
            (
                "@page{size:portrait}",
                "height:122px",
                vec![[0, 0, 60, 120], [0, 0, 60, 2]],
            ),
            (
                "html{writing-mode:vertical-rl}@page{size:portrait}",
                "width:65px",
                vec![[0, 0, 60, 120], [55, 0, 5, 120]],
            ),
            (
                "@page{size:landscape}",
                "height:62px",
                vec![[0, 0, 120, 60], [0, 0, 120, 2]],
            ),
            (
                "@page{size:letter landscape}",
                "height:8px",
                vec![[0, 0, 1056, 8]],
            ),
            ("@page{size:A4}", "height:8px", vec![[0, 0, 794, 8]]),
            (
                "@page :first{size:96px 40px}@page :left{size:108px 48px}",
                "height:90px",
                vec![[0, 0, 96, 40], [0, 0, 108, 48], [0, 0, 120, 2]],
            ),
            (
                "@page Cover{size:96px 48px;margin:4px 8px}",
                "page:Cover;width:50vw;height:50vh",
                vec![[8, 4, 40, 20]],
            ),
        ] {
            let body = format!("<style>{css}</style><div id=flow style='{style}'></div>");
            assert_eq!(
                print_flow(&body, 120., 60.),
                expected.into_iter().map(|r| vec![r]).collect::<Vec<_>>(),
                "{css}"
            );
        }
    });
}

#[test]
fn page_box_sizing_accounts_for_auto_margins_and_constraints() {
    crate::test_thread::run(|| {
        for (css, height, expected) in [
            (
                "size:96px 48px;margin:4px 8px;width:60px;height:20px",
                24,
                vec![[8, 4, 60, 20], [8, 4, 60, 4]],
            ),
            (
                "margin:auto;width:80px;height:40px",
                44,
                vec![[20, 10, 80, 40], [20, 10, 80, 4]],
            ),
            (
                "max-width:80px;min-height:64px;margin:4px",
                66,
                vec![[4, 4, 80, 64], [4, 4, 80, 2]],
            ),
            (
                "size:20px;padding:9.75px",
                62,
                vec![[0, 0, 120, 60], [0, 0, 120, 2]],
            ),
            (
                "margin:2px 4px;border:2px solid blue;padding:3px 6px",
                52,
                vec![[12, 7, 96, 46], [12, 7, 96, 6]],
            ),
            ("padding:10%", 52, vec![[12, 6, 96, 48], [12, 6, 96, 4]]),
            ("margin:2.25px 3.25px", 56, vec![[3, 2, 114, 56]]),
        ] {
            let body = format!(
                "<style>@page{{{css}}}</style><div id=flow style='height:{height}px'></div>"
            );
            assert_eq!(
                print_flow(&body, 120., 60.),
                expected.into_iter().map(|r| vec![r]).collect::<Vec<_>>(),
                "{css}"
            );
        }
    });
}

#[test]
fn page_decorations_belong_to_the_border_box_outside_stitched_space() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = printed_page(&context, layout::LayoutOptions::default().paged);
        for (root, style, expected) in [
            (
                "direction:rtl",
                "height:38px",
                [[16, 8, 64, 32], [16, 8, 64, 6]],
            ),
            (
                "writing-mode:vertical-rl",
                "width:72px",
                [[16, 8, 64, 32], [72, 8, 8, 32]],
            ),
        ] {
            page.ParseDocumentSource(&format!("<!doctype html><style>body{{margin:0}}html{{{root}}}@page{{size:96px 48px;margin:4px 8px;padding:2px 6px;border:2px solid blue}}</style><div id=flow style='{style}'></div>")).unwrap();
            page.SetPrintPageArea(Some(Size {
                width: 120.,
                height: 60.,
            }))
            .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            foundation::CollectLayoutHeapForTesting();
            assert_eq!(stitched_pages(&page)[0], [0, 0, 64, 32]);
            assert_eq!(
                printed_rects(&page, "flow"),
                expected.map(|r| vec![r]),
                "{root}"
            );
            let doc = page.MainDocument();
            let layout = doc.Layout().borrow();
            layout.WithPaintInput(|result| {
                for container in result.PaintCursor().Children() {
                    let border = container.Children().next().unwrap();
                    let area = border.Children().next().unwrap().Cursor();
                    let sheet = container.Cursor().Size();
                    let frame = border.Cursor().Size();
                    assert_eq!((sheet.width.ToInt(), sheet.height.ToInt()), (96, 48));
                    assert_eq!((frame.width.ToInt(), frame.height.ToInt()), (80, 40));
                    assert_eq!(container.PaintData().Borders().left, 0.);
                    assert_eq!(border.PaintData().Borders().left, 2.);
                    assert_eq!(border.PaintData().Padding().left, 6.);
                    assert_eq!(border.PaintData().Padding().top, 2.);
                    assert_eq!(container.Cursor().Offset(), Default::default());
                    assert_eq!(area.Offset(), Default::default());
                }
            }).unwrap();
        }
    });
}

#[test]
fn positioned_pages_inherit_the_sheet_size_and_content_origin() {
    crate::test_thread::run(|| {
        let body = r#"<style>@page{size:96px 48px;margin:4px 8px}</style>
            <div id=flow style="position:absolute;top:85px;height:8px;width:20px"></div>"#;
        assert_eq!(
            print_flow(body, 120., 60.),
            [vec![], vec![], vec![[8, 9, 20, 8]]]
        );
    });
}

#[test]
fn changing_page_size_rebuilds_stitched_rects_and_restores_the_default_sheet() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = printed_page(&context, layout::LayoutOptions::default().paged);
        page.ParseDocumentSource(
            r#"<!doctype html><style>body{margin:0}</style>
            <style id=sheet>@page :first{size:96px 40px}@page :left{size:108px 48px}</style>
            <div id=flow style="height:90px"></div>"#,
        )
        .unwrap();
        page.SetPrintPageArea(Some(Size {
            width: 120.,
            height: 60.,
        }))
        .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(
            stitched_pages(&page),
            [[0, 0, 96, 40], [0, 40, 108, 48], [0, 88, 120, 60]]
        );
        for (css, sheet_size, expected) in [
            ("@page{size:portrait}", (60, 120), vec![[0, 0, 60, 120]]),
            (
                "@page{size:96px 48px;margin:4px 8px;width:60px;height:20px}",
                (76, 28),
                (0..5).map(|i| [0, i * 20, 60, 20]).collect(),
            ),
            (
                "@page{margin:2px 4px;border:2px solid blue;padding:3px 6px}",
                (120, 60),
                vec![[0, 0, 96, 46], [0, 46, 96, 46]],
            ),
            ("", (120, 60), vec![[0, 0, 120, 60], [0, 60, 120, 60]]),
        ] {
            page.ApplyDOMMutation(DOMMutation {
                mutation_type: DOMMutationType::kSetTextContent,
                target_node_id: id(&page.state, "sheet"),
                value: css.into(),
                ..Default::default()
            })
            .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            foundation::CollectLayoutHeapForTesting();
            assert_eq!(stitched_pages(&page), expected, "{css}");
            let doc = page.MainDocument();
            let layout = doc.Layout().borrow();
            layout.WithPaintInput(|result| {
                for container in result.FragmentCursor().Children() {
                    // Over-constrained page boxes adjust the sheet.
                    assert_eq!(
                        (
                            container.Size().width.ToInt(),
                            container.Size().height.ToInt()
                        ),
                        sheet_size
                    );
                }
            }).unwrap();
        }
    });
}

#[test]
fn css_and_default_paper_stay_in_css_pixels_across_screen_scale_changes() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = printed_page(&context, layout::LayoutOptions::default().paged);
        page.ParseDocumentSource(
            r#"<!doctype html><html id=root><style>body{margin:0}
            @page :first{size:96px 48px;margin:4px 8px}
            </style><div id=flow style="height:125vh"></div></html>"#,
        )
        .unwrap();
        page.SetPrintPageArea(Some(Size {
            width: 120.,
            height: 60.,
        }))
        .unwrap();
        for scale in [2., 1., 2.] {
            page.ResizeViewport(320., 200., scale).unwrap();
            assert!(page
                .SetPrintPageArea(Some(Size {
                    width: 120.,
                    height: 0.75
                }))
                .is_err());
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!(root_client_size(&page), (80., 40.), "scale {scale}");
            assert_eq!(
                stitched_pages(&page),
                [[0, 0, 80, 40], [0, 40, 120, 60]],
                "scale {scale}"
            );
            assert_eq!(
                printed_rects(&page, "flow"),
                [vec![[8, 4, 80, 40]], vec![[0, 0, 120, 10]]],
                "scale {scale}"
            );
        }
        page.SetPrintPageArea(None).unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert!(stitched_pages(&page).is_empty());
        assert_eq!(root_client_size(&page), (320., 200.));
        // ClientRects here are the unadjusted layout rectangles at 2x.
        assert_eq!(
            geometry(&page.state, id(&page.state, "flow"))[0].width,
            640.
        );
    });
}

pub(super) fn margin_rects(page: &Page) -> Vec<Vec<[i32; 4]>> {
    let doc = page.MainDocument();
    let layout = doc.Layout().borrow();
    layout.WithPaintInput(|result| {
        let pages = result
            .FragmentCursor()
            .Children()
            .map(|container| {
                container
                    .Children()
                    .skip(1)
                    .map(|margin| {
                        let owner = unsafe { &*margin.GetLayoutObject() };
                        assert!(owner.StyleRef().IsPageMarginBox());
                        let offset = margin.Offset();
                        let size = margin.Size();
                        // Compare snapped edges to the printed rectangles. Fixed-point
                        // distribution can leave a fractional unit at a shared edge.
                        let x = offset.left.Round();
                        let y = offset.top.Round();
                        [
                            x,
                            y,
                            (offset.left + size.width).Round() - x,
                            (offset.top + size.height).Round() - y,
                        ]
                    })
                    .collect()
            })
            .collect();
        pages
    }).unwrap()
}

#[test]
fn generated_page_corners_follow_physical_edges_and_selector_order() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = printed_page(&context, layout::LayoutOptions::default().paged);
        page.ParseDocumentSource(
            r#"<!doctype html><style>body{margin:0}
          @page{margin:12px 20px 16px 24px; font:8px/10px sans-serif;
            @top-left-corner{content:"A"}
            @top-right-corner{content:"B"}
            @bottom-right-corner{content:"C"}
            @bottom-left-corner{content:"D"}}
          @page :first{@top-right-corner{content:none}}
          </style><div id=flow style="height:66px"></div>"#,
        )
        .unwrap();
        page.SetPrintPageArea(Some(Size {
            width: 160.,
            height: 88.,
        }))
        .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        foundation::CollectLayoutHeapForTesting();
        assert_eq!(stitched_pages(&page), [[0, 0, 116, 60], [0, 60, 116, 60]]);
        assert_eq!(
            margin_rects(&page),
            [
                vec![[0, 0, 24, 12], [140, 72, 20, 16], [0, 72, 24, 16]],
                vec![
                    [0, 0, 24, 12],
                    [140, 0, 20, 12],
                    [140, 72, 20, 16],
                    [0, 72, 24, 16]
                ],
            ]
        );
    });
}

pub(super) fn margin_texts(page: &Page) -> Vec<String> {
    use layout::result::FragmentCursor;
    let doc = page.MainDocument();
    let layout = doc.Layout().borrow();
    layout.WithPaintInput(|result| {
        let pages = result
            .FragmentCursor()
            .Children()
            .map(|container| {
                let mut text = String::new();
                for margin in container.Children().skip(1) {
                    let mut walk = vec![margin];
                    while let Some(cursor) = walk.pop() {
                        if let FragmentCursor::Inline { item, items, .. } = cursor {
                            if item.IsText() {
                                assert!(unsafe { &*item.GetLayoutObject() }.SourceId().is_none());
                                text.push_str(&item.Text(items).ToString().Utf8());
                            }
                        }
                        let next = walk.len();
                        walk.extend(cursor.Children());
                        walk[next..].reverse();
                    }
                }
                text
            })
            .collect();
        pages
    }).unwrap()
}

fn page_with_margins(context: &crate::BrowserContext, css: &str, flow: &str) -> Page {
    let mut page = printed_page(context, layout::LayoutOptions::default().paged);
    page.ParseDocumentSource(&format!(
        r#"<!doctype html><style>body{{margin:0}}</style>
           <style id=sheet>{css}</style><div id=flow style="{flow}"></div>"#
    ))
    .unwrap();
    page.SetPrintPageArea(Some(Size {
        width: 160.,
        height: 88.,
    }))
    .unwrap();
    page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
    page
}

fn printer_params() -> layout::values::PrintParams {
    let mut params = layout::values::PrintParams::new(Size {
        width: 160.,
        height: 88.,
    });
    // Left 3, top 2, right 8, bottom 6. All edges use the largest inset.
    params.printable_area = gfx::RectF::new(gfx::PointF::new(3., 2.), gfx::SizeF::new(149., 80.));
    params
}

#[test]
fn printable_insets_repaginate_the_same_sheet_and_restore_the_print_viewport() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let params = printer_params();
        let mut page = page_with_margins(
            &context,
            "@page Cover{margin:2px 12px 4px 9px;page-margin-safety:clamp}",
            "page:Cover;width:100vw;height:76px",
        );
        let full = [vec![[9, 2, 139, 76]]];
        let inset = [vec![[9, 8, 139, 72]], vec![[9, 8, 139, 4]]];
        assert_eq!(printed_rects(&page, "flow"), full);
        for count in [1, 2, 1] {
            page.SetPrintParams(Some(layout::values::PrintParams {
                pages_per_sheet: count,
                ..params
            }))
            .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            if count == 1 {
                assert_eq!(printed_rects(&page, "flow"), inset);
                assert_eq!(stitched_pages(&page), [[0, 0, 139, 72], [0, 72, 139, 72]]);
            } else {
                assert_eq!(printed_rects(&page, "flow"), full);
            }
        }
        for invalid in [
            layout::values::PrintParams {
                pages_per_sheet: 0,
                ..params
            },
            layout::values::PrintParams {
                printable_area: gfx::RectF::default(),
                ..params
            },
            layout::values::PrintParams {
                printable_area: gfx::RectF::new(
                    gfx::PointF::new(12., 0.),
                    gfx::SizeF::new(150., 88.),
                ),
                ..params
            },
        ] {
            assert_eq!(
                page.SetPrintParams(Some(invalid)).unwrap_err().kind(),
                std::io::ErrorKind::InvalidInput
            );
        }
        assert_eq!(printed_rects(&page, "flow"), inset);
        page.ParseDocumentSource("<!doctype html><style>body{margin:0}@page{margin:2px;page-margin-safety:add}</style><div id=flow style='width:50vw;height:50vh'></div>").unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(printed_rects(&page, "flow"), [vec![[10, 10, 70, 34]]]);
        page.SetPrintPageArea(Some(params.default_page_size))
            .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(printed_rects(&page, "flow"), [vec![[2, 2, 78, 42]]]);
    });
}

#[test]
fn printable_insets_move_only_auto_margins_facing_the_paper_edges() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = page_with_margins(
            &context,
            "@page{margin:20px;font:6px/8px sans-serif;
              @top-left-corner{content:counter(pages);width:10px;height:10px;margin:auto;page-margin-safety:clamp}
              @top-right-corner{content:'T';width:10px;height:10px;margin:auto}
              @bottom-right-corner{content:'B';width:14px;height:10px;margin:auto;page-margin-safety:add}}",
            "height:4px",
        );
        assert_eq!(
            margin_rects(&page),
            [vec![[5, 5, 10, 10], [145, 5, 10, 10], [143, 73, 14, 10]]]
        );
        page.SetPrintParams(Some(printer_params())).unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        foundation::CollectLayoutHeapForTesting();
        // The right margin can borrow at most 3px, so the box stops at x=140.
        assert_eq!(
            margin_rects(&page),
            [vec![[8, 8, 10, 10], [145, 5, 10, 10], [140, 70, 14, 10]]]
        );
        assert_eq!(stitched_pages(&page), [[0, 0, 120, 48]]);
    });
}

fn print_descriptions(page: &Page) -> Vec<layout::result::PrintPageDescription> {
    let doc = page.MainDocument();
    let layout = doc.Layout().borrow();
    let output = layout.Query().Output().unwrap();
    assert_eq!(output.GetPageDescription(output.PageCount()), None);
    assert_eq!(output.GetPageDescription(usize::MAX), None);
    assert_eq!(output.GetPageContent(output.PageCount()), None);
    assert_eq!(output.GetPageContent(usize::MAX), None);
    (0..output.PageCount())
        .map(|i| {
            let description = output.GetPageDescription(i).unwrap();
            let content = output.GetPageContent(i).unwrap();
            assert_eq!(content.scale, description.target_scale);
            assert_eq!(Some(content.stitched), output.StitchedPageContentRect(i));
            description
        })
        .collect()
}

#[test]
fn fitting_paper_preserves_named_page_breaks_and_centers_smaller_continuations() {
    use layout::values::{PrintParams, PrintScalingOption};
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = page_with_margins(
            &context,
            "@page Cover{size:320px 176px;margin:12px 20px 16px 24px}
             @page Cover:left{size:88px 136px;margin:4px 6px}",
            "page:Cover;height:240px",
        );
        let original = print_descriptions(&page);
        let areas = [[0, 0, 276, 148], [0, 148, 76, 128]];
        assert_eq!(stitched_pages(&page), areas);
        let mut print = PrintParams::new(Size {
            width: 160.,
            height: 88.,
        });
        print.print_scaling_option = PrintScalingOption::kCenterShrinkToFitPaper;
        page.SetPrintParams(Some(print)).unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        foundation::CollectLayoutHeapForTesting();
        assert_eq!(stitched_pages(&page), areas);
        let fitted = print_descriptions(&page);
        assert_eq!(fitted.len(), 2);
        for (sheet, (width, height, scale, edges)) in fitted.iter().zip([
            (160, 88, 0.5, [6, 10, 8, 12]),
            (88, 160, 1., [16, 6, 16, 6]),
        ]) {
            assert_eq!(
                (sheet.size.width.ToInt(), sheet.size.height.ToInt()),
                (width, height)
            );
            assert_eq!(sheet.target_scale, scale);
            let m = sheet.margins;
            assert_eq!([m.top, m.right, m.bottom, m.left].map(|v| v.ToInt()), edges);
        }
        // The offsets are on paper, while fragment sizes remain in CSS layout coordinates.
        assert_eq!(
            printed_rects(&page, "flow"),
            [vec![[12, 6, 276, 148]], vec![[6, 16, 76, 92]]]
        );
        page.SetPrintPageArea(Some(print.default_page_size))
            .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(print_descriptions(&page), original);
        assert_eq!(stitched_pages(&page), areas);
    });
}

#[test]
fn fitting_paper_uses_fractional_paper_width_before_rounding_the_area() {
    use layout::values::{PrintParams, PrintScalingOption};
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page =
            page_with_margins(&context, "@page{size:800px 640px;margin:0}", "height:500px");
        // 298 PDF points at 96 DPI round to 397 + 21/64 CSS pixels.
        let mut print = PrintParams::new(Size {
            width: 298. * 96. / 72.,
            height: 352.,
        });
        print.print_scaling_option = PrintScalingOption::kCenterShrinkToFitPaper;
        page.SetPrintParams(Some(print)).unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        let sheet = print_descriptions(&page)[0];
        assert_eq!(sheet.size.width.ToFloat(), 397.328125);
        assert_eq!(sheet.target_scale, 397.328125 / 800.);
        assert_eq!(stitched_pages(&page), [[0, 0, 800, 640]]);
    });
}

#[test]
fn fitting_paper_protects_printer_edges_and_keeps_margin_boxes_at_paper_scale() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = page_with_margins(
            &context,
            "@page{size:320px 176px;page-margin-safety:clamp;font:6px/8px sans-serif;
                   @top-center{content:counter(pages);width:20px}}",
            "height:150px",
        );
        let mut print = printer_params();
        print.print_scaling_option = layout::values::PrintScalingOption::kCenterShrinkToFitPaper;
        page.SetPrintParams(Some(print)).unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        // Eight paper pixels require sixteen source pixels on each edge.
        assert_eq!(
            stitched_pages(&page),
            [[0, 0, 288, 144], [0, 144, 288, 144]]
        );
        assert_eq!(margin_rects(&page), vec![vec![[70, 0, 20, 8]]; 2]);
        assert_eq!(margin_texts(&page), ["2", "2"]);
        for sheet in print_descriptions(&page) {
            assert_eq!(sheet.target_scale, 0.5);
            let m = sheet.margins;
            assert_eq!(
                [m.top, m.right, m.bottom, m.left].map(|v| v.ToInt()),
                [0, 8, 8, 8]
            );
        }
    });
}

#[test]
fn print_descriptions_follow_named_pages_and_orientation_only_edits() {
    use layout_style::style::{
        page_orientation::PageOrientation::{kRotateLeft, kRotateRight, kUpright},
        page_size_type::PageSizeType,
    };
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let rules = "@page Cover{size:144px 80px;margin:10px 12px}
            @page Cover:first{page-orientation:rotate-left;page-orientation:landscape}
            @page Cover:left{page-orientation:rotate-right}";
        let mut page = page_with_margins(&context, rules, "page:Cover;height:130px");
        let rects = [[0, 0, 120, 60], [0, 60, 120, 60], [0, 120, 120, 60]];
        assert_eq!(stitched_pages(&page), rects);
        let sheets = print_descriptions(&page);
        assert_eq!(sheets.len(), 3);
        for (sheet, orientation) in sheets.iter().zip([kRotateLeft, kRotateRight, kUpright]) {
            assert_eq!(sheet.orientation, orientation);
            assert_eq!(sheet.page_size_type, PageSizeType::kFixed);
            assert_eq!(
                (sheet.size.width.ToInt(), sheet.size.height.ToInt()),
                (144, 80)
            );
        }
        page.ApplyDOMMutation(DOMMutation {
            mutation_type: DOMMutationType::kSetTextContent,
            target_node_id: id(&page.state, "sheet"),
            value: rules.replace("rotate-left", "upright").into(),
            ..Default::default()
        })
        .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        foundation::CollectLayoutHeapForTesting();
        let revised = print_descriptions(&page);
        assert_eq!(revised[0].orientation, kUpright);
        assert_eq!(revised[1..], sheets[1..]);
        assert_eq!(stitched_pages(&page), rects);
        page.ParseDocumentSource("<!doctype html><body>").unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        let blank = print_descriptions(&page);
        assert_eq!(blank.len(), 1);
        assert_eq!(blank[0].orientation, kUpright);
        assert_eq!(blank[0].page_size_type, PageSizeType::kAuto);
        page.SetPrintPageArea(None).unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert!(print_descriptions(&page).is_empty());
    });
}

#[test]
fn print_descriptions_suppress_only_edges_occupied_by_author_margin_boxes() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let page = page_with_margins(
            &context,
            "@page{margin:12px 20px 16px 24px;font:8px/10px sans-serif}
             @page :first{@top-center{content:counter(pages);width:32px}}
             @page :left{@bottom-right-corner{content:'B'}}",
            "height:126px",
        );
        assert_eq!(
            stitched_pages(&page),
            [[0, 0, 116, 60], [0, 60, 116, 60], [0, 120, 116, 60]]
        );
        let sheets = print_descriptions(&page);
        let edges: Vec<_> = sheets
            .iter()
            .map(|sheet| {
                let m = sheet.margins;
                [m.top, m.right, m.bottom, m.left].map(|v| v.ToInt())
            })
            .collect();
        assert_eq!(edges, [[0, 20, 16, 24], [12, 0, 0, 24], [12, 20, 16, 24]]);
    });
}

#[test]
fn print_descriptions_measure_the_border_box_on_the_physical_sheet() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let page = page_with_margins(
            &context,
            "@page{size:portrait;margin:4.25px 6.25px 8.25px 10.25px;
                   padding:3px;border:2px solid blue}",
            "height:5px",
        );
        let sheet = print_descriptions(&page)[0];
        assert_eq!(
            sheet.page_size_type,
            layout_style::style::page_size_type::PageSizeType::kPortrait
        );
        assert_eq!(
            (sheet.size.width.ToInt(), sheet.size.height.ToInt()),
            (88, 160)
        );
        let m = sheet.margins;
        assert_eq!(
            [m.top, m.right, m.bottom, m.left].map(|v| v.ToFloat()),
            [4., 6.5, 8.5, 10.]
        );
        assert_eq!(stitched_pages(&page), [[0, 0, 62, 138]]);
    });
}

#[test]
fn page_margin_images_use_the_selected_replaced_engine_and_release_their_sources() {
    crate::test_thread::run(|| {
        let mut context = crate::BrowserContext::default();
        context.images = Some(Arc::new(crate::DefaultImageProvider));
        let images = PackageProbe::observe(ReplacedLayoutEngine);
        let registry = layout::CreateLayoutRegistry(layout::LayoutOptions {
            replaced: Some(images.clone()),
            ..Default::default()
        });
        let mut rendering = PageRendering::default_in(
            &context.memory_allocator,
            context.options.fonts.render,
            None,
        );
        rendering.initial.SetTestLayout(crate::layout_instances(registry, Default::default()));
        let mut page = Page::new(PageConfig::new(&context, 320., 200., rendering)).unwrap();
        let sources = |page: &Page| {
            let doc = page.MainDocument();
            let owner = doc.document.borrow();
            let document = owner.GetDocument();
            document
                .ReferencedStyleImageConsumers()
                .into_iter()
                .filter(|(node, _)| *node == document.Root())
                .flat_map(|(_, urls)| urls.to_vec())
                .collect::<Vec<_>>()
        };
        let first = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAA0AAAAHCAIAAABcElBNAAAAEUlEQVR4nGN4KapNDGIYYeoABGxplA9wqt4AAAAASUVORK5CYII=";
        let second = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAABcAAAAJCAIAAABWlCAcAAAAFUlEQVR4nGMQXp5MOWIYNWXUFBIQAGHc5nSNO5ewAAAAAElFTkSuQmCC";
        for (url, width, height) in [(first, 13, 7), (second, 23, 9)] {
            let before = images.counts();
            page.ParseDocumentSource(&format!(
                r#"<!doctype html><style>
                @page {{size:192px 144px;margin:24px 16px;
                    @top-left {{content:url("{url}") counter(page) "/" counter(pages)}}
                }}
                body{{margin:0;height:150px}}
                </style>"#
            ))
            .unwrap();
            assert!(sources(&page).is_empty());
            page.SetPrintPageArea(Some(Size {
                width: 192.,
                height: 144.,
            }))
            .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!(sources(&page), [url]);
            // Drive ordinary resource turns. No DOM edit or explicit request
            // should be necessary for the first print-only URL to load.
            let doc = page.MainDocument();
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            let resource_id = loop {
                let owner = doc.document.borrow();
                if let Some(image) = owner.GetDocument().ImageResourceFor(url) {
                    break image.id;
                }
                drop(owner);
                assert!(std::time::Instant::now() < deadline, "image never loaded");
                page.RunFor(std::time::Duration::from_millis(5)).unwrap();
            };
            assert_ne!(resource_id, 0);
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!(margin_texts(&page), ["1/2", "2/2"]);
            {
                let layout = doc.Layout().borrow();
                layout.WithPaintInput(|result| {
                    for sheet in result.PaintCursor().Children() {
                        let mut count = 0;
                        let mut walk = sheet.Children().skip(1).collect::<Vec<_>>();
                        while let Some(child) = walk.pop() {
                            let cursor = child.Cursor();
                            if let Some(image) = unsafe { cursor.GetLayoutObject().as_ref() }
                                .filter(|o| o.IsLayoutImage())
                            {
                                assert!(image.IsAnonymous());
                                count += 1;
                                assert_eq!(
                                    child.PaintData().DocumentStyleResources().image_resource_id,
                                    Some(resource_id)
                                );
                                let size = cursor.Size();
                                assert_eq!([size.width.ToInt(), size.height.ToInt()], [width, height]);
                            }
                            walk.extend(child.Children());
                        }
                        assert_eq!(count, 1);
                    }
                }).unwrap();
            }
            let after = images.counts();
            assert!(
                after[0] > before[0] && after[2] > before[2],
                "{before:?} -> {after:?}"
            );
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!(images.counts(), after);
            assert_eq!(sources(&page), [url]);
            page.SetPrintPageArea(None).unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert!(sources(&page).is_empty());
        }
        drop(page);
        assert_eq!(Arc::strong_count(&images), 1);
    });
}

#[test]
fn all_page_margin_fragments_follow_clockwise_paint_order() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let slots = [
            "top-left-corner",
            "top-left",
            "top-center",
            "top-right",
            "top-right-corner",
            "right-top",
            "right-middle",
            "right-bottom",
            "bottom-right-corner",
            "bottom-right",
            "bottom-center",
            "bottom-left",
            "bottom-left-corner",
            "left-bottom",
            "left-middle",
            "left-top",
        ];
        let mut rules = String::new();
        for (slot, ch) in slots.into_iter().zip('A'..='P') {
            let dimension = if slot.ends_with("-corner") {
                ""
            } else if slot.starts_with("top-") || slot.starts_with("bottom-") {
                "width:20px"
            } else {
                "height:12px"
            };
            rules.push_str(&format!("@{slot}{{content:'{ch}';{dimension}}}"));
        }
        for (mode, flow) in [
            ("", "height:6px"),
            ("direction:rtl", "height:6px"),
            ("writing-mode:vertical-rl", "width:6px"),
        ] {
            let css = format!(
                "html{{{mode}}}@page{{margin:12px 20px 16px 24px;font:8px/10px sans-serif;{rules}}}"
            );
            let page = page_with_margins(&context, &css, flow);
            assert_eq!(
                margin_rects(&page),
                [vec![
                    [0, 0, 24, 12],
                    [24, 0, 20, 12],
                    [72, 0, 20, 12],
                    [120, 0, 20, 12],
                    [140, 0, 20, 12],
                    [140, 12, 20, 12],
                    [140, 36, 20, 12],
                    [140, 60, 20, 12],
                    [140, 72, 20, 16],
                    [120, 72, 20, 16],
                    [72, 72, 20, 16],
                    [24, 72, 20, 16],
                    [0, 72, 24, 16],
                    [0, 60, 24, 12],
                    [0, 36, 24, 12],
                    [0, 12, 24, 12],
                ]],
                "{mode}"
            );
            assert_eq!(margin_texts(&page), ["ABCDEFGHIJKLMNOP"], "{mode}");
        }
    });
}

#[test]
fn page_edges_share_space_by_intrinsic_lengths_and_center_constraints() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        for (rules, expected, text) in [
            (
                concat!(
                    "@top-left{content:'M'}@top-right{content:'M'}",
                    "@bottom-center{content:'M'}@left-middle{content:'M'}",
                    "@right-middle{content:'M'}"
                ),
                vec![
                    [24, 0, 58, 12],
                    [82, 0, 58, 12],
                    [140, 12, 20, 60],
                    [24, 72, 116, 16],
                    [0, 12, 24, 60],
                ],
                "MMMMM",
            ),
            (
                "@top-left{content:'L'}@top-center{content:'C';width:36px}@top-right{content:'R'}",
                vec![[24, 0, 40, 12], [64, 0, 36, 12], [100, 0, 40, 12]],
                "LCR",
            ),
            (
                concat!(
                    "@top-left{content:'L';width:36px}@top-center{content:'C'}",
                    "@top-right{content:'R';width:12px}"
                ),
                vec![[24, 0, 36, 12], [60, 0, 44, 12], [128, 0, 12, 12]],
                "LCR",
            ),
            (
                concat!(
                    "@bottom-left-corner{content:'X';height:10px;width:12px;margin:auto}",
                    "@top-center{content:'T';width:20px;height:10px;margin:auto}"
                ),
                vec![[72, 1, 20, 10], [6, 75, 12, 10]],
                "TX",
            ),
            (
                concat!(
                    "@top-left-corner{content:'A';width:16px;height:10px}",
                    "@top-right{content:'Z';margin:2px 6px;width:16px}"
                ),
                vec![[8, 2, 16, 10], [118, 2, 16, 8]],
                "AZ",
            ),
            (
                "@top-left{content:''}@top-right{content:''}",
                vec![[24, 0, 58, 12], [82, 0, 58, 12]],
                "",
            ),
        ] {
            let css =
                format!("@page{{margin:12px 20px 16px 24px;font:8px/10px sans-serif;{rules}}}");
            let page = page_with_margins(&context, &css, "height:6px");
            assert_eq!(margin_rects(&page), [expected], "{rules}");
            assert_eq!(margin_texts(&page), [text], "{rules}");
        }
    });
}

#[test]
fn margin_content_tracks_page_names_sheet_edits_and_positioned_continuations() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = page_with_margins(
            &context,
            "@page Cover{margin:12px 20px 16px 24px;font:8px/10px sans-serif;@top-center{content:'C';width:32px}}",
            "page:Cover;height:66px",
        );
        assert_eq!(
            margin_rects(&page),
            [vec![[66, 0, 32, 12]], vec![[66, 0, 32, 12]]]
        );
        assert_eq!(margin_texts(&page), ["C", "C"]);
        for (rules, text) in [
            (
                "@page{margin:12px 20px 16px 24px}@page Cover:first{@top-left{content:'N'}}",
                vec!["N", ""],
            ),
            (
                "@page{margin:12px 20px 16px 24px;@top-center{content:normal}}",
                vec!["", ""],
            ),
            ("", vec![""]),
        ] {
            page.ApplyDOMMutation(DOMMutation {
                mutation_type: DOMMutationType::kSetTextContent,
                target_node_id: id(&page.state, "sheet"),
                value: rules.into(),
                ..Default::default()
            })
            .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            foundation::CollectLayoutHeapForTesting();
            assert_eq!(margin_texts(&page), text, "{rules}");
        }
        page.SetPrintPageArea(None).unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(
            geometry(&page.state, id(&page.state, "flow"))[0].width,
            320.
        );
        let page = page_with_margins(
            &context,
            "@page{margin:12px 20px 16px 24px;font:8px/10px sans-serif;@top-center{content:'F';width:32px}}",
            "position:absolute;top:129px;height:4px;width:4px",
        );
        assert_eq!(margin_rects(&page), vec![vec![[66, 0, 32, 12]]; 3]);
        assert_eq!(margin_texts(&page), ["F", "F", "F"]);
    });
}

const COUNTER_SHEET: &str = "@page{margin:12px 20px 16px 24px;font:8px/10px sans-serif}";

#[test]
fn page_counters_resolve_author_rules_across_stylesheet_edits() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = printed_page(&context, layout::LayoutOptions::default().paged);
        // Change only the definitions. The page declarations and flow stay put.
        let pages = "@page{@top-center{content:counter(page,Sheet) '/' counter(pages,Sheet)}}";
        page.ParseDocumentSource(&format!(
            r#"<!doctype html><style>body{{margin:0}}{COUNTER_SHEET}{pages}</style>
               <style id=rules></style><div style="height:138px"></div>"#
        ))
        .unwrap();
        page.SetPrintPageArea(Some(Size {
            width: 160.,
            height: 88.,
        }))
        .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(margin_texts(&page), ["1/3", "2/3", "3/3"]);

        for (rules, expected) in [
            (
                "@counter-style Sheet{system:fixed;symbols:'A' 'B' 'C';prefix:'[';suffix:'] '}",
                ["A/C", "B/C", "C/C"],
            ),
            (
                "@counter-style Sheet{system:extends Bits;pad:3 '0';suffix:'! '}\
                 @counter-style Bits{system:numeric;symbols:'O' 'I';prefix:'T'}",
                ["00I/0II", "0IO/0II", "0II/0II"],
            ),
            (
                "@counter-style Sheet{system:fixed;symbols:'One';fallback:Spare} \
                 @counter-style Spare{system:extends upper-alpha;prefix:'ignored'}",
                ["One/C", "B/C", "C/C"],
            ),
            (
                "@counter-style Sheet{system:fixed;symbols:'One';fallback:Spare} \
                 @counter-style Spare{system:fixed 2;symbols:'Two';fallback:Sheet}",
                ["One/3", "Two/3", "3/3"],
            ),
            (
                "@layer low,high; \
                 @layer high{@counter-style Sheet{system:cyclic;symbols:'x' 'y'}} \
                 @layer low{@counter-style Sheet{system:cyclic;symbols:'low'}} \
                 @counter-style Sheet{system:numeric;symbols:bad}",
                ["x/x", "y/x", "x/x"],
            ),
            (
                "@counter-style sheet{system:cyclic;symbols:'lower'}",
                ["1/3", "2/3", "3/3"],
            ),
            ("", ["1/3", "2/3", "3/3"]),
        ] {
            page.ApplyDOMMutation(DOMMutation {
                mutation_type: DOMMutationType::kSetTextContent,
                target_node_id: id(&page.state, "rules"),
                value: rules.to_owned(),
                ..Default::default()
            })
            .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            foundation::CollectLayoutHeapForTesting();
            assert_eq!(margin_texts(&page), expected, "{rules}");
        }

        for (rules, flow, expected) in [
            (
                "@counter-style Label{system:alphabetic;symbols:a b;prefix:start;suffix:end}\
                 @page{counter-increment:chapter 1;@top-center{content:counters(chapter,'.',Label) '-' counter(missing, Label)}}",
                "height:138px",
                &["a-0", "b-0", "aa-0"][..],
            ),
            (
                "@counter-style decimal-leading-zero{system:cyclic;symbols:'Y' 'N'}\
                 @page{@top-center{content:counter(page,decimal-leading-zero) '-' counter(pages,decimal-leading-zero)}}",
                "height:138px",
                &["Y-Y", "N-Y", "Y-Y"],
            ),
            (
                "@counter-style Sheet{system:cyclic;symbols:aa bb cc}\
                 @page Cover{@top-center{content:counter(page,Sheet) '/' counter(pages,Sheet)}}",
                "page:Cover;height:78px",
                &["aa/bb", "bb/bb"],
            ),
            (
                "@counter-style Sheet{system:extends lower-roman;prefix:'!';suffix:'~'}\
                 @page{@top-center{content:counter(page,Sheet) '/' counter(pages,Sheet)}}",
                "position:absolute;top:135px;height:3px;width:3px",
                &["i/iii", "ii/iii", "iii/iii"],
            ),
        ] {
            let css = format!("{COUNTER_SHEET}{rules}");
            let page = page_with_margins(&context, &css, flow);
            foundation::CollectLayoutHeapForTesting();
            assert_eq!(margin_texts(&page), expected, "{rules}");
        }
    });
}

#[test]
fn page_counters_preserve_scope_and_predefined_representations() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        for (rules, expected) in [
            (
                "@page{@top-center{content:'p' counter(page) '/' counter(pages)}}",
                ["p1/3", "p2/3", "p3/3"],
            ),
            (
                "@page{@top-center{content:counter(page,lower-roman) '/' counter(pages,upper-roman)}}",
                ["i/III", "ii/III", "iii/III"],
            ),
            (
                "@page{counter-increment:page 2;@top-left{counter-increment:page 10;content:counter(page)}@bottom-right{content:counter(page)}}",
                ["122", "144", "166"],
            ),
            (
                "@page{@top-center{content:counter(page)}}@page :first{counter-reset:page 7}",
                ["7", "1", "2"],
            ),
            (
                "@page{@top-center{content:counter(page)}}@page :first{counter-set:page 8}",
                ["8", "9", "10"],
            ),
            (
                "html{counter-reset:page 4 chapter 5}@page{counter-increment:chapter 2;@top-center{content:counter(chapter) '-' counter(page)}}",
                ["7-5", "9-6", "11-7"],
            ),
            // The total-count pass starts a new context at the first page.
            (
                "html{counter-reset:page 4 chapter 5}@page{counter-increment:chapter 2;@top-center{content:counter(chapter) '-' counter(page) '/' counter(pages)}}",
                ["2-1/3", "4-2/3", "6-3/3"],
            ),
            (
                "@page{counter-increment:chapter 1;@top-left{counter-reset:chapter 20;content:counters(chapter,'.')}@bottom-left{content:counter(chapter,upper-alpha) '-' counter(missing)}}",
                ["20A-0", "20B-0", "20C-0"],
            ),
            (
                "@page{@top-center{content:counter(page,decimal-leading-zero) '/' counter(pages,decimal-leading-zero)}}",
                ["01/03", "02/03", "03/03"],
            ),
            (
                "@page{counter-increment:page 26;@top-center{content:counter(page,lower-latin)}}",
                ["z", "az", "bz"],
            ),
        ] {
            let css = format!("{COUNTER_SHEET}{rules}");
            let page = page_with_margins(&context, &css, "height:138px");
            foundation::CollectLayoutHeapForTesting();
            assert_eq!(margin_texts(&page), expected, "{rules}");
        }
    });
}

fn has_layout_counters(page: &Page) -> bool {
    let doc = page.MainDocument();
    let layout = doc.Layout().borrow();
    layout.WithPaintInput(|result| {
        let root = unsafe { result.FragmentCursor().GetLayoutObject().as_ref() }.unwrap();
        unsafe { root.View().as_ref() }.unwrap().HasLayoutCounters()
    }).unwrap()
}

#[test]
fn page_counters_count_named_pages_once_and_refresh_on_repagination() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let css = format!(
            "{COUNTER_SHEET}@page Cover{{@top-center{{content:counter(page) '/' counter(pages)}}}}"
        );
        let mut page = page_with_margins(&context, &css, "page:Cover;height:78px");
        assert_eq!(margin_texts(&page), ["1/2", "2/2"]);
        for (height, expected) in [
            (138, vec!["1/3", "2/3", "3/3"]),
            (12, vec!["1/1"]),
            (65, vec!["1/2", "2/2"]),
        ] {
            page.ApplyDOMMutation(DOMMutation {
                mutation_type: DOMMutationType::kSetAttribute,
                target_node_id: id(&page.state, "flow"),
                name: "style".into(),
                value: format!("page:Cover;height:{height}px"),
                ..Default::default()
            })
            .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            foundation::CollectLayoutHeapForTesting();
            assert!(has_layout_counters(&page));
            assert_eq!(margin_texts(&page), expected);
        }
        page.SetPrintPageArea(None).unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        foundation::CollectLayoutHeapForTesting();
        assert!(stitched_pages(&page).is_empty());
        assert!(!has_layout_counters(&page));
    });
}

#[test]
fn page_counters_reuse_the_positioned_area_even_when_only_extra_pages_need_totals() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        for (selector, content, expected) in [
            (
                "",
                "counter(page) '/' counter(pages)",
                ["1/3", "2/3", "3/3"],
            ),
            (":left", "counter(page) '/' counter(pages)", ["", "2/3", ""]),
            ("", "counter(page)", ["1", "2", "3"]),
        ] {
            let css =
                format!("{COUNTER_SHEET}@page {selector}{{@top-center{{content:{content}}}}}");
            let page = page_with_margins(
                &context,
                &css,
                "position:absolute;top:135px;left:0;height:3px;width:3px",
            );
            assert_eq!(margin_texts(&page), expected);
            assert_eq!(
                printed_rects(&page, "flow"),
                [vec![], vec![], vec![[24, 27, 3, 3]]]
            );
        }
    });
}

#[test]
fn page_counters_only_rebuild_wrappers_during_the_total_pass() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let calls = Arc::new(AtomicUsize::new(0));
        let root =
            PackageProbe::observe(PagedLayoutEngine::new(
                Box::new(PageContainerEngine),
                Box::new(NarrowArea(calls.clone())),
            ));
        let mut page = printed_page(&context, Some(root.clone()));
        page.ParseDocumentSource(
            r#"<!doctype html><style>body{margin:0}
               @page{font:8px/10px sans-serif;@top-center{content:counter(pages)}}
               </style><div id=flow style="height:145px"></div>"#,
        )
        .unwrap();
        page.SetPrintPageArea(Some(Size {
            width: 120.,
            height: 60.,
        }))
        .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(margin_texts(&page), ["3", "3", "3"]);
        assert_eq!(
            printed_rects(&page, "flow"),
            [
                vec![[0, 0, 113, 60]],
                vec![[0, 0, 113, 60]],
                vec![[0, 0, 113, 25]]
            ]
        );
        let areas = calls.load(Relaxed);
        assert_eq!(areas, 3 * root.counts()[2]);
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(calls.load(Relaxed), areas);
    });
}

#[test]
fn page_quotes_track_depth_per_margin_and_keep_silent_boxes() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        for (rules, expected) in [
            (
                "@page{quotes:'[' ']' '(' ')';@top-center{content:open-quote 'a' open-quote 'b' open-quote 'c' close-quote close-quote close-quote}}",
                "[a(b(c))]",
            ),
            (
                "@page{@top-center{quotes:'[' ']' '(' ')';content:no-open-quote open-quote 'b' close-quote no-close-quote open-quote 'c' close-quote}}",
                "(b)[c]",
            ),
            (
                "@page{quotes:'[' ']';@top-center{content:close-quote no-close-quote 'a' open-quote 'b' close-quote close-quote}}",
                "a[b]",
            ),
            ("@page{quotes:none;@top-center{content:open-quote 'x' close-quote}}", "x"),
            (
                "@page{quotes:'[' ']' '(' ')';@top-left{content:open-quote 'a'}@top-right{content:close-quote 'b' open-quote 'c'}}",
                "[ab[c",
            ),
            (
                "@page{quotes:'<<' '>>' '(' ')';@top-center{content:open-quote 'a' open-quote 'b' close-quote close-quote}}",
                "<<a(b)>>",
            ),
        ] {
            let page = page_with_margins(&context, &format!("{COUNTER_SHEET}{rules}"), "height:138px");
            foundation::CollectLayoutHeapForTesting();
            assert_eq!(margin_texts(&page), [expected; 3], "{rules}");
        }
        let css = format!("{COUNTER_SHEET}@page{{@top-center{{content:no-open-quote;width:20px;background:red}}}}");
        let page = page_with_margins(&context, &css, "height:138px");
        assert_eq!(margin_texts(&page), ["", "", ""]);
        assert_eq!(margin_rects(&page), vec![vec![[72, 0, 20, 12]]; 3]);
    });
}

#[test]
fn page_quotes_inherit_the_document_language_and_respect_explicit_pairs() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = printed_page(&context, layout::LayoutOptions::default().paged);
        for (lang, override_style, expected) in [
            ("", "", "“a‘b’”"),
            ("de", "", "„a‚b‘“"),
            ("fr", "", "«a«b»»"),
            ("ja", "", "「a『b』」"),
            ("de-CH", "", "„a‚b‘“"),
            ("fr-CH", "", "«a‹b›»"),
            ("de-DE-x-phonebk", "", "„a‚b‘“"),
            ("de", "quotes:'[' ']' '(' ')'", "[a(b)]"),
            ("ja", "quotes:none", "ab"),
            ("fr", "-webkit-locale:'de'", "«a«b»»"),
        ] {
            page.ParseDocumentSource(&format!(
                r#"<!doctype html><html lang="{lang}"><style>body{{margin:0}}
                {COUNTER_SHEET}@page{{@top-center{{content:open-quote 'a' open-quote 'b' close-quote close-quote;{override_style}}}}}
                </style><div style="height:138px"></div>"#
            )).unwrap();
            page.SetPrintPageArea(Some(Size {
                width: 160.,
                height: 88.,
            }))
            .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            foundation::CollectLayoutHeapForTesting();
            assert_eq!(
                margin_texts(&page),
                [expected; 3],
                "{lang} {override_style}"
            );
        }
    });
}

#[test]
fn page_quotes_follow_regenerated_counters_and_style_changes() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let css = |pairs: &str| {
            format!(
            "{COUNTER_SHEET}@page{{quotes:{pairs};@top-center{{content:open-quote counter(page) '/' counter(pages) close-quote}}}}"
        )
        };
        let mut page = page_with_margins(&context, &css("'<' '>'"), "height:138px");
        assert_eq!(margin_texts(&page), ["<1/3>", "<2/3>", "<3/3>"]);
        for (quotes, expected) in [
            ("'<<' '>>'", ["<<1/3>>", "<<2/3>>", "<<3/3>>"]),
            ("none", ["1/3", "2/3", "3/3"]),
            ("auto", ["“1/3”", "“2/3”", "“3/3”"]),
        ] {
            page.ApplyDOMMutation(DOMMutation {
                mutation_type: DOMMutationType::kSetTextContent,
                target_node_id: id(&page.state, "sheet"),
                value: css(quotes),
                ..Default::default()
            })
            .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            foundation::CollectLayoutHeapForTesting();
            assert_eq!(margin_texts(&page), expected);
        }
        page.SetPrintPageArea(None).unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        foundation::CollectLayoutHeapForTesting();
        assert!(!has_layout_counters(&page));
    });
}

#[test]
fn page_quotes_refresh_when_the_root_language_changes() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut page = printed_page(&context, layout::LayoutOptions::default().paged);
        page.ParseDocumentSource(
            r#"<!doctype html><html id=root lang=fr><style>body{margin:0}
               @page{margin:12px;font:8px/10px sans-serif;
                  @top-center{content:open-quote 'a' close-quote}}
               </style><div style="height:20px"></div>"#,
        )
        .unwrap();
        page.SetPrintPageArea(Some(Size {
            width: 160.,
            height: 88.,
        }))
        .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(margin_texts(&page), ["«a»"]);
        for (lang, expected) in [("de", "„a“"), ("ja", "「a」"), ("", "“a”")] {
            page.ApplyDOMMutation(DOMMutation {
                mutation_type: DOMMutationType::kSetAttribute,
                target_node_id: id(&page.state, "root"),
                name: "lang".into(),
                value: lang.into(),
                ..Default::default()
            })
            .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            foundation::CollectLayoutHeapForTesting();
            assert_eq!(margin_texts(&page), [expected], "{lang}");
        }
    });
}
