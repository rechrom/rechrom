//! VideoFrameSubmitter (third_party/blink/renderer/platform/graphics/
//! video_frame_submitter.cc at 6c1d401fcca5e1b0030563a90c2f2bba168e0c15) and
//! the per-element SurfaceLayerBridge it feeds
//! (third_party/blink/renderer/platform/graphics/surface_layer_bridge.cc).
//!
//! WebMediaPlayerImpl hands each new frame to its VideoFrameCompositor,
//! whose submitter turns it into a CompositorFrame for the video's own child
//! Surface (VideoFrameSubmitter::SubmitFrame ->
//! VideoFrameResourceProvider::AppendQuads with VideoResourceUpdater's
//! TransferableResource). The parent frame embeds that Surface through a
//! cc::SurfaceLayer, which the Paint artifact names as a ForeignLayer.
//!
//! The embedder supplies the three things that are not the submitter's own
//! (`VideoFrameSubmitterClient`): the immutable TransferableResource of a
//! frame (VideoResourceUpdater over the raster resource provider), the
//! SurfaceLayer created through the main LayerTreeHost, and the child
//! Surface's CompositorFrameSink.
use gfx::{
    color4f::Color4f,
    geometry::{Rect, RectF, Size},
};
use image_resource::VideoFrameResource;
use std::{cell::RefCell, collections::HashMap, io};

/// The services a VideoFrameSubmitter uses that belong to its embedder.
// Kept: embedder service (VideoResourceUpdater, SurfaceLayerBridge's
// cc::SurfaceLayer and the child viz::mojom::CompositorFrameSink).
pub trait VideoFrameSubmitterClient {
    /// The ForeignLayer handle of the video's cc::SurfaceLayer.
    type Layer: Clone;
    /// VideoResourceUpdater::ObtainFrameResource: the immutable
    /// TransferableResource of `frame` (one multiplanar SharedImage).
    fn CreateVideoTransferableResource(
        &self,
        frame: &VideoFrameResource,
    ) -> io::Result<viz_common::TransferableResource>;
    /// SurfaceLayerBridge::CreateSurfaceLayer: a cc::SurfaceLayer, created
    /// through the main LayerTreeHost, embedding the child Surface
    /// `surface_id` and stretching it to the layer bounds
    /// (surface_layer_bridge.cc:126-143).
    fn CreateSurfaceLayer(&self, surface_id: u64) -> Self::Layer;
    /// CompositorFrameSink::SubmitCompositorFrame of the child Surface
    /// `surface_id`.
    fn SubmitCompositorFrame(
        &self,
        surface_id: u64,
        frame: viz_common::CompositorFrame,
    ) -> io::Result<()>;
}

/// One media element's VideoFrameSubmitter with its SurfaceLayer.
struct VideoFrameSubmitter<L> {
    surface_id: u64,
    // The natural size the Surface was allocated for: a new size allocates
    // a new Surface (VideoFrameSubmitter::OnReceivedContextProvider /
    // frame size change -> GenerateNewSurfaceId).
    frame_size: (u32, u32),
    layer: L,
    // viz::FrameTokenGenerator of this submitter.
    frame_token: u32,
}

/// The VideoFrameSubmitters of one Document's media elements, by element
/// node identity.
pub struct VideoFrameSubmitters<L> {
    submitters: RefCell<HashMap<u64, VideoFrameSubmitter<L>>>,
}

impl<L> Default for VideoFrameSubmitters<L> {
    fn default() -> Self {
        Self {
            submitters: RefCell::new(HashMap::new()),
        }
    }
}

impl<L: Clone> VideoFrameSubmitters<L> {
    pub fn IsEmpty(&self) -> bool {
        self.submitters.borrow().is_empty()
    }

    /// WebMediaPlayerImpl::Repaint -> VideoFrameCompositor ->
    /// VideoFrameSubmitter::SubmitFrame for the element `node_id`: allocates
    /// the child Surface and its SurfaceLayer on the first frame or a natural
    /// size change, submits the frame to that Surface and returns the
    /// ForeignLayer Paint records for the element.
    pub fn PublishVideoFrame<C>(
        &self,
        node_id: u64,
        video: &VideoFrameResource,
        client: &C,
    ) -> io::Result<L>
    where
        C: VideoFrameSubmitterClient<Layer = L> + ?Sized,
    {
        let frame_size = (video.width, video.height);
        let replace_surface = self
            .submitters
            .borrow()
            .get(&node_id)
            .is_none_or(|current| current.frame_size != frame_size);
        if replace_surface {
            let surface_id = NewVideoSurfaceId()?;
            // The client call runs outside the submitter map borrow.
            let layer = client.CreateSurfaceLayer(surface_id);
            self.submitters.borrow_mut().insert(
                node_id,
                VideoFrameSubmitter {
                    surface_id,
                    frame_size,
                    layer,
                    frame_token: 0,
                },
            );
        }
        let resource = client.CreateVideoTransferableResource(video)?;
        let (surface_id, layer, frame_token) = {
            let mut submitters = self.submitters.borrow_mut();
            let submitter = submitters
                .get_mut(&node_id)
                .expect("video frame submitter was created");
            submitter.frame_token = submitter.frame_token.wrapping_add(1).max(1);
            (
                submitter.surface_id,
                submitter.layer.clone(),
                submitter.frame_token,
            )
        };
        let frame = BuildVideoCompositorFrame(video, resource, frame_token)?;
        client.SubmitCompositorFrame(surface_id, frame)?;
        Ok(layer)
    }

    /// The element left the Document or its player was destroyed
    /// (VideoFrameSubmitter destruction releases the Surface).
    pub fn Remove(&self, node_id: u64) {
        self.submitters.borrow_mut().remove(&node_id);
    }
}

/// A process-unique child Surface identity in the video namespace: the
/// upper half of the 64-bit SurfaceId space below 2^63, disjoint from the
/// widgets' Surfaces.
fn NewVideoSurfaceId() -> io::Result<u64> {
    const VIDEO_SURFACE_NAMESPACE: u64 = 1_u64 << 32;
    static NEXT_VIDEO_SURFACE: std::sync::atomic::AtomicU64 =
        std::sync::atomic::AtomicU64::new(VIDEO_SURFACE_NAMESPACE);
    let raw = NEXT_VIDEO_SURFACE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if raw < VIDEO_SURFACE_NAMESPACE || raw >= (1_u64 << 63) {
        return Err(io::Error::other("video SurfaceId namespace exhausted"));
    }
    Ok(raw)
}

/// VideoFrameSubmitter::SubmitFrame (video_frame_submitter.cc): one root
/// render pass, one opaque texture quad over the frame's natural size
/// (VideoFrameResourceProvider::AppendQuads ->
/// VideoResourceUpdater::AppendQuad, media/renderers/
/// video_resource_updater.cc), the frame's TransferableResource, and the
/// metadata of a video Surface.
fn BuildVideoCompositorFrame(
    video: &VideoFrameResource,
    resource: viz_common::TransferableResource,
    frame_token: u32,
) -> io::Result<viz_common::CompositorFrame> {
    let width =
        i32::try_from(video.width).map_err(|_| io::Error::other("video frame width overflow"))?;
    let height = i32::try_from(video.height)
        .map_err(|_| io::Error::other("video frame height overflow"))?;
    let rect = Rect::FromXYWH(0, 0, width, height);
    let mut pass = viz_common::CompositorRenderPass::new(1);
    pass.id = viz_common::draw_quad::RenderPassId(1);
    pass.output_rect = rect;
    pass.damage_rect = rect;
    pass.has_damage_from_contributing_content = true;
    pass.has_transparent_background = false;
    let shared = pass.AppendSharedQuadState();
    {
        let state = pass.SharedQuadStateMutable(shared);
        state.quad_layer_rect = rect;
        state.visible_quad_layer_rect = rect;
        state.are_contents_opaque = true;
        state.opacity = 1.0;
    }
    pass.AppendTextureQuad(
        shared,
        rect,
        rect,
        false,
        viz_common::ResourceId(resource.id.0),
        RectF::FromXYWH(0.0, 0.0, 1.0, 1.0),
        true,
        Color4f::default(),
        false,
        false,
        true,
        true,
    );
    let mut frame = viz_common::CompositorFrame::default();
    frame.metadata.device_scale_factor = 1.0;
    frame.metadata.page_scale_factor = 1.0;
    frame.metadata.may_contain_video = true;
    frame.metadata.frame_token = frame_token;
    frame.metadata.visible_viewport_size = Size::new(width, height);
    frame.metadata.root_background_color = Color4f {
        red: 0.0,
        green: 0.0,
        blue: 0.0,
        alpha: 1.0,
    };
    frame.render_pass_list.push(Box::new(pass));
    frame.resource_list.push(resource);
    Ok(frame)
}
