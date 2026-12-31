//! Display placements and the owned Viz-to-Renderer transaction.
pub use crate::{
    frame::AggregatedFrame,
    pass::{AggregatedRenderPass, SharedQuadState, Transform},
};
pub use gfx::color4f::Color4f;
use std::{collections::BTreeMap, sync::Arc};
use surface_data::SurfaceId;
use viz_common::{
    draw_quad::RenderPassId, raster_resource_lease::RasterResourceLease,
    transferable_resource::RasterTransferableResource, ResourceId,
};
pub type DeviceRect = gfx::geometry::Rect;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SurfacePlacement {
    pub surface_id: SurfaceId,
    pub destination: DeviceRect,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DisplayRootSolidColorQuad {
    pub destination: DeviceRect,
    pub color: Color4f,
}
#[derive(Clone, Debug, PartialEq)]
pub struct DisplayRootFrame {
    pub background_color: Color4f,
    /// Front-to-back, matching AggregatedRenderPass quad ordering.
    pub solid_color_quads: Vec<DisplayRootSolidColorQuad>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct DrawReceipt(pub(crate) Vec<(SurfaceId, u64)>);

#[derive(Clone, Copy)]
pub struct RootPresentation {
    pub pass_id: u64,
    pub destination: DeviceRect,
}

/// The sole Viz-to-Renderer interface. Chromium's AggregatedFrame remains a
/// pure display value; resource resolution and draw acknowledgement stay
/// opaque capabilities owned by this Engine output transaction.
pub struct VizOutput {
    pub(crate) frame: AggregatedFrame,
    pub(crate) resources: BTreeMap<u32, DisplayResource>,
    pub(crate) receipt: DrawReceipt,
    pub(crate) roots: Vec<RootPresentation>,
    pub(crate) output_rect: DeviceRect,
    pub(crate) output_damage_rects: Vec<DeviceRect>,
}

/// Viz's imported display resource. Chromium's DisplayResourceProvider keeps
/// the complete TransferableResource in ChildResource rather than projecting
/// it immediately to CPU pixels (display_resource_provider.h:250-300). The
/// optional immutable lease pins the current software snapshot; a GPU-backed
/// SharedImage remains present even when no host mapping exists.
pub struct DisplayResource {
    pub transferable: RasterTransferableResource,
    pub read_lease: Option<Arc<dyn RasterResourceLease>>,
}

impl VizOutput {
    /// Build the draw transaction without copying resource leases or passes.
    pub fn from_parts(
        frame: AggregatedFrame,
        resources: BTreeMap<u32, DisplayResource>,
        submissions: Vec<(SurfaceId, u64)>,
        roots: Vec<RootPresentation>,
        output_rect: DeviceRect,
        output_damage_rects: Vec<DeviceRect>,
    ) -> Self {
        Self {
            frame,
            resources,
            receipt: DrawReceipt(submissions),
            roots,
            output_rect,
            output_damage_rects,
        }
    }

    pub fn submissions(&self) -> &[(SurfaceId, u64)] {
        &self.receipt.0
    }

    pub fn roots(&self) -> &[RootPresentation] {
        &self.roots
    }

    pub fn Frame(&self) -> &AggregatedFrame {
        &self.frame
    }
    /// Display-stage mutation performed after aggregation and before drawing.
    /// Chromium's Display owns this interval and uses it for occlusion culling.
    pub fn FrameMut(&mut self) -> &mut AggregatedFrame {
        &mut self.frame
    }
    pub fn Resource(&self, id: ResourceId) -> Option<Arc<dyn RasterResourceLease>> {
        self.resources.get(&id.0)?.read_lease.clone()
    }
    /// Complete imported resource for GPU renderer/image-context creation.
    /// Renderer packages receive the SharedImage and its synchronization type
    /// without gaining access to the producer's pool, tile or compositor.
    pub fn TransferableResource(&self, id: ResourceId) -> Option<&RasterTransferableResource> {
        self.resources
            .get(&id.0)
            .map(|resource| &resource.transferable)
    }
    pub fn RootDestination(&self, id: RenderPassId) -> Option<DeviceRect> {
        self.roots
            .iter()
            .find(|root| root.pass_id == id.0)
            .map(|root| root.destination)
    }
    pub fn OutputRect(&self) -> DeviceRect {
        self.output_rect
    }
    pub fn DamagePixels(&self) -> usize {
        self.frame
            .RenderPasses()
            .iter()
            .map(|pass| {
                let damage = pass.DamageRect();
                damage.width().max(0) as usize * damage.height().max(0) as usize
            })
            .sum()
    }
    pub fn OutputDamageRect(&self) -> DeviceRect {
        self.output_damage_rects
            .iter()
            .copied()
            .fold(DeviceRect::default(), |mut total, damage| {
                total.Union(damage);
                total
            })
    }
    pub fn OutputDamageRects(&self) -> &[DeviceRect] {
        &self.output_damage_rects
    }
}
