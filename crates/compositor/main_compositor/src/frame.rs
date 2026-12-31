//! The borrowed target, viewport and the frame submission protocol.
use super::*;
use compositor_tree::geometry::Size as CompositorSize;
use compositor_values::compositor_config::CompositorViewportState;

/// Vertical insets in device pixels. Permanent controls bound the layout
/// viewport. Temporary occlusion only reduces the visible viewport inside it.
/// See WebViewImpl::ResizeWithBrowserControls (web_view_impl.cc:1422-1485).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ViewportInsets {
    pub top: u32,
    pub bottom: u32,
    pub occluded: u32,
}

impl ViewportInsets {
    pub fn layout_height(self, surface_height: u32) -> u32 {
        surface_height
            .saturating_sub(self.top)
            .saturating_sub(self.bottom)
            .max(1)
    }

    pub fn visible_height(self, layout_height: i32) -> i32 {
        (layout_height - self.occluded.min(i32::MAX as u32) as i32).max(0)
    }
}

/// The widget state of a `width`x`height`@`scale` viewport before the first
/// artifact (Blink's initial VisualProperties). A value, independent of any
/// Page.
pub fn InitialCompositorViewport(
    width: u32,
    height: u32,
    scale: f64,
    visible: bool,
) -> io::Result<CompositorViewportState> {
    if !scale.is_finite() || scale <= 0.0 || scale > f32::MAX as f64 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "viewport scale must be positive",
        ));
    }
    Ok(CompositorViewportState {
        size: CompositorSize::new(
            i32::try_from(width).map_err(|_| {
                io::Error::new(io::ErrorKind::InvalidInput, "viewport width is too large")
            })?,
            i32::try_from(height).map_err(|_| {
                io::Error::new(io::ErrorKind::InvalidInput, "viewport height is too large")
            })?,
        ),
        device_scale_factor: scale as f32,
        page_scale_factor: 1.0,
        min_page_scale_factor: 1.0,
        max_page_scale_factor: 1.0,
        visible,
    })
}

/// The same recording can be reused with a different viewport or updated
/// in place. Layerization and presentation track their own last success.
pub(super) struct ArtifactKey {
    artifact: std::sync::Weak<paint::artifact::PaintArtifact>,
    revision: u64,
    viewport: (u32, u32, u64),
}

impl ArtifactKey {
    pub(super) fn new(artifact: &Artifact, width: u32, height: u32, scale: f64) -> Self {
        Self {
            artifact: Arc::downgrade(artifact),
            revision: artifact.recording_revision,
            viewport: (width, height, scale.to_bits()),
        }
    }

    pub(super) fn matches(&self, artifact: &Artifact, width: u32, height: u32, scale: f64) -> bool {
        self.viewport == (width, height, scale.to_bits())
            && self.revision == artifact.recording_revision
            && self
                .artifact
                .upgrade()
                .is_some_and(|old| Arc::ptr_eq(&old, artifact))
    }

    pub(super) fn viewport(&self) -> (u32, u32, f64) {
        let (width, height, scale) = self.viewport;
        (width, height, f64::from_bits(scale))
    }
}

/// Physical pixel dimensions and row stride. The compositor cannot retain
/// the embedder's storage after Composite returns.
pub struct FrameTarget<'a> {
    pub width: u32,
    pub height: u32,
    pub scale: f64,
    pub pixels: &'a mut [u32],
    pub format: PixelFormat,
    pub stride: usize,
}

/// Both frame producers move a CompositorFrame into their sink. The pass
/// determines the picture payload. Only retained surfaces need generations
/// and resource returns, so the sink supplies both types.
pub type SubmittedFrame<P> = viz_common::compositor_render_pass::CompositorFrame<
    viz_common::CompositorFrameMetadata,
    P,
    viz_common::TransferableResource,
>;

pub trait FrameSink {
    type Surface;
    type Pass;
    type Ack;

    fn SubmitFrame(
        &mut self,
        surface: Self::Surface,
        frame: SubmittedFrame<Self::Pass>,
    ) -> io::Result<Self::Ack>;
}
