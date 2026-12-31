//! Window presentation receives placement and already rendered Page surfaces.
//! No document, paint artifact, Page compositor, or raster worker lives here.
use crate::{
    begin_frame_source::{BeginFrame, LogicalBeginFrameSource},
    display::{self, Display},
    engine::{Output, UserEvent},
    presentation_runtime::{Config, DisplayExecutor},
    window_surface::DisplayTarget,
};
use base_containers::FlatMap;
use foundation::begin_frame::BeginFrameSource;
use platform::host::output::FrameCompletion;
use std::{
    io,
    sync::{mpsc, Arc},
    time::{Duration, Instant},
};

/// Window-owned availability of the surfaces embedded by the current Scene.
/// Desktop DelegatedFrameHost::EmbedSurface uses a zero-frame resize deadline:
/// an existing fallback surface is drawable even at the preceding size. Page
/// producers remain independent; geometry mismatch must not make Display wait
/// for their next frames. Browser-owned tab state still uses its revision fence.
#[derive(Default)]
struct SurfaceReadiness {
    scene: Option<crate::page_presentation::Scene>,
    viewports: FlatMap<crate::page_presentation::Document, crate::engine::Viewport>,
    local_surface_ids:
        FlatMap<crate::page_presentation::Document, compositor::frame::LocalSurfaceId>,
    embedder_revisions: FlatMap<crate::page_presentation::Document, u64>,
    /// DisplayDamageTracker::surface_states_, per Page producer.
    begin_frame_states: FlatMap<crate::page_presentation::Document, SurfaceBeginFrameState>,
    #[cfg_attr(not(test), allow(dead_code))]
    ready_damage: bool,
    interaction_damage: bool,
}

/// DisplayDamageTracker::SurfaceBeginFrameState
/// (components/viz/service/display/display_damage_tracker.h): the last
/// BeginFrame the producer was sent and the last one it acknowledged, with a
/// CompositorFrame or with DidNotProduceFrame.
#[derive(Clone, Copy, Default)]
struct SurfaceBeginFrameState {
    last_args: Option<viz::BeginFrameId>,
    last_ack: Option<viz::BeginFrameId>,
    // Used only by the host pre-commit wait. Viz still requires a real ack.
    late_deadline: Option<viz::BeginFrameId>,
}

impl SurfaceBeginFrameState {
    fn pending(&self, frame_id: viz::BeginFrameId) -> bool {
        self.last_args == Some(frame_id) && self.last_ack != Some(frame_id)
    }
}

impl SurfaceReadiness {
    fn affects_current_scene(&self, document: crate::page_presentation::Document) -> bool {
        self.scene.as_ref().is_some_and(|scene| {
            scene
                .visible_documents()
                // The document generation may advance during a same-tab
                // navigation. It still replaces the Surface embedded by this
                // tab view. A different tab id is unreachable from this root.
                .any(|visible| visible.0 == document.0)
        })
    }

    fn observe_page(&mut self, interaction: bool) -> bool {
        let all_ready = self.all_placed_surfaces_available();
        if all_ready {
            self.ready_damage = true;
            self.interaction_damage |= interaction;
        }
        all_ready
    }

    fn observe(&mut self, message: &display::Message) -> Option<bool> {
        match message {
            display::Message::Visibility(false) => None,
            display::Message::Visibility(true) | display::Message::Redraw => {
                Some(self.observe_page(false))
            }
            display::Message::Scene(scene) => {
                // DisplayDamageTracker::OnSurfaceMarkedForDestruction: a
                // destroyed producer is no longer expected to answer.
                self.begin_frame_states
                    .retain(|document, _| scene.live_documents.contains(document));
                self.scene = Some(scene.clone());
                // A tab switch normally selects an already submitted Surface.
                // Treat that retained surface as ready immediately, including
                // during resize. The new child surface replaces its fallback
                // independently when it arrives.
                let all_ready = self.all_placed_surfaces_available();
                self.ready_damage = all_ready;
                // Scene geometry is browser state, not user interaction.
                // Do not let a stale content fallback select the interaction
                // deadline before the exact toolbar/root surface arrives.
                self.interaction_damage = false;
                Some(all_ready)
            }
            display::Message::Prepare { submitted } => {
                let document = submitted.provenance.document;
                let local_surface_id = submitted.frame.local_surface_id;
                let Some(parameters) = submitted
                    .frame
                    .frame
                    .render_pass_list
                    .last()
                    .map(|pass| (pass.output_rect.width(), pass.output_rect.height()))
                else {
                    return None;
                };
                if let Some(current) = self.local_surface_ids.get(&document) {
                    let same_embed = current.embed_token == local_surface_id.embed_token;
                    if same_embed && !local_surface_id.IsSameOrNewerThan(current) {
                        return None;
                    }
                    if *current == local_surface_id
                        && self.viewports.get(&document).is_some_and(|viewport| {
                            parameters != (viewport.width as i32, viewport.height as i32)
                        })
                    {
                        return None;
                    }
                }
                // RenderFrameMetadataProviderImpl::OnRenderFrameMetadataChanged
                // (render_frame_metadata_provider_impl.cc:128-154) notifies
                // RenderWidgetHostImpl::OnLocalSurfaceIdChanged (:2966-2984)
                // before activation. Repeated frames of the old Surface cannot
                // acknowledge a newer resize. Do not wait behind Display draws.
                let previous = self.local_surface_ids.insert(document, local_surface_id);
                if previous != Some(local_surface_id) {
                    (submitted.visual_properties_ack)();
                }
                self.viewports.insert(document, submitted.viewport);
                self.embedder_revisions.insert(
                    document,
                    submitted
                        .provenance
                        .content
                        .map_or(0, |content| content.embedder_revision),
                );
                self.affects_current_scene(document)
                    .then(|| self.observe_page(submitted.is_handling_interaction))
            }
            display::Message::CopyOutput {
                expected_viewport, ..
            } => {
                // DirectRenderer copy requests count as display damage. Keep
                // the request behind the exact root Scene so a resize followed
                // immediately by capture cannot schedule the preceding size.
                let all_ready = self
                    .scene
                    .as_ref()
                    .is_some_and(|scene| scene.viewport == *expected_viewport)
                    && self.all_placed_surfaces_available();
                if all_ready {
                    self.ready_damage = true;
                }
                Some(all_ready)
            }
            display::Message::Submit { .. }
            | display::Message::SwapAck(_)
            | display::Message::Stop => None,
        }
    }

    fn all_placed_surfaces_available(&self) -> bool {
        self.scene.as_ref().is_some_and(|scene| {
            !scene.placements.is_empty()
                && scene.visible_documents().all(|requested| {
                    let selected = self.viewports.get(&requested).or_else(|| {
                        // DelegatedFrameHost keeps the previous document's
                        // Surface in the same tab view until the new
                        // document submits its first frame.
                        self.viewports
                            .iter()
                            .rev()
                            .find_map(|(document, viewport)| {
                                (document.0 == requested.0).then_some(viewport)
                            })
                    });
                    let surface_available = selected.is_some()
                        || (selected.is_none()
                            // The browser chrome must itself have a frame before
                            // a root can be presented. A newly selected content
                            // view is different: before its first frame Chromium
                            // draws the root with that child absent, exposing the
                            // view background instead of retaining the old tab.
                            && scene.active_document == Some(requested));
                    let revision_ready = requested.0 != 0
                        || self
                            .embedder_revisions
                            .get(&requested)
                            .copied()
                            .unwrap_or(0)
                            == scene.root_revision;
                    // BrowserView adopts new root bounds synchronously. Until
                    // our Page-backed toolbar submits that size, its existing
                    // Surface is the same zero-frame-deadline fallback used by
                    // WebContents: retain its source dimensions and clip it,
                    // never scale it. The browser-owned revision fence above
                    // still prevents a tab-state mismatch.
                    surface_available && revision_ready
                })
        })
    }

    // Damage waiting for a swap slot is independent of producers that still
    // owe an answer to the current BeginFrame (has_pending_surfaces).
    fn has_ready_damage(&self) -> bool {
        self.ready_damage
    }

    fn has_interaction_damage(&self) -> bool {
        self.interaction_damage
    }

    fn did_schedule_draw(&mut self) {
        self.ready_damage = false;
        self.interaction_damage = false;
    }

    /// DisplayDamageTracker::OnSurfaceDamageExpected
    /// (display_damage_tracker.cc:249-271), reached from
    /// CompositorFrameSinkSupport::OnBeginFrame through
    /// SurfaceManager::SurfaceDamageExpected.
    fn surface_damage_expected(
        &mut self,
        document: crate::page_presentation::Document,
        frame_id: viz::BeginFrameId,
    ) {
        self.begin_frame_states
            .get_or_insert_with(document, SurfaceBeginFrameState::default)
            .last_args = Some(frame_id);
    }

    /// The BeginFrameAck half of DisplayDamageTracker::ProcessSurfaceDamage
    /// (display_damage_tracker.cc:118-132): a submitted CompositorFrame or a
    /// DidNotProduceFrame acknowledges its BeginFrame. Stray acks for a prior
    /// BeginFrame never replace a newer one. Returns whether the ack was
    /// recorded (Chromium's `valid_ack`).
    fn surface_acked(
        &mut self,
        document: crate::page_presentation::Document,
        frame_id: viz::BeginFrameId,
    ) -> bool {
        if !frame_id.IsSequenceValid() {
            return false;
        }
        let Some(state) = self.begin_frame_states.get_mut(&document) else {
            return false;
        };
        // BeginFrameId::IsNextInSequenceTo (begin_frame_args.cc): the stored
        // ack is from the same source and later than this one.
        if state.last_ack.is_some_and(|last| {
            last.source_id == frame_id.source_id && last.sequence_number > frame_id.sequence_number
        }) {
            return false;
        }
        state.last_ack = Some(frame_id);
        true
    }

    /// DisplayDamageTracker::HasPendingSurfaces
    /// (display_damage_tracker.cc:150-185): a producer that was sent the
    /// current BeginFrame and has neither submitted for it nor acknowledged it
    /// keeps the DisplayScheduler in its regular deadline.
    /// Its third exemption, Surface::HasUnackedActiveFrame, covers producers
    /// throttled on CompositorFrameAck; a Page producer is never throttled by
    /// Viz (ImplPresentation::accept_output acknowledges each submission
    /// itself), so the exemption never applies here.
    fn has_pending_begin_frame_surfaces(&self, current: viz::BeginFrameId) -> bool {
        current.IsSequenceValid()
            && self.begin_frame_states.values().any(|state| state.pending(current))
    }

    fn late_deadline(&mut self, document: crate::page_presentation::Document, frame_id: viz::BeginFrameId) {
        if let Some(state) = self.begin_frame_states.get_mut(&document) {
            if state.pending(frame_id) {
                state.late_deadline = Some(frame_id);
            }
        }
    }

    fn has_pending_host_draw(&self, current: viz::BeginFrameId) -> bool {
        current.IsSequenceValid()
            && self.begin_frame_states.values().any(|state| {
                state.pending(current) && state.late_deadline != Some(current)
            })
    }

    /// The DisplayScheduler's `has_pending_surfaces_` input. Besides the
    /// producers that still owe the current BeginFrame, a Scene whose placed
    /// surfaces are not all drawable yet (no fallback, or a different
    /// browser-owned revision) waits as Chromium waits for a missing root
    /// frame.
    fn has_pending_surfaces(&self, current: viz::BeginFrameId) -> bool {
        !self.all_placed_surfaces_available() || self.has_pending_begin_frame_surfaces(current)
    }
}

pub(crate) enum Command {
    Display(display::Message),
    Tick(BeginFrame),
    SwapSkipped,
    Ack(u64),
    /// SurfaceManager::SurfaceDamageExpected: a Page producer that needs
    /// BeginFrames was sent this one (CompositorFrameSinkSupport::OnBeginFrame).
    SurfaceDamageExpected {
        document: crate::page_presentation::Document,
        frame_id: viz::BeginFrameId,
    },
    LateDeadline {
        document: crate::page_presentation::Document,
        frame_id: viz::BeginFrameId,
    },
    /// CompositorFrameSinkSupport::DidNotProduceFrame: the producer
    /// acknowledged this BeginFrame without a CompositorFrame.
    DidNotProduceFrame {
        document: crate::page_presentation::Document,
        frame_id: viz::BeginFrameId,
    },
}
pub(crate) fn spawn(
    initialize_thread: platform::ThreadInitializer,
    font_render: platform::font::FontRenderSettings,
    raster: crate::MemoryAllocator,
    config: Config,
    mut scheduler: crate::WindowScheduler,
    target: DisplayTarget,
    output: Output,
    source: Arc<LogicalBeginFrameSource>,
) -> io::Result<mpsc::Sender<Command>> {
    let (sender, receiver) = mpsc::channel();
    let ticks = sender.clone();
    source.SetClient(Arc::new(move |frame| {
        let _ = ticks.send(Command::Tick(frame));
    }))?;
    let reply = sender.clone();
    std::thread::Builder::new()
        .name("window-presentation".into())
        .stack_size(crate::thread_stack::RENDER)
        .spawn(move || {
            initialize_thread();
            let _scope = browser_tracing::scope(browser_tracing::Context {
                target_id: 1,
                ..Default::default()
            });
            let result = run(
                initialize_thread, font_render, raster, config, scheduler.as_mut(),
                target, output.clone(), source, receiver, reply,
            );
            if let Err(error) = result {
                (output.notify)(UserEvent::Fatal(crate::engine::FatalError::new(
                    "window-presentation",
                    error,
                )));
            }
        })?;
    Ok(sender)
}
pub(crate) enum DisplayWork {
    Command(display::Message),
    SwapAckReady,
}

fn display_timing(frame: BeginFrame) -> viz::FrameTiming {
    viz::FrameTiming {
        frame_id: viz::BeginFrameId {
            source_id: frame.source_id,
            sequence_number: frame.sequence_number,
        },
        frame_time: frame.frame_time,
        interval: frame.interval,
        source_deadline: frame.deadline,
    }
}

// Chromium runs the scheduler and Display::DrawAndSwap on one sequence
// (display_scheduler.cc:810-838, display.cc:1099-1103,1138-1141). With
// a dedicated display thread the queued draw must already occupy a slot.
// Every draw completes with either a real swap ACK or a skipped swap.
fn scheduled_draw(
    scheduler: &mut dyn viz::IDisplaySchedulerEngine<BeginFrame>,
    frame: BeginFrame,
) -> DisplayWork {
    browser_tracing::instant(
        "compositor",
        "Window.Draw",
        &[
            ("id", frame.sequence_number as f64),
            ("source_id", frame.source_id as f64),
        ],
    );
    scheduler.DidSwapBuffers();
    DisplayWork::Command(display::Message::Submit { frame })
}

// display_scheduler.cc:866-890 and begin_frame_source.cc:152-171,578-581.
// Chromium wakes a throttled source after releasing the swap slot. Here the
// physical pulse is shared with Page and may already have been consumed.
// Renew demand only if the deadline closed with undrawn damage. An open
// interval is rescheduled by the ACK itself and retains its original ID.
fn release_swap_slot(
    scheduler: &mut dyn viz::IDisplaySchedulerEngine<BeginFrame>,
    surfaces: &SurfaceReadiness,
) -> bool {
    let throttled = !scheduler.CanDrawAndSwap();
    scheduler.DidReceiveSwapBuffersAck();
    throttled
        && surfaces.has_ready_damage()
        && !scheduler.InsideBeginFrameDeadlineInterval()
        && scheduler.CanDrawAndSwap()
}

fn apply_display_work(
    display: &mut Display,
    acks: &mpsc::Receiver<u64>,
    work: DisplayWork,
    completion: Option<&FrameCompletion>,
    post_swap_skipped: &Arc<dyn Fn() + Send + Sync>,
    post_ack: &Arc<dyn Fn(u64) + Send + Sync>,
) -> io::Result<Vec<display::Effect>> {
    // Completion tokens have their own queue and are consumed by the Display
    // owner before any queued draw, exactly as in the previous executor.
    let mut effects = Vec::new();
    while let Ok(id) = acks.try_recv() {
        effects.extend(display.Handle(
            display::Message::SwapAck(id),
            post_swap_skipped,
            post_ack,
        )?);
    }
    if let DisplayWork::Command(message) = work {
        let tick = match &message {
            display::Message::Submit { frame } => Some(frame.frame_time),
            _ => None,
        };
        let result = display.Handle(message, post_swap_skipped, post_ack);
        if let (Some(done), Some(time)) = (completion, tick) {
            done(time);
        }
        effects.extend(result?);
    }
    Ok(effects)
}
fn run(
    initialize_thread: platform::ThreadInitializer,
    font_render: platform::font::FontRenderSettings,
    raster: crate::MemoryAllocator,
    config: Config,
    scheduler: &mut dyn viz::IDisplaySchedulerEngine<BeginFrame>,
    mut target: DisplayTarget,
    output: Output,
    source: Arc<LogicalBeginFrameSource>,
    receiver: mpsc::Receiver<Command>,
    reply: mpsc::Sender<Command>,
) -> io::Result<()> {
    let completion = target.device().frame_completion();
    let (acks, ack_receiver) = mpsc::channel();
    let swap_skipped_reply = reply.clone();
    let post_swap_skipped: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
        let _ = swap_skipped_reply.send(Command::SwapSkipped);
    });
    let post_ack: Arc<dyn Fn(u64) + Send + Sync> = Arc::new(move |id| {
        if acks.send(id).is_ok() {
            let _ = reply.send(Command::Ack(id));
        }
    });
    let mut local = None;
    let mut remote = None;
    if config.display_executor == DisplayExecutor::DedicatedThread {
        let (sender, receiver) = mpsc::channel();
        remote = Some(sender);
        let source = source.clone();
        let post_swap_skipped = post_swap_skipped.clone();
        let post_ack = post_ack.clone();
        let completion = completion.clone();
        std::thread::Builder::new()
            .name("window-display".into())
            .stack_size(crate::thread_stack::RENDER)
            .spawn(move || {
                initialize_thread();
                let mut display = Display::New(target, output.clone(), config, font_render, raster);
                while let Ok(work) = receiver.recv() {
                    if matches!(work, DisplayWork::Command(display::Message::Stop)) {
                        break;
                    }
                    let result = apply_display_work(
                        &mut display,
                        &ack_receiver,
                        work,
                        completion.as_ref(),
                        &post_swap_skipped,
                        &post_ack,
                    );
                    match result {
                        Ok(effects) => {
                            for _ in effects {
                                source.request_begin_frame();
                            }
                        }
                        Err(error) => {
                            (output.notify)(UserEvent::Fatal(crate::engine::FatalError::new(
                                "display", error,
                            )));
                            break;
                        }
                    }
                }
            })?;
    } else {
        local = Some((
            Display::New(target, output, config, font_render, raster),
            ack_receiver,
        ));
    }
    let mut dispatch = |work| -> io::Result<()> {
        if let Some(sender) = &remote {
            sender
                .send(work)
                .map_err(|_| io::Error::other("Display stopped"))?;
        } else if let Some((display, acks)) = &mut local {
            for _ in apply_display_work(
                display,
                acks,
                work,
                completion.as_ref(),
                &post_swap_skipped,
                &post_ack,
            )? {
                source.request_begin_frame();
            }
        }
        Ok(())
    };
    let mut surfaces = SurfaceReadiness::default();
    // DisplayScheduler::current_begin_frame_args_ (its frame id).
    let mut current_begin_frame = viz::BeginFrameId::default();
    let mut awaiting_damage = None;
    loop {
        let timeout = scheduler
            .NextDeadline()
            .map_or(Duration::from_secs(1), |t| {
                t.saturating_duration_since(Instant::now())
            });
        match receiver.recv_timeout(timeout) {
            Ok(Command::Display(display::Message::Stop))
            | Err(mpsc::RecvTimeoutError::Disconnected) => {
                dispatch(DisplayWork::Command(display::Message::Stop))?;
                return Ok(());
            }
            Ok(Command::SurfaceDamageExpected { document, frame_id }) => {
                browser_tracing::instant(
                    "compositor",
                    "Window.Expected",
                    &[
                        ("id", frame_id.sequence_number as f64),
                        ("source_id", frame_id.source_id as f64),
                        ("tab_id", document.0 as f64),
                        ("document_generation", document.1 as f64),
                    ],
                );
                surfaces.surface_damage_expected(document, frame_id);
                // DisplayDamageTracker::NotifyPendingSurfacesChanged ->
                // DisplayScheduler::OnPendingSurfacesChanged. Outside a
                // deadline interval the next OnBeginFrame recomputes it.
                scheduler.OnPendingSurfacesChanged(surfaces.has_pending_surfaces(current_begin_frame));
            }
            Ok(Command::LateDeadline { document, frame_id }) => {
                surfaces.late_deadline(document, frame_id);
            }
            Ok(Command::DidNotProduceFrame { document, frame_id }) => {
                browser_tracing::instant(
                    "compositor",
                    "Window.Empty",
                    &[
                        ("id", frame_id.sequence_number as f64),
                        ("source_id", frame_id.source_id as f64),
                        ("tab_id", document.0 as f64),
                        ("document_generation", document.1 as f64),
                    ],
                );
                // ProcessSurfaceDamage without display damage: a valid ack
                // only notifies pending surfaces changed
                // (display_damage_tracker.cc:134-138).
                if surfaces.surface_acked(document, frame_id) {
                    scheduler
                        .OnPendingSurfacesChanged(surfaces.has_pending_surfaces(current_begin_frame));
                }
            }
            Ok(Command::Display(message)) => {
                if let display::Message::Visibility(visible) = &message {
                    scheduler.SetVisible(*visible);
                }
                let all_surfaces_ready = surfaces.observe(&message);
                let (damage_frame_id, acked) = match &message {
                    display::Message::Prepare { submitted } => {
                        let frame_id = submitted.frame.frame.metadata.begin_frame_ack.frame_id;
                        browser_tracing::instant(
                            "compositor",
                            "Window.Prepared",
                            &[
                                ("id", frame_id.sequence_number as f64),
                                ("source_id", frame_id.source_id as f64),
                                ("tab_id", submitted.provenance.document.0 as f64),
                                ("document_generation", submitted.provenance.document.1 as f64),
                                ("frame_token", submitted.frame.frame.metadata.frame_token as f64),
                                ("ready", (all_surfaces_ready == Some(true)) as u8 as f64),
                            ],
                        );
                        let frame_id = viz::BeginFrameId {
                            source_id: frame_id.source_id,
                            sequence_number: frame_id.sequence_number,
                        };
                        // The submitted frame's BeginFrameAck ends the
                        // producer's pending state for that BeginFrame
                        // (DisplayDamageTracker::ProcessSurfaceDamage).
                        let acked =
                            surfaces.surface_acked(submitted.provenance.document, frame_id);
                        (frame_id, acked)
                    }
                    _ => (viz::BeginFrameId::default(), false),
                };
                dispatch(DisplayWork::Command(message))?;
                if all_surfaces_ready.is_none() && acked {
                    // A frame that does not damage this display still
                    // acknowledges its BeginFrame
                    // (display_damage_tracker.cc:134-138).
                    scheduler
                        .OnPendingSurfacesChanged(surfaces.has_pending_surfaces(current_begin_frame));
                }
                if let Some(all_surfaces_ready) = all_surfaces_ready {
                    // Damage after a completed deadline belongs to the next
                    // scheduler opportunity. Chromium's optional previous-frame
                    // swap requires CanDrawForPreviousFrame; a deadline alone
                    // does not authorize another Submit for the same frame.
                    // Source: components/viz/service/display/
                    //         display_scheduler.cc OnDisplayDamaged.
                    //
                    // SurfaceDamageObserver has already folded the submitted
                    // CompositorFrameMetadata into DamageTracker at this
                    // point in Chromium. Preserve that ordering here: active
                    // scroll damage is ready now and therefore selects the
                    // immediate deadline instead of waiting until the regular
                    // display draw deadline and missing Core Animation's latch.
                    // is_handling_interaction is aggregate display-frame state.
                    // A previous-size fallback satisfies the desktop resize
                    // deadline. Missing required surfaces, a different
                    // browser-owned tab revision, or a producer that still
                    // owes the current BeginFrame keep this root pending.
                    //
                    // Interaction damage only bypasses pending producers for
                    // the display frame whose deadline interval it arrived in.
                    // Damage that arrives after that frame's deadline has
                    // already run (DidFinishFrame) is late damage for the
                    // previous frame: it must not make the next BeginFrame
                    // immediate before the producers that were just sent that
                    // BeginFrame answer it, otherwise every later frame is
                    // drawn one vsync after the BeginFrame that produced it.
                    if all_surfaces_ready
                        && surfaces.has_interaction_damage()
                        && scheduler.InsideBeginFrameDeadlineInterval()
                    {
                        scheduler.SetDamageDueToInteraction(true);
                    }
                    scheduler.OnPendingSurfacesChanged(
                        !all_surfaces_ready
                            || surfaces.has_pending_begin_frame_surfaces(current_begin_frame),
                    );
                    if let Some(frame) = scheduler.OnDisplayDamaged(damage_frame_id, Instant::now())
                    {
                        surfaces.did_schedule_draw();
                        dispatch(scheduled_draw(scheduler, frame))?;
                    }
                }
                if all_surfaces_ready.is_some() {
                    source.request_begin_frame();
                }
            }
            Ok(Command::Tick(frame)) => {
                browser_tracing::instant(
                    "compositor",
                    "Window.Tick",
                    &[
                        ("id", frame.sequence_number as f64),
                        ("source_id", frame.source_id as f64),
                    ],
                );
                let timing = display_timing(frame);
                current_begin_frame = timing.frame_id;
                awaiting_damage = completion.as_ref().map(|_| timing.frame_time);
                if let Some(previous) = scheduler.OnBeginFrameContinuation(frame, timing) {
                    surfaces.did_schedule_draw();
                    dispatch(scheduled_draw(scheduler, previous))?;
                }
                // DisplayScheduler::OnBeginFrameContinuation ->
                // UpdateHasPendingSurfaces (display_scheduler.cc:461-484) and
                // DesiredBeginFrameDeadlineMode (display_scheduler.cc:717-770).
                // The ordered source ran the compositor phase first, so every
                // Page producer sent this BeginFrame has already posted its
                // SurfaceDamageExpected ahead of this Tick. While one of them
                // owes it a frame or an ack the deadline is regular; its
                // submission (or DidNotProduceFrame) then reschedules the
                // deadline to immediate, so the frame produced for this
                // BeginFrame is drawn in this interval. With nothing pending
                // the deadline is immediate. Undrawn damage that arrived after
                // the previous deadline no longer selects the immediate
                // deadline by itself, and its interaction state stays with the
                // finished display frame (see the Prepare arm above).
                surfaces.interaction_damage = false;
                scheduler.OnPendingSurfacesChanged(surfaces.has_pending_surfaces(current_begin_frame));
                scheduler.DidPrepareFrame();
            }
            Ok(completion @ (Command::SwapSkipped | Command::Ack(_))) => {
                let resume = release_swap_slot(scheduler, &surfaces);
                if let Command::Ack(id) = completion {
                    browser_tracing::instant(
                        "compositor",
                        "Window.SwapAck",
                        &[("present_sequence", id as f64)],
                    );
                    dispatch(DisplayWork::SwapAckReady)?;
                }
                if resume {
                    source.request_begin_frame();
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        if let Some(frame) = scheduler.TakeIfDrawDue(Instant::now()) {
            awaiting_damage = None;
            surfaces.did_schedule_draw();
            dispatch(scheduled_draw(scheduler, frame))?;
        }
        // Only the worker completes a scheduled draw. A Page waiting solely
        // for a possible new tree need not hold the host transaction open.
        // Keep its Viz deadline and submission path intact.
        if let (Some(done), Some(time)) = (&completion, awaiting_damage) {
            if !scheduler.InsideBeginFrameDeadlineInterval()
                || (!scheduler.ShouldDraw()
                    && !surfaces.has_pending_host_draw(current_begin_frame))
            {
                awaiting_damage = None;
                done(time);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        engine::Viewport,
        page_presentation::{DeviceRect, Placement, Scene},
    };

    #[test]
    fn producer_is_pending_until_it_answers_the_current_begin_frame() {
        let content = (1, 1);
        let frame = |sequence_number| viz::BeginFrameId {
            source_id: 1,
            sequence_number,
        };
        let mut state = SurfaceReadiness::default();
        // Never sent a BeginFrame: not pending.
        assert!(!state.has_pending_begin_frame_surfaces(frame(5)));
        state.surface_damage_expected(content, frame(5));
        assert!(state.has_pending_begin_frame_surfaces(frame(5)));
        // A stale ack for an earlier BeginFrame does not answer this one.
        assert!(state.surface_acked(content, frame(4)));
        assert!(state.has_pending_begin_frame_surfaces(frame(5)));
        // Its CompositorFrame (or DidNotProduceFrame) for this BeginFrame does.
        assert!(state.surface_acked(content, frame(5)));
        assert!(!state.has_pending_begin_frame_surfaces(frame(5)));
        // An older ack never replaces the newer one.
        assert!(!state.surface_acked(content, frame(4)));
        assert!(!state.has_pending_begin_frame_surfaces(frame(5)));
        // The next BeginFrame makes it pending again; an expectation for a
        // later BeginFrame does not hold the current one.
        state.surface_damage_expected(content, frame(6));
        assert!(state.has_pending_begin_frame_surfaces(frame(6)));
        assert!(!state.has_pending_begin_frame_surfaces(frame(5)));
    }

    #[test]
    fn late_input_deadline_releases_only_its_own_host_wait() {
        let mut state = SurfaceReadiness::default();
        let content = (1, 1);
        let controls = (0, 0);
        let frame = viz::BeginFrameId { source_id: 1, sequence_number: 5 };
        let next = viz::BeginFrameId { sequence_number: 6, ..frame };
        state.surface_damage_expected(content, frame);
        state.surface_damage_expected(controls, frame);
        state.late_deadline(content, frame);
        assert!(state.has_pending_host_draw(frame));
        assert!(state.surface_acked(controls, frame));
        assert!(!state.has_pending_host_draw(frame));
        assert!(state.has_pending_begin_frame_surfaces(frame));
        assert!(state.surface_acked(content, frame));
        assert!(!state.has_pending_begin_frame_surfaces(frame));

        state.surface_damage_expected(content, next);
        state.late_deadline(content, frame);
        assert!(state.has_pending_host_draw(next));
        assert!(state.has_pending_begin_frame_surfaces(next));
    }

    #[test]
    fn queued_draw_throttles_resize_until_display_completes_it() {
        let start = Instant::now();
        let interval = Duration::from_micros(16_667);
        let mut scheduler = viz::DisplayScheduler::new(viz::PendingSwapParams::default(), false, true);
        let tick = |sequence_number: u32, scheduler: &mut dyn viz::IDisplaySchedulerEngine<BeginFrame>| {
            let frame_time = start + interval * sequence_number;
            let frame = BeginFrame::from(foundation::begin_frame::BeginFrameArgs {
                source_id: 1,
                sequence_number: u64::from(sequence_number),
                frame_time,
                interval,
                deadline: frame_time + interval,
            });
            scheduler.OnBeginFrameContinuation(frame, display_timing(frame))
        };
        // Each resize supplies damage independently of the clock.
        scheduler.SetNeedsOneBeginFrame(true);
        assert!(tick(1, &mut scheduler).is_none());
        let first = tick(2, &mut scheduler).unwrap();
        let _queued = scheduled_draw(&mut scheduler, first);
        scheduler.SetNeedsOneBeginFrame(true);
        // Neither deadline may enqueue another draw while Display is busy.
        assert!(tick(3, &mut scheduler).is_none());
        assert!(tick(4, &mut scheduler).is_none());
        let mut surfaces = SurfaceReadiness { ready_damage: true, ..Default::default() };
        assert!(!release_swap_slot(&mut scheduler, &surfaces));
        assert_eq!(tick(5, &mut scheduler).unwrap().sequence_number, 4);

        // The last spring update arrives while the preceding swap is busy.
        // After its deadline Page has gone idle. Only the ACK can wake it.
        scheduler.DidSwapBuffers();
        scheduler.SetNeedsOneBeginFrame(true);
        assert!(scheduler.OnBeginFrameDeadline(start + interval * 6).is_none());
        assert!(release_swap_slot(&mut scheduler, &surfaces));
        assert!(tick(7, &mut scheduler).is_none());
        let last = scheduler.OnBeginFrameDeadline(start + interval * 8).unwrap();
        assert_eq!(last.sequence_number, 7);
        surfaces.did_schedule_draw();
        let _queued = scheduled_draw(&mut scheduler, last);
        assert!(!release_swap_slot(&mut scheduler, &surfaces));

        // Hand off a live instance with an outstanding swap and a two-slot
        // budget. Rebuilding the default scheduler loses both facts.
        let params = viz::PendingSwapParams { max_pending_swaps: 2, ..Default::default() };
        let mut selected = viz::DisplaySchedulerEngine::new(params, false, true);
        selected.SetNeedsOneBeginFrame(true);
        selected.DidSwapBuffers();
        let mut options = crate::Options::without_script(None);
        options.display_scheduler = Some(Box::new(selected));
        let mut installed = options.take_display_scheduler();
        let scheduler = installed.as_mut();
        assert!(tick(9, scheduler).is_none());
        assert!(scheduler.CanDrawAndSwap());
        scheduler.DidPrepareFrame();
        let queued = tick(10, scheduler).unwrap();
        assert_eq!(queued.sequence_number, 9);
        let _queued = scheduled_draw(scheduler, queued);
        scheduler.OnDisplayDamaged(viz::BeginFrameId::default(), start + interval * 10);
        assert!(!scheduler.CanDrawAndSwap());
        assert!(!release_swap_slot(scheduler, &surfaces));
        assert!(scheduler.CanDrawAndSwap());
    }

    #[test]
    fn resize_damage_uses_available_fallback_surfaces() {
        let toolbar = (0, 0);
        let content = (1, 1);
        let mut state = SurfaceReadiness::default();
        state.observe(&display::Message::Scene(Scene {
            viewport: Viewport {
                toolbar_height: 86,
                toolbar_at_bottom: false,
                width: 1000,
                height: 700,
                scale: 1.0,
            },
            browser_root: Default::default(),
            selection_target: None,
            active_document: Some(content),
            embedded: vec![(content, viz::adapter::SurfaceId(2))],
            placements: vec![Placement {
                document: toolbar,
                destination: DeviceRect::new(0, 0, 1000, 700),
            }],
            live_documents: vec![toolbar, content],
            background_documents: Vec::new(),
            tab_switcher_open: false,
            metadata: Vec::new(),
            root_revision: 0,
        }));

        state.viewports.insert(
            toolbar,
            Viewport {
                toolbar_height: 0,
                toolbar_at_bottom: false,
                width: 1000,
                height: 700,
                scale: 1.0,
            },
        );
        assert!(state.affects_current_scene(content));
        assert!(!state.affects_current_scene((2, 1)));
        assert!(state.observe_page(true));
        assert!(state.has_ready_damage());
        assert!(state.has_interaction_damage());
        state.viewports.insert(
            content,
            Viewport {
                toolbar_height: 0,
                toolbar_at_bottom: false,
                width: 900,
                height: 614,
                scale: 1.0,
            },
        );
        assert!(state.observe_page(false));
        assert!(state.has_ready_damage());
        state.viewports.insert(
            content,
            Viewport {
                toolbar_height: 0,
                toolbar_at_bottom: false,
                width: 1000,
                height: 614,
                scale: 1.0,
            },
        );
        assert!(state.observe_page(false));
        assert!(state.has_ready_damage());
        assert!(state.has_interaction_damage());

        state.did_schedule_draw();
        assert!(!state.has_ready_damage());
        assert!(!state.has_interaction_damage());

        // A toolbar Page may finish the next browser mutation before the host
        // Scene message reaches Display. The newer toolbar must wait for its
        // matching root commit instead of appearing over the previous tab.
        state.embedder_revisions.insert(toolbar, 1);
        assert!(!state.observe_page(false));
        assert!(!state.has_ready_damage());
        let mut next_toolbar_scene = state.scene.clone().unwrap();
        next_toolbar_scene.root_revision = 1;
        assert_eq!(
            state.observe(&display::Message::Scene(next_toolbar_scene)),
            Some(true)
        );
        state.did_schedule_draw();

        let next_content = (1, 2);
        assert_eq!(
            state.observe(&display::Message::Scene(Scene {
                viewport: Viewport {
                    toolbar_height: 86,
                    toolbar_at_bottom: false,
                    width: 1000,
                    height: 700,
                    scale: 1.0,
                },
                browser_root: Default::default(),
                selection_target: None,
                active_document: Some(next_content),
                embedded: vec![(content, viz::adapter::SurfaceId(2))],
                placements: vec![Placement {
                    document: toolbar,
                    destination: DeviceRect::new(0, 0, 1000, 700),
                }],
                live_documents: vec![toolbar, next_content],
                background_documents: Vec::new(),
                tab_switcher_open: false,
                metadata: Vec::new(),
                root_revision: 1,
            })),
            Some(true),
            "the previous document surface keeps a same-tab navigation drawable"
        );
        assert!(state.has_ready_damage());
        assert!(!state.has_interaction_damage());
    }

    #[test]
    fn resized_root_uses_stale_toolbar_without_latching_interaction() {
        let toolbar = (0, 0);
        let content = (1, 1);
        let mut state = SurfaceReadiness::default();
        state.viewports.insert(
            toolbar,
            Viewport {
                toolbar_height: 0,
                toolbar_at_bottom: false,
                width: 1000,
                height: 700,
                scale: 1.0,
            },
        );
        state.viewports.insert(
            content,
            Viewport {
                toolbar_height: 0,
                toolbar_at_bottom: false,
                width: 1000,
                height: 614,
                scale: 1.0,
            },
        );
        let resized = Scene {
            viewport: Viewport {
                toolbar_height: 86,
                toolbar_at_bottom: false,
                width: 1100,
                height: 700,
                scale: 1.0,
            },
            browser_root: Default::default(),
            selection_target: None,
            active_document: Some(content),
            embedded: vec![(content, viz::adapter::SurfaceId(2))],
            placements: vec![Placement {
                document: toolbar,
                destination: DeviceRect::new(0, 0, 1100, 700),
            }],
            live_documents: vec![toolbar, content],
            background_documents: Vec::new(),
            tab_switcher_open: false,
            metadata: Vec::new(),
            root_revision: 0,
        };

        assert_eq!(state.observe(&display::Message::Scene(resized)), Some(true));
        assert!(state.has_ready_damage());
        assert!(!state.has_interaction_damage());

        // The retained toolbar and WebContents surfaces make the resized root
        // drawable immediately. A later Page frame can use the interaction
        // deadline without waiting for an exact toolbar size.
        assert!(state.observe_page(true));
        assert!(state.has_ready_damage());
        assert!(state.has_interaction_damage());

        state.viewports.insert(
            toolbar,
            Viewport {
                toolbar_height: 0,
                toolbar_at_bottom: false,
                width: 1100,
                height: 700,
                scale: 1.0,
            },
        );
        assert!(state.observe_page(false));
        assert!(state.has_ready_damage());
        assert!(state.has_interaction_damage());
    }
}
