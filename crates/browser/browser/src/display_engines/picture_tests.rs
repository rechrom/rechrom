// Exercise the display's own picture receiver without a Page or tile cache.
use super::*;
use cc_paint::CpuPaintOp;
use compositor_values::input_types::ElementId;
use raster::{ContentDisplayItemList, CpuPaintCanvas, IDisplayListEngine, RasterPlaybackParams};
use software_renderer::{PicturePlaybackEngine, PixelFormat, PixelStorage, RenderPassFilterEngine, RenderTarget, VideoSamplingEngine};
use std::{
    io,
    sync::{
        atomic::{AtomicUsize, Ordering::Relaxed},
        Arc,
    },
};
use viz::adapter::{Color4f, DeviceRect, SurfaceId};
use viz_common::{draw_quad::RenderPassId, CompositorFrame, CompositorRenderPass, SkBlendMode};

struct Lists(Arc<AtomicUsize>);

impl IDisplayListEngine for Lists {
    fn Raster(
        &self,
        list: &ContentDisplayItemList,
        canvas: &mut dyn CpuPaintCanvas,
        params: &mut RasterPlaybackParams<'_>,
        repeat: i32,
    ) -> io::Result<()> {
        assert_eq!(repeat, 1);
        assert!(params
            .raster_inducing_scroll_offsets
            .unwrap()
            .contains_key(&ElementId::new(17)));
        match self.0.fetch_add(1, Relaxed) {
            1 => Err(io::Error::other("nested picture refused")),
            3 => Ok(()),
            _ => raster::DisplayListEngine.Raster(list, canvas, params, repeat),
        }
    }
}

fn picture_frame(rect: DeviceRect) -> CompositorFrame {
    let init = layerize::host::CreateMainHostParams(&Default::default()).unwrap();
    use layerize::host::assembly::{IMainPaintEngine, MainPaintEngine, MainPaintInit};
    let services = MainPaintEngine::default()
        .CreatePaintServices(MainPaintInit {
            features: init.paint_features,
            diagnostics: init.paint_diagnostics,
            allocator: Default::default(),
        })
        .unwrap();
    let mut child = services.CcServices().CreateDisplayItemList();
    child.StartPaint();
    child.push(CpuPaintOp::DrawTransparentColorSrc);
    child.EndPaintOfUnpaired(rect);
    child.Finalize();
    let mut list = services.CcServices().CreateDisplayItemList();
    list.StartPaint();
    list.push(CpuPaintOp::DrawColor {
        color: Color4f {
            green: 1.,
            alpha: 1.,
            ..Default::default()
        },
        blend: SkBlendMode::kSrc,
    });
    list.EndPaintOfUnpaired(rect);
    let id = ElementId::new(17);
    list.PushDrawScrollingContentsOp(id, Arc::new(child), rect);
    list.Finalize();

    let mut pass = Box::<CompositorRenderPass>::default();
    pass.SetNew(RenderPassId(1), rect, rect, &Default::default());
    pass.has_transparent_background = true;
    let shared = pass.AppendSharedQuadState();
    let state = pass.SharedQuadStateMutable(shared);
    state.quad_layer_rect = rect;
    state.visible_quad_layer_rect = rect;
    let quad = pass.CreateAndAppendPictureDrawQuad();
    pass.PictureDrawQuadSetNew(
        quad,
        shared,
        rect,
        rect,
        true,
        gfx::RectF::FromXYWH(0., 0., 4., 4.),
        false,
        rect,
        1.,
        Default::default(),
        Some(Arc::new(list)),
        [(id, Default::default())].into(),
    );
    let mut frame = CompositorFrame::default();
    frame.metadata.frame_token = 1;
    frame.metadata.device_scale_factor = 1.;
    frame.render_pass_list.push(pass);
    frame
}

#[test]
fn picture_lists_survive_rejection_and_nested_replay() {
    let rect = DeviceRect::FromXYWH(0, 0, 4, 4);
    let calls = Arc::new(AtomicUsize::new(0));
    let mut display = DisplayEngines::new(Default::default());
    display.renderer = display_renderer(SoftwareRenderer::new(
        Box::new(PicturePlaybackEngine::new(
            Default::default(),
            Box::new(Lists(calls.clone())),
        )),
        Box::new(RenderPassFilterEngine::default()),
        Box::new(VideoSamplingEngine),
    ));
    let surface = SurfaceId(1);
    display
        .viz
        .SubmitFrame(surface, picture_frame(rect))
        .unwrap();
    let draw = |renderer: &mut DisplayRenderer| {
        let mut frame = display.viz.AggregateForCopy(surface, rect).unwrap();
        renderer.Render(
            &mut frame,
            RenderTarget {
                width: 4,
                height: 4,
                row_stride: 4,
                format: PixelFormat::Rgba8888,
                pixels: PixelStorage::owned(vec![u32::MAX; 16]),
                framebuffer_damage: rect,
            },
        )
    };
    let error = draw(&mut display.renderer).err().unwrap();
    assert_eq!(error.to_string(), "nested picture refused");
    let (update, skipped) = draw(&mut display.renderer).unwrap();
    assert_eq!(update.picture_quads, 1);
    assert_eq!(&skipped.pixels[..], &[0xff00ff00; 16]);
    let (_, drawn) = draw(&mut display.renderer).unwrap();
    assert_eq!(&drawn.pixels[..], &[0; 16]);
    let (_, copy) = draw(&mut (display.create_copy_renderer)()).unwrap();
    assert_eq!(&copy.pixels[..], &[0; 16]);
    assert_eq!(calls.load(Relaxed), 6);
    drop(display);
    assert_eq!(Arc::strong_count(&calls), 1);
}
