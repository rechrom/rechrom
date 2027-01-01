//! Page compositor output transported to the window-owned Viz service.
use interaction::input_events::Offset;
use platform::{display::DisplayProperties, host::window::DragRegion};
use base_containers::FlatMap;
use browser::page::{PageChildCompositorFrame, PageCompositorFrame, PageReturnedResource};
use std::{io, sync::Arc, time::Instant};
pub type Document = (u64, u64);
pub const BROWSER_ROOT: Document = (0, 0);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceRoute {
    pub document: Document,
    pub origin: Offset,
}

impl SurfaceRoute {
    pub fn local(&self, point: Offset) -> Offset {
        Offset {
            x: point.x - self.origin.x,
            y: point.y - self.origin.y,
        }
    }

}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    /// Reserved logical height in the root viewport. Child surfaces have no inset.
    pub toolbar_height: u32,
    pub toolbar_at_bottom: bool,
    pub width: u32,
    pub height: u32,
    pub scale: f64,
}

impl Viewport {
    /// A Page widget has no browser toolbar of its own.
    pub fn widget(self) -> Self {
        Self {
            toolbar_height: 0,
            toolbar_at_bottom: false,
            ..self
        }
    }

    /// Overlay widgets cover the page, including the area under floating controls.
    pub fn overlay(self) -> Self {
        Self {
            height: self.page_pixels(),
            ..self.widget()
        }
    }

    pub fn overlay_origin(self) -> Offset {
        Offset {
            x: 0.,
            y: self.content_top_dip(),
        }
    }

    pub fn virtual_display(self) -> DisplayProperties {
        let rect = platform::display::ScreenRect::new(
            0,
            0,
            self.logical_width().round() as i32,
            (f64::from(self.height) / self.scale).round() as i32,
        );
        DisplayProperties {
            screen: platform::display::ScreenInfo::new(rect, self.scale),
            safe_area: None,
        }
    }

    /// CLI and DevTools sizes describe the content in CSS pixels. Round the
    /// two surfaces separately so the content gets the exact requested size.
    pub fn for_content(width: u32, height: u32, scale: f64, toolbar_height: u32) -> Self {
        let mut root = Self {
            width: (f64::from(width) * scale).round() as u32,
            height: (f64::from(height) * scale).round() as u32,
            scale,
            toolbar_height,
            toolbar_at_bottom: false,
        };
        root.height = root.height.saturating_add(root.toolbar_pixels());
        root
    }
    pub fn toolbar_dip(self) -> f64 {
        f64::from(self.toolbar_height)
    }
    pub fn toolbar_pixels(self) -> u32 {
        (self.toolbar_dip() * self.scale).round() as u32
    }
    pub fn content_top(self) -> u32 {
        if self.toolbar_at_bottom {
            0
        } else {
            self.toolbar_pixels()
        }
    }
    pub fn content_top_dip(self) -> f64 {
        if self.toolbar_at_bottom {
            0.0
        } else {
            self.toolbar_dip()
        }
    }
    pub fn toolbar_top(self) -> u32 {
        if self.toolbar_at_bottom {
            self.content_pixels()
        } else {
            0
        }
    }
    pub fn logical_width(self) -> f64 {
        f64::from(self.width) / self.scale
    }
    pub fn content_pixels(self) -> u32 {
        self.height.saturating_sub(self.toolbar_pixels()).max(1)
    }
    /// Bottom controls float over the document. Its frame extends under
    /// the controls while the visible viewport stops above them.
    pub fn page_pixels(self) -> u32 {
        if self.toolbar_at_bottom {
            self.height
        } else {
            self.content_pixels()
        }
    }
    pub fn content_height(self) -> f64 {
        f64::from(self.content_pixels()) / self.scale
    }
    pub fn changes_visual_properties(self, current: Self) -> bool {
        self.valid() && self != current
    }

    pub fn valid(self) -> bool {
        self.width > 0
            && self.height > self.toolbar_pixels()
            && self.scale.is_finite()
            && self.scale > 0.0
            && u64::from(self.width) * u64::from(self.height) <= 64 * 1024 * 1024
    }
}


#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResizeProvenance {
    pub id: u64,
    pub queued_at: Instant,
    pub samples: usize,
}
impl ResizeProvenance {
    pub fn merge(&mut self, next: Self) {
        if next.queued_at < self.queued_at {
            self.id = next.id;
            self.queued_at = next.queued_at;
        }
        self.samples = self.samples.saturating_add(next.samples);
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContentFrameProvenance {
    pub sequence: u64,
    pub recording_revision: u64,
    /// The compositor BeginMainFrame whose effects were consumed before this
    /// Page output was produced. This is the cross-sequence equivalent of
    /// Chromium's DataForCommit ownership boundary.
    pub main_frame_epoch: u64,
    /// Last impl scroll callback incorporated by this Page output.
    pub compositor_scroll_sequence: u64,
    /// Latest browser-owned mutation applied before this Page frame was
    /// produced. The root embedder uses this only as a commit fence; the Page
    /// still owns and renders its normal live state.
    pub embedder_revision: u64,
    /// App-owned live-resize transaction represented by this content frame.
    pub resize: Option<ResizeProvenance>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameProvenance {
    pub document: Document,
    pub content: Option<ContentFrameProvenance>,
}
impl FrameProvenance {
    pub(super) fn trace_fields(self, sequence: u64) -> [(&'static str, f64); 7] {
        [
            ("present_sequence", sequence as f64),
            ("tab_id", self.document.0 as f64),
            ("document_generation", self.document.1 as f64),
            ("has_content", self.content.is_some() as u8 as f64),
            ("content_sequence", self.content.map_or(0, |c| c.sequence) as f64),
            ("content_recording_revision", self.content.map_or(0, |c| c.recording_revision) as f64),
            ("compositor_scroll_sequence", self.content.map_or(0, |c| c.compositor_scroll_sequence) as f64),
        ]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Thumbnail {
    pub surface: viz::adapter::SurfaceId,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Copy)]
pub enum SurfaceUpdate {
    Available(viz::adapter::SurfaceId),
    Evicted(viz::adapter::SurfaceId),
    Thumbnail(Thumbnail),
}

pub type SurfaceChanged = Arc<dyn Fn(SurfaceUpdate) + Send + Sync>;

/// Submission facts shared by the scheduler and Display. They can run on
/// different sequences, so each checks the frame against its own last surface.
#[derive(Clone, Copy)]
pub(super) struct SurfaceInfo {
    pub id: compositor::frame::LocalSurfaceId,
    pub viewport: Viewport,
    pub revision: Option<u64>,
}

/// DelegatedFrameHost retains the newest available generation of the same
/// tab until its replacement commits. A different tab is never a fallback.
pub(super) fn selected_surface<T>(
    surfaces: &FlatMap<Document, T>,
    requested: Document,
    available: impl Fn(&T) -> bool,
) -> Option<Document> {
    if surfaces.get(&requested).is_some_and(&available) {
        return Some(requested);
    }
    surfaces.iter().rev().find_map(|(&doc, surface)| {
        (doc.0 == requested.0 && available(surface)).then_some(doc)
    })
}

/// A Page's move-only FrameSink submission. The window display owns the sole
/// Viz/Renderer service and returns resources to this Page's compositor.
pub struct PageFrame {
    pub selection_changed: Arc<dyn Fn(crate::Handles) + Send + Sync>,
    pub provenance: FrameProvenance,
    pub viewport: Viewport,
    /// Chromium CompositorFrameMetadata::is_handling_interaction. Viz carries
    /// this through aggregation so the platform presenter can apply its
    /// native interaction-frame presentation policy.
    pub is_handling_interaction: bool,
    /// Delegated child surfaces referenced by `frame`. Display submits these
    /// under their producer-allocated public identities before the parent
    /// frame reaches Viz; they are never independent root-scene placements.
    pub child_frames: Vec<PageChildCompositorFrame>,
    pub frame: PageCompositorFrame,
    pub reclaim: Arc<dyn Fn(Vec<PageReturnedResource>) + Send + Sync>,
    /// Delegated immutable media frames are not registered in the parent cc
    /// ResourceProvider. Keep their return route separate so a coincident
    /// numeric ResourceId cannot retire a parent tile.
    pub child_reclaim: Arc<dyn Fn(Vec<PageReturnedResource>) + Send + Sync>,
    /// Ordered updates from Display for this document incarnation.
    pub surface_changed: SurfaceChanged,
    /// Browser-side VisualProperties ACK on a new LocalSurfaceId, before
    /// activation and independent of the display's swap acknowledgement.
    pub visual_properties_ack: Arc<dyn Fn() + Send + Sync>,
    pub presentation_feedback:
        Arc<dyn Fn(browser::page::PageFramePresentationFeedback) + Send + Sync>,
}
impl PageFrame {
    /// A late frame is harmless. A malformed frame must return its resources
    /// and report the error on the Display sequence.
    pub(super) fn surface_info(&self, previous: Option<SurfaceInfo>) -> io::Result<Option<SurfaceInfo>> {
        let id = self.frame.local_surface_id;
        let root = self.frame.frame.render_pass_list.last()
            .ok_or_else(|| io::Error::other("compositor frame has no root render pass"))?;
        if let Some(old) = previous {
            if old.id.embed_token == id.embed_token && !id.IsSameOrNewerThan(&old.id) {
                return Ok(None);
            }
            if id == old.id && (root.output_rect.width(), root.output_rect.height())
                != (old.viewport.width as i32, old.viewport.height as i32)
            {
                return Err(io::Error::other(
                    "CompositorFrame dimensions changed without a new LocalSurfaceId",
                ));
            }
        }
        Ok(Some(SurfaceInfo {
            id,
            viewport: self.viewport,
            revision: self.provenance.content.map(|c| c.embedder_revision),
        }))
    }

    pub(crate) fn Reclaim(&self, resources: Vec<PageReturnedResource>) {
        if !resources.is_empty() {
            (self.reclaim)(resources);
        }
    }

    /// Return every resource in a frame that never crossed the external Viz
    /// submission boundary, including delegated child frames.
    pub(crate) fn ReclaimAll(&self) {
        let resources = self
            .frame
            .frame
            .resource_list
            .iter()
            .map(|resource| resource.ToReturnedResource())
            .collect::<Vec<_>>();
        self.Reclaim(resources);
        let child_resources = self
            .child_frames
            .iter()
            .flat_map(|child| {
                child
                    .frame
                    .resource_list
                    .iter()
                    .map(|resource| resource.ToReturnedResource())
            })
            .collect::<Vec<_>>();
        if !child_resources.is_empty() {
            (self.child_reclaim)(child_resources);
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}
impl DeviceRect {
    pub fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
}
#[derive(Clone, PartialEq)]
pub struct Placement {
    pub document: Document,
    pub destination: DeviceRect,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BrowserRootSolidColorQuad {
    pub destination: DeviceRect,
    pub color: [u8; 4],
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowserRootFrame {
    pub background_color: [u8; 4],
    /// Front-to-back, matching CompositorRenderPass::quad_list ordering.
    pub solid_color_quads: Vec<BrowserRootSolidColorQuad>,
}
impl Default for BrowserRootFrame {
    fn default() -> Self {
        Self {
            background_color: [255; 4],
            solid_color_quads: Vec::new(),
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct Scene {
    /// Focused, visible widget permitted to show and hit-test handles.
    pub selection_target: Option<SurfaceRoute>,
    pub viewport: Viewport,
    /// BrowserView-owned pixels that exist independently of renderer-owned
    /// toolbar and WebContents Surfaces. Keeping them in the root frame makes
    /// resize fallback gutters participate in Viz damage and color handling.
    pub browser_root: BrowserRootFrame,
    /// Only these roots are placed by the window. Descendant geometry
    /// and stacking live in the embedding Page's compositor frame.
    pub placements: Vec<Placement>,
    /// WebContents provenance excludes browser controls and overlay widgets.
    pub active_document: Option<Document>,
    pub embedded: Vec<(Document, viz::adapter::SurfaceId)>,
    pub live_documents: Vec<Document>,
    /// Only hidden primary WebContents can lose their delegated frame.
    pub background_documents: Vec<Document>,
    pub tab_switcher_open: bool,
    pub metadata: Vec<DragRegion>,
    /// Exact browser UI revision belonging to this root commit.
    ///
    /// A minimum revision fence is insufficient: the toolbar Page can finish
    /// the next mutation before this Scene reaches Display, which would pair
    /// new browser UI with the previous tab Surface for one frame.
    pub root_revision: u64,
}

impl Scene {
    pub(super) fn accepts_revision(&self, document: Document, revision: u64) -> bool {
        document.0 != 0 || revision == self.root_revision
    }

    /// Keep active navigation fallbacks even if their document has retired.
    pub(super) fn retired_surfaces<T>(
        &self,
        surfaces: &FlatMap<Document, T>,
        available: impl Fn(&T) -> bool,
    ) -> Vec<Document> {
        surfaces.keys().copied().filter(|doc| {
            !self.live_documents.contains(doc) && !self.visible_documents().any(|visible| {
                visible.0 == doc.0 && selected_surface(surfaces, visible, &available) == Some(*doc)
            })
        }).collect()
    }

    pub fn visible_documents(&self) -> impl Iterator<Item = Document> + '_ {
        self.placements.iter().map(|p| p.document)
            .chain(self.embedded.iter().map(|&(document, _)| document))
    }
}
