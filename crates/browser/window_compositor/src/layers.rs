//! Browser compositor on the window presentation sequence. Chromium's
//! CompositorImpl::CreateLayerTreeHost (compositor_impl_android.cc:340-350)
//! owns a slim tree independently of the embedded renderer producers.
use crate::{BrowserRootFrame, SurfaceRoute, Viewport};
use compositor::frame::{Selection, SelectionBound, SelectionBoundType, SelectionBoundType as Kind};
use interaction::input_events::Offset;
use compositor::slim::{FrameSink, Layer, LayerTree};
use std::io;
use viz::adapter::{Color4f, DeviceRect, SurfaceId, SurfacePlacement};

const DIAMETER: f64 = 18.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Handle {
    pub kind: Kind,
    pub visible: bool,
    tip: Offset,
    pub line: Offset,
}

impl Handle {
    fn from_bound(bound: &SelectionBound, to_dip: f64) -> Self {
        let tip = Offset {
            x: f64::from(bound.edge_end.x()) * to_dip,
            y: f64::from(bound.edge_end.y()) * to_dip,
        };
        let line = Offset {
            x: (tip.x + f64::from(bound.edge_start.x()) * to_dip) * 0.5,
            y: (tip.y + f64::from(bound.edge_start.y()) * to_dip) * 0.5,
        };
        Self {
            kind: bound.kind,
            visible: bound.visible,
            tip,
            line,
        }
    }

    pub fn origin(self) -> Offset {
        let inset = match self.kind {
            Kind::LEFT => DIAMETER,
            Kind::RIGHT => 0.,
            _ => DIAMETER * 0.5,
        };
        Offset {
            x: self.tip.x - inset,
            y: self.tip.y,
        }
    }

    // touch_handle.cc:177-193. Never steal a down in the text line above
    // the drawable. The contact ellipse can extend the hit area elsewhere.
    pub fn hit(self, point: Offset, radius: f64) -> bool {
        let origin = self.origin();
        let dx = (point.x - origin.x - DIAMETER * 0.5).abs() - DIAMETER * 0.5;
        let dy = point.y - origin.y - DIAMETER;
        point.y >= origin.y && dx.max(0.).hypot(dy.max(0.)) <= radius
    }

    pub fn distance(self, point: Offset) -> f64 {
        let origin = self.origin();
        (point.x - origin.x - DIAMETER * 0.5).hypot(point.y - origin.y - DIAMETER * 0.5)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Handles(pub [Option<Handle>; 2]);

impl Handles {
    // GetViewportSelection divides screen pixels by the cc raster scale.
    // Page::widget's artifact viewport has already folded layout zoom into
    // Paint, so that scale can differ from the window's physical DPR.
    pub fn from_selection(
        bounds: &Selection<SelectionBound>,
        raster_scale: f64,
        window_scale: f64,
    ) -> Self {
        let to_dip = raster_scale / window_scale;
        match bounds.start.kind {
            Kind::LEFT | Kind::RIGHT if matches!(bounds.end.kind, Kind::LEFT | Kind::RIGHT) => {
                Self([
                    Some(Handle::from_bound(&bounds.start, to_dip)),
                    Some(Handle::from_bound(&bounds.end, to_dip)),
                ])
            }
            Kind::CENTER => Self([Some(Handle::from_bound(&bounds.start, to_dip)), None]),
            _ => Self::default(),
        }
    }
}

// Android uses themed drawables (HandleViewResources.java:76-113). The
// portable embedder supplies a premultiplied teardrop at the device scale.
fn bitmap(kind: Kind, scale: f64) -> (gfx::geometry::Size, Vec<u8>) {
    let n = (DIAMETER * scale).round().clamp(1., 512.) as i32;
    let radius = n as f64 * 0.5;
    let mut pixels = Vec::with_capacity((n * n * 4) as usize);
    for y in 0..n {
        for x in 0..n {
            let dx = x as f64 + 0.5 - radius;
            let dy = y as f64 + 0.5 - radius;
            let corner = dy < 0.
                && match kind {
                    Kind::LEFT => dx > 0.,
                    Kind::RIGHT => dx < 0.,
                    _ => false,
                };
            let coverage = if corner {
                1.
            } else {
                (radius + 0.5 - dx.hypot(dy)).clamp(0., 1.)
            };
            pixels.extend([232., 106., 26., 255.].map(|v| (v * coverage).round() as u8));
        }
    }
    (gfx::geometry::Size::new(n, n), pixels)
}

fn color([red, green, blue, alpha]: [u8; 4]) -> Color4f {
    Color4f {
        red: f32::from(red) / 255.,
        green: f32::from(green) / 255.,
        blue: f32::from(blue) / 255.,
        alpha: f32::from(alpha) / 255.,
    }
}

pub(crate) struct WindowLayers {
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

impl WindowLayers {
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
            if route.document != crate::BROWSER_ROOT {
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
                        let (size, bitmap) = bitmap(handle.kind, scale);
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
        thumbnail: crate::scene::Thumbnail,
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
                    range: placement.surface_id.RuntimeRange(),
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
    use crate::scene::Thumbnail;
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
        let mut window = WindowLayers::new(engine);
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
                renderer::PixelTarget {
                    width: 2,
                    height: 2,
                    row_stride: 2,
                    format: renderer::PixelFormat::Bgra8888,
                    pixels: renderer::PixelStorage::owned(vec![0; 4]),
                    framebuffer_damage: bounds,
                },
            )
            .unwrap();
        assert_eq!(&target.pixels[..], &[pixel; 4]);
    }
}
