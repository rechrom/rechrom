//! Exercise the renderer slots at the display's Viz transaction boundary.
use super::*;
use gfx::geometry::Size;
use renderer::{
    IDirectRendererEngine, IOcclusionEngine, IQuadOrderEngine, OcclusionCullStats, QuadSink,
    RenderUpdate,
};
use renderer_skia::{PixelFormat, PixelStorage, RenderTarget};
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

struct Direct(DirectRendererEngine<RendererSkiaBackend>, Rc<Calls>);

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
        RendererSkiaBackend::default(),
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
