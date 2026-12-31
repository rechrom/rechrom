//! A single, full-damage PictureDrawQuad. The frame owns its root PaintRecord
//! until the synchronous sink finishes. No tile leases or surface IDs.
use super::*;
use paint::artifact::PaintArtifact;

use ::gfx::geometry::{Rect, RectF};
use viz_common::{
    compositor_render_pass::{CompositorRenderPass, FrameValueTypes, FrameValues},
    draw_quad::{QuadMaterial, RenderPassId},
    shared_image_format::SinglePlaneFormat,
    SoftwareFrameValues,
};

pub fn SharedRootPaintRecord(artifact: &Arc<PaintArtifact>) -> cc_paint::PaintRecord {
    paint::artifact::paint_property_tree::PropertyTreeState::WithRoot(|root| {
        paint::artifact::PaintRecordForArtifact(artifact, root)
    })
}

// Use the same pass geometry, effects and frame metadata as cc. A root
// recording is already in paint order. It needs no layer display list,
// spatial index, or conversion to tiled cc paint operations.
type RootPass = CompositorRenderPass<
    FrameValues<
        viz_common::FrameTransform,
        <SoftwareFrameValues as FrameValueTypes>::FrameFilters,
        <SoftwareFrameValues as FrameValueTypes>::FramePath,
        <SoftwareFrameValues as FrameValueTypes>::FrameCopyRequest,
        cc_paint::PaintRecord,
    >,
>;

/// A full-damage root picture for the synchronous frame sink.
pub type SnapshotFrame = SubmittedFrame<RootPass>;

/// Build a single root picture for the requested physical viewport.
/// The widget submits the frame to the same sink as the built-in compositor.
pub trait SnapshotFrameBuilder {
    fn build_frame(
        &self,
        artifact: &Arc<paint::artifact::PaintArtifact>,
        width: u32,
        height: u32,
        scale: f64,
    ) -> io::Result<SnapshotFrame>;
}

#[derive(Default)]
pub struct SnapshotCompositor;

impl FrameTarget<'_> {
    pub fn submit(mut self, frame: SnapshotFrame) -> io::Result<RenderUpdate> {
        self.SubmitFrame((), frame)
    }
}

impl<T: SnapshotFrameBuilder> ICompositorEngine for T {
    fn Composite(
        &self,
        _client: &dyn LayerTreeViewDelegate,
        artifact: &Arc<paint::artifact::PaintArtifact>,
        target: FrameTarget<'_>,
    ) -> io::Result<RenderUpdate> {
        let frame = self.build_frame(artifact, target.width, target.height, target.scale)?;
        target.submit(frame)
    }
}

impl SnapshotFrameBuilder for SnapshotCompositor {
    fn build_frame(
        &self,
        artifact: &Arc<paint::artifact::PaintArtifact>,
        width: u32,
        height: u32,
        scale: f64,
    ) -> io::Result<SnapshotFrame> {
        let viewport = InitialCompositorViewport(width, height, scale, true)?;
        let output = Rect::FromXYWH(0, 0, viewport.size.width(), viewport.size.height());
        // Layout already applied its zoom to the recorded coordinates.
        let zoom = artifact
            .resources
            .as_ref()
            .map_or(1.0, |r| r.layout_zoom_factor);
        let contents_scale = (scale / zoom) as f32;
        if output.IsEmpty() || !contents_scale.is_finite() || contents_scale <= 0. {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid snapshot viewport",
            ));
        }
        let mut pass = Box::new(RootPass::new(1));
        pass.SetNew(RenderPassId(1), output, output, &Default::default());
        pass.has_transparent_background = false;
        let shared = pass.AppendSharedQuadState();
        let state = pass.SharedQuadStateMutable(shared);
        state.quad_layer_rect = output;
        state.visible_quad_layer_rect = output;
        let quad = pass.CreateAndAppendPictureDrawQuad();
        let record = SharedRootPaintRecord(artifact);
        pass.PictureDrawQuadSetNew(
            quad,
            shared,
            output,
            output,
            true,
            RectF::FromXYWH(0., 0., width as f32, height as f32),
            false,
            output,
            contents_scale,
            Default::default(),
            Some(Arc::new(record)),
            Default::default(),
        );
        let mut frame = SubmittedFrame::default();
        frame.metadata.device_scale_factor = viewport.device_scale_factor;
        frame.metadata.page_scale_factor = viewport.page_scale_factor;
        frame.metadata.visible_viewport_size = output.size();
        frame.metadata.is_software = true;
        frame.render_pass_list.push(pass);
        Ok(frame)
    }
}

impl FrameSink for FrameTarget<'_> {
    type Surface = ();
    type Pass = RootPass;
    type Ack = RenderUpdate;

    fn SubmitFrame(&mut self, (): (), frame: SubmittedFrame<RootPass>) -> io::Result<RenderUpdate> {
        let invalid = || io::Error::new(io::ErrorKind::InvalidData, "expected one root picture");
        let [pass] = frame.render_pass_list.as_slice() else {
            return Err(invalid());
        };
        let [quad] = pass.quad_list.as_slice() else {
            return Err(invalid());
        };
        let QuadMaterial::Picture {
            display_item_list: Some(record),
            contents_scale,
            ..
        } = &quad.material
        else {
            return Err(invalid());
        };
        if !frame.resource_list.is_empty()
            || pass.output_rect != pass.damage_rect
            || pass.output_rect != Rect::FromXYWH(0, 0, self.width as i32, self.height as i32)
        {
            return Err(invalid());
        }
        let format = match self.format {
            PixelFormat::Rgba8888 => SinglePlaneFormat::RGBA_8888,
            PixelFormat::Bgra8888 => SinglePlaneFormat::BGRA_8888,
            PixelFormat::Bgrx8888 => SinglePlaneFormat::BGRX_8888,
        };
        raster::RasterizePaintOpsToTarget(
            record.ops(),
            record.resources().map(|resources| &**resources),
            self.width,
            self.height,
            f64::from(*contents_scale),
            self.pixels,
            format,
            self.stride,
        )?;
        Ok(RenderUpdate {
            direct_root_target: true,
            damage_pixels: self.width as usize * self.height as usize,
            ..Default::default()
        })
    }
}
