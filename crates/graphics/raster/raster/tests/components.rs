//! Exercise the same trait object that the Page shares with both cc services.
#![allow(non_snake_case)]
use cc_paint::{
    CpuDrawImage, CpuImageProvider, CpuPaintRecord, CpuScopedRasterResult, RasterImageProviderRef,
};
use cc_raster::{
    raster_source::{PartialRasterFullReplay, RasterSourceStorage},
    ui_resource::{HostUISurface, SourceBitmap, UIImageInfo, UISurface},
};
use gfx::{
    axis_transform2d::RasterTransform,
    color4f::Color4f,
    color_space::RasterColorSpace,
    geometry::{AxisTransform2d, Rect, Size, Vector2dF},
};
use image_resource::ImmutableImageBitmap;
use raster::{
    DisplayListEngine, DragRecord, DragReplayEngine, DragSnapshots, DragTarget, DragText,
    IDragReplayEngine, IImageScaler, ILinkDragEngine, IOpaqueRasterEngine, IRasterEngine,
    IRasterSourceEngine, IRecordDragEngine, ITilePlaybackEngine, IUiSurfaceEngine,
    MapResourceForRead, OpaqueRasterRects, PaintReplayEngine, RasterCanvas, RasterComponents,
    RasterEngine, RasterOutput, RasterPlayback, RasterRequest, RasterSourceEngine, SourcePlayback,
    TileTarget, UiSurfaceEngine,
};
use std::{
    collections::BTreeMap,
    io,
    sync::{Arc, Mutex},
};
use viz_common::{shared_image_format::SinglePlaneFormat, ResourceId};

struct Images;
impl CpuImageProvider for Images {
    fn GetRasterContent(&mut self, _: &CpuDrawImage) -> CpuScopedRasterResult {
        panic!("the fixture has no images")
    }
}

fn empty_source(full: Rect) -> RasterSourceStorage {
    RasterSourceStorage {
        display_list: None,
        background_color: Default::default(),
        requires_clear: false,
        is_solid_color: false,
        solid_color: Default::default(),
        recorded_bounds: full,
        size: full.size(),
        slow_down_raster_scale_factor_for_debug: 1,
        recording_scale_factor: 1.,
        directly_composited_image_info: None,
        full_replays_for_partial_raster: vec![],
        debug_name: Default::default(),
    }
}

#[derive(Default)]
struct Playback(Mutex<Vec<(u64, Rect)>>);
impl ITilePlaybackEngine for Playback {
    fn Raster(&self, request: RasterPlayback<'_, '_>, target: TileTarget<'_>) -> io::Result<()> {
        assert_eq!(target.size(), Size::new(2, 1));
        assert_eq!(target.format(), SinglePlaneFormat::RGBA_8888);
        assert_eq!(target.color_space(), &RasterColorSpace::CreateDisplayP3());
        assert_eq!(target.row_bytes(), 8);
        let dirty = *request.invalid_content_rect;
        self.0.lock().unwrap().push((request.new_content_id, dirty));
        let bytes = target.into_pixels();
        let x = (dirty.x() - request.content_rect.x()) as usize;
        bytes[x * 4..(x + dirty.width() as usize) * 4].fill(request.new_content_id as u8);
        if request.new_content_id == 4 {
            return Err(io::Error::other("failed after mutation"));
        }
        Ok(())
    }
}

#[test]
fn selected_playback_survives_partial_replay_failure_and_retry() -> io::Result<()> {
    let playback = Arc::new(Playback::default());
    let engine: Arc<dyn IRasterEngine> = Arc::new(RasterEngine::new(
        93,
        Default::default(),
        RasterComponents {
            playback: playback.clone(),
            ..Default::default()
        },
    ));
    let size = Size::new(2, 1);
    let format = SinglePlaneFormat::RGBA_8888;
    let image = engine
        .Raster(RasterRequest::AllocateTile {
            resource: ResourceId(7),
            size,
            format: &format,
            color: &RasterColorSpace::CreateDisplayP3(),
        })?
        .IntoSharedImage()?;
    let id = image.RasterAllocationId();
    assert!(!engine.Query().IsResourceReadyToDraw(id));
    let full = Rect::FromXYWH(10, 20, 2, 1);
    let right = Rect::FromXYWH(11, 20, 1, 1);
    let mut source = empty_source(full);
    let update = |source: &RasterSourceStorage, previous, next| {
        let mut buffer = engine
            .Raster(RasterRequest::AcquireTile {
                resource: id,
                size,
                format: &format,
                resource_content_id: previous,
                previous_content_id: previous,
            })?
            .IntoTileBuffer()?;
        assert!(image.RasterReadLease().is_none());
        assert_eq!(
            engine
                .Raster(RasterRequest::Shutdown)
                .and_then(RasterOutput::Finish)
                .unwrap_err()
                .kind(),
            io::ErrorKind::WouldBlock
        );
        engine
            .Raster(RasterRequest::Tile {
                buffer: buffer.as_mut(),
                playback: RasterPlayback {
                    source,
                    content_rect: &full,
                    invalid_content_rect: &right,
                    new_content_id: next,
                    raster_transform: &Default::default(),
                    use_lcd_text: false,
                    msaa_sample_count: 0,
                    visible: true,
                    hdr_headroom: 1.,
                    image_provider: &mut RasterImageProviderRef(&mut Images),
                    raster_inducing_scroll_offsets: &Default::default(),
                },
            })
            .and_then(RasterOutput::Finish)
    };
    let verify = |left, right| {
        let lease = image.RasterReadLease().unwrap();
        let pixels = MapResourceForRead(lease.as_ref()).unwrap();
        assert_eq!(&pixels.bytes()[..4], &[left; 4]);
        assert_eq!(&pixels.bytes()[4..], &[right; 4]);
        pixels.bytes().as_ptr()
    };
    let token = || image.EndImport(&image.creation_sync_token());
    update(&source, 0, 1)?;
    assert!(engine.Query().IsResourceReadyToDraw(id));
    let first = verify(1, 1);
    update(&source, 1, 2)?;
    assert_eq!(first, verify(1, 2));
    // Full clip context on a scratch tile, but publish only the dirty column.
    source
        .full_replays_for_partial_raster
        .push(PartialRasterFullReplay {
            outer: full,
            inner: right,
            replay_rect: full,
        });
    update(&source, 2, 3)?;
    assert_eq!(first, verify(1, 3));
    let last = token();
    assert_eq!(last.command_buffer_id, 93);
    assert_eq!(
        update(&source, 3, 4).unwrap_err().to_string(),
        "failed after mutation"
    );
    assert!(image.RasterReadLease().is_none());
    assert!(!engine.Query().IsResourceReadyToDraw(id));
    assert_eq!(token().release_count, last.release_count);
    source.full_replays_for_partial_raster.clear();
    update(&source, 3, 5)?;
    verify(5, 5);
    assert!(engine.Query().IsResourceReadyToDraw(id));
    assert_eq!(token().release_count, last.release_count + 1);
    assert_eq!(
        *playback.0.lock().unwrap(),
        [(1, full), (2, right), (3, full), (4, full), (5, full)]
    );
    engine.Raster(RasterRequest::Shutdown)?.Finish()?;
    drop(engine);
    assert_eq!(Arc::strong_count(&playback), 1);
    verify(5, 5);
    Ok(())
}

struct Drag;
impl IDragReplayEngine for Drag {
    fn ImageDrag(&self) -> Arc<dyn raster::IImageDragEngine> {
        Arc::new(raster::ImageDragEngine)
    }

    fn RasterizeLinkDragImage(
        &self,
        size: (i32, i32),
        scale: f32,
        _: &[((f32, f32), font_engine::embedder::PlainTextPaint)],
    ) -> io::Result<Option<ImmutableImageBitmap>> {
        assert_eq!((size, scale), ((12, 7), 2.));
        Err(io::Error::other("link refused"))
    }
    fn RasterizeDragImageRecord(
        &self,
        _: &CpuPaintRecord,
        layout: (f64, f64),
        offset: (f64, f64),
        scale: f32,
        opacity: f32,
        _: &BTreeMap<u32, canvas::child_paint_record::CanvasSnapshotReplacement>,
    ) -> io::Result<Option<ImmutableImageBitmap>> {
        assert_eq!(
            (layout, offset, scale, opacity),
            ((2., 3.), (4., 5.), 2., 0.75)
        );
        Ok(None)
    }
}

struct Scaler;
impl IImageScaler for Scaler {
    fn ScaleImage(&self, _: &[u8], _: Size, _: Rect, target: &mut [u8], _: Size) -> io::Result<()> {
        target.fill(42);
        Ok(())
    }
}

struct Surfaces;
impl IUiSurfaceEngine for Surfaces {
    fn MakeN32Premul(&self, size: Size) -> UIImageInfo {
        UIImageInfo {
            size,
            min_row_bytes: 16,
        }
    }
    fn NewSourceBitmap<'a>(&self) -> SourceBitmap<'a> {
        UiSurfaceEngine.NewSourceBitmap()
    }
    fn WrapPixels<'a>(
        &self,
        info: UIImageInfo,
        pixels: &'a mut [u8],
        stride: usize,
    ) -> Option<UISurface<'a>> {
        pixels[0] = 37;
        UiSurfaceEngine.WrapPixels(info, pixels, stride)
    }
    fn RasterSurface<'a>(&self, _: UIImageInfo) -> Option<UISurface<'a>> {
        None
    }
}

#[test]
fn page_services_use_the_selected_instances_and_only_the_scaler_outlives_the_sink() {
    let scaler: Arc<dyn IImageScaler> = Arc::new(Scaler);
    let drag = Arc::new(Drag);
    let engine: Arc<dyn IRasterEngine> = Arc::new(RasterEngine::new(
        42,
        Default::default(),
        RasterComponents {
            playback: Arc::new(Playback::default()),
            drag: drag.clone(),
            scaler: scaler.clone(),
            surfaces: Box::new(Surfaces),
        },
    ));
    let size = Size::new(1, 1);
    let RasterOutput::UiInfo(info) = engine.Raster(RasterRequest::UiInfo(size)).unwrap() else {
        panic!("expected image info")
    };
    assert_eq!(info.min_row_bytes, 16);
    assert!(engine
        .Raster(RasterRequest::UiSurface {
            info: info.clone(),
            pixels: None
        })
        .unwrap()
        .IntoSurface()
        .unwrap()
        .is_none());
    let mut pixels = [0; 16];
    let ptr = pixels.as_ptr();
    let surface = engine
        .Raster(RasterRequest::UiSurface {
            info,
            pixels: Some((&mut pixels, 16)),
        })
        .unwrap()
        .IntoSurface()
        .unwrap()
        .unwrap();
    assert_eq!(surface.peekPixels().pixels.as_ptr(), ptr);
    drop(surface);
    assert_eq!(pixels[0], 37);
    assert_eq!(
        engine
            .Raster(RasterRequest::LinkDrag {
                size: (12, 7),
                scale: 2.,
                text: &[]
            })
            .err()
            .unwrap()
            .to_string(),
        "link refused"
    );
    assert!(engine
        .Raster(RasterRequest::RecordDrag {
            record: &CpuPaintRecord::default(),
            layout_size: (2., 3.),
            paint_offset: (4., 5.),
            scale: 2.,
            opacity: 0.75,
            snapshots: &BTreeMap::new(),
        })
        .and_then(RasterOutput::IntoBitmap)
        .unwrap()
        .is_none());
    let cached = engine.Query().ImageScaler();
    assert!(Arc::ptr_eq(&cached, &scaler));
    drop(engine);
    assert_eq!(Arc::strong_count(&drag), 1);
    cached
        .ScaleImage(
            &[0; 4],
            size,
            Rect::FromXYWH(0, 0, 1, 1),
            &mut pixels[..4],
            size,
        )
        .unwrap();
    assert_eq!(&pixels[..4], &[42; 4]);
}

#[test]
fn drag_children_see_separate_inputs_and_only_successful_pixels_are_exported() -> io::Result<()> {
    struct Label;
    impl ILinkDragEngine for Label {
        fn Draw(
            &self,
            target: DragTarget<'_>,
            size: (i32, i32),
            scale: f32,
            _: &DragText,
        ) -> io::Result<()> {
            assert_eq!((size, scale), ((5, 3), 1.5));
            assert_eq!(target.size(), Size::new(7, 4));
            target.into_pixels()[..4].copy_from_slice(&[128, 0, 0, 128]);
            Ok(())
        }
    }

    struct Record(Arc<Mutex<usize>>);
    impl IRecordDragEngine for Record {
        fn Draw(
            &self,
            target: DragTarget<'_>,
            _: &DragRecord,
            offset: (f64, f64),
            scale: f32,
            snapshots: &DragSnapshots,
        ) -> io::Result<()> {
            assert_eq!((offset, scale), ((-3., 4.), 2.));
            assert_eq!(target.size(), Size::new(4, 6));
            assert!(matches!(
                snapshots.get(&17),
                Some(canvas::child_paint_record::CanvasSnapshotReplacement::EmptyCanvas)
            ));
            let pixels = target.into_pixels();
            assert!(pixels.iter().all(|v| *v == 0));
            for pixel in pixels.chunks_exact_mut(4) {
                pixel.copy_from_slice(&[0, 255, 0, 255]);
            }
            let mut calls = self.0.lock().unwrap();
            *calls += 1;
            if *calls == 1 {
                return Err(io::Error::other("record refused"));
            }
            Ok(())
        }
    }

    let calls = Arc::new(Mutex::new(0));
    let engine: Arc<dyn IRasterEngine> = Arc::new(RasterEngine::new(
        94,
        Default::default(),
        RasterComponents {
            drag: Arc::new(DragReplayEngine::new(
                Box::new(Label),
                Box::new(Record(calls.clone())),
                Arc::new(raster::ImageDragEngine),
            )),
            ..Default::default()
        },
    ));
    assert!(engine
        .Raster(RasterRequest::LinkDrag {
            size: (0, 2),
            scale: 1.,
            text: &[]
        })?
        .IntoBitmap()?
        .is_none());
    let link = engine
        .Raster(RasterRequest::LinkDrag {
            size: (5, 3),
            scale: 1.5,
            text: &[],
        })?
        .IntoBitmap()?
        .unwrap();
    assert_eq!((link.width, link.height), (7, 4));
    assert_eq!(&link.rgba8[..4], &[255, 0, 0, 128]);
    let snapshots = BTreeMap::from([(
        17,
        canvas::child_paint_record::CanvasSnapshotReplacement::EmptyCanvas,
    )]);
    let replay = |opacity| {
        engine
            .Raster(RasterRequest::RecordDrag {
                record: &DragRecord::default(),
                layout_size: (2., 3.),
                paint_offset: (-3., 4.),
                scale: 2.,
                opacity,
                snapshots: &snapshots,
            })
            .and_then(RasterOutput::IntoBitmap)
    };
    assert!(replay(f32::NAN).is_err());
    assert_eq!(*calls.lock().unwrap(), 0);
    assert_eq!(replay(0.5).err().unwrap().to_string(), "record refused");
    let record = replay(0.5)?.unwrap();
    assert_eq!((record.width, record.height), (4, 6));
    assert!(record.rgba8.chunks_exact(4).all(|p| p == [0, 255, 0, 127]));
    assert_eq!(*calls.lock().unwrap(), 2);
    drop(engine);
    assert_eq!(Arc::strong_count(&calls), 1);
    Ok(())
}

// Finish the tile after its preamble. Missing display-list validation must
// not run if the injected source declines further drawing.
struct ClearOnly(RasterSourceEngine);
impl IRasterSourceEngine for ClearOnly {
    fn Prepare(&self, canvas: &mut dyn RasterCanvas, source: SourcePlayback) -> io::Result<bool> {
        self.0.Prepare(canvas, source)?;
        Ok(false)
    }
}

struct RightEdge;
impl IOpaqueRasterEngine for RightEdge {
    fn ClearRects(&self, source: &SourcePlayback, scale: Vector2dF) -> Option<OpaqueRasterRects> {
        assert_eq!(scale, Vector2dF::new(1., 1.));
        assert_eq!(source.translation, Vector2dF::new(0.5, 0.));
        Some(OpaqueRasterRects {
            outer: source.content_rect,
            inner: Rect::FromXYWH(0, 0, 2, 1),
        })
    }
}

#[test]
fn nested_source_and_edge_selection_change_only_the_expected_pixels() -> io::Result<()> {
    let full = Rect::FromXYWH(0, 0, 3, 1);
    let mut source = empty_source(full);
    source.recording_scale_factor = 2.;
    source.background_color = Color4f {
        red: 1.,
        green: 0.,
        blue: 0.,
        alpha: 1.,
    };
    let playback = |source| {
        PaintReplayEngine::new(
            0,
            Default::default(),
            Box::new(ClearOnly(source)),
            Box::new(DisplayListEngine),
        )
    };
    let normal = playback(RasterSourceEngine::default());
    let right = playback(RasterSourceEngine::new(Box::new(RightEdge)));
    let draw = |engine: &dyn ITilePlaybackEngine, source: &RasterSourceStorage, dirty: Rect| {
        let mut pixels = [255; 12];
        let transform = RasterTransform::FromScaleAndTranslation(
            Vector2dF::new(2., 2.),
            Vector2dF::new(0.5, 0.),
        );
        engine.Raster(
            RasterPlayback {
                source,
                content_rect: &full,
                invalid_content_rect: &dirty,
                new_content_id: 1,
                raster_transform: &transform,
                use_lcd_text: false,
                msaa_sample_count: 0,
                visible: true,
                hdr_headroom: 1.,
                image_provider: &mut RasterImageProviderRef(&mut Images),
                raster_inducing_scroll_offsets: &Default::default(),
            },
            TileTarget::new(
                full.size(),
                SinglePlaneFormat::RGBA_8888,
                &RasterColorSpace::CreateSRGB(),
                &mut pixels,
            )?,
        )?;
        Ok::<_, io::Error>(pixels)
    };
    let red = [255, 0, 0, 255];
    let white = [255; 4];
    let middle = Rect::FromXYWH(1, 0, 1, 1);
    assert_eq!(
        draw(&normal, &source, full)?,
        [red, white, white].concat()[..]
    );
    assert_eq!(draw(&normal, &source, middle)?, [255; 12]);
    assert_eq!(
        draw(&right, &source, full)?,
        [white, white, red].concat()[..]
    );
    source.requires_clear = true;
    assert_eq!(draw(&right, &source, full)?, [0; 12]);
    assert_eq!(
        draw(&right, &source, middle)?,
        [white, [0; 4], white].concat()[..]
    );
    assert_eq!(
        draw(&right, &source, Rect::FromXYWH(6, 0, 1, 1))?,
        [255; 12]
    );
    Ok(())
}

#[test]
fn document_drag_validates_the_output_before_allocating() {
    let engine: Arc<dyn IRasterEngine> = Arc::new(RasterEngine::new(
        95,
        Default::default(),
        Default::default(),
    ));
    let record = raster::DocumentPaintRecord {
        ops: &[],
        resources: None,
        record_size: image_resource::IntrinsicSize {
            width: 1,
            height: 1,
        },
    };
    let draw = |width, scale, opacity| {
        engine
            .Raster(RasterRequest::ImageDrag {
                source: raster::DragImageSource::Document {
                    record,
                    size: (width, 1),
                },
                scale: (scale, 1.),
                opacity,
            })
            .and_then(RasterOutput::IntoBitmap)
    };
    assert!(draw(1, 0.5, 1.).unwrap().is_none());
    assert!(draw(1, f32::INFINITY, 1.).is_err());
    assert!(draw(1, 1., f32::NAN).is_err());
    assert!(draw(u32::MAX, 1., 1.).is_err());
    let bitmap = draw(2, 1., 1.).unwrap().unwrap();
    assert_eq!(&bitmap.rgba8[..], &[0; 8]);
    let document = engine
        .Raster(RasterRequest::Document {
            record,
            width: 2,
            height: 1,
        })
        .and_then(RasterOutput::IntoBitmap)
        .unwrap()
        .unwrap();
    assert_eq!(&bitmap.rgba8[..], &document.rgba8[..]);
}
