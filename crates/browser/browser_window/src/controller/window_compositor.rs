//! Browser compositor on the window presentation sequence. Chromium's
//! CompositorImpl::CreateLayerTreeHost (compositor_impl_android.cc:340-350)
//! owns a slim tree independently of the embedded renderer producers.
use crate::controller::{
    engine::Viewport,
    input_surface_routing::SurfaceRoute,
    page_presentation::BrowserRootFrame,
    touch_selection::{self, Handles},
};
use compositor::frame::SelectionBoundType;
use compositor::slim::{FrameSink, Layer, LayerTree};
use std::io;
use viz::adapter::{Color4f, DeviceRect, SurfaceId, SurfacePlacement, VizEngine};

fn color([red, green, blue, alpha]: [u8; 4]) -> Color4f {
    Color4f {
        red: f32::from(red) / 255.,
        green: f32::from(green) / 255.,
        blue: f32::from(blue) / 255.,
        alpha: f32::from(alpha) / 255.,
    }
}

pub(crate) struct WindowCompositor {
    tree: LayerTree,
    sink: FrameSink,
    root: Option<(SurfacePlacement, f32)>,
    background: BrowserRootFrame,
    background_changed: bool,
    placements: Vec<SurfacePlacement>,
    viewport: Option<Viewport>,
    pub(crate) selection: Option<(SurfaceRoute, Handles)>,
    images: Vec<(
        SelectionBoundType,
        gfx::geometry::Size,
        compositor::slim::UIResource,
    )>,
}

impl WindowCompositor {
    pub fn new(raster: std::sync::Arc<dyn browser::IRasterEngine>) -> Self {
        Self {
            tree: LayerTree::default(),
            sink: compositor::slim::FrameSink::new(raster),
            root: None,
            background: BrowserRootFrame::default(),
            background_changed: true,
            placements: Vec::new(),
            viewport: None,
            selection: None,
            images: Vec::new(),
        }
    }

    pub fn set_background(&mut self, background: &BrowserRootFrame) {
        if self.background != *background {
            self.background = background.clone();
            self.background_changed = true;
        }
    }

    fn handle_layers(&mut self, output: DeviceRect, viewport: Viewport) -> io::Result<()> {
        let mut clip = output;
        let mut layers = Vec::new();
        if let Some((route, handles)) = self.selection {
            let scale = viewport.scale;
            if route.document != crate::controller::TOOLBAR {
                clip = DeviceRect::FromXYWH(
                    0,
                    viewport.content_top() as i32,
                    viewport.width as i32,
                    viewport.content_pixels() as i32,
                );
            }
            for handle in handles.0.into_iter().flatten().filter(|h| h.visible) {
                let index = match self
                    .images
                    .iter()
                    .position(|(kind, _, _)| *kind == handle.kind)
                {
                    Some(index) => index,
                    None => {
                        let (size, bitmap) = touch_selection::bitmap(handle.kind, scale);
                        let resource = self.sink.create_ui_resource(size, &bitmap)?;
                        self.images.push((handle.kind, size, resource));
                        self.images.len() - 1
                    }
                };
                let (_, size, resource) = &self.images[index];
                let origin = handle.origin();
                let x = ((origin.x + route.origin.x) * scale).round() as i32;
                let y = ((origin.y + route.origin.y) * scale).round() as i32;
                layers.push(Layer::UIResource {
                    bounds: DeviceRect::FromXYWH(
                        x - clip.x(),
                        y - clip.y(),
                        size.width(),
                        size.height(),
                    ),
                    image: resource.clone(),
                    opacity: 1.,
                });
            }
        }
        self.tree.set_group(2, clip, layers);
        Ok(())
    }

    pub fn release_thumbnail(&mut self, viz: &mut dyn viz::adapter::engine::IVizEngine, surface: SurfaceId) {
        if let Some(resources) = viz.DestroySurface(surface) {
            self.sink.reclaim(resources);
        }
    }

    /// The thumbnail is an immutable slim UI resource. No layer in this
    /// tree references the tab surface or its frame sink.
    pub fn submit_thumbnail(
        &mut self,
        viz: &mut dyn viz::adapter::engine::IVizEngine,
        thumbnail: crate::controller::page_presentation::Thumbnail,
        pixels: &[u32],
    ) -> io::Result<()> {
        let bounds = DeviceRect::FromXYWH(0, 0, thumbnail.width as i32, thumbnail.height as i32);
        let image = self.sink.create_ui_resource(bounds.size(), bytemuck::cast_slice(pixels))?;
        let mut tree = LayerTree::default();
        tree.set_viewport(bounds, 1., Color4f::default());
        tree.set_group(0, bounds, vec![Layer::UIResource { bounds, image, opacity: 1. }]);
        let frame = tree.generate_frame(&mut self.sink, Default::default())
            .ok_or_else(|| io::Error::other("empty thumbnail"))?;
        let submission = viz.SubmitFrame(thumbnail.surface, frame).map_err(io::Error::other)?;
        self.sink.reclaim(submission.returned_resources);
        Ok(())
    }

    pub fn release(&mut self, viz: &mut dyn viz::adapter::engine::IVizEngine) {
        if let Some((root, _)) = self.root.take() {
            if let Some(resources) = viz.DestroySurface(root.surface_id) {
                self.sink.reclaim(resources);
            }
        }
    }

    pub fn submit(
        &mut self,
        viz: &mut dyn viz::adapter::engine::IVizEngine,
        next_surface: &mut u64,
        output: DeviceRect,
        viewport: Viewport,
        handles: Option<(SurfaceRoute, Handles)>,
        placements: &[SurfacePlacement],
        id: compositor::frame::BeginFrameId,
    ) -> io::Result<SurfacePlacement> {
        let scale = viewport.scale as f32;
        if self.root.is_some_and(|(_, old_scale)| scale != old_scale) {
            self.images.clear();
        }
        let resize = self
            .root
            .is_none_or(|(root, old_scale)| root.destination != output || old_scale != scale);
        if resize {
            self.release(viz);
            let surface_id = SurfaceId(*next_surface);
            *next_surface = next_surface.wrapping_add(1).max(1);
            self.root = Some((
                SurfacePlacement {
                    surface_id,
                    destination: output,
                },
                scale,
            ));
        }
        let (root, _) = self.root.unwrap();
        if resize || self.background_changed {
            self.tree
                .set_viewport(output, scale, color(self.background.background_color));
            let backdrops = self
                .background
                .solid_color_quads
                .iter()
                .rev()
                .map(|quad| {
                    let r = quad.destination;
                    Layer::SolidColor {
                        bounds: DeviceRect::FromXYWH(r.x, r.y, r.width as i32, r.height as i32),
                        color: color(quad.color),
                    }
                })
                .collect();
            self.tree.set_group(0, output, backdrops);
            self.background_changed = false;
        }
        if resize || self.placements != placements {
            self.placements.clear();
            self.placements.extend_from_slice(placements);
            // Only top-level placements belong here. BrowserRoot already
            // embeds its WebContents and popup Surfaces in the UI Page.
            let surfaces = placements
                .iter()
                .map(|placement| Layer::Surface {
                    bounds: placement.destination,
                    range: VizEngine::RuntimeSurfaceRange(placement.surface_id),
                })
                .collect();
            self.tree.set_group(1, output, surfaces);
        }
        if self.viewport != Some(viewport) || self.selection != handles {
            self.viewport = Some(viewport);
            self.selection = handles;
            self.handle_layers(output, viewport)?;
        }
        if let Some(frame) = self.tree.generate_frame(&mut self.sink, id) {
            let submission = viz
                .SubmitFrame(root.surface_id, frame)
                .map_err(|error| io::Error::other(error.to_string()))?;
            self.sink.reclaim(submission.returned_resources);
            if resize {
                viz.SetRootSurface(root.surface_id);
            }
            browser_tracing::instant(
                "frame",
                "Window.RootFrameSubmitted",
                &[("id", id.sequence_number as f64)],
            );
        }
        Ok(root)
    }
}

#[test]
fn window_thumbnails_use_the_supplied_raster_and_release_it() {
    use crate::controller::page_presentation::Thumbnail;
    use std::sync::Arc;
    let mut display = browser::DisplayEngines::new(Default::default());
    let bounds = DeviceRect::FromXYWH(0, 0, 2, 2);
    let mut uploads = Vec::new();
    for (command_buffer, pixel) in [(801, 0xffff0000), (802, 0xff00ff00)] {
        let engine: Arc<dyn browser::IRasterEngine> = Arc::new(browser::RasterEngine::new(
            command_buffer,
            Default::default(),
            Default::default(),
        ));
        let owner = Arc::downgrade(&engine);
        let mut window = WindowCompositor::new(engine);
        let surface = SurfaceId(command_buffer);
        window
            .submit_thumbnail(
                display.viz.as_mut(),
                Thumbnail {
                    surface,
                    width: 2,
                    height: 2,
                },
                &[pixel; 4],
            )
            .unwrap();
        let frame = display.viz.AggregateForCopy(surface, bounds).unwrap();
        let upload = frame
            .Frame()
            .RenderPasses()
            .iter()
            .flat_map(|pass| pass.Quads())
            .find_map(|quad| frame.TransferableResource(quad.resource_id()))
            .unwrap();
        assert_eq!(upload.sync_token.command_buffer_id, command_buffer);
        let allocation = upload.shared_image.RasterAllocationId();
        window.release_thumbnail(display.viz.as_mut(), surface);
        drop(window);
        assert!(owner.upgrade().is_none());
        uploads.push((allocation, pixel, frame));
    }
    // Both producers allocated the same local id. Viz holds each original
    // lease, even after both surfaces and both producers are gone.
    assert_eq!(uploads[0].0, uploads[1].0);
    for (_, pixel, mut frame) in uploads {
        let (_, target) = display
            .renderer
            .Render(
                &mut frame,
                software_renderer::RenderTarget {
                    width: 2,
                    height: 2,
                    row_stride: 2,
                    format: software_renderer::PixelFormat::Bgra8888,
                    pixels: software_renderer::PixelStorage::owned(vec![0; 4]),
                    framebuffer_damage: bounds,
                },
            )
            .unwrap();
        assert_eq!(&target.pixels[..], &[pixel; 4]);
    }
}
