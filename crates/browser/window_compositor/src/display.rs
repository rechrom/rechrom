//! Final display compositor state with one Viz/Renderer service shared by all Pages.
use base_containers::{FlatMap, FlatSet};
use crate::{
    scene::{
        selected_surface, Document, FrameProvenance, PageFrame as SubmittedFrame, Scene, SurfaceChanged,
        SurfaceInfo, SurfaceUpdate, Thumbnail,
    },
    CopyOutputResult, CopyOutputTarget, Client,
    scene::Viewport,
    output::{self, DisplayTarget},
};
use browser::page::PageReturnedResource;
use crate::tabs::{FrameEvictionManager, thumbnail_size};
use renderer::{PixelFormat, PixelStorage, PixelTarget};
use viz::adapter::{DeviceRect, SurfaceId};
use platform::host::output::{FrameRequest, OutputSize, SoftwareFrame};
use std::{
    collections::VecDeque,
    io,
    sync::{mpsc, Arc},
    time::Instant,
};

pub(crate) enum Message {
    Visibility(bool),
    Redraw,
    Scene(Scene),
    Prepare {
        submitted: SubmittedFrame,
    },
    Submit {
        frame: crate::source::BeginFrame,
    },
    SwapAck(u64),
    CopyOutput {
        expected_viewport: Viewport,
        target: CopyOutputTarget,
        /// Page producers that must publish a newer main-frame transaction
        /// than the one currently resident in Display before this copy can
        /// read back the active root.
        fresh_documents: Vec<Document>,
        reply: mpsc::Sender<Result<CopyOutputResult, String>>,
    },
}
#[derive(Clone)]
struct PresentationParticipant {
    frame: viz::adapter::PresentedSurfaceFrame,
    notify: Arc<dyn Fn(browser::page::PageFramePresentationFeedback) + Send + Sync>,
}
struct PageSurface {
    surface_changed: SurfaceChanged,
    selection_changed: Arc<dyn Fn(crate::layers::Handles) + Send + Sync>,
    render_metadata: Option<Arc<compositor::frame::RenderFrameMetadata>>,
    surface: viz::adapter::SurfaceId,
    /// Public child identities embedded by this Page's active parent frame.
    /// They remain Viz-owned resources, not top-level Scene placements.
    child_surfaces: FlatSet<viz::adapter::SurfaceId>,
    local_surface_id: compositor::frame::LocalSurfaceId,
    viewport: Viewport,
    provenance: FrameProvenance,
    is_handling_interaction: bool,
    reclaim: Arc<dyn Fn(Vec<PageReturnedResource>) + Send + Sync>,
    child_reclaim: Arc<dyn Fn(Vec<PageReturnedResource>) + Send + Sync>,
    presentation_feedback: Arc<dyn Fn(browser::page::PageFramePresentationFeedback) + Send + Sync>,
}
impl PageSurface {
    fn info(&self) -> SurfaceInfo {
        SurfaceInfo {
            id: self.local_surface_id,
            viewport: self.viewport,
            revision: self.provenance.content.map(|c| c.embedder_revision),
        }
    }
}

struct PreparedDisplayFrame {
    presentation: Vec<PresentationParticipant>,
    output: SoftwareFrame,
    provenance: FrameProvenance,
    sequence: u64,
    viewport: Viewport,
    drag_regions: Vec<platform::host::window::DragRegion>,
    is_handling_interaction: bool,
}

struct PendingCopyOutput {
    expected_viewport: Viewport,
    target: CopyOutputTarget,
    minimum_main_frame_epochs: Vec<(Document, u64)>,
    reply: mpsc::Sender<Result<CopyOutputResult, String>>,
}

pub(crate) struct Display {
    target: DisplayTarget,
    visible: bool,
    viz: Box<dyn viz::adapter::engine::IVizEngine>,
    window: crate::layers::WindowLayers,
    renderer: browser::DisplayRenderer,
    readback: browser::DisplayReadback,
    create_copy_renderer: fn() -> browser::DisplayRenderer,
    pages: FlatMap<Document, PageSurface>,
    frames: FrameEvictionManager,
    thumbnails: FlatMap<Document, Thumbnail>,
    scene: Option<Scene>,
    pending: bool,
    prepared: Option<PreparedDisplayFrame>,
    sequence: u64,
    next_surface: u64,
    client: Client,
    capture_frames: bool,
    pending_swap: Option<u64>,
    last_rendered_placements: Option<Vec<viz::adapter::SurfacePlacement>>,
    last_presented_frame: Option<(Viewport, FrameProvenance)>,
    offscreen_frame_ready_notified: bool,
    pending_copy_outputs: VecDeque<PendingCopyOutput>,
}

impl Display {
    pub(crate) fn New(
        target: DisplayTarget,
        client: Client,
        config: crate::DisplayConfig,
        font_render: platform::font::FontRenderSettings,
        raster: browser::MemoryAllocator,
    ) -> Self {
        let engines = (config.display)(font_render);
        Self {
            target,
            visible: true,
            viz: engines.viz,
            window: crate::layers::WindowLayers::new((config.raster)(font_render, raster)),
            renderer: engines.renderer,
            readback: engines.readback,
            create_copy_renderer: engines.create_copy_renderer,
            pages: FlatMap::new(),
            frames: FrameEvictionManager::new(config.max_saved_frames),
            thumbnails: FlatMap::new(),
            scene: None,
            pending: false,
            prepared: None,
            sequence: 0,
            // Page producers allocate delegated child SurfaceIds in their own
            // low public range. Display roots are private embedding surfaces;
            // keep them in a disjoint range so a child identity can be
            // submitted verbatim as required by its SurfaceDrawQuad.
            next_surface: 1_u64 << 63,
            client,
            capture_frames: config.capture_frames,
            pending_swap: None,
            last_rendered_placements: None,
            last_presented_frame: None,
            offscreen_frame_ready_notified: false,
            pending_copy_outputs: VecDeque::new(),
        }
    }

    /// True requests another BeginFrame from the ordered source.
    pub(crate) fn Handle(
        &mut self,
        message: Message,
        post_swap_skipped: &Arc<dyn Fn() + Send + Sync>,
        post_swap_ack: &Arc<dyn Fn(u64) + Send + Sync>,
    ) -> io::Result<bool> {
        match message {
            Message::Visibility(visible) => {
                // viz::Display::SetVisible (display.cc:417-437). Discard
                // prepared output while retaining the last submitted surfaces.
                self.visible = visible;
                if !visible {
                    self.target.device().invalidate_pending_presentations();
                    self.prepared = None;
                    self.last_rendered_placements = None;
                    self.last_presented_frame = None;
                }
                self.pending = true;
                Ok(false)
            }
            Message::Redraw => {
                // viz::Display::DidReceiveSwapBuffersAck (display.cc:1172-1177):
                // recreated buffers require full root damage, even with the
                // same scene and no new child frames. Keep any in-flight ACK.
                self.prepared = None;
                self.last_rendered_placements = None;
                self.pending = true;
                Ok(true)
            }
            Message::Scene(scene) => {
                if self.scene.as_ref() == Some(&scene) {
                    return Ok(false);
                }
                // Display::Resize (display.cc:440-459) damages the next
                // draw. A completed swap handed to the output device by
                // SoftwareOutputDeviceMac::EndPaint still owns its place
                // in the queue. Cancelling it on every size notification
                // can starve the window thread during live resize.
                //
                // A tab/document switch, popup transition, scale change or
                // different browser UI revision must still fence old output.
                let same_embedding = self.scene.as_ref().is_some_and(|old| {
                    old.root_revision == scene.root_revision
                        && old.viewport.scale == scene.viewport.scale
                        && old.visible_documents().eq(scene.visible_documents())
                });
                if !same_embedding {
                    self.target.device().invalidate_pending_presentations();
                }
                // Unsubmitted aggregates always belong to the exact old scene.
                self.prepared = None;
                self.UpdateCopyOutputsForScene(&scene);
                self.window.set_background(&scene.browser_root);
                self.UpdateTabFrames(&scene);
                self.scene = Some(scene);
                self.PrunePages();
                self.pending = true;
                Ok(true)
            }
            Message::Prepare { submitted } => self.Prepare(submitted),
            Message::Submit { .. } if !self.visible => {
                post_swap_skipped();
                Ok(false)
            }
            Message::Submit { frame } => self.Submit(frame, post_swap_skipped, post_swap_ack),
            Message::SwapAck(sequence) => {
                let accepted = self.pending_swap == Some(sequence);
                if accepted {
                    self.pending_swap = None;
                }
                browser_tracing::instant(
                    "frame",
                    "DisplaySwapAcknowledged",
                    &[
                        ("present_sequence", sequence as f64),
                        ("accepted", accepted as u8 as f64),
                    ],
                );
                Ok(accepted && (self.pending || self.prepared.is_some()))
            }
            Message::CopyOutput {
                expected_viewport,
                target,
                fresh_documents,
                reply,
            } => {
                let mut minimum_main_frame_epochs = fresh_documents
                    .into_iter()
                    .map(|document| {
                        let next = self
                            .pages
                            .get(&document)
                            .and_then(|page| page.provenance.content)
                            .map_or(1, |content| content.main_frame_epoch.saturating_add(1));
                        (document, next)
                    })
                    .collect::<Vec<_>>();
                minimum_main_frame_epochs.sort_unstable_by_key(|(document, _)| *document);
                minimum_main_frame_epochs.dedup_by_key(|(document, _)| *document);
                // Only an unfenced copy of the already presented viewport
                // can bypass the asynchronous Page producers.
                if let Some((viewport, provenance)) = self.last_presented_frame.filter(|(viewport, _)| {
                    minimum_main_frame_epochs.is_empty() && *viewport == expected_viewport
                }) {
                    let _ = reply.send(self.CopyOutput(viewport, target, provenance));
                    return Ok(false);
                }
                self.pending_copy_outputs.push_back(PendingCopyOutput {
                    expected_viewport,
                    target,
                    minimum_main_frame_epochs,
                    reply,
                });
                // Otherwise damage the matching Scene or wait for it to arrive.
                let ready = self.scene.as_ref().is_some_and(|s| s.viewport == expected_viewport);
                self.pending |= ready;
                Ok(ready)
            }
        }
    }

    fn Selected(&self, requested: Document) -> Option<Document> {
        selected_surface(&self.pages, requested, |page| page.provenance.content.is_some())
    }

    fn Reclaim(
        reclaim: &Arc<dyn Fn(Vec<PageReturnedResource>) + Send + Sync>,
        resources: Vec<PageReturnedResource>,
    ) {
        if !resources.is_empty() {
            reclaim(resources);
        }
    }

    fn DestroySurface(
        &mut self,
        surface: viz::adapter::SurfaceId,
        reclaim: &Arc<dyn Fn(Vec<PageReturnedResource>) + Send + Sync>,
    ) {
        if let Some(resources) = self.viz.DestroySurface(surface) {
            Self::Reclaim(reclaim, resources);
        }
    }

    fn DestroyPageSurface(&mut self, page: PageSurface) {
        // Remove the parent graph edge before destroying its delegated
        // children. Surface destruction returns every still-owned resource to
        // the Page compositor through the same FrameSink reclaim route.
        self.DestroySurface(page.surface, &page.reclaim);
        for child in page.child_surfaces {
            self.DestroySurface(child, &page.child_reclaim);
        }
    }

    fn ParentReferencesChild(
        frame: &compositor::frame::CompositorFrame,
        child: viz::adapter::SurfaceId,
    ) -> bool {
        let runtime_id = child.RuntimeId();
        frame
            .metadata
            .referenced_surfaces
            .iter()
            .any(|range| range.start == Some(runtime_id) || range.end == runtime_id)
            || frame.render_pass_list.iter().any(|pass| {
                pass.quad_list.iter().any(|quad| {
                    matches!(
                        &quad.material,
                        compositor::frame::QuadMaterial::Surface {
                            surface_range,
                            ..
                        } if surface_range.start == Some(runtime_id)
                            || surface_range.end == runtime_id
                    )
                })
            })
    }

    fn PrunePages(&mut self) {
        let Some(scene) = &self.scene else {
            return;
        };
        for document in scene.retired_surfaces(&self.pages, |page| page.provenance.content.is_some()) {
            if let Some(page) = self.pages.remove(&document) {
                self.DestroyPageSurface(page);
            }
        }
    }

    fn Prepare(&mut self, mut submitted: SubmittedFrame) -> io::Result<bool> {
        let document = submitted.provenance.document;
        if self.frames.was_evicted(document) {
            submitted.ReclaimAll();
            return Ok(false);
        }
        let resize = submitted
            .provenance
            .content
            .and_then(|content| content.resize);
        let _resize_scope = resize.map(|resize| {
            browser_tracing::scope(browser_tracing::Context {
                task_id: resize.id,
                ..Default::default()
            })
        });
        if Self::DiagnoseRoots() {
            eprintln!(
                "display-page document={document:?} token={}",
                submitted.frame.frame.metadata.frame_token,
            );
        }
        browser_tracing::instant(
            "frame",
            "DisplayPageFrameReceived",
            &[
                ("tab_id", document.0 as f64),
                ("document_generation", document.1 as f64),
                (
                    "content_sequence",
                    submitted.provenance.content.map_or(0, |c| c.sequence) as f64,
                ),
                (
                    "embedder_revision",
                    submitted
                        .provenance
                        .content
                        .map_or(0, |content| content.embedder_revision) as f64,
                ),
                ("child_frames", submitted.child_frames.len() as f64),
            ],
        );
        let current = self.pages.get(&document);
        let previous = current.map(PageSurface::info);
        let info = match submitted.surface_info(previous) {
            Ok(Some(info)) => info,
            rejected => {
                submitted.ReclaimAll();
                return rejected.map(|_| false);
            }
        };
        let local_surface_id = info.id;
        // A resize damages the same embedding. A new producer, scale or
        // browser root revision fences queued presentations.
        let same_embedding = previous.is_some_and(|old| {
            old.id.embed_token == info.id.embed_token
                && old.viewport.scale == info.viewport.scale
                && old.revision == info.revision
        });
        let carried_resize = current.and_then(|page| page.provenance.content).and_then(|c| c.resize);
        let new_surface = previous.is_none_or(|old| old.id != info.id);
        let (surface, mut child_surfaces) = if new_surface {
            let children = if let Some(previous) = self.pages.remove(&document) {
                self.DestroySurface(previous.surface, &previous.reclaim);
                previous.child_surfaces
            } else {
                FlatSet::new()
            };
            let surface = viz::adapter::SurfaceId(self.next_surface);
            self.next_surface = self.next_surface.wrapping_add(1).max(1);
            (surface, children)
        } else {
            let page = &self.pages[&document];
            (page.surface, page.child_surfaces.clone())
        };
        if let (Some(resize), Some(content)) =
            (carried_resize, submitted.provenance.content.as_mut())
        {
            if let Some(current) = &mut content.resize {
                current.merge(resize);
            } else {
                content.resize = Some(resize);
            }
        }
        let reclaim = submitted.reclaim.clone();
        let child_reclaim = submitted.child_reclaim.clone();
        let incoming_children = std::mem::take(&mut submitted.child_frames);
        for child in incoming_children {
            if !Self::ParentReferencesChild(&submitted.frame.frame, child.surface_id) {
                Self::Reclaim(
                    &child_reclaim,
                    child
                        .frame
                        .resource_list
                        .iter()
                        .map(|resource| resource.ToReturnedResource())
                        .collect(),
                );
                continue;
            }
            let child_surface = child.surface_id;
            let submission = self
                .viz
                .SubmitFrame(child_surface, child.frame)
                .map_err(|error| io::Error::other(error.to_string()))?;
            let returned_resources = submission.returned_resources.len();
            Self::Reclaim(&child_reclaim, submission.returned_resources);
            child_surfaces.insert(child_surface);
            browser_tracing::instant(
                "frame",
                "DisplayChildFrameSubmitted",
                &[
                    ("surface_id", child_surface.0 as f64),
                    ("returned_resources", returned_resources as f64),
                ],
            );
        }
        let retained_children = child_surfaces
            .iter()
            .copied()
            .filter(|child| Self::ParentReferencesChild(&submitted.frame.frame, *child))
            .collect::<FlatSet<_>>();
        let token = submitted.frame.frame.metadata.frame_token;
        let submission = self
            .viz
            .SubmitFrame(surface, submitted.frame.frame)
            .map_err(|error| io::Error::other(error.to_string()))?;
        browser_tracing::instant(
            "compositor",
            "Window.SurfaceSubmitted",
            &[
                ("tab_id", document.0 as f64),
                ("document_generation", document.1 as f64),
                ("frame_token", token as f64),
                // Page SurfaceIds start at 2^63. A single f64 loses the low bits.
                ("surface_id_hi", (surface.0 >> 32) as f64),
                ("surface_id_lo", surface.0 as u32 as f64),
                ("submission", submission.submission as f64),
            ],
        );
        Self::Reclaim(&reclaim, submission.returned_resources);
        for child in child_surfaces.difference(&retained_children).copied() {
            self.DestroySurface(child, &child_reclaim);
        }
        // Only accepted producer frames can change handle geometry. Both the
        // overlay and the UI hit test use these exact viewport bounds.
        self.pages.insert(
            document,
            PageSurface {
                surface_changed: submitted.surface_changed.clone(),
                selection_changed: submitted.selection_changed,
                render_metadata: submitted.frame.render_metadata,
                surface,
                child_surfaces: retained_children,
                local_surface_id,
                viewport: submitted.viewport,
                provenance: submitted.provenance,
                is_handling_interaction: submitted.is_handling_interaction,
                reclaim,
                child_reclaim,
                presentation_feedback: submitted.presentation_feedback,
            },
        );
        if new_surface && document.0 != 0 {
            (submitted.surface_changed)(SurfaceUpdate::Available(surface));
            self.OnNewTabSurface(document);
        }
        let affects_current_scene = self.scene.as_ref().is_some_and(|scene| {
            scene.visible_documents().any(|doc| self.Selected(doc) == Some(document))
        });
        if affects_current_scene {
            if !same_embedding {
                self.target.device().invalidate_pending_presentations();
            }

            // Only damage reachable from the current root can replace a
            // prepared aggregate or request another display draw.
            self.prepared = None;
            self.pending = true;
        }
        if previous.is_none_or(|old| old.revision.is_some() != info.revision.is_some()) {
            self.PrunePages();
        }
        Ok(false)
    }

    fn DiagnoseRoots() -> bool {
        static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ENABLED.get_or_init(|| std::env::var_os("RECHROM_DIAG_ROOTS").is_some())
    }

    fn DrawPending(&mut self, frame: crate::source::BeginFrame) -> io::Result<()> {
        if !self.pending {
            return Ok(());
        }
        let Some(scene) = &self.scene else {
            return Ok(());
        };
        let viewport = scene.viewport;
        let mut placements = vec![];
        let mut presentation_routes = FlatMap::new();
        let mut is_handling_interaction = false;
        let mut stale_surfaces = 0usize;
        let mut missing_surfaces = 0usize;
        let mut provenance = FrameProvenance {
            document: scene.active_document.unwrap_or((0, 0)),
            content: None,
        };
        // Child frames are reached recursively through the root Surface.
        // Keep feedback and interaction state tied to the exact bindings
        // the root committed, including the previous navigation generation.
        for &(document, surface) in &scene.embedded {
            let Some(page) = self.pages.get(&document).filter(|p| p.surface == surface) else {
                // The producer resized. Wait for the new binding, never
                // publish the old root with a missing child.
                return Ok(());
            };
            presentation_routes.insert(surface, page.presentation_feedback.clone());
            is_handling_interaction |= page.is_handling_interaction;
            if scene.active_document.is_some_and(|active| active.0 == document.0) {
                provenance = page.provenance;
            }
        }
        for placement in &scene.placements {
            let Some(document) = self.Selected(placement.document) else {
                // A newly selected WebContents can have no CompositorFrame yet.
                // Chromium still commits the browser root and exposes the
                // view's background; it does not keep pixels from the previous
                // tab in that child view. Omit only this unavailable child. A
                // root-scene change below makes the host target unretained, so
                // the uncovered destination is cleared before ready roots are
                // published. Same-tab navigation continues to use Selected's
                // previous-generation Surface fallback.
                missing_surfaces += 1;
                continue;
            };
            let page = &self.pages[&document];
            presentation_routes.insert(page.surface, page.presentation_feedback.clone());
            let revision = page.info().revision.unwrap_or(0);
            if !scene.accepts_revision(placement.document, revision) {
                browser_tracing::instant(
                    "frame",
                    "DisplayToolbarRevisionPending",
                    &[
                        ("available_revision", revision as f64),
                        ("required_revision", scene.root_revision as f64),
                    ],
                );
                // Browser UI and the selected child Surface form one root
                // commit. Exact matching rejects both directions of the race:
                // an old toolbar under a new tab and a new toolbar that reaches
                // Display before its matching Scene.
                return Ok(());
            }
            is_handling_interaction |= page.is_handling_interaction;
            let local = page.viewport;
            // Desktop Chromium gives top-level resizes a zero-frame surface
            // deadline. Viz can therefore aggregate the previous child
            // surface immediately, without stretching it, while the renderer
            // produces the new LocalSurfaceId. The uncovered part of the new
            // bounds is the fallback gutter. Requiring an exact size here
            // instead caused the fast toolbar and slower document producers
            // to continually overtake one another during a live resize, so
            // almost no window frames could be submitted until the drag ended.
            if local.width != placement.destination.width
                || local.height != placement.destination.height
            {
                stale_surfaces += 1;
            }
            placements.push(viz::adapter::SurfacePlacement {
                surface_id: page.surface,
                destination: viz::adapter::DeviceRect::FromXYWH(
                    placement.destination.x,
                    placement.destination.y,
                    local.width as i32,
                    local.height as i32,
                ),
            });
            if scene.active_document == Some(placement.document) {
                provenance = page.provenance;
            }
        }
        if placements.is_empty() {
            return Ok(());
        }
        // Consume the dirty bit only after a complete scene candidate exists.
        // A resize can deliver toolbar/content LocalSurfaceId generations on
        // different Page sequences; the last complete aggregate remains live
        // while either producer catches up.
        self.pending = false;
        self.sequence = self.sequence.wrapping_add(1);
        let sequence = self.sequence;
        let resize = provenance.content.and_then(|content| content.resize);
        let _resize_scope = resize.map(|resize| {
            browser_tracing::scope(browser_tracing::Context {
                task_id: resize.id,
                ..Default::default()
            })
        });
        let mut prepare_trace = browser_tracing::span("present", "Display.PrepareFrame");
        prepare_trace.set("width", viewport.width as f64);
        prepare_trace.set("height", viewport.height as f64);
        prepare_trace.set("device_scale", viewport.scale);
        prepare_trace.set("stale_surfaces", stale_surfaces as f64);
        prepare_trace.set("missing_surfaces", missing_surfaces as f64);
        let output_rect =
            viz::adapter::DeviceRect::FromXYWH(0, 0, viewport.width as i32, viewport.height as i32);
        let handles = scene.selection_target.and_then(|route| {
            let page = self.pages.get(&route.document)?;
            if !presentation_routes.contains_key(&page.surface) {
                return None;
            }
            let metadata = page.render_metadata.as_deref()?;
            let handles = crate::layers::Handles::from_selection(
                &metadata.selection, page.viewport.scale, viewport.scale,
            );
            Some((route, handles))
        });
        let previous = self.window.selection;
        let root = self.window.submit(
            &mut *self.viz,
            &mut self.next_surface,
            output_rect,
            viewport,
            handles,
            &placements,
            compositor::frame::BeginFrameId {
                source_id: frame.source_id,
                sequence_number: frame.sequence_number,
            },
        )?;
        // Publish hit geometry only after the exact UI/child binding has
        // passed the revision fence. A tab can become visible without a new
        // producer frame, and a resize can temporarily retire its handles.
        if previous != handles {
            if let Some((old, _)) = previous {
                if handles.map(|(route, _)| route.document) != Some(old.document) {
                    if let Some(page) = self.pages.get(&old.document) {
                        (page.selection_changed)(Default::default());
                    }
                }
            }
            if let Some((route, bounds)) = handles {
                (self.pages[&route.document].selection_changed)(bounds);
            }
        }
        let mut aggregate = self
            .viz
            .Aggregate(output_rect, &[root])
            .map_err(|error| io::Error::other(error.to_string()))?;
        browser_tracing::instant(
            "compositor",
            "Window.Aggregate",
            &[
                ("id", frame.sequence_number as f64),
                ("present_sequence", sequence as f64),
            ],
        );
        let presentation = self
            .viz
            .PresentationFrames(&aggregate)
            .into_iter()
            .filter_map(|frame| {
                let notify = presentation_routes.get(&frame.surface_id)?.clone();
                // Join the actual aggregated surface to this draw. Late
                // damage can come from an earlier producer BeginFrame.
                browser_tracing::instant(
                    "compositor",
                    "Window.Aggregated",
                    &[
                        ("id", frame.frame_id.sequence_number as f64),
                        ("source_id", frame.frame_id.source_id as f64),
                        ("frame_token", frame.frame_token as f64),
                        ("surface_id_hi", (frame.surface_id.0 >> 32) as f64),
                        ("surface_id_lo", frame.surface_id.0 as u32 as f64),
                        ("submission", frame.submission as f64),
                        ("present_sequence", sequence as f64),
                    ],
                );
                Some(PresentationParticipant { frame, notify })
            })
            .collect();
        let damage_pixels = aggregate.DamagePixels();
        // Compare the resolved Viz roots that will actually be drawn. A new
        // document can initially select the previous generation's Surface;
        // when its first frame arrives the Scene document is unchanged but
        // the selected SurfaceId changes. That root replacement must clear
        // the retained host target before a transparent Page root is drawn.
        let full_redraw = stale_surfaces != 0
            || self.last_rendered_placements.as_ref() != Some(&placements);
        if Self::DiagnoseRoots() {
            let roots = aggregate
                .Frame()
                .RenderPasses()
                .iter()
                .filter_map(|pass| {
                    aggregate.RootDestination(pass.RenderPassId()).map(|destination| {
                        format!(
                            "pass={} destination={destination:?} output={:?} damage={:?} transparent={}",
                            pass.RenderPassId().0,
                            pass.OutputRect(),
                            pass.DamageRect(),
                            pass.has_transparent_background,
                        )
                    })
                })
                .collect::<Vec<_>>()
                .join(" | ");
            let passes = aggregate
                .Frame()
                .RenderPasses()
                .iter()
                .map(|pass| {
                    let quads = pass
                        .Quads()
                        .iter()
                        .map(|quad| {
                            let material = match &quad.material {
                                compositor::frame::QuadMaterial::Picture { .. } => {
                                    "Picture".to_string()
                                }
                                compositor::frame::QuadMaterial::SharedElement { .. } => {
                                    "SharedElement".to_string()
                                }
                                compositor::frame::QuadMaterial::SolidColor { .. } => {
                                    "SolidColor".to_string()
                                }
                                compositor::frame::QuadMaterial::DebugBorder { .. } => {
                                    "DebugBorder".to_string()
                                }
                                compositor::frame::QuadMaterial::Tile { .. } => {
                                    "Tile".to_string()
                                }
                                compositor::frame::QuadMaterial::Texture {
                                    is_video_frame,
                                    ..
                                } => format!("Texture(video={is_video_frame})"),
                                compositor::frame::QuadMaterial::Surface { .. } => {
                                    "Surface".to_string()
                                }
                                compositor::frame::QuadMaterial::CompositorRenderPass {
                                    render_pass_id,
                                    ..
                                } => format!("RenderPass({})", render_pass_id.0),
                            };
                            format!(
                                "rect={:?} visible={:?} material={material}",
                                quad.geometry.rect, quad.geometry.visible_rect,
                            )
                        })
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!(
                        "pass={} output={:?} damage={:?} quads=[{quads}]",
                        pass.RenderPassId().0,
                        pass.OutputRect(),
                        pass.DamageRect(),
                    )
                })
                .collect::<Vec<_>>()
                .join(" | ");
            eprintln!(
                "display-roots sequence={sequence} placements={placements:?} previous={:?} full_redraw={full_redraw} stale={stale_surfaces} roots=[{roots}] passes=[{passes}]",
                self.last_rendered_placements,
            );
        }
        let output_damage = if full_redraw {
            vec![compositor::frame::Rect::FromXYWH(
                0,
                0,
                viewport.width as i32,
                viewport.height as i32,
            )]
        } else {
            aggregate.OutputDamageRects().to_vec()
        };
        let output = self.target.device().acquire_frame(FrameRequest {
            size: OutputSize {
                width: viewport.width,
                height: viewport.height,
                scale: viewport.scale,
            },
            sequence,
            damage: output_damage,
        })?;
        let row_stride = output.target().row_stride();
        let format = output.target().format();
        // A changed root may expose pixels outside the incoming Page. Device
        // repair damage and scene invalidation are independent.
        let framebuffer_damage = if full_redraw {
            output_rect
        } else {
            output.framebuffer_damage()
        };
        let (update, target) = self.renderer.Render(
            &mut aggregate,
            renderer::PixelTarget {
                width: viewport.width,
                height: viewport.height,
                pixels: renderer::PixelStorage::host(output),
                format,
                row_stride,
                framebuffer_damage,
            },
        )?;
        let mut output = *target
            .pixels
            .into_host::<SoftwareFrame>()
            .map_err(|_| io::Error::other("Renderer returned a foreign host target"))?;
        output::finish_render(&mut output, viewport, sequence);
        self.viz.DidDraw(aggregate);
        self.last_rendered_placements = Some(placements);
        prepare_trace.set("direct_root_target", update.direct_root_target as u8 as f64);
        prepare_trace.set("damage_pixels", damage_pixels as f64);
        self.prepared = Some(PreparedDisplayFrame {
            presentation,
            output,
            provenance,
            sequence,
            viewport,
            drag_regions: scene.metadata.clone(),
            is_handling_interaction,
        });
        if resize.is_some() {
            if let Some(content) = self
                .pages
                .get_mut(&provenance.document)
                .and_then(|page| page.provenance.content.as_mut())
            {
                content.resize = None;
            }
        }
        let [present, tab, generation, has_content, content, revision, scroll] = provenance.trace_fields(sequence);
        browser_tracing::instant("frame", "CompositorCandidateReady", &[
            present, tab, generation, has_content, content, revision, scroll,
            ("prepare_phase_ms", Instant::now().saturating_duration_since(frame.frame_time).as_secs_f64() * 1000.),
            ("stale_surfaces", stale_surfaces as f64),
        ]);
        Ok(())
    }

    fn Submit(
        &mut self,
        frame: crate::source::BeginFrame,
        post_swap_skipped: &Arc<dyn Fn() + Send + Sync>,
        post_swap_ack: &Arc<dyn Fn(u64) + Send + Sync>,
    ) -> io::Result<bool> {
        let _frame = browser_tracing::scope(browser_tracing::Context {
            target_id: crate::CONTENT_TRACE_TARGET,
            source_id: frame.source_id,
            frame_id: frame.sequence_number,
            ..Default::default()
        });
        let started = Instant::now();
        let mut frame_trace = browser_tracing::span("frame", "FrameCycle");
        frame_trace.set("interval_ms", frame.interval.as_secs_f64() * 1000.0);
        frame_trace.set(
            "source_deadline_ms",
            frame
                .deadline
                .saturating_duration_since(frame.frame_time)
                .as_secs_f64()
                * 1000.0,
        );
        frame_trace.set(
            "deadline_ms",
            viz::FrameTiming {
                frame_id: viz::BeginFrameId {
                    source_id: frame.source_id,
                    sequence_number: frame.sequence_number,
                },
                frame_time: frame.frame_time,
                interval: frame.interval,
                source_deadline: frame.deadline,
            }
            .Deadlines()
            .draw_and_swap
            .saturating_duration_since(frame.frame_time)
            .as_secs_f64()
                * 1000.0,
        );
        frame_trace.set(
            "start_age_ms",
            started
                .saturating_duration_since(frame.frame_time)
                .as_secs_f64()
                * 1000.0,
        );
        frame_trace.set(
            "draw_start_age_ms",
            started
                .saturating_duration_since(frame.frame_time)
                .as_secs_f64()
                * 1000.0,
        );
        if self.pending_swap.is_some() {
            frame_trace.set("submitted", 0.0);
            frame_trace.set("swap_throttled", 1.0);
            post_swap_skipped();
            return Ok(true);
        }
        self.DrawPending(frame)?;
        if self.pending {
            // DrawPending deliberately keeps the dirty state when the exact
            // browser-root candidate is incomplete (for example, the toolbar
            // has not reached the Scene's revision yet).  In that state an
            // older prepared target is not a legal fallback: it was rendered
            // from a different root scene.  Keep the last frame that actually
            // reached the native presenter and try again on the next pulse.
            frame_trace.set("submitted", 0.0);
            frame_trace.set("root_candidate_incomplete", 1.0);
            post_swap_skipped();
            return Ok(true);
        }
        let Some(prepared) = self.prepared.take() else {
            frame_trace.set("submitted", 0.0);
            post_swap_skipped();
            return Ok(false);
        };
        let PreparedDisplayFrame {
            presentation: participants,
            output,
            provenance,
            sequence,
            viewport,
            drag_regions,
            is_handling_interaction,
        } = prepared;
        let resize = provenance.content.and_then(|content| content.resize);
        let _resize_scope = resize.map(|resize| {
            browser_tracing::scope(browser_tracing::Context {
                task_id: resize.id,
                ..Default::default()
            })
        });
        frame_trace.set(
            "is_handling_interaction",
            is_handling_interaction as u8 as f64,
        );
        // Source: SoftwareOutputDeviceMac::EndPaint ->
        // DisplayCALayerTree::GotIOSurfaceFrame. This output submits the ready
        // IOSurface immediately; the GPU overlay presenter's separate
        // VSyncAlignedPresentationForScrolling queue does not apply here.
        // Headless capture has no visible native presentation boundary.
        // Submission activates this complete compositor frame; pending or
        // failed candidates never replace the last published frame.
        let presentation = self.target.is_window();
        if presentation && self.capture_frames {
            let mut readback = output::readback_frame(output.target(), viewport, self.readback)?;
            readback.provenance = Some(provenance);
            self.client.publish(readback);
        }
        let client = self.client.clone();
        let post_swap_ack = post_swap_ack.clone();
        // scheduled_draw already reserved the scheduler slot. Install the
        // native sequence before the potentially synchronous swap callback.
        self.pending_swap = Some(sequence);
        let present_trace = browser_tracing::span("present", "Display.PresentPrepared");
        let presented = output.present(
            Box::new(move |_, finished| {
                if let Some(resize) = resize {
                    browser_tracing::interval(
                        "resize",
                        "ResizeToPresentationComplete",
                        resize.queued_at,
                        finished,
                        &[
                            ("samples", resize.samples as f64),
                            ("width", viewport.width as f64),
                            ("height", viewport.height as f64),
                            ("device_scale", viewport.scale),
                            ("present_sequence", sequence as f64),
                            ("native", presentation as u8 as f64),
                        ],
                    );
                }
                if presentation {
                    client.swap_completed(viewport);
                }
                (post_swap_ack)(sequence);
            }),
            Box::new(move |outcome| {
                // A swap ACK releases the scheduler slot even when the
                // native transaction was cancelled before reaching the layer.
                if matches!(
                    outcome,
                    browser::page::PagePresentationOutcome::Unavailable(
                        browser::page::PagePresentationUnavailableReason::DiscardedBeforePresentation
                    )
                ) {
                    browser_tracing::instant(
                        "present",
                        "Display.DiscardedBeforePresentation",
                        &[("present_sequence", sequence as f64)],
                    );
                }
                for participant in participants{
                    (participant.notify)(browser::page::PageFramePresentationFeedback{surface_id:participant.frame.surface_id.0,viz_submission:participant.frame.submission,frame_token:participant.frame.frame_token,frame_id:participant.frame.frame_id,outcome});
                }
            }),
        );
        drop(present_trace);
        if let Err(error) = presented {
            self.pending_swap = None;
            return Err(error);
        }
        self.last_presented_frame = Some((viewport, provenance));
        {
            let _trace = browser_tracing::span("present", "Display.FulfillCopyOutputs");
            self.FulfillCopyOutputs(viewport, provenance);
        }
        if let Some(capture) = self.client.screencast() {
            let _trace = browser_tracing::span("present", "Display.Screencast");
            self.target.screencast(viewport, sequence, capture);
        }
        if !presentation && !self.offscreen_frame_ready_notified {
            self.offscreen_frame_ready_notified = true;
            self.client.frame_ready();
        }
        frame_trace.set("submitted", 1.0);
        frame_trace.set(
            "deadline_missed",
            (Instant::now() > frame.deadline) as u8 as f64,
        );
        self.client.drag_regions(viewport, sequence, drag_regions);
        let [present, tab, generation, has_content, content, revision, scroll] = provenance.trace_fields(sequence);
        browser_tracing::instant("frame", "CompositorFrameSubmitted", &[
            present, ("source_id", frame.source_id as f64), ("frame_id", frame.sequence_number as f64),
            tab, generation, has_content, content, revision, scroll,
        ]);
        if !presentation && self.capture_frames {
            self.client.offscreen_published(sequence, provenance);
            // This exact prepared candidate is now the completed offscreen
            // target. RGBA conversion is deferred until CopyOutput is
            // requested, like Chromium's DirectRenderer readback path. This
            // is neither an on-screen presentation timestamp nor FCP/LCP.
            browser_tracing::instant("frame", "OffscreenFramePublished", &[
                present, tab, generation, has_content, content, revision,
            ]);
        }
        if presentation {
            browser_tracing::instant(
                "frame",
                "FrameSubmittedToCompositor",
                &[("present_sequence", sequence as f64), ("compositor", 1.0)],
            );
        }
        Ok(false)
    }

    fn CopyOutput(
        &self,
        viewport: Viewport,
        target: CopyOutputTarget,
        provenance: FrameProvenance,
    ) -> Result<CopyOutputResult, String> {
        let mut output = self.target.copy_output_rgba(viewport, target, self.readback)
            .map_err(|error| error.to_string())?;
        output.provenance = Some(provenance);
        Ok(output)
    }

    fn FulfillCopyOutputs(&mut self, viewport: Viewport, provenance: FrameProvenance) {
        let mut pending = std::mem::take(&mut self.pending_copy_outputs);
        pending.retain(|request| {
            let fresh = request
                .minimum_main_frame_epochs
                .iter()
                .all(|(document, minimum)| {
                    self.pages
                        .get(document)
                        .and_then(|page| page.provenance.content)
                        .is_some_and(|content| content.main_frame_epoch >= *minimum)
                });
            if request.expected_viewport != viewport || !fresh {
                return true;
            }
            let result = self.CopyOutput(viewport, request.target, provenance);
            let _ = request.reply.send(result);
            false
        });
        self.pending_copy_outputs = pending;
    }

    fn UpdateCopyOutputsForScene(&mut self, scene: &Scene) {
        // Carry pending copies to the winning root after a resize. Closed
        // documents no longer owe a main-frame transaction.
        for request in &mut self.pending_copy_outputs {
            request.expected_viewport = scene.viewport;
            request.minimum_main_frame_epochs.retain(|(document, _)| {
                scene.visible_documents().any(|doc| doc == *document)
            });
        }
    }
}

impl Display {
    fn UpdateTabFrames(&mut self, next: &Scene) {
        self.ReleaseThumbnails(&next.live_documents);
        self.frames.retain_background(&next.background_documents);
        for &doc in &next.background_documents {
            if self.pages.contains_key(&doc) && !self.frames.is_saved(doc) {
                self.SaveTabFrame(doc);
            }
        }
        if next.tab_switcher_open {
            if let Some(doc) = next.active_document {
                if self
                    .scene
                    .as_ref()
                    .is_none_or(|old| !old.tab_switcher_open || old.active_document != Some(doc))
                {
                    self.CaptureThumbnail(doc);
                }
            }
        }
    }

    fn OnNewTabSurface(&mut self, doc: Document) {
        let Some(scene) = &self.scene else { return };
        if scene.background_documents.contains(&doc) {
            // The first frame may arrive after WasHidden.
            self.SaveTabFrame(doc);
        } else if scene.tab_switcher_open && scene.active_document == Some(doc) {
            self.CaptureThumbnail(doc);
        }
    }

    fn SaveTabFrame(&mut self, doc: Document) {
        self.CaptureThumbnail(doc);
        if let Some(victim) = self.frames.unlock(doc) {
            if let Some(page) = self.pages.remove(&victim) {
                // DelegatedFrameHost::ContinueDelegatedFrameEviction
                // (delegated_frame_host.cc:446-527). Forget this binding only.
                (page.surface_changed)(SurfaceUpdate::Evicted(page.surface));
                self.DestroyPageSurface(page);
            }
        }
    }

    fn ReleaseThumbnails(&mut self, live: &[Document]) {
        self.thumbnails.retain(|doc, image| {
            if live.contains(doc) {
                return true;
            }
            self.window.release_thumbnail(&mut *self.viz, image.surface);
            false
        });
    }

    // ThumbnailTabHelper::CaptureThumbnailOnTabBackgrounded
    // (chrome/browser/ui/thumbnails/thumbnail_tab_helper.cc:241-274).
    // Copy just the WebContents subtree before its frame can be evicted.
    fn CaptureThumbnail(&mut self, doc: Document) {
        let Some(page) = self.pages.get(&doc) else {
            return;
        };
        let Some((width, height)) = thumbnail_size(page.viewport.width, page.viewport.height)
        else {
            return;
        };
        let Ok(pixels) = self.CopyTabSurface(page.surface, width, height) else {
            return;
        };
        let surface = SurfaceId(self.next_surface);
        self.next_surface = self.next_surface.wrapping_add(1).max(1);
        let image = Thumbnail {
            surface,
            width,
            height,
        };
        if self
            .window
            .submit_thumbnail(&mut *self.viz, image, &pixels)
            .is_err()
        {
            return;
        }
        if let Some(old) = self.thumbnails.insert(doc, image) {
            self.window.release_thumbnail(&mut *self.viz, old.surface);
        }
        (page.surface_changed)(SurfaceUpdate::Thumbnail(image));
    }

    fn CopyTabSurface(
        &self,
        surface: SurfaceId,
        width: u32,
        height: u32,
    ) -> io::Result<PixelStorage> {
        let rect = DeviceRect::FromXYWH(0, 0, width as i32, height as i32);
        let mut copy = self
            .viz
            .AggregateForCopy(surface, rect)
            .map_err(io::Error::other)?;
        // Pass backings and draw receipts are private to this copy. They
        // must not displace the retained window passes or pin source tiles.
        let mut renderer = (self.create_copy_renderer)();
        let (_, output) = renderer.Render(
            &mut copy,
            PixelTarget {
                width,
                height,
                pixels: PixelStorage::owned(vec![0; (width * height) as usize]),
                format: PixelFormat::Bgra8888,
                row_stride: width as usize,
                framebuffer_damage: rect,
            },
        )?;
        Ok(output.pixels)
    }
}

impl Drop for Display {
    fn drop(&mut self) {
        self.ReleaseThumbnails(&[]);
        self.window.release(&mut *self.viz);
        for request in self.pending_copy_outputs.drain(..) {
            let _ = request.reply.send(Err("Display stopped".into()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn viewport(width: u32) -> Viewport {
        Viewport {
            toolbar_height: 48,
            toolbar_at_bottom: false,
            width,
            height: 48 + 1,
            scale: 1.0,
        }
    }

    fn scene(viewport: Viewport) -> Scene {
        Scene {
            viewport,
            browser_root: crate::scene::BrowserRootFrame {
                background_color: [255; 4],
                solid_color_quads: Vec::new(),
            },
            selection_target: None,
            active_document: None,
            embedded: Vec::new(),
            placements: Vec::new(),
            live_documents: Vec::new(),
            background_documents: Vec::new(),
            tab_switcher_open: false,
            metadata: Vec::new(),
            root_revision: 0,
        }
    }

    fn output() -> Client {
        struct TestClient;
        impl crate::DisplayClient for TestClient {
            fn frame_ready(&self) {}
            fn swap_completed(&self, _: Viewport) {}
            fn drag_regions(&self, _: Viewport, _: u64, _: Vec<platform::host::window::DragRegion>) {}
            fn fatal(&self, source: &'static str, error: io::Error) { panic!("{source}: {error}") }
        }
        Arc::new(TestClient)
    }

    fn provenance() -> FrameProvenance {
        FrameProvenance {
            document: (1, 1),
            content: None,
        }
    }

    fn post_swap_ack() -> Arc<dyn Fn(u64) + Send + Sync> {
        Arc::new(|_| {})
    }

    fn post_swap_skipped() -> Arc<dyn Fn() + Send + Sync> {
        Arc::new(|| {})
    }

    #[test]
    fn tab_preview_survives_eviction_and_reactivation() {
        use browser::viz_engines::{
            AggregationRequest, CoreSurfaceId, ISurfaceAggregationEngine, SurfaceAggregationEngine,
            SurfaceEngine, VizError, VizOutput,
        };
        use compositor::slim::{Layer, LayerTree};
        use viz::adapter::{Color4f, DeviceRect};

        // Exercise the host's selection on the real thumbnail path. The first
        // refusal must reach the caller. Eviction then retries with the same
        // instance and still renders both halves of the original Surface.
        struct CopyProbe {
            inner: SurfaceAggregationEngine,
            reject: std::cell::Cell<bool>,
        }

        impl ISurfaceAggregationEngine for CopyProbe {
            fn Aggregate(&mut self, request: AggregationRequest<'_>) -> Result<VizOutput, VizError> {
                self.inner.Aggregate(request)
            }

            fn AggregateForCopy(&self, request: AggregationRequest<'_>) -> Result<VizOutput, VizError> {
                if self.reject.replace(false) {
                    return Err(VizError::InvalidPlacement);
                }
                self.inner.AggregateForCopy(request)
            }

            fn OnSurfaceDestroyed(&mut self, id: CoreSurfaceId) {
                self.inner.OnSurfaceDestroyed(id);
            }
        }

        let mut display = Display::New(
            DisplayTarget::Offscreen(Default::default()),
            output(),
            crate::DisplayConfig {
                max_saved_frames: 1,
                display: |fonts| {
                    let mut engines = browser::DisplayEngines::new(fonts);
                    engines.viz = Box::new(browser::VizEngine::new(
                        Box::new(SurfaceEngine::default()),
                        Box::new(CopyProbe {
                            inner: SurfaceAggregationEngine::default(),
                            reject: std::cell::Cell::new(true),
                        }),
                    ));
                    engines
                },
                ..Default::default()
            },
            Default::default(),
            Default::default(),
        );
        let mut size = viewport(600);
        size.height = 400;
        size.toolbar_at_bottom = true;
        let doc = (1, 1);
        let mut root = scene(size);
        root.active_document = Some(doc);
        root.live_documents.push(doc);
        let update = |display: &mut Display, root: &Scene| {
            display
                .Handle(
                    Message::Scene(root.clone()),
                    &post_swap_skipped(),
                    &post_swap_ack(),
                )
                .unwrap();
        };
        update(&mut display, &root);
        let (tx, rx) = mpsc::channel();
        let submit = |display: &mut Display| {
            let mut tree = LayerTree::default();
            let bounds = DeviceRect::FromXYWH(0, 0, 600, 400);
            tree.set_viewport(
                bounds,
                1.,
                Color4f {
                    blue: 1.,
                    alpha: 1.,
                    ..Default::default()
                },
            );
            tree.set_group(
                0,
                bounds,
                vec![Layer::SolidColor {
                    bounds: DeviceRect::FromXYWH(0, 0, 300, 400),
                    color: Color4f {
                        red: 1.,
                        alpha: 1.,
                        ..Default::default()
                    },
                }],
            );
            let mut sink = compositor::slim::FrameSink::new(browser::NewPageRasterEngine(
                Default::default(),
                Default::default(),
            ));
            let send = tx.clone();
            display
                .Prepare(SubmittedFrame {
                    selection_changed: Arc::new(|_| {}),
                    provenance: provenance(),
                    viewport: size,
                    is_handling_interaction: false,
                    child_frames: vec![],
                    frame: browser::page::PageCompositorFrame {
                        render_metadata: None,
                        local_surface_id: Default::default(),
                        frame: tree.generate_frame(&mut sink, Default::default()).unwrap(),
                    },
                    reclaim: Arc::new(|_| {}),
                    child_reclaim: Arc::new(|_| {}),
                    surface_changed: Arc::new(move |event| send.send(event).unwrap()),
                    visual_properties_ack: Arc::new(|| {}),
                    presentation_feedback: Arc::new(|_| {}),
                })
                .unwrap();
        };
        submit(&mut display);
        let original = display.pages[&doc].surface;
        let failure = display.CopyTabSurface(original, 300, 200).err().expect("copy refused");
        assert_eq!(
            failure.get_ref().and_then(|err| err.downcast_ref::<VizError>()),
            Some(&VizError::InvalidPlacement),
        );
        root.active_document = None;
        root.background_documents.push(doc);
        update(&mut display, &root);
        assert!(!display.viz.HasActiveFrame(original));
        let preview = display.thumbnails[&doc];
        assert_eq!((preview.width, preview.height), (300, 200));
        let pixels = display.CopyTabSurface(preview.surface, 300, 200).unwrap();
        assert_eq!(pixels[300 * 100 + 50], 0xffff0000);
        assert_eq!(pixels[300 * 100 + 250], 0xff0000ff);
        assert!(matches!(rx.try_recv(), Ok(SurfaceUpdate::Available(id)) if id == original));
        assert!(matches!(rx.try_recv(), Ok(SurfaceUpdate::Thumbnail(img)) if img == preview));
        assert!(matches!(rx.try_recv(), Ok(SurfaceUpdate::Evicted(id)) if id == original));

        // An in-flight submit after WasHidden cannot resurrect the evicted surface.
        submit(&mut display);
        assert!(!display.pages.contains_key(&doc));
        root.background_documents.clear();
        root.active_document = Some(doc);
        update(&mut display, &root);
        submit(&mut display);
        assert_ne!(display.pages[&doc].surface, original);
        assert!(display.viz.HasActiveFrame(display.pages[&doc].surface));
        root.active_document = None;
        root.live_documents.clear();
        update(&mut display, &root);
        assert!(!display.viz.HasActiveFrame(preview.surface));
    }

    #[test]
    fn pending_and_completed_copies_use_the_supplied_readback() {
        let size = viewport(2);
        let mut display = Display::New(
            DisplayTarget::with_pixels(2, &[0; 98]),
            output(),
            crate::DisplayConfig {
                display: |fonts| {
                    let mut engines = browser::DisplayEngines::new(fonts);
                    engines.readback = |_, stride, _, width, y, height| {
                        assert_eq!((stride, width, y, height), (2, 2, 48, 1));
                        Ok(vec![42; 8])
                    };
                    engines
                },
                ..Default::default()
            },
            Default::default(),
            Default::default(),
        );
        for pending in [true, false] {
            let (reply, response) = mpsc::channel();
            display.Handle(Message::CopyOutput {
                expected_viewport: size,
                target: CopyOutputTarget::Page,
                fresh_documents: Vec::new(),
                reply,
            }, &post_swap_skipped(), &post_swap_ack()).unwrap();
            if pending {
                assert!(matches!(response.try_recv(), Err(mpsc::TryRecvError::Empty)));
                display.last_presented_frame = Some((size, provenance()));
                display.FulfillCopyOutputs(size, provenance());
            }
            let copy = response.try_recv().unwrap().unwrap();
            assert_eq!(copy.pixels, [42; 8]);
            assert_eq!(copy.provenance.unwrap().document, provenance().document);
        }
    }

    #[test]
    fn replacing_output_at_the_same_size_redraws_an_unchanged_scene() {
        let root = scene(viewport(320));
        let mut display = Display::New(
            DisplayTarget::Offscreen(Default::default()),
            output(),
            Default::default(),
            Default::default(),
            Default::default(),
        );
        display.scene = Some(root.clone());
        display.last_rendered_placements = Some(Vec::new());
        display.pending_swap = Some(7);
        let skipped = post_swap_skipped();
        let ack = post_swap_ack();
        assert!(!display.Handle(Message::Scene(root), &skipped, &ack).unwrap());
        assert!(!display.pending);

        let requested = display.Handle(Message::Redraw, &skipped, &ack).unwrap();
        assert!(requested);
        assert!(display.pending);
        assert!(display.last_rendered_placements.is_none());
        assert_eq!(display.pending_swap, Some(7));
        display.Handle(Message::SwapAck(7), &skipped, &ack).unwrap();
        assert!(display.pending);
    }

    #[test]
    fn queued_native_swap_survives_resize_but_not_an_embedding_change() {
        use crate::scene::{DeviceRect, Placement};
        use platform::host::output::{OutputDevice, PixelBuffer};
        use std::sync::atomic::{AtomicBool, Ordering};

        // Model a platform callback still queued on the window thread.
        struct PendingOutput(Arc<AtomicBool>);
        impl OutputDevice for PendingOutput {
            type Target = dyn PixelBuffer;

            fn invalidate_pending_presentations(&mut self) {
                self.0.store(true, Ordering::Release);
            }
            fn acquire_frame(&mut self, _: FrameRequest) -> io::Result<SoftwareFrame> {
                unreachable!("the pending swap occupies the only slot")
            }
        }

        let cancelled = Arc::new(AtomicBool::new(false));
        let mut display = Display::New(
            DisplayTarget::Window(Box::new(PendingOutput(cancelled.clone()))),
            output(),
            Default::default(),
            Default::default(),
            Default::default(),
        );
        let mut root = scene(viewport(900));
        root.placements.push(Placement {
            document: (1, 1),
            destination: DeviceRect::new(0, 48, 900, 1),
        });
        display.scene = Some(root.clone());
        display.pending_swap = Some(17);
        let send_scene = |display: &mut Display, scene: &Scene| {
            display.Handle(Message::Scene(scene.clone()), &post_swap_skipped(), &post_swap_ack()).unwrap();
        };
        for width in [901, 905, 897] {
            root.viewport.width = width;
            root.placements[0].destination.width = width;
            send_scene(&mut display, &root);
            assert!(!cancelled.load(Ordering::Acquire));
            assert_eq!(display.pending_swap, Some(17));
            assert!(display.pending);
        }
        root.placements[0].document = (2, 1);
        send_scene(&mut display, &root);
        assert!(cancelled.swap(false, Ordering::AcqRel));
        root.root_revision += 1;
        send_scene(&mut display, &root);
        assert!(cancelled.load(Ordering::Acquire));
        display.Handle(Message::SwapAck(17), &post_swap_skipped(), &post_swap_ack()).unwrap();
        assert!(display.pending_swap.is_none());
    }

    #[test]
    fn shutdown_replies_to_pending_copies_on_both_display_owners() {
        use crate::{DisplayConfig, DisplayExecutor, OrderedBeginFrameSource, WindowCompositor};

        struct Idle;
        impl platform::vsync::VSyncProvider for Idle {
            fn request_vsync(&self) {}
        }
        for display_executor in [DisplayExecutor::DedicatedThread, DisplayExecutor::CompositorThread] {
            let sources = OrderedBeginFrameSource::new(|_| Ok(Box::new(Idle)))
                .unwrap().bind(Arc::new(|_| {})).unwrap();
            let window = WindowCompositor::new(
                Arc::new(|| {}), Default::default(), Default::default(),
                DisplayConfig { display_executor, ..Default::default() },
                Box::new(viz::DisplayScheduler::new(Default::default(), false, true)),
                DisplayTarget::Offscreen(Default::default()), output(), sources,
            ).unwrap();
            // The producer is still unwinding. Its sender must not keep
            // the window alive or strand a copy waiting for the next frame.
            let page = window.attach((1, 1), |_| {});
            let (reply, result) = mpsc::channel();
            window.copy_output(viewport(3), CopyOutputTarget::Page, vec![page.document()], reply).unwrap();
            drop(window);
            let reply = result.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
            assert_eq!(reply.unwrap_err(), "Display stopped");
            drop(page);
        }
    }

    #[test]
    fn resize_then_copy_output_waits_for_matching_presentation() {
        let old = viewport(2);
        let new = viewport(3);
        let mut display = Display::New(
            DisplayTarget::with_pixels(
                old.width,
                &vec![0xff11_1111; old.width as usize * old.height as usize],
            ),
            output(),
            crate::DisplayConfig { capture_frames: true, ..Default::default() },
            Default::default(),
            Default::default(),
        );
        display.scene = Some(scene(old));
        display.last_presented_frame = Some((old, provenance()));
        let (reply, result) = mpsc::channel();
        let post_swap_skipped = post_swap_skipped();
        let post_swap_ack = post_swap_ack();

        let requested = display
            .Handle(
                Message::CopyOutput {
                    expected_viewport: new,
                    target: CopyOutputTarget::Page,
                    fresh_documents: Vec::new(),
                    reply,
                },
                &post_swap_skipped,
                &post_swap_ack,
            )
            .unwrap();

        assert!(!requested);
        assert!(result.try_recv().is_err());
        assert_eq!(display.pending_copy_outputs.len(), 1);

        let requested = display
            .Handle(
                Message::Scene(scene(new)),
                &post_swap_skipped,
                &post_swap_ack,
            )
            .unwrap();
        assert!(requested);
        assert!(result.try_recv().is_err());

        display.target = DisplayTarget::with_pixels(
            new.width,
            &vec![0xff60_5040; new.width as usize * new.height as usize],
        );
        display.FulfillCopyOutputs(new, provenance());
        let captured = result.recv().unwrap().unwrap();
        assert_eq!((captured.width, captured.height), (3, 1));
        assert_eq!(captured.pixels, [0x60, 0x50, 0x40, 255].repeat(3));
        assert!(display.pending_copy_outputs.is_empty());
    }

    #[test]
    fn superseded_copy_output_follows_latest_scene() {
        let expected = viewport(3);
        let replacement = viewport(4);
        let mut display = Display::New(
            DisplayTarget::Offscreen(Default::default()),
            output(),
            crate::DisplayConfig { capture_frames: true, ..Default::default() },
            Default::default(),
            Default::default(),
        );
        display.scene = Some(scene(expected));
        let (reply, result) = mpsc::channel();
        let post_swap_skipped = post_swap_skipped();
        let post_swap_ack = post_swap_ack();
        display
            .Handle(
                Message::CopyOutput {
                    expected_viewport: expected,
                    target: CopyOutputTarget::Toolbar,
                    fresh_documents: Vec::new(),
                    reply,
                },
                &post_swap_skipped,
                &post_swap_ack,
            )
            .unwrap();

        display
            .Handle(
                Message::Scene(scene(replacement)),
                &post_swap_skipped,
                &post_swap_ack,
            )
            .unwrap();

        assert!(result.try_recv().is_err());
        assert_eq!(display.pending_copy_outputs.len(), 1);
        display.target = DisplayTarget::with_pixels(
            replacement.width,
            &vec![0xff30_2010; replacement.width as usize * replacement.height as usize],
        );
        display.FulfillCopyOutputs(replacement, provenance());
        let captured = result.recv().unwrap().unwrap();
        assert_eq!(captured.width, replacement.width);
        assert!(display.pending_copy_outputs.is_empty());
    }
}
