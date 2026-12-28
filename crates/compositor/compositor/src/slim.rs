//! Window-side subset of cc/slim. No Page, display or raster worker lives
//! here. Children are in paint order, quads are emitted front to back.
//! Source: cc/slim/layer_tree.h:40-87, layer_tree_impl.cc:469-479,525-622.
use crate::{CompositorFrame, CompositorRenderPass, TransferableResource};
use cc_raster::ui_resource::{HostUISharedImageUsage, UiRasterServices};
use gfx::{
    color4f::Color4f,
    color_space::RasterColorSpace,
    geometry::{Rect, RectF, Size},
};
use std::{collections::BTreeMap, io, sync::Arc};
use viz_common::{
    begin_frame::BeginFrameId,
    draw_quad::{QuadMaterial, RenderPassId},
    returned_resource::RasterReturnedResource,
    shared_image_format::SinglePlaneFormat,
    surfaces::SurfaceRange,
    transferable_resource::RasterResourceSource,
};

/// Immutable, premultiplied BGRA. The tree and the sink's outstanding
/// exports each retain the backing until their respective last use.
#[derive(Clone)]
pub struct UIResource(TransferableResource);
impl PartialEq for UIResource {
    fn eq(&self, other: &Self) -> bool {
        self.0.id == other.0.id && self.0.sync_token == other.0.sync_token
    }
}

/// Bounds and clips are in device pixels of the enclosing group. Groups
/// translate and clip descendants. Opacity belongs to individual leaves.
#[derive(PartialEq)]
pub enum Layer {
    Group {
        bounds: Rect,
        children: Vec<Layer>,
    },
    SolidColor {
        bounds: Rect,
        color: Color4f,
    },
    Surface {
        bounds: Rect,
        range: SurfaceRange,
    },
    UIResource {
        bounds: Rect,
        image: UIResource,
        opacity: f32,
    },
}

impl Layer {
    fn bounds(&self) -> Rect {
        match self {
            Self::Group { bounds, .. }
            | Self::SolidColor { bounds, .. }
            | Self::Surface { bounds, .. }
            | Self::UIResource { bounds, .. } => *bounds,
        }
    }

    // cc/slim/layer_tree_impl.cc:525-622, cc/slim/surface_layer.cc:139-165,
    // cc/slim/ui_resource_layer.cc:86-122.
    fn append(
        &self,
        parent: Rect,
        clip: Rect,
        frame: &mut CompositorFrame,
        pass: &mut CompositorRenderPass,
    ) {
        let mut target = self.bounds();
        target.Offset(parent.x(), parent.y());
        let mut visible = target;
        visible.Intersect(clip);
        if visible.IsEmpty() {
            return;
        }
        if let Self::Group { children, .. } = self {
            for child in children.iter().rev() {
                child.append(target, visible, frame, pass);
            }
            return;
        }
        let rect = Rect::FromXYWH(0, 0, target.width(), target.height());
        visible.Offset(-target.x(), -target.y());
        let shared = pass.AppendSharedQuadState();
        let state = pass.SharedQuadStateMutable(shared);
        state
            .quad_to_target_transform
            .transform_mut()
            .PostTranslate(target.x() as f32, target.y() as f32);
        state.quad_layer_rect = rect;
        state.visible_quad_layer_rect = visible;
        state.clip_rect = Some(clip);
        match self {
            Self::SolidColor { color, .. } => {
                state.are_contents_opaque = color.alpha >= 1.;
                let material = QuadMaterial::SolidColor {
                    color: *color,
                    force_anti_aliasing_off: true,
                };
                let quad = pass.AppendMaterial(material.clone());
                pass.SetQuad(quad, shared, rect, visible, color.alpha < 1., material);
            }
            Self::Surface { range, .. } => {
                frame.metadata.referenced_surfaces.push(*range);
                // The embedder supplies the actual pixel extent of the selected
                // surface, including the old size during a resize fallback.
                pass.AppendSurfaceQuad(
                    shared,
                    rect,
                    visible,
                    true,
                    *range,
                    Color4f::default(),
                    true,
                    false,
                    true,
                );
            }
            Self::UIResource { image, opacity, .. } => {
                state.opacity = opacity.clamp(0., 1.);
                let id = image.0.id;
                if !frame.resource_list.iter().any(|r| r.id == id) {
                    frame.resource_list.push(image.0.clone());
                }
                pass.AppendTextureQuad(
                    shared,
                    rect,
                    visible,
                    true,
                    id,
                    RectF::FromXYWH(0., 0., 1., 1.),
                    true,
                    Color4f::default(),
                    false,
                    false,
                    false,
                    false,
                );
            }
            Self::Group { .. } => unreachable!(),
        }
    }
}

/// One sink per window. UI ids are local to this producer, never looked
/// up in a Page's resource provider. Source: cc/slim/frame_sink_impl.cc:
/// 263-282,335-374 (resource returns and PrepareSendToParent).
pub struct FrameSink {
    raster: Arc<dyn UiRasterServices>,
    exports: BTreeMap<u32, (TransferableResource, i32)>,
    token: u32,
}
impl FrameSink {
    pub fn new(raster: Arc<dyn UiRasterServices>) -> Self {
        Self {
            raster,
            exports: BTreeMap::new(),
            token: 0,
        }
    }

    pub fn create_ui_resource(&self, size: Size, pixels: &[u8]) -> io::Result<UIResource> {
        let mut usage = HostUISharedImageUsage::DISPLAY_READ;
        usage |= HostUISharedImageUsage::CPU_WRITE_ONLY;
        let shared_image = self
            .raster
            .CreateSharedImageWithPixels(
                SinglePlaneFormat::BGRA_8888,
                size,
                &RasterColorSpace::CreateSRGB(),
                usage,
                "slim::UIResource",
                pixels,
            )
            .ok_or_else(|| io::Error::other("slim UI resource allocation failed"))?;
        Ok(UIResource(TransferableResource {
            id: shared_image.RasterAllocationId(),
            source: RasterResourceSource::Ui,
            sync_token: shared_image.creation_sync_token(),
            shared_image,
            synchronization_type: Default::default(),
        }))
    }

    pub fn reclaim(&mut self, resources: Vec<RasterReturnedResource>) {
        for returned in resources {
            let (resource, outstanding) = self
                .exports
                .get_mut(&returned.id.0)
                .expect("returned resource belongs to this window");
            resource
                .shared_image
                .UpdateDestructionSyncToken(&returned.sync_token);
            *outstanding -= returned.count;
            assert!(*outstanding >= 0);
            if *outstanding == 0 {
                self.exports.remove(&returned.id.0);
            }
        }
    }

    fn prepare(&mut self, frame: &mut CompositorFrame, id: BeginFrameId) {
        self.token = self.token.wrapping_add(1).max(1);
        frame.metadata.frame_token = self.token;
        frame.metadata.begin_frame_ack.frame_id = id;
        frame.metadata.begin_frame_ack.has_damage = true;
        for resource in &frame.resource_list {
            self.exports
                .entry(resource.id.0)
                .or_insert_with(|| (resource.clone(), 0))
                .1 += 1;
        }
    }
}

/// Retained layer groups in back-to-front order. Only changed groups are
/// replaced. Unchanged child Surface references survive independent Page frames.
#[derive(Default)]
pub struct LayerTree {
    viewport: Rect,
    scale: f32,
    background: Color4f,
    groups: Vec<Layer>,
    damage: Rect,
}
impl LayerTree {
    pub fn set_viewport(&mut self, viewport: Rect, scale: f32, background: Color4f) {
        if (self.viewport, self.scale, self.background) != (viewport, scale, background) {
            self.viewport = viewport;
            self.scale = scale;
            self.background = background;
            self.damage = viewport;
        }
    }

    pub fn set_group(&mut self, index: usize, bounds: Rect, children: Vec<Layer>) {
        let replacement = Layer::Group { bounds, children };
        if self.groups.get(index) == Some(&replacement) {
            return;
        }
        // Damage both old and new bounds, including removed layers.
        // Source: cc/slim/layer_tree_impl.cc ProcessDamageForRenderPass.
        let mut invalidate = |layer: &Layer| {
            if let Layer::Group { bounds, children } = layer {
                for child in children {
                    let mut area = child.bounds();
                    area.Offset(bounds.x(), bounds.y());
                    area.Intersect(*bounds);
                    self.damage.Union(area);
                }
            }
        };
        if let Some(old) = self.groups.get(index) {
            invalidate(old);
        }
        invalidate(&replacement);
        if index >= self.groups.len() {
            self.groups.resize_with(index + 1, || Layer::Group {
                bounds: Rect::default(),
                children: Vec::new(),
            });
        }
        self.groups[index] = replacement;
    }

    pub fn generate_frame(
        &mut self,
        sink: &mut FrameSink,
        id: BeginFrameId,
    ) -> Option<CompositorFrame> {
        let mut damage = std::mem::take(&mut self.damage);
        damage.Intersect(self.viewport);
        if damage.IsEmpty() {
            return None;
        }
        let mut frame = CompositorFrame::default();
        frame.metadata.device_scale_factor = self.scale;
        frame.metadata.root_background_color = self.background;
        let mut pass = Box::<CompositorRenderPass>::default();
        pass.id = RenderPassId(1);
        pass.output_rect = self.viewport;
        pass.damage_rect = damage;
        pass.has_transparent_background = self.background.alpha < 1.;
        for group in self.groups.iter().rev() {
            group.append(self.viewport, self.viewport, &mut frame, &mut pass);
        }
        if self.background.alpha > 0. {
            Layer::SolidColor {
                bounds: self.viewport,
                color: self.background,
            }
            .append(self.viewport, self.viewport, &mut frame, &mut pass);
        }
        frame.render_pass_list.push(pass);
        sink.prepare(&mut frame, id);
        Some(frame)
    }
}
