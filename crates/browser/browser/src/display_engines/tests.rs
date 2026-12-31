//! Exercise the renderer slots at the display's Viz transaction boundary.
use super::*;
use gfx::geometry::Size;
use renderer::{
    IDirectRendererEngine, IOcclusionEngine, IQuadOrderEngine, OcclusionCullStats, QuadSink,
    RenderUpdate,
};
use software_renderer::{PixelFormat, PixelStorage, RenderTarget};
use std::{cell::Cell, io, rc::Rc};
use viz::adapter::{
    AggregatedFrame, AggregatedRenderPass, Color4f, DeviceRect as Rect, SurfaceId,
    SurfacePlacement, VizOutput,
};
use viz_common::{
    draw_quad::{DrawQuad, QuadGeometry, QuadMaterial, RenderPassId},
    CompositorFrame, CompositorRenderPass,
};

fn frame(rect: Rect) -> CompositorFrame {
    let mut pass = CompositorRenderPass::default();
    pass.id = RenderPassId(1);
    pass.output_rect = rect;
    pass.damage_rect = rect;
    // Front red quad on the ordinary path, back blue quad in a BSP context.
    for (red, blue, sorting) in [(1., 0., 0), (0., 1., 1)] {
        let id = pass.AppendSharedQuadState();
        let state = pass.SharedQuadStateMutable(id);
        state.quad_layer_rect = rect;
        state.visible_quad_layer_rect = rect;
        state.sorting_context_id = sorting;
        pass.quad_list.push(DrawQuad {
            geometry: QuadGeometry {
                shared_quad_state: Some(id),
                rect,
                visible_rect: rect,
                needs_blending: false,
            },
            material: QuadMaterial::SolidColor {
                color: Color4f {
                    red,
                    green: 0.,
                    blue,
                    alpha: 1.,
                },
                force_anti_aliasing_off: false,
            },
        });
    }
    let mut frame = CompositorFrame::default();
    frame.metadata.frame_token = 1;
    frame.metadata.device_scale_factor = 1.;
    frame.render_pass_list.push(Box::new(pass));
    frame
}

fn target() -> RenderTarget {
    RenderTarget {
        width: 4,
        height: 2,
        row_stride: 4,
        format: PixelFormat::Rgba8888,
        framebuffer_damage: Rect::default(),
        pixels: PixelStorage::owned(vec![0; 8]),
    }
}

#[derive(Default)]
struct Calls {
    validated: Cell<usize>,
    draws: Cell<usize>,
    culls: Cell<usize>,
    walks: Cell<usize>,
}

struct Direct(DirectRendererEngine<SoftwareRenderer>, Rc<Calls>);

impl IDirectRendererEngine<RenderTarget> for Direct {
    fn ValidateTarget(&self, input: &VizOutput, target: &RenderTarget) -> io::Result<Size> {
        let size = self.0.ValidateTarget(input, target)?;
        self.1.validated.set(self.1.validated.get() + 1);
        Ok(size)
    }

    fn DrawFrame(
        &mut self,
        input: &VizOutput,
        viewport: Size,
        target: RenderTarget,
    ) -> io::Result<(RenderUpdate, RenderTarget)> {
        assert_eq!(self.1.culls.get(), self.1.draws.get() + 1);
        self.1.draws.set(self.1.draws.get() + 1);
        self.0.DrawFrame(input, viewport, target)
    }
}

struct HalfVisible(Rc<Calls>);
impl IOcclusionEngine for HalfVisible {
    fn RemoveOverdrawQuads(&mut self, frame: &mut AggregatedFrame) -> OcclusionCullStats {
        assert_eq!(self.0.validated.get(), self.0.culls.get() + 1);
        self.0.culls.set(self.0.culls.get() + 1);
        frame.render_pass_list[0].quad_list[0].geometry.visible_rect = Rect::FromXYWH(0, 0, 2, 2);
        OcclusionCullStats::default()
    }
}

struct Order(Rc<Calls>);
impl IQuadOrderEngine for Order {
    fn DrawQuads(
        &mut self,
        input: &VizOutput,
        pass: &AggregatedRenderPass,
        scissor: Rect,
        draw: &mut QuadSink<'_>,
    ) -> io::Result<()> {
        assert!(std::ptr::eq(pass, &input.Frame().RenderPasses()[0]));
        assert_eq!(pass.Quads()[0].geometry.visible_rect.width(), 2);
        self.0.walks.set(self.0.walks.get() + 1);
        let mut visited = Vec::new();
        QuadOrderEngine.DrawQuads(input, pass, scissor, &mut |index, clips| {
            visited.push(index);
            draw(index, clips)?;
            if self.0.walks.get() == 2 {
                // Fail inside the BSP walk, after binding and queuing a draw.
                return draw(pass.Quads().len(), None);
            }
            Ok(())
        })?;
        assert_eq!(visited, [1, 0]);
        Ok(())
    }
}

#[test]
fn renderer_reuses_supplied_stages_and_recovers_the_bound_target() {
    let mut display = DisplayEngines::new(Default::default());
    let calls = Rc::new(Calls::default());
    let direct = DirectRendererEngine::new(
        RendererSettings {
            partial_swap_enabled: true,
            ..Default::default()
        },
        SoftwareRenderer::default(),
        Box::new(Order(calls.clone())),
    );
    display.renderer = Box::new(RendererEngine::new(
        Box::new(HalfVisible(calls.clone())),
        Box::new(Direct(direct, calls.clone())),
    ));
    let rect = Rect::FromXYWH(0, 0, 4, 2);
    let surface_id = SurfaceId(1);
    let placements = [SurfacePlacement {
        surface_id,
        destination: rect,
    }];
    display.viz.SubmitFrame(surface_id, frame(rect)).unwrap();
    let mut input = display.viz.Aggregate(rect, &placements).unwrap();
    let invalid = RenderTarget {
        row_stride: 1,
        ..target()
    };
    assert!(display.renderer.Render(&mut input, invalid).is_err());
    assert_eq!(calls.culls.get(), 0);

    let first = target();
    let storage = first.pixels.as_ptr();
    let (_, output) = display.renderer.Render(&mut input, first).unwrap();
    assert_eq!(storage, output.pixels.as_ptr());
    let row = [0xff0000ff, 0xff0000ff, 0xffff0000, 0xffff0000];
    assert_eq!(&output.pixels[..4], &row);
    display.viz.DidDraw(input);

    // The independent copy must see the unmodified surface and its own
    // default culler. Its draw cannot consume window damage.
    let mut copy = display.viz.AggregateForCopy(surface_id, rect).unwrap();
    let (_, image) = (display.create_copy_renderer)()
        .Render(&mut copy, target())
        .unwrap();
    assert!(image.pixels.iter().all(|&p| p == 0xff0000ff));
    let mut idle = display.viz.Aggregate(rect, &placements).unwrap();
    let (update, mut retained) = display.renderer.Render(&mut idle, output).unwrap();
    assert_eq!(update.passes, 0);
    assert_eq!(calls.walks.get(), 1);
    display.viz.DidDraw(idle);

    let mut repair = display.viz.Aggregate(rect, &placements).unwrap();
    retained.framebuffer_damage = Rect::FromXYWH(0, 0, 1, 1);
    let result = display.renderer.Render(&mut repair, retained);
    assert_eq!(result.err().unwrap().kind(), io::ErrorKind::InvalidData);
    // No DidDraw on failure. Even with zero Viz and framebuffer damage,
    // the same instance must unbind the failed target and repaint both rows.
    let mut retry = display.viz.Aggregate(rect, &placements).unwrap();
    assert_eq!(retry.DamagePixels(), 0);
    let (_, restored) = display.renderer.Render(&mut retry, target()).unwrap();
    assert_eq!(&restored.pixels[4..], &row);
    display.viz.DidDraw(retry);
    assert_eq!((calls.culls.get(), calls.walks.get()), (4, 3));
    assert_eq!(calls.draws.get(), 4);
    drop(display);
    assert_eq!(Rc::strong_count(&calls), 1);
}

#[test]
fn merged_and_bypassed_video_share_one_sampler_and_lease() {
    use gfx::geometry::RectF;
    use image_resource::{
        ImageOrientation, VideoColorMatrix, VideoColorPrimaries, VideoColorRange, VideoColorSpace,
        VideoFrameResource, VideoPixelFormat, VideoTransferFunction,
    };
    use software_renderer::IVideoSamplingEngine;
    use std::sync::{Arc, Weak};
    use viz_common::raster_resource_lease::RasterResourceLease;

    struct Sampler {
        calls: Rc<Cell<usize>>,
        original: Weak<dyn RasterResourceLease>,
    }
    impl IVideoSamplingEngine for Sampler {
        fn Sample(&mut self, lease: &dyn RasterResourceLease, output: Size) -> io::Result<Vec<u8>> {
            let original = self.original.upgrade().unwrap();
            assert!(std::ptr::addr_eq(lease, original.as_ref()));
            let call = self.calls.get() + 1;
            self.calls.set(call);
            let expected = if call == 1 || call == 4 {
                Size::new(2, 1)
            } else {
                Size::new(4, 2)
            };
            assert_eq!(output, expected);
            let mut pixels = VideoSamplingEngine.Sample(lease, output)?;
            if call == 2 {
                // A truncated result must fail before Skia reads the image.
                pixels.pop();
            } else {
                for pixel in pixels.chunks_exact_mut(4) {
                    pixel[0] = 255;
                }
            }
            Ok(pixels)
        }
    }

    let raster = raster::RasterEngine::new(93, 0, Default::default());
    let resource = raster
        .CreateImmutableVideoTransferableResource(&VideoFrameResource {
            width: 2,
            height: 1,
            orientation: ImageOrientation::kDefault,
            format: VideoPixelFormat::Nv12,
            color_space: VideoColorSpace {
                primaries: VideoColorPrimaries::Bt709,
                transfer: VideoTransferFunction::Bt709Apple,
                matrix: VideoColorMatrix::Bt709,
                range: VideoColorRange::Limited,
            },
            y_stride: 2,
            uv_stride: 2,
            y_plane: Arc::new(vec![16, 16]),
            uv_plane: Arc::new(vec![16, 114]),
        })
        .unwrap();
    let original = Arc::downgrade(&resource.RasterReadLease().unwrap());
    let calls = Rc::new(Cell::new(0));
    let mut display = DisplayEngines::new(Default::default());
    display.renderer = display_renderer(SoftwareRenderer::new(
        Default::default(),
        Box::new(Sampler {
            calls: calls.clone(),
            original: original.clone(),
        }),
    ));

    let child = SurfaceId(2);
    let parent = SurfaceId(1);
    let source = Rect::FromXYWH(0, 0, 2, 1);
    let output = Rect::FromXYWH(0, 0, 4, 2);
    let placements = [SurfacePlacement {
        surface_id: parent,
        destination: output,
    }];
    let surface = |bounds, token| {
        let mut frame = CompositorFrame::default();
        frame.metadata.frame_token = token;
        frame.metadata.device_scale_factor = 1.;
        let mut pass = CompositorRenderPass::new(1);
        pass.id = RenderPassId(1);
        pass.output_rect = bounds;
        pass.damage_rect = bounds;
        let id = pass.AppendSharedQuadState();
        let state = pass.SharedQuadStateMutable(id);
        state.quad_layer_rect = bounds;
        state.visible_quad_layer_rect = bounds;
        frame.render_pass_list.push(Box::new(pass));
        (frame, id)
    };
    let (mut video, id) = surface(source, 1);
    video.render_pass_list[0].AppendTextureQuad(
        id,
        source,
        source,
        false,
        resource.id,
        RectF::FromXYWH(0., 0., 1., 1.),
        true,
        Color4f::default(),
        false,
        false,
        true,
        true,
    );
    video.resource_list.push(resource);
    display.viz.SubmitFrame(child, video).unwrap();
    // Viz merges the child at 1:1. Scaling the same surface preserves its
    // pass, so the software renderer can sample directly at device size.
    let embed = |token, bounds| {
        let (mut frame, id) = surface(output, token);
        frame.render_pass_list[0].AppendSurfaceQuad(
            id,
            bounds,
            bounds,
            false,
            viz::adapter::VizEngine::RuntimeSurfaceRange(child),
            Color4f::default(),
            true,
            false,
            true,
        );
        frame
    };

    display.viz.SubmitFrame(parent, embed(1, source)).unwrap();
    let mut merged = display.viz.Aggregate(output, &placements).unwrap();
    assert_eq!(merged.Frame().RenderPasses().len(), 1);
    let (_, first) = display.renderer.Render(&mut merged, target()).unwrap();
    assert_eq!(&first.pixels[..4], &[0xff0022ff, 0xff0022ff, 0, 0]);
    display.viz.DidDraw(merged);

    display.viz.SubmitFrame(parent, embed(2, output)).unwrap();
    let mut separate = display.viz.Aggregate(output, &placements).unwrap();
    assert_eq!(separate.Frame().RenderPasses().len(), 2);
    let failure = display.renderer.Render(&mut separate, first).err().unwrap();
    assert_eq!(failure.kind(), io::ErrorKind::InvalidData);
    drop(separate);
    let mut retry = display.viz.Aggregate(output, &placements).unwrap();
    let (update, result) = display.renderer.Render(&mut retry, target()).unwrap();
    assert_eq!(update.passes, 1);
    assert!(result.pixels.iter().all(|&p| p == 0xff0022ff));
    display.viz.DidDraw(retry);

    let mut copy = display.viz.AggregateForCopy(parent, output).unwrap();
    let (_, image) = (display.create_copy_renderer)()
        .Render(&mut copy, target())
        .unwrap();
    assert!(image.pixels.iter().all(|&p| p == 0xff002200));
    assert_eq!(calls.get(), 3);
    drop(copy);

    // Only parent opacity changed. The bypassed pass has no reusable
    // pixels, even though Viz reports no new damage from the video.
    let mut faded = embed(3, output);
    faded.render_pass_list[0].shared_quad_state_list[0].opacity = 0.5;
    display.viz.SubmitFrame(parent, faded).unwrap();
    let mut input = display.viz.Aggregate(output, &placements).unwrap();
    assert!(!input.Frame().RenderPasses()[0].has_damage_from_contributing_content);
    let (update, faded) = display.renderer.Render(&mut input, result).unwrap();
    assert_eq!(calls.get(), 4);
    assert_eq!(update.passes, 2);
    // A uniform source must stay uniform at the right and bottom edges.
    // Bilinear filtering there must never reach allocation padding.
    let first = faded.pixels[0];
    assert!((127..=128).contains(&(first & 0xff)));
    assert!(faded.pixels.iter().all(|&pixel| pixel == first));
    display.viz.DidDraw(input);
    drop(display);
    assert_eq!(Rc::strong_count(&calls), 1);
    assert!(original.upgrade().is_none());
}
