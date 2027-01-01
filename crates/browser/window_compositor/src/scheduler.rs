//! Window presentation receives placement and already rendered Page surfaces.
//! No document, paint artifact, Page compositor, or raster worker lives here.
use crate::{
    source::{BeginFrame, LogicalBeginFrameSource},
    display::{self, Display},
    scene::{selected_surface, Document, Scene, SurfaceInfo},
    Client,
    DisplayConfig, DisplayExecutor,
    output::DisplayTarget,
};
use base_containers::FlatMap;
use foundation::begin_frame::BeginFrameSource;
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
    scene: Option<Scene>,
    surfaces: FlatMap<Document, SurfaceInfo>,
    /// DisplayDamageTracker::surface_states_, per Page producer.
    begin_frame_states: FlatMap<Document, Producer>,
    #[cfg_attr(not(test), allow(dead_code))]
    ready_damage: bool,
    interaction_damage: bool,
}

/// The host may stop waiting before the producer acknowledges the frame.
#[derive(Clone, Copy, Default)]
struct Producer {
    frames: viz::embedder::SurfaceBeginFrameState,
    late_deadline: Option<viz::BeginFrameId>,
}

impl SurfaceReadiness {
    fn affects_current_scene(&self, document: Document) -> bool {
        self.scene.as_ref().is_some_and(|scene| {
            scene
                .visible_documents()
                // The document generation may advance during a same-tab
                // navigation. It still replaces the Surface embedded by this
                // tab view. A different tab id is unreachable from this root.
                .any(|visible| visible.0 == document.0)
        })
    }

    fn prune(&mut self) {
        if let Some(scene) = &self.scene {
            for doc in scene.retired_surfaces(&self.surfaces, |info| info.revision.is_some()) {
                self.surfaces.remove(&doc);
            }
        }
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
                self.prune();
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
                // The display owner reclaims rejected frames and reports errors.
                let previous = self.surfaces.get(&document).copied();
                let info = submitted.surface_info(previous).ok()??;
                // RenderFrameMetadataProviderImpl::OnRenderFrameMetadataChanged
                // (render_frame_metadata_provider_impl.cc:128-154) notifies
                // RenderWidgetHostImpl::OnLocalSurfaceIdChanged (:2966-2984)
                // before activation. Repeated frames of the old Surface cannot
                // acknowledge a newer resize. Do not wait behind Display draws.
                self.surfaces.insert(document, info);
                if previous.is_none_or(|old| old.revision.is_some() != info.revision.is_some()) {
                    self.prune();
                }
                if previous.is_none_or(|old| old.id != info.id) {
                    (submitted.visual_properties_ack)();
                }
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
            | display::Message::SwapAck(_) => None,
        }
    }

    fn all_placed_surfaces_available(&self) -> bool {
        self.scene.as_ref().is_some_and(|scene| {
            !scene.placements.is_empty()
                && scene.visible_documents().all(|requested| {
                    let selected = selected_surface(&self.surfaces, requested, |s| s.revision.is_some());
                    // A new tab can expose its background before first paint.
                    // A resized surface can be clipped at its old dimensions,
                    // but the browser UI must match this root commit exactly.
                    match selected {
                        Some(doc) => scene.accepts_revision(requested, self.surfaces[&doc].revision.unwrap_or(0)),
                        None => scene.active_document == Some(requested) && requested.0 != 0,
                    }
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
        document: Document,
        frame_id: viz::BeginFrameId,
    ) {
        self.begin_frame_states
            .get_or_insert_with(document, Producer::default)
            .frames
            .OnBeginFrame(frame_id);
    }

    fn surface_acked(
        &mut self,
        document: Document,
        frame_id: viz::BeginFrameId,
    ) -> bool {
        self.begin_frame_states
            .get_mut(&document)
            .is_some_and(|producer| producer.frames.Acknowledge(frame_id))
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
        self.begin_frame_states.values().any(|producer| producer.frames.IsPending(current))
    }

    fn late_deadline(&mut self, document: Document, frame_id: viz::BeginFrameId) {
        if let Some(state) = self.begin_frame_states.get_mut(&document) {
            if state.frames.IsPending(frame_id) {
                state.late_deadline = Some(frame_id);
            }
        }
    }

    fn has_pending_host_draw(&self, current: viz::BeginFrameId) -> bool {
        self.begin_frame_states.values().any(|producer| {
            producer.frames.IsPending(current) && producer.late_deadline != Some(current)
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

pub(super) enum Command {
    Stop,
    Display(display::Message),
    Tick(BeginFrame),
    SwapSkipped,
    Ack(u64),
    /// SurfaceManager::SurfaceDamageExpected: a Page producer that needs
    /// BeginFrames was sent this one (CompositorFrameSinkSupport::OnBeginFrame).
    SurfaceDamageExpected {
        document: Document,
        frame_id: viz::BeginFrameId,
    },
    Signal { document: Document, signal: browser::FrameSignal },
}
enum DisplayWork {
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

pub(super) fn run(
    initialize_thread: platform::ThreadInitializer,
    font_render: platform::font::FontRenderSettings,
    raster: browser::MemoryAllocator,
    config: DisplayConfig,
    scheduler: &mut dyn viz::IDisplaySchedulerEngine<BeginFrame>,
    mut target: DisplayTarget,
    client: Client,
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
    let display_client = client.clone();
    let on_frame = completion.clone();
    let display_source = source.clone();
    let create_display = move || {
        let mut display = Display::New(target, display_client, config, font_render, raster);
        move |work: DisplayWork| -> io::Result<()> {
            // Completion tokens precede any queued draw on the Display owner.
            while let Ok(id) = ack_receiver.try_recv() {
                if display.Handle(display::Message::SwapAck(id), &post_swap_skipped, &post_ack)? {
                    display_source.request_begin_frame();
                }
            }
            if let DisplayWork::Command(message) = work {
                let tick = match &message {
                    display::Message::Submit { frame } => Some(frame.frame_time),
                    _ => None,
                };
                let result = display.Handle(message, &post_swap_skipped, &post_ack);
                if let (Some(done), Some(time)) = (&on_frame, tick) {
                    done(time);
                }
                if result? {
                    display_source.request_begin_frame();
                }
            }
            Ok(())
        }
    };
    let mut dispatch: Box<dyn FnMut(DisplayWork) -> io::Result<()>> = match config.display_executor {
        DisplayExecutor::CompositorThread => Box::new(create_display()),
        DisplayExecutor::DedicatedThread => {
            let (sender, work) = mpsc::channel();
            std::thread::Builder::new()
                .name("window-display".into())
                .stack_size(browser_renderer::stack::RENDER)
                .spawn(move || {
                    initialize_thread();
                    let mut handle = create_display();
                    for message in work {
                        if let Err(error) = handle(message) {
                            client.fatal("display", error);
                            break;
                        }
                    }
                })?;
            Box::new(move |message| sender.send(message).map_err(|_| io::Error::other("Display stopped")))
        }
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
            Ok(Command::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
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
            Ok(Command::Signal { document, signal: browser::FrameSignal::LateDeadline(frame_id) }) => {
                surfaces.late_deadline(document, frame_id);
            }
            Ok(Command::Signal { document, signal: browser::FrameSignal::DidNotProduce(frame_id) }) => {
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
        scene::Viewport,
        scene::{DeviceRect, Placement},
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
        let mut installed: crate::WindowScheduler = Box::new(selected);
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

    fn surface(width: u32, height: u32) -> SurfaceInfo {
        SurfaceInfo {
            id: Default::default(),
            viewport: Viewport {
                toolbar_height: 0,
                toolbar_at_bottom: false,
                width,
                height,
                scale: 1.0,
            },
            revision: Some(0),
        }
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

        state.surfaces.insert(toolbar, surface(1000, 700));
        assert!(state.affects_current_scene(content));
        assert!(!state.affects_current_scene((2, 1)));
        assert!(state.observe_page(true));
        assert!(state.has_ready_damage());
        assert!(state.has_interaction_damage());
        state.surfaces.insert(content, surface(900, 614));
        assert!(state.observe_page(false));
        assert!(state.has_ready_damage());
        state.surfaces.insert(content, surface(1000, 614));
        assert!(state.observe_page(false));
        assert!(state.has_ready_damage());
        assert!(state.has_interaction_damage());

        state.did_schedule_draw();
        assert!(!state.has_ready_damage());
        assert!(!state.has_interaction_damage());

        // A toolbar Page may finish the next browser mutation before the host
        // Scene message reaches Display. The newer toolbar must wait for its
        // matching root commit instead of appearing over the previous tab.
        state.surfaces.get_mut(&toolbar).unwrap().revision = Some(1);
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
        let closed = (2, 1);
        state.surfaces.insert(closed, surface(900, 614));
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
        assert!(!state.surfaces.contains_key(&closed));
        assert!(state.surfaces.contains_key(&content));
        let mut next = state.scene.clone().unwrap();
        next.embedded[0].0 = next_content;
        assert_eq!(state.observe(&display::Message::Scene(next)), Some(true));
        assert!(state.surfaces.contains_key(&content));
        state.surfaces.insert(next_content, surface(1000, 614));
        state.prune();
        assert!(!state.surfaces.contains_key(&content));
        assert!(state.has_ready_damage());
        assert!(!state.has_interaction_damage());
    }

    #[test]
    fn resized_root_uses_stale_toolbar_without_latching_interaction() {
        let toolbar = (0, 0);
        let content = (1, 1);
        let mut state = SurfaceReadiness::default();
        state.surfaces.insert(toolbar, surface(1000, 700));
        state.surfaces.insert(content, surface(1000, 614));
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

        state.surfaces.insert(toolbar, surface(1100, 700));
        assert!(state.observe_page(false));
        assert!(state.has_ready_damage());
        assert!(state.has_interaction_damage());
    }
}
