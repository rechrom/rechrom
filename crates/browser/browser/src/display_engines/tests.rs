//! Exercise the renderer slots at the display's Viz transaction boundary.
use super::*;
use gfx::geometry::Size;
use renderer::{
    DirectRendererEngine, OcclusionEngine, RenderPassPlanningEngine, QuadOrderEngine,
    IDirectRendererEngine, IOcclusionEngine, IQuadOrderEngine, OcclusionCullStats, QuadSink,
    RenderUpdate,
};
use software_renderer::{
    PicturePlaybackEngine, PixelFormat, PixelStorage, RenderPassFilterEngine, RenderTarget, VideoSamplingEngine,
};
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
        Box::new(RenderPassPlanningEngine),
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

    let raster = raster::RasterEngine::new(93, Default::default(), Default::default());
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
        Box::new(PicturePlaybackEngine::default()),
        Box::new(RenderPassFilterEngine::default()),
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

    // Turning off bypass must force a real backing even at full opacity.
    let settings = RendererSettings {
        disable_render_pass_bypassing: true,
        ..Default::default()
    };
    let mut unmerged = RendererEngine::new(
        Box::new(OcclusionEngine::new(
            settings.occlusion_culler_settings.clone(),
        )),
        Box::new(DirectRendererEngine::new(
            settings,
            SoftwareRenderer::default(),
            Box::new(RenderPassPlanningEngine),
            Box::new(QuadOrderEngine),
        )),
    );
    let mut copy = display.viz.AggregateForCopy(parent, output).unwrap();
    let (update, _) =
        renderer::IRendererEngine::Render(&mut unmerged, &mut copy, target()).unwrap();
    assert_eq!(update.passes, 2);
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

#[test]
fn failed_pass_discards_filtered_pixels_and_replays_the_same_picture() {
    use gfx::geometry::{RectF, Vector2dF};
    use layerize::host::CreateMainHostParams;
    use paint::artifact::cc::paint::filter_operation::FilterOperation;
    use renderer::{IRenderPassPlanningEngine, PassDamage, RenderPassRequirements};
    use software_renderer::{
        Backdrop, Foreground, IPicturePlaybackEngine, IRenderPassFilterEngine, PassBacking,
        PictureList, PicturePlayback, RasterTarget,
    };
    use std::{
        cell::RefCell,
        collections::BTreeMap,
        sync::{Arc, Weak},
    };

    type Events = Rc<RefCell<Vec<&'static str>>>;
    struct Planner(Events);
    impl IRenderPassPlanningEngine for Planner {
        fn CalculateRenderPassRequirements(
            &mut self,
            pass: &AggregatedRenderPass,
            root: bool,
            settings: &RendererSettings,
        ) -> RenderPassRequirements {
            assert!(!root, "this display draws its root into the host target");
            self.0.borrow_mut().push("plan");
            let mut req =
                RenderPassPlanningEngine.CalculateRenderPassRequirements(pass, root, settings);
            req.size = Size::new(8, 4);
            req
        }

        fn ComputeScissorRectForRenderPass(
            &mut self,
            input: &VizOutput,
            pass: &AggregatedRenderPass,
            damage: PassDamage,
        ) -> Rect {
            self.0.borrow_mut().push(match damage {
                PassDamage::Root { .. } => "root",
                PassDamage::Child { .. } => "child",
            });
            RenderPassPlanningEngine.ComputeScissorRectForRenderPass(input, pass, damage)
        }
    }

    struct Pictures(Events, Weak<PictureList>, PicturePlaybackEngine);
    impl IPicturePlaybackEngine for Pictures {
        fn Replay(
            &mut self,
            target: &mut RasterTarget<'_>,
            picture: PicturePlayback<'_>,
        ) -> io::Result<()> {
            assert!(std::ptr::eq(self.1.as_ptr(), picture.list));
            self.0.borrow_mut().push("picture");
            self.2.Replay(target, picture)?;
            target.clear(0xff00ff00).unwrap();
            Ok(())
        }
    }

    struct Filters(Events, RenderPassFilterEngine, bool);
    impl IRenderPassFilterEngine for Filters {
        fn RetainBackdrops(&mut self, req: &BTreeMap<RenderPassId, RenderPassRequirements>) {
            assert_eq!(req.len(), 1);
            assert_eq!(req.values().next().unwrap().size, Size::new(8, 4));
            self.0.borrow_mut().push("retain");
            self.1.RetainBackdrops(req);
        }

        fn ClearBackdrops(&mut self) {
            self.0.borrow_mut().push("clear");
            self.1.ClearBackdrops();
        }

        fn ApplyImageFilter(
            &mut self,
            request: Foreground<'_>,
        ) -> io::Result<Option<(PassBacking, Rect)>> {
            assert_eq!(request.source.unwrap().rect().size(), Size::new(8, 4));
            self.0.borrow_mut().push("filter");
            let result = self.1.ApplyImageFilter(request)?;
            if std::mem::take(&mut self.2) {
                return Err(io::Error::other("injected filter failure"));
            }
            Ok(result)
        }

        fn DrawBackdropFilter(
            &mut self,
            target: &mut RasterTarget<'_>,
            update: &mut RenderUpdate,
            request: Backdrop<'_>,
        ) -> io::Result<()> {
            self.0.borrow_mut().push("backdrop");
            self.1.DrawBackdropFilter(target, update, request)
        }
    }

    let params = CreateMainHostParams(&Default::default()).unwrap();
    use layerize::host::assembly::{IMainPaintEngine, MainPaintEngine, MainPaintInit};
    let services = MainPaintEngine::default()
        .CreatePaintServices(MainPaintInit {
            features: params.paint_features,
            diagnostics: params.paint_diagnostics,
            allocator: Default::default(),
        })
        .unwrap();
    let mut list = services.CcServices().CreateDisplayItemList();
    list.Finalize();
    let list = Arc::new(list);
    let events = Events::default();
    let backend = SoftwareRenderer::new(
        Box::new(Pictures(
            events.clone(),
            Arc::downgrade(&list),
            PicturePlaybackEngine::default(),
        )),
        Box::new(Filters(
            events.clone(),
            RenderPassFilterEngine::default(),
            true,
        )),
        Box::new(VideoSamplingEngine),
    );
    let settings = RendererSettings {
        partial_swap_enabled: true,
        ..Default::default()
    };
    let culler = OcclusionEngine::new(settings.occlusion_culler_settings.clone());
    let direct = DirectRendererEngine::new(
        settings,
        backend,
        Box::new(Planner(events.clone())),
        Box::new(QuadOrderEngine),
    );
    let mut display = DisplayEngines::new(Default::default());
    display.renderer = Box::new(RendererEngine::new(Box::new(culler), Box::new(direct)));

    let rect = Rect::FromXYWH(0, 0, 4, 2);
    let surface_id = SurfaceId(1);
    let placements = [SurfacePlacement {
        surface_id,
        destination: rect,
    }];
    let submit = |token| {
        let mut input = frame(rect);
        input.metadata.frame_token = token;
        let child = &mut input.render_pass_list[0];
        child.has_damage_from_contributing_content = true;
        if token == 1 {
            child
                .filters
                .Append(&FilterOperation::CreateOpacityFilter(1.));
        } else {
            child
                .backdrop_filters
                .Append(&FilterOperation::CreateBlurFilter(1.));
        }
        child.quad_list.truncate(1);
        child.quad_list[0].material = QuadMaterial::Picture {
            tex_coord_rect: RectF::from(rect),
            content_rect: rect,
            nearest_neighbor: false,
            contents_scale: 1.,
            image_animation_map: Default::default(),
            display_item_list: Some(list.clone()),
            raster_inducing_scroll_offsets: Default::default(),
        };
        let mut root = frame(rect).render_pass_list.pop().unwrap();
        root.id = RenderPassId(2);
        root.quad_list.truncate(1);
        root.quad_list[0].material = QuadMaterial::CompositorRenderPass {
            render_pass_id: child.id,
            mask_resource_id: Default::default(),
            mask_uv_rect: Default::default(),
            mask_texture_size: Default::default(),
            filters_scale: Vector2dF::new(1., 1.),
            filters_origin: Default::default(),
            force_anti_aliasing_off: true,
            backdrop_filter_quality: 1.,
            intersects_damage_under: true,
        };
        input.render_pass_list.push(root);
        input
    };
    display.viz.SubmitFrame(surface_id, submit(1)).unwrap();
    let mut failed = display.viz.Aggregate(rect, &placements).unwrap();
    let err = display
        .renderer
        .Render(&mut failed, target())
        .err()
        .unwrap();
    assert_eq!(err.to_string(), "injected filter failure");
    assert_eq!(
        events.take(),
        ["plan", "retain", "child", "picture", "root", "filter", "clear"]
    );
    drop(failed);

    for (token, action) in [(1, "filter"), (2, "backdrop")] {
        if token == 2 {
            display.viz.SubmitFrame(surface_id, submit(token)).unwrap();
        }
        let mut input = display.viz.Aggregate(rect, &placements).unwrap();
        let (update, image) = display.renderer.Render(&mut input, target()).unwrap();
        assert_eq!(
            events.take(),
            ["plan", "retain", "child", "picture", "root", action]
        );
        assert_eq!(update.picture_quads, 1);
        assert!(
            image.pixels.iter().all(|&p| p == 0xff00ff00),
            "{:?}",
            &image.pixels[..]
        );
        display.viz.DidDraw(input);
    }
    drop(display);
    assert_eq!(Rc::strong_count(&events), 1);
    assert_eq!(Arc::strong_count(&list), 1);
}
